use crate::db::StateStore;
use crate::scanner::discover_all;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use pylaios_core::{DiscoveryConfig, StoragePaths, load_or_create_config};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;

pub const DEFAULT_WATCH_DEBOUNCE: Duration = Duration::from_secs(2);
const PENDING_DIR_RETRY_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Error)]
pub enum WatchError {
    #[error("初始化文件系统监听器失败: {0}")]
    Notify(#[from] notify::Error),
    #[error("读取应用发现配置失败: {0}")]
    Config(#[from] pylaios_core::ConfigError),
    #[error("所有 {attempted} 个候选目录均注册监听失败: {details}")]
    AllWatchesFailed { attempted: usize, details: String },
}

/// 收集待监听的应用目录（已存在的开始菜单/Scoop Shims，以及全部已去重的用户自定义目录——不静默丢弃暂不存在的自定义目录）。
pub fn collect_watch_dirs(cfg: &DiscoveryConfig) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if cfg.scan_start_menu {
        if let Ok(program_data) = std::env::var("ProgramData") {
            let p = PathBuf::from(program_data)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs");
            if p.is_dir() {
                candidates.push(p);
            }
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            let p = PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs");
            if p.is_dir() {
                candidates.push(p);
            }
        }
    }
    if cfg.scan_scoop {
        let scoop_shims = if let Ok(scoop_root) = std::env::var("SCOOP") {
            Some(PathBuf::from(scoop_root).join("shims"))
        } else {
            std::env::var("USERPROFILE")
                .ok()
                .map(|u| PathBuf::from(u).join("scoop").join("shims"))
        };
        if let Some(p) = scoop_shims
            && p.is_dir()
        {
            candidates.push(p);
        }
    }
    // 用户显式配置的自定义目录无论当前是否存在/可访问，均保留进入监听与失败报告/后台重试链路，绝不静默丢弃。
    for custom in &cfg.custom_dirs {
        candidates.push(custom.path.clone());
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for dir in candidates {
        let key = crate::scanner::normalize_path_key_bytes(&dir);
        if seen.insert(key) {
            out.push(dir);
        }
    }
    out
}

fn is_relevant_event(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) | EventKind::Any
    )
}

/// 后台目录增量监听器：监听开始菜单、Scoop 与自定义绿色目录，防抖后自动增量同步 SQLite 应用索引。
pub struct AppDirWatcher {
    watched_dirs: Vec<PathBuf>,
    pending_dirs: Vec<PathBuf>,
    failed_dirs: Vec<(PathBuf, String)>,
    thread: Option<JoinHandle<()>>,
    done_rx: mpsc::Receiver<()>,
}

impl AppDirWatcher {
    pub fn start(
        paths: StoragePaths,
        stop: Arc<AtomicBool>,
        debounce: Duration,
    ) -> Result<Self, WatchError> {
        let cfg = load_or_create_config(&paths.config_file)?;
        let candidate_dirs = collect_watch_dirs(&cfg.discovery);

        // 使用有界容量为 1 的唤醒通道 + 原子脏标志合并高频事件，彻底杜绝事件风暴导致的无界内存增长。
        let dirty = Arc::new(AtomicBool::new(false));
        let dirty_cb = Arc::clone(&dirty);
        let (wake_tx, wake_rx) = mpsc::sync_channel::<()>(1);
        let mut watcher: RecommendedWatcher =
            notify::recommended_watcher(move |res: notify::Result<notify::Event>| match res {
            Ok(event) => {
                if is_relevant_event(&event.kind) {
                    dirty_cb.store(true, Ordering::Release);
                    let _ = wake_tx.try_send(());
                }
            }
            Err(err) => {
                eprintln!("[Pylaios Watcher] 目录监听事件异常: {err}");
            }
        })?;

        let attempted = candidate_dirs.len();
        let mut watched_dirs = Vec::new();
        let mut pending_dirs = Vec::new();
        let mut failed_dirs = Vec::new();
        for dir in candidate_dirs {
            if !dir.is_dir() {
                eprintln!(
                    "[Pylaios Watcher] 目录暂不存在，已加入后台自动挂接队列: {}",
                    dir.display()
                );
                pending_dirs.push(dir);
                continue;
            }
            match watcher.watch(&dir, RecursiveMode::Recursive) {
                Ok(()) => watched_dirs.push(dir),
                Err(err) => {
                    let msg = err.to_string();
                    eprintln!(
                        "[Pylaios Watcher] 注册目录监听失败 ({}): {msg}",
                        dir.display()
                    );
                    failed_dirs.push((dir, msg));
                }
            }
        }

        // 若所有候选目录均已存在却全部注册监听失败（且无待创建目录），直接返回错误而不是启动空监听器。
        if attempted > 0 && watched_dirs.is_empty() && pending_dirs.is_empty() {
            let details = failed_dirs
                .iter()
                .map(|(p, e)| format!("{} ({e})", p.display()))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(WatchError::AllWatchesFailed { attempted, details });
        }

        let mut pending_retry_dirs = pending_dirs.clone();

        let (done_tx, done_rx) = mpsc::sync_channel::<()>(1);
        let debounce = debounce.max(Duration::from_millis(200));
        let thread = std::thread::spawn(move || {
            // 持有 watcher 直至线程退出，确保目录句柄随线程结束确定性释放
            let mut watcher = watcher;
            let mut pending_deadline: Option<Instant> = None;
            let mut next_retry_at = Instant::now() + PENDING_DIR_RETRY_INTERVAL;

            while !stop.load(Ordering::Acquire) {
                if !pending_retry_dirs.is_empty() && Instant::now() >= next_retry_at {
                    let mut still_pending = Vec::new();
                    let mut newly_attached = false;
                    for dir in pending_retry_dirs.drain(..) {
                        if dir.is_dir() && watcher.watch(&dir, RecursiveMode::Recursive).is_ok() {
                            println!(
                                "[Pylaios Watcher] 目录已就绪并自动恢复监听: {}",
                                dir.display()
                            );
                            newly_attached = true;
                        } else {
                            still_pending.push(dir);
                        }
                    }
                    pending_retry_dirs = still_pending;
                    next_retry_at = Instant::now() + PENDING_DIR_RETRY_INTERVAL;
                    if newly_attached {
                        pending_deadline = Some(Instant::now() + debounce);
                    }
                }

                if dirty.swap(false, Ordering::AcqRel) {
                    pending_deadline = Some(Instant::now() + debounce);
                }

                let wait_slice = match pending_deadline {
                    Some(deadline) => {
                        let now = Instant::now();
                        if now >= deadline {
                            pending_deadline = None;
                            run_incremental_reconcile(&paths);
                            continue;
                        }
                        (deadline - now).min(Duration::from_millis(200))
                    }
                    None => Duration::from_millis(200),
                };

                match wake_rx.recv_timeout(wait_slice) {
                    Ok(()) => {
                        if dirty.swap(false, Ordering::AcqRel) {
                            pending_deadline = Some(Instant::now() + debounce);
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }

            let _ = done_tx.try_send(());
        });

        Ok(Self {
            watched_dirs,
            pending_dirs,
            failed_dirs,
            thread: Some(thread),
            done_rx,
        })
    }

    pub fn watched_dirs(&self) -> &[PathBuf] {
        &self.watched_dirs
    }

    pub fn pending_dirs(&self) -> &[PathBuf] {
        &self.pending_dirs
    }

    pub fn failed_dirs(&self) -> &[(PathBuf, String)] {
        &self.failed_dirs
    }

    /// 有界等待监听线程收敛退出，避免守护进程关闭时阻塞。
    pub fn shutdown(mut self, timeout: Duration) {
        if let Some(handle) = self.thread.take() {
            match self.done_rx.recv_timeout(timeout) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                    if let Err(payload) = handle.join() {
                        eprintln!("[Pylaios Watcher] 监听线程异常 panic: {payload:?}");
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    eprintln!(
                        "[Pylaios Watcher] 等待监听线程在 {:?} 内退出超时，将继续结束进程。",
                        timeout
                    );
                }
            }
        }
    }
}

fn run_incremental_reconcile(paths: &StoragePaths) {
    let cfg = match load_or_create_config(&paths.config_file) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("[Pylaios Watcher] 重载配置失败，跳过本次增量扫描: {err}");
            return;
        }
    };
    let outcome = match discover_all(&cfg.discovery) {
        Ok(o) => o,
        Err(err) => {
            eprintln!("[Pylaios Watcher] 增量应用扫描失败: {err}");
            return;
        }
    };
    let mut store = match StateStore::open(&paths.state_db) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("[Pylaios Watcher] 打开本地索引数据库失败: {err}");
            return;
        }
    };
    match store.reconcile_apps(&outcome.apps, &outcome.succeeded_sources) {
        Ok(report) => {
            if cfg.general.history_days > 0 {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                if let Err(err) = store.prune_history(cfg.general.history_days, now) {
                    eprintln!("[Pylaios Watcher] 清理过期历史失败: {err}");
                }
            }
            println!(
                "[Pylaios Watcher] 目录变动触发增量同步：已同步 {} 个应用，清理 {} 个失效条目。",
                report.upserted, report.removed
            );
        }
        Err(err) => {
            eprintln!("[Pylaios Watcher] 写入增量应用索引失败: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_and_deduplicates_existing_custom_dirs() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pylaios_watch_test_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();

        let cfg = DiscoveryConfig {
            scan_start_menu: false,
            scan_registry: false,
            scan_scoop: false,
            custom_dirs: vec![
                pylaios_core::CustomScanDir {
                    path: dir.clone(),
                    max_depth: 2,
                },
                pylaios_core::CustomScanDir {
                    path: dir.clone(),
                    max_depth: 2,
                },
                pylaios_core::CustomScanDir {
                    path: dir.join("nonexistent_sub"),
                    max_depth: 2,
                },
            ],
            ..Default::default()
        };

        let dirs = collect_watch_dirs(&cfg);
        // 保留已去重的两个不同自定义目录（含暂不存在的目录，交由 start() 报告失败并后台重试）
        assert_eq!(dirs.len(), 2);
        assert_eq!(dirs[0], dir);
        assert_eq!(dirs[1], dir.join("nonexistent_sub"));

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
