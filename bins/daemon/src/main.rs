#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod menu;
mod routing;
mod tray;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand};
use pylaios_core::{
    AppEntry, AppSourceKind, DiscoveryConfig, GeneralSettingsPatch, LaunchProfile, ModifierConfig,
    PickerLayout, PylaiosConfig, RoutingRule, RuleAction, StoragePaths, ThemeMode, UrlRule,
    WindowPosition, append_routing_rule, append_url_rule, delete_launch_profile,
    delete_routing_rule, delete_url_rule, duplicate_routing_rule, load_or_create_config,
    move_routing_rule, patch_general_settings_ext, save_discovery_config, save_launch_profile,
    save_modifiers_config, set_routing_rule_enabled, set_url_rule_enabled, update_routing_rule,
    update_url_rule,
};
use pylaios_discovery::{
    CachedIcon, HistoryRow, StateStore, TrustedDirConfig, build_pinyin_keys, compute_app_id,
    dedup_apps_by_exec_path, discover_all, parse_windows_args,
};
use pylaios_executor::{build_launch_plans, execute_plans};
use pylaios_ipc::{IpcError, IpcRequest, IpcResponse, default_pipe_name, send_request};
use pylaios_router::{parse_trusted_dir_config, read_dir_config_in};
use pylaios_ui::{
    ConsoleActions, ConsoleBgEvent, ConsoleInit, EditAppInput, NewAppInput, PickerActions,
    PickerBgEvent, PickerInit, build_file_peek, run_console_window, run_picker_window,
};
use std::collections::BTreeMap;
use routing::{
    PickerLaunchOptions, RouteDispatchOutcome, apply_picker_candidate_rules, evaluate_and_dispatch,
    now_unix_secs, record_open_history, spawn_picker_process,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

#[derive(Parser)]
#[command(name = "pylaios", about = "Pylaios 现代应用选择器与本地意图路由器")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// 打开图形化管理后台（默认）
    Console,
    /// 启动单实例常驻守护进程（Named Pipe IPC + 静默路由转发）
    Daemon,
    /// 探测后台守护进程运行状态
    Ping,
    /// 优雅停止正在运行的后台守护进程
    StopDaemon,
    /// 通过意图路由引擎打开目标文件（优先经 Named Pipe 转发至守护进程）
    Route {
        /// 强制弹出选择器（等同于按住 Shift 键）
        #[arg(long)]
        force_picker: bool,
        /// 是否以管理员身份启动 (UAC)
        #[arg(long)]
        elevate: bool,
        /// 目标文件或文件夹路径
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// 为一个或多个目标文件弹出应用选择器
    Pick {
        /// 是否默认以管理员身份启动 (UAC)
        #[arg(long)]
        elevate: bool,
        /// 顶部/底部规则提示文案（由路由引擎透传）
        #[arg(long)]
        rule_banner: Option<String>,
        /// 仅展示指定候选应用 ID / 名称（可重复传参）
        #[arg(long = "filter")]
        filter_candidates: Vec<String>,
        /// 置顶展示指定候选应用 ID / 名称（可重复传参）
        #[arg(long = "pin")]
        pin_candidates: Vec<String>,
        /// 目标文件或文件夹路径
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// 注册当前用户（HKCU）资源管理器右键菜单
    RegisterMenu,
    /// 移除当前用户（HKCU）资源管理器右键菜单
    UnregisterMenu,
}

fn resolve_storage() -> Result<(PathBuf, StoragePaths)> {
    let exe = std::env::current_exe().context("获取当前可执行文件路径失败")?;
    let exe_dir = exe.parent().context("无法解析可执行文件所在目录")?;
    let paths = StoragePaths::resolve(exe_dir)?;
    paths.ensure_dirs()?;
    Ok((exe, paths))
}

fn main() -> Result<()> {
    // Windows COM LocalServer32 激活时会向进程自动追加 `-Embedding` / `/Embedding`；
    // 允许 1 个或多个纯 Embedding 标志（兼容旧版注册表已写入 `-Embedding` 导致重复追加的场景），
    // 同时绝不误伤 `pylaios.exe route -- -Embedding` 等带业务子命令的调用。
    let raw_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let is_com_embedding = !raw_args.is_empty()
        && raw_args.iter().all(|arg| {
            arg.to_str().is_some_and(|s| {
                s.eq_ignore_ascii_case("-Embedding") || s.eq_ignore_ascii_case("/Embedding")
            })
        });
    if is_com_embedding {
        let (exe_path, _paths) = resolve_storage()?;
        return run_com_embedding(&exe_path);
    }

    let cli = Cli::parse();
    let (exe_path, paths) = resolve_storage()?;

    match cli.command.unwrap_or(Commands::Console) {
        Commands::Console => run_console(&exe_path, &paths),
        Commands::Daemon => tray::run_daemon_with_tray(&exe_path, &paths),
        Commands::Ping => run_ping(),
        Commands::StopDaemon => run_stop_daemon(),
        Commands::Route {
            force_picker,
            elevate,
            files,
        } => run_route(&exe_path, &paths, &files, force_picker, elevate),
        Commands::Pick {
            elevate,
            rule_banner,
            filter_candidates,
            pin_candidates,
            files,
        } => run_picker(
            &exe_path,
            &paths,
            &files,
            PickerLaunchOptions {
                elevate,
                rule_banner,
                filter_candidates,
                pin_candidates,
            },
        ),
        Commands::RegisterMenu => {
            menu::register_classic_menu(&exe_path)?;
            println!("已成功注册当前用户（HKCU）右键菜单。");
            Ok(())
        }
        Commands::UnregisterMenu => {
            menu::unregister_classic_menu()?;
            println!("已移除当前用户（HKCU）右键菜单。");
            Ok(())
        }
    }
}

fn run_com_embedding(exe_path: &Path) -> Result<()> {
    let exe_owned = exe_path.to_path_buf();
    let _dispatched = pylaios_win_bridge::run_com_embedding_server(
        std::time::Duration::from_secs(15),
        move |files| {
            // 1. 优先通过 Named Pipe 毫秒级转发给常驻守护进程（避免阻塞 COM RPC 返回 Explorer）
            if let Some(utf8_files) = files
                .iter()
                .map(|p| p.to_str().map(str::to_string))
                .collect::<Option<Vec<String>>>()
                && let Ok(pipe_name) = default_pipe_name()
            {
                let req = IpcRequest::OpenTargets {
                    files: utf8_files,
                    force_picker: true,
                    elevate: false,
                };
                match send_request(&pipe_name, &req, 1500) {
                    Ok(IpcResponse::Accepted { .. }) => return,
                    Ok(IpcResponse::Error { message }) => {
                        eprintln!("[Pylaios COM] 守护进程路由失败，回退独立子进程拉起: {message}");
                    }
                    Ok(other) => {
                        eprintln!(
                            "[Pylaios COM] 收到未预期 IPC 响应，回退独立子进程拉起: {other:?}"
                        );
                    }
                    Err(err) => {
                        eprintln!("[Pylaios COM] IPC 不可用，回退独立子进程拉起: {err}");
                    }
                }
            }
            // 2. 守护进程未运行或含非 UTF-8 路径时，异步拉起独立子进程执行 route --force-picker，不阻塞 COM Execute 返回
            if let Err(err) = std::process::Command::new(&exe_owned)
                .arg("route")
                .arg("--force-picker")
                .args(&files)
                .spawn()
            {
                eprintln!("[Pylaios COM] 回退启动独立路由进程失败: {err}");
            }
        },
    )
    .context("COM -Embedding 本地服务端运行失败")?;
    Ok(())
}

fn run_ping() -> Result<()> {
    let pipe_name = default_pipe_name()?;
    match send_request(&pipe_name, &IpcRequest::Ping, 1500)? {
        IpcResponse::Pong { pid, version } => {
            println!("Pylaios 守护进程运行中 (PID={pid}, version={version})");
            Ok(())
        }
        IpcResponse::Error { message } => bail!("守护进程返回错误: {message}"),
        other => bail!("收到未预期的 IPC 响应: {other:?}"),
    }
}

fn run_stop_daemon() -> Result<()> {
    let pipe_name = default_pipe_name()?;
    match send_request(&pipe_name, &IpcRequest::Shutdown, 2000)? {
        IpcResponse::Accepted { message } => {
            println!("{message}");
            Ok(())
        }
        IpcResponse::Error { message } => bail!("停止守护进程失败: {message}"),
        other => bail!("收到未预期的 IPC 响应: {other:?}"),
    }
}

fn run_route(
    exe_path: &Path,
    paths: &StoragePaths,
    files: &[PathBuf],
    force_picker: bool,
    elevate: bool,
) -> Result<()> {
    // 优先通过 Named Pipe 转发至常驻守护进程；若路径含非 UTF-8 字符则直接本地无损处理
    if let Some(utf8_files) = files
        .iter()
        .map(|p| p.to_str().map(str::to_string))
        .collect::<Option<Vec<String>>>()
    {
        let pipe_name = default_pipe_name()?;
        let req = IpcRequest::OpenTargets {
            files: utf8_files,
            force_picker,
            elevate,
        };
        match send_request(&pipe_name, &req, 1500) {
            Ok(IpcResponse::Accepted { message }) => {
                println!("{message}");
                return Ok(());
            }
            Ok(IpcResponse::Error { message }) => {
                return Err(anyhow!("守护进程路由失败: {message}"));
            }
            Ok(other) => {
                return Err(anyhow!("守护进程返回了未预期的响应: {other:?}"));
            }
            Err(IpcError::ServerNotRunning) => {
                // 守护进程未启动时回退至本进程直接求值并执行
            }
            Err(err) => {
                return Err(anyhow!("通过 Named Pipe 连接守护进程失败: {err}"));
            }
        }
    }

    let cfg = load_or_create_config(&paths.config_file)?;
    match evaluate_and_dispatch(paths, &cfg, files, force_picker, elevate)? {
        RouteDispatchOutcome::SilentOpened(msg) => {
            println!("{msg}");
            Ok(())
        }
        RouteDispatchOutcome::NeedPicker(opts) => run_picker(exe_path, paths, files, opts),
    }
}

struct DaemonPickerActions {
    exe_path: PathBuf,
    paths: StoragePaths,
    files: Vec<PathBuf>,
    apps: Vec<AppEntry>,
    incognito: bool,
    history_days: u32,
}

impl PickerActions for DaemonPickerActions {
    fn start_icon_loader(&mut self) -> Option<Receiver<PickerBgEvent>> {
        let (tx, rx) = mpsc::channel();
        let apps_bg = self.apps.clone();
        let db_path = self.paths.state_db.clone();
        std::thread::spawn(move || {
            let res = StateStore::open(&db_path)
                .and_then(|mut s| s.load_or_extract_icons(&apps_bg));
            let ev = match res {
                Ok(outcome) => {
                    for warn in &outcome.warnings {
                        eprintln!("[Pylaios] {warn}");
                    }
                    PickerBgEvent::IconsLoaded {
                        icons: outcome.icons,
                        warnings: outcome.warnings.len(),
                    }
                }
                Err(err) => PickerBgEvent::Error(format!("加载应用图标缓存失败: {err}")),
            };
            let _ = tx.send(ev);
        });
        Some(rx)
    }

    fn launch_app(&mut self, app_id: &str, elevate: bool) -> Result<(), String> {
        let Some(app) = self.apps.iter().find(|a| a.id == app_id) else {
            return Err("未找到对应的应用条目。".to_string());
        };
        let plans = build_launch_plans(app, None, &self.files, elevate)
            .map_err(|e| format!("构造启动计划失败: {e}"))?;
        execute_plans(&plans).map_err(|e| format!("启动失败: {e}"))?;
        if !self.incognito {
            record_open_history(&self.paths.state_db, &self.files, &app.id, self.history_days)
                .map_err(|e| format!("目标已启动，但记录打开历史失败: {e}"))?;
        }
        Ok(())
    }

    fn save_ext_rule(&mut self, ext: &str, app_id: &str) -> Result<(), String> {
        let ext_clean = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        if ext_clean.is_empty() {
            return Err("无法识别文件扩展名".to_string());
        }
        let app_name = self
            .apps
            .iter()
            .find(|a| a.id == app_id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| app_id.to_string());
        let rule = RoutingRule {
            name: format!(".{ext_clean} 默认用 {app_name} 打开"),
            enabled: true,
            when_profile: vec![],
            ext: vec![ext_clean],
            dir_paths: vec![],
            dir_recursive: true,
            has_ancestor: vec![],
            when_process_running: None,
            zone_id_min: None,
            min_size: None,
            file_count: None,
            mime_prefix: None,
            action: RuleAction::Open,
            target: Some(format!("app:{app_id}")),
            candidates: vec![],
        };
        append_routing_rule(&self.paths.config_file, &rule)
            .map_err(|e| format!("保存默认打开规则失败: {e}"))
    }

    fn set_theme(&mut self, theme: ThemeMode) -> Result<(), String> {
        patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                theme: Some(theme),
                ..Default::default()
            },
        )
        .map_err(|e| format!("保存主题设置失败: {e}"))
    }

    fn set_layout(&mut self, layout: PickerLayout) -> Result<(), String> {
        patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                picker_layout: Some(layout),
                ..Default::default()
            },
        )
        .map_err(|e| format!("保存布局设置失败: {e}"))
    }

    fn open_native_openwith(&mut self) -> Result<(), String> {
        if self.files.len() > 1 {
            return Err(format!(
                "Windows 原生 OpenWith.exe 仅支持单文件（当前选中 {} 项），请直接使用上方应用列表多选打开。",
                self.files.len()
            ));
        }
        pylaios_win_bridge::launch_native_openwith(&self.files[0])
            .map_err(|e| format!("调用 Windows 原生打开方式失败: {e}"))
    }

    fn open_console(&mut self) -> Result<(), String> {
        std::process::Command::new(&self.exe_path)
            .arg("console")
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("打开管理后台失败: {e}"))
    }
}

fn run_picker(
    exe_path: &Path,
    paths: &StoragePaths,
    files: &[PathBuf],
    opts: PickerLaunchOptions,
) -> Result<()> {
    let Some(_single_guard) = pylaios_win_bridge::acquire_single_instance(
        "Local\\Pylaios.Picker.SingleInstance",
        "Pylaios — 选择打开方式",
    ) else {
        return Ok(());
    };
    let cfg = load_or_create_config(&paths.config_file)?;
    let store = StateStore::open(&paths.state_db)?;
    let mut visible_apps = dedup_apps_by_exec_path(store.list_apps(false)?);
    visible_apps.sort_by_key(|a| a.name.to_lowercase());

    let first = &files[0];
    let target_title = first
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| first.to_string_lossy().into_owned());
    let target_subtitle = first.to_string_lossy().into_owned();
    let target_ext = first
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let dir_hash = routing::compute_dir_hash(first);
    let history_scores = target_ext
        .as_deref()
        .and_then(|ext| store.query_ext_frecency(ext, &dir_hash, now_unix_secs()).ok())
        .unwrap_or_default();
    drop(store);

    let win_rec = target_ext
        .as_deref()
        .map(pylaios_win_bridge::query_windows_ext_recommendations)
        .unwrap_or_default();

    let filtered_apps =
        apply_picker_candidate_rules(visible_apps, &opts.filter_candidates, &opts.pin_candidates);
    let mut pinned_candidates = opts.pin_candidates.clone();
    pinned_candidates.extend(opts.filter_candidates.iter().cloned());

    let file_peek = Some(build_file_peek(files));

    let init = PickerInit {
        target_title,
        target_subtitle,
        target_ext,
        target_count: files.len(),
        apps: filtered_apps.clone(),
        initial_icons: HashMap::new(),
        theme: cfg.general.theme,
        layout: cfg.general.picker_layout,
        elevate: opts.elevate,
        enable_quick_preview: cfg.general.enable_quick_preview,
        rule_banner: opts.rule_banner,
        file_peek,
        pinned_candidates,
        history_scores,
        win_recommended_paths: win_rec.recommended_exe_paths,
        win_recommended_names: win_rec.recommended_ui_names,
        win_perceived_type: win_rec.perceived_type,
    };

    let actions = DaemonPickerActions {
        exe_path: exe_path.to_path_buf(),
        paths: paths.clone(),
        files: files.to_vec(),
        apps: filtered_apps,
        incognito: cfg.general.incognito,
        history_days: cfg.general.history_days,
    };

    let res = run_picker_window(init, actions).map_err(|e| anyhow!("运行 Picker 窗口失败: {e}"));
    drop(_single_guard);
    res
}

struct DaemonConsoleActions {
    exe_path: PathBuf,
    paths: StoragePaths,
    cfg: PylaiosConfig,
    initial_apps_for_bg: Vec<AppEntry>,
}

impl ConsoleActions for DaemonConsoleActions {
    fn start_initial_icon_load(&mut self) -> Option<Receiver<ConsoleBgEvent>> {
        let (tx, rx) = mpsc::channel();
        let apps_bg = std::mem::take(&mut self.initial_apps_for_bg);
        let db_path = self.paths.state_db.clone();
        std::thread::spawn(move || {
            let res = StateStore::open(&db_path)
                .and_then(|mut s| s.load_or_extract_icons(&apps_bg));
            let ev = match res {
                Ok(outcome) => {
                    for warn in &outcome.warnings {
                        eprintln!("[Pylaios] {warn}");
                    }
                    ConsoleBgEvent::IconsLoaded {
                        icons: outcome.icons,
                        warnings: outcome.warnings.len(),
                    }
                }
                Err(err) => ConsoleBgEvent::Banner {
                    message: format!("加载应用图标缓存失败: {err}"),
                    is_error: true,
                },
            };
            let _ = tx.send(ev);
        });
        Some(rx)
    }

    fn trigger_rescan(&mut self) -> Result<Receiver<ConsoleBgEvent>, String> {
        let (tx, rx) = mpsc::channel();
        let discovery_cfg = self.cfg.discovery.clone();
        let history_days = self.cfg.general.history_days;
        let db_path = self.paths.state_db.clone();
        std::thread::spawn(move || {
            let res = (|| -> Result<ConsoleBgEvent> {
                let outcome = discover_all(&discovery_cfg)?;
                let mut store = StateStore::open(&db_path)?;
                let report = store.reconcile_apps(&outcome.apps, &outcome.succeeded_sources)?;
                if history_days > 0 {
                    store.prune_history(history_days, now_unix_secs())?;
                }
                let latest_apps = store.list_apps(true)?;
                let icon_outcome = store.load_or_extract_icons(&latest_apps)?;
                for warn in &icon_outcome.warnings {
                    eprintln!("[Pylaios] {warn}");
                }
                let latest_hist = store.list_recent_history(100)?;
                let warn_cnt = outcome.failed_sources.len() + outcome.partial_sources.len();
                let icon_warn_cnt = icon_outcome.warnings.len();
                let message = if warn_cnt > 0 || icon_warn_cnt > 0 {
                    format!(
                        "扫描完成：已同步 {} 个应用（清理 {} 个），另有 {warn_cnt} 个来源告警、{icon_warn_cnt} 个图标提取告警。",
                        report.upserted, report.removed
                    )
                } else {
                    format!(
                        "扫描完成：已同步 {} 个应用，清理失效条目 {} 个。",
                        report.upserted, report.removed
                    )
                };
                Ok(ConsoleBgEvent::RescanFinished {
                    apps: latest_apps,
                    icons: icon_outcome.icons,
                    history: latest_hist,
                    message,
                })
            })();
            let ev = match res {
                Ok(ev) => ev,
                Err(err) => ConsoleBgEvent::Banner {
                    message: format!("扫描失败: {err}"),
                    is_error: true,
                },
            };
            let _ = tx.send(ev);
        });
        Ok(rx)
    }

    fn open_picker_now(&mut self) -> Result<(), String> {
        spawn_picker_process(
            &self.exe_path,
            std::slice::from_ref(&self.paths.config_file),
            &PickerLaunchOptions::default(),
        )
        .map_err(|e| format!("唤起应用选择器失败: {e}"))
    }

    fn set_app_hidden(&mut self, app_id: &str, hidden: bool) -> Result<(), String> {
        StateStore::open(&self.paths.state_db)
            .and_then(|s| s.set_app_hidden(app_id, hidden))
            .map_err(|e| format!("更新应用状态失败: {e}"))
    }

    fn add_manual_app(
        &mut self,
        input: NewAppInput,
    ) -> Result<(Vec<AppEntry>, HashMap<String, CachedIcon>), String> {
        let raw_exec = input.exec_path.trim().trim_matches('"');
        if raw_exec.is_empty() {
            return Err("请选择或输入应用程序的可执行文件路径。".to_string());
        }
        let exec_path = PathBuf::from(raw_exec);
        if !exec_path.is_file() {
            return Err(format!("可执行文件不存在或不是有效文件：{}", exec_path.display()));
        }

        let name = {
            let trimmed = input.name.trim();
            if trimmed.is_empty() {
                exec_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("未命名应用")
                    .to_string()
            } else {
                trimmed.to_string()
            }
        };

        let default_args = if input.default_args_raw.trim().is_empty() {
            Vec::new()
        } else {
            parse_windows_args(input.default_args_raw.trim())
                .map_err(|e| format!("解析默认启动参数失败（请检查引号配对）: {e}"))?
        };

        let working_dir = {
            let trimmed = input.working_dir.trim().trim_matches('"');
            if trimmed.is_empty() {
                None
            } else {
                let dir = PathBuf::from(trimmed);
                if !dir.is_dir() {
                    return Err(format!("工作目录不存在或不是有效文件夹：{}", dir.display()));
                }
                Some(dir)
            }
        };

        let aliases: Vec<String> = input
            .aliases_csv
            .split([',', '，', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();

        let (pinyin_full, pinyin_abbr) = build_pinyin_keys(&name);
        let id = compute_app_id(&exec_path, &default_args);
        let entry = AppEntry {
            id,
            name,
            pinyin_full,
            pinyin_abbr,
            exec_path,
            aumid: None,
            source: AppSourceKind::Manual,
            default_args,
            working_dir,
            icon_location: None,
            aliases,
            hidden: false,
            updated_at: now_unix_secs(),
        };

        let mut store = StateStore::open(&self.paths.state_db)
            .map_err(|e| format!("打开应用库数据库失败: {e}"))?;
        store
            .upsert_apps(std::slice::from_ref(&entry))
            .map_err(|e| format!("写入手动应用失败: {e}"))?;
        let icons = store
            .load_or_extract_icons(std::slice::from_ref(&entry))
            .map(|o| o.icons)
            .unwrap_or_default();
        let apps = store
            .list_apps(true)
            .map_err(|e| format!("应用已写入但刷新列表失败: {e}"))?;
        Ok((apps, icons))
    }

    fn update_app(
        &mut self,
        input: EditAppInput,
    ) -> Result<(Vec<AppEntry>, HashMap<String, CachedIcon>), String> {
        let mut store = StateStore::open(&self.paths.state_db)
            .map_err(|e| format!("打开应用库数据库失败: {e}"))?;
        let apps = store
            .list_apps(true)
            .map_err(|e| format!("读取应用库失败: {e}"))?;
        let Some(mut existing) = apps.into_iter().find(|a| a.id == input.app_id) else {
            return Err("未找到目标应用记录。".to_string());
        };

        let raw_exec = input.exec_path.trim().trim_matches('"');
        if raw_exec.is_empty() {
            return Err("可执行文件路径不能为空。".to_string());
        }
        let exec_path = PathBuf::from(raw_exec);
        if !exec_path.is_file() {
            return Err(format!("可执行文件不存在：{}", exec_path.display()));
        }

        let name = input.name.trim();
        if !name.is_empty() {
            existing.name = name.to_string();
            let (pf, pa) = build_pinyin_keys(name);
            existing.pinyin_full = pf;
            existing.pinyin_abbr = pa;
        }
        existing.exec_path = exec_path;
        existing.default_args = if input.default_args_raw.trim().is_empty() {
            Vec::new()
        } else {
            parse_windows_args(input.default_args_raw.trim())
                .map_err(|e| format!("解析默认启动参数失败: {e}"))?
        };
        existing.working_dir = {
            let trimmed = input.working_dir.trim().trim_matches('"');
            if trimmed.is_empty() {
                None
            } else {
                let d = PathBuf::from(trimmed);
                if !d.is_dir() {
                    return Err(format!("工作目录不存在：{}", d.display()));
                }
                Some(d)
            }
        };
        existing.aliases = input
            .aliases_csv
            .split([',', '，', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        existing.updated_at = now_unix_secs();

        store
            .upsert_apps(std::slice::from_ref(&existing))
            .map_err(|e| format!("更新应用记录失败: {e}"))?;
        let icons = store
            .load_or_extract_icons(std::slice::from_ref(&existing))
            .map(|o| o.icons)
            .unwrap_or_default();
        let latest = store
            .list_apps(true)
            .map_err(|e| format!("刷新应用列表失败: {e}"))?;
        Ok((latest, icons))
    }

    fn delete_manual_app(&mut self, app_id: &str) -> Result<Vec<AppEntry>, String> {
        let store = StateStore::open(&self.paths.state_db)
            .map_err(|e| format!("打开应用库数据库失败: {e}"))?;
        let apps = store
            .list_apps(true)
            .map_err(|e| format!("读取应用库失败: {e}"))?;
        let Some(target) = apps.iter().find(|a| a.id == app_id) else {
            return Err("未找到目标应用记录。".to_string());
        };
        if target.source != AppSourceKind::Manual {
            return Err("仅支持删除手动添加的应用；系统扫描应用请使用「隐藏」。".to_string());
        }
        store
            .delete_app(app_id)
            .map_err(|e| format!("删除手动应用失败: {e}"))?;
        store
            .list_apps(true)
            .map_err(|e| format!("应用已删除但刷新列表失败: {e}"))
    }

    fn launch_app_directly(
        &mut self,
        app_id: &str,
        profile_key: Option<&str>,
    ) -> Result<(), String> {
        let store = StateStore::open(&self.paths.state_db)
            .map_err(|e| format!("打开应用库失败: {e}"))?;
        let apps = store
            .list_apps(true)
            .map_err(|e| format!("读取应用库失败: {e}"))?;
        let Some(app) = apps.iter().find(|a| a.id == app_id) else {
            return Err("未找到目标应用。".to_string());
        };
        let prof = profile_key.and_then(|k| self.cfg.profiles.get(k));
        let elevate = prof.is_some_and(|p| p.elevate);
        let plans = build_launch_plans(app, prof, &[], elevate)
            .map_err(|e| format!("构造启动计划失败: {e}"))?;
        execute_plans(&plans).map_err(|e| format!("启动应用失败: {e}"))
    }

    fn save_launch_profile(
        &mut self,
        key: String,
        profile: LaunchProfile,
    ) -> Result<BTreeMap<String, LaunchProfile>, String> {
        save_launch_profile(&self.paths.config_file, &key, &profile)
            .map_err(|e| format!("保存启动方案失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("重载配置失败: {e}"))?;
        let profs = reloaded.profiles.clone();
        self.cfg = reloaded;
        Ok(profs)
    }

    fn delete_launch_profile(
        &mut self,
        key: &str,
    ) -> Result<BTreeMap<String, LaunchProfile>, String> {
        delete_launch_profile(&self.paths.config_file, key)
            .map_err(|e| format!("删除启动方案失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("重载配置失败: {e}"))?;
        let profs = reloaded.profiles.clone();
        self.cfg = reloaded;
        Ok(profs)
    }

    fn add_rule(&mut self, rule: RoutingRule) -> Result<Vec<RoutingRule>, String> {
        append_routing_rule(&self.paths.config_file, &rule)
            .map_err(|e| format!("保存路由规则失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("规则已写入但重载配置失败: {e}"))?;
        let rules = reloaded.rules.clone();
        self.cfg = reloaded;
        Ok(rules)
    }

    fn update_rule(&mut self, index: usize, rule: RoutingRule) -> Result<Vec<RoutingRule>, String> {
        update_routing_rule(&self.paths.config_file, index, &rule)
            .map_err(|e| format!("更新路由规则失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("重载配置失败: {e}"))?;
        let rules = reloaded.rules.clone();
        self.cfg = reloaded;
        Ok(rules)
    }

    fn move_rule(&mut self, from: usize, to: usize) -> Result<Vec<RoutingRule>, String> {
        move_routing_rule(&self.paths.config_file, from, to)
            .map_err(|e| format!("调整规则顺序失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("重载配置失败: {e}"))?;
        let rules = reloaded.rules.clone();
        self.cfg = reloaded;
        Ok(rules)
    }

    fn duplicate_rule(&mut self, index: usize) -> Result<Vec<RoutingRule>, String> {
        duplicate_routing_rule(&self.paths.config_file, index)
            .map_err(|e| format!("复制规则失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("重载配置失败: {e}"))?;
        let rules = reloaded.rules.clone();
        self.cfg = reloaded;
        Ok(rules)
    }

    fn toggle_rule_enabled(
        &mut self,
        index: usize,
        enabled: bool,
    ) -> Result<Vec<RoutingRule>, String> {
        set_routing_rule_enabled(&self.paths.config_file, index, enabled)
            .map_err(|e| format!("更新规则状态失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("状态已写入但重载配置失败: {e}"))?;
        let rules = reloaded.rules.clone();
        self.cfg = reloaded;
        Ok(rules)
    }

    fn delete_rule(&mut self, index: usize) -> Result<Vec<RoutingRule>, String> {
        delete_routing_rule(&self.paths.config_file, index)
            .map_err(|e| format!("删除路由规则失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("规则已删除但重载配置失败: {e}"))?;
        let rules = reloaded.rules.clone();
        self.cfg = reloaded;
        Ok(rules)
    }

    fn add_url_rule(&mut self, rule: UrlRule) -> Result<Vec<UrlRule>, String> {
        append_url_rule(&self.paths.config_file, &rule)
            .map_err(|e| format!("保存网址规则失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("重载配置失败: {e}"))?;
        let out = reloaded.url_rules.clone();
        self.cfg = reloaded;
        Ok(out)
    }

    fn update_url_rule(&mut self, index: usize, rule: UrlRule) -> Result<Vec<UrlRule>, String> {
        update_url_rule(&self.paths.config_file, index, &rule)
            .map_err(|e| format!("更新网址规则失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("重载配置失败: {e}"))?;
        let out = reloaded.url_rules.clone();
        self.cfg = reloaded;
        Ok(out)
    }

    fn toggle_url_rule_enabled(
        &mut self,
        index: usize,
        enabled: bool,
    ) -> Result<Vec<UrlRule>, String> {
        set_url_rule_enabled(&self.paths.config_file, index, enabled)
            .map_err(|e| format!("切换网址规则状态失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("重载配置失败: {e}"))?;
        let out = reloaded.url_rules.clone();
        self.cfg = reloaded;
        Ok(out)
    }

    fn delete_url_rule(&mut self, index: usize) -> Result<Vec<UrlRule>, String> {
        delete_url_rule(&self.paths.config_file, index)
            .map_err(|e| format!("删除网址规则失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("重载配置失败: {e}"))?;
        let out = reloaded.url_rules.clone();
        self.cfg = reloaded;
        Ok(out)
    }

    fn reopen_history_item(&mut self, target_path: &str, app_id: &str) -> Result<(), String> {
        let store = StateStore::open(&self.paths.state_db)
            .map_err(|e| format!("打开应用库失败: {e}"))?;
        let apps = store
            .list_apps(true)
            .map_err(|e| format!("读取应用库失败: {e}"))?;
        let Some(app) = apps.iter().find(|a| a.id == app_id) else {
            return Err("原记录对应的应用已不在应用库中。".to_string());
        };
        let files = vec![PathBuf::from(target_path)];
        let plans = build_launch_plans(app, None, &files, false)
            .map_err(|e| format!("构造启动计划失败: {e}"))?;
        execute_plans(&plans).map_err(|e| format!("重新打开失败: {e}"))
    }

    fn trust_directory(&mut self, raw_dir: &str) -> Result<(Vec<TrustedDirConfig>, String), String> {
        let trimmed = raw_dir.trim().trim_matches('"');
        if trimmed.is_empty() {
            return Err("请输入包含 .openwith.toml 的项目目录路径。".to_string());
        }
        let dir = PathBuf::from(trimmed);
        let Some(discovered) =
            read_dir_config_in(&dir).map_err(|e| format!("读取 .openwith.toml 失败: {e}"))?
        else {
            return Err(format!("目录 {} 下未找到 .openwith.toml 文件。", dir.display()));
        };
        let parsed = parse_trusted_dir_config(&discovered.raw_bytes)
            .map_err(|e| format!("校验 .openwith.toml 语法失败: {e}"))?;
        let latest = StateStore::open(&self.paths.state_db)
            .and_then(|s| {
                s.trust_dir_config(&discovered.dir_path, &discovered.sha256_hex, now_unix_secs())?;
                s.list_trusted_dir_configs()
            })
            .map_err(|e| format!("写入目录信任记录失败: {e}"))?;
        let msg = format!(
            "已信任目录 {}（含 {} 条目录规则，SHA-256 已锁定）。",
            discovered.dir_path.display(),
            parsed.rules.len()
        );
        Ok((latest, msg))
    }

    fn revoke_trusted_dir(
        &mut self,
        raw_dir: &str,
    ) -> Result<(Vec<TrustedDirConfig>, String), String> {
        let dir = PathBuf::from(raw_dir);
        let (removed, latest) = StateStore::open(&self.paths.state_db)
            .and_then(|s| {
                let removed = s.revoke_dir_config(&dir)?;
                let latest = s.list_trusted_dir_configs()?;
                Ok((removed, latest))
            })
            .map_err(|e| format!("撤销目录信任失败: {e}"))?;
        let msg = if removed {
            "已撤销该目录的 .openwith.toml 信任记录。".to_string()
        } else {
            "未找到该目录的信任记录（可能已被移除）。".to_string()
        };
        Ok((latest, msg))
    }

    fn prune_history_now(&mut self) -> Result<(usize, Vec<HistoryRow>), String> {
        let keep_days = self.cfg.general.history_days;
        StateStore::open(&self.paths.state_db)
            .and_then(|s| {
                let deleted = s.prune_history(keep_days, now_unix_secs())?;
                let rows = s.list_recent_history(100)?;
                Ok((deleted, rows))
            })
            .map_err(|e| format!("清理历史失败: {e}"))
    }

    fn toggle_classic_menu(&mut self, install: bool) -> Result<bool, (bool, String)> {
        let res = if install {
            menu::register_classic_menu(&self.exe_path)
        } else {
            menu::unregister_classic_menu()
        };
        let now_installed = menu::is_classic_menu_installed(&self.exe_path);
        match res {
            Ok(()) => Ok(now_installed),
            Err(err) => Err((now_installed, format!("右键菜单操作失败: {err}"))),
        }
    }

    fn toggle_com_openwith(
        &mut self,
        enable: bool,
    ) -> Result<bool, (bool, Option<String>, String)> {
        let res = if enable {
            pylaios_win_bridge::enable_com_openwith_takeover(&self.exe_path)
        } else {
            pylaios_win_bridge::disable_com_openwith_takeover()
        };
        let (now_enabled, reg_err) = match pylaios_win_bridge::is_com_openwith_enabled() {
            Ok(v) => (v, None),
            Err(e) => (false, Some(e.to_string())),
        };
        match res {
            Ok(()) => Ok(now_enabled),
            Err(err) => Err((now_enabled, reg_err, format!("COM 接管操作失败: {err}"))),
        }
    }

    fn open_default_apps_settings(&mut self) -> Result<(), String> {
        pylaios_win_bridge::open_windows_default_apps_settings()
            .map_err(|e| format!("打开系统设置失败: {e}"))
    }

    fn select_theme(&mut self, mode: ThemeMode) -> Result<(), String> {
        patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                theme: Some(mode),
                ..Default::default()
            },
        )
        .map_err(|e| format!("保存主题配置失败: {e}"))?;
        self.cfg.general.theme = mode;
        Ok(())
    }

    fn select_layout(&mut self, layout: PickerLayout) -> Result<(), String> {
        patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                picker_layout: Some(layout),
                ..Default::default()
            },
        )
        .map_err(|e| format!("保存视图配置失败: {e}"))?;
        self.cfg.general.picker_layout = layout;
        Ok(())
    }

    fn select_window_pos(&mut self, pos: WindowPosition) -> Result<(), String> {
        patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                window_position: Some(pos),
                ..Default::default()
            },
        )
        .map_err(|e| format!("保存窗口位置配置失败: {e}"))?;
        self.cfg.general.window_position = pos;
        Ok(())
    }

    fn update_active_profile(&mut self, profile: &str) -> Result<(), String> {
        if profile.trim().is_empty() {
            return Err("场景名称不能为空。".to_string());
        }
        patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                active_profile: Some(profile),
                ..Default::default()
            },
        )
        .map_err(|e| format!("保存活跃场景配置失败: {e}"))?;
        self.cfg.general.active_profile = profile.to_string();
        Ok(())
    }

    fn update_hotkey(&mut self, hotkey: &str) -> Result<(), String> {
        let hk = hotkey.trim();
        if hk.is_empty() {
            return Err("全局快捷键不能为空。".to_string());
        }
        patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                hotkey: Some(hk),
                ..Default::default()
            },
        )
        .map_err(|e| format!("保存全局快捷键失败: {e}"))?;
        self.cfg.general.hotkey = hk.to_string();
        Ok(())
    }

    fn update_history_days(&mut self, days: u32) -> Result<(), String> {
        patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                history_days: Some(days),
                ..Default::default()
            },
        )
        .map_err(|e| format!("保存历史保留天数失败: {e}"))?;
        self.cfg.general.history_days = days;
        Ok(())
    }

    fn toggle_quick_preview(&mut self, enabled: bool) -> Result<(), String> {
        patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                enable_quick_preview: Some(enabled),
                ..Default::default()
            },
        )
        .map_err(|e| format!("保存极速预览配置失败: {e}"))?;
        self.cfg.general.enable_quick_preview = enabled;
        Ok(())
    }

    fn toggle_autostart(&mut self, enabled: bool) -> Result<bool, (bool, String)> {
        let prev_snapshot = match pylaios_win_bridge::capture_autostart_snapshot() {
            Ok(snap) => snap,
            Err(err) => {
                return Err((
                    pylaios_win_bridge::is_autostart_enabled(&self.exe_path),
                    format!("读取开机自启注册表快照失败: {err}"),
                ));
            }
        };
        if let Err(err) = pylaios_win_bridge::set_autostart_enabled(&self.exe_path, enabled) {
            return Err((
                pylaios_win_bridge::is_autostart_enabled(&self.exe_path),
                format!("更新开机自启注册表失败: {err}"),
            ));
        }
        match patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                autostart: Some(enabled),
                ..Default::default()
            },
        ) {
            Ok(()) => {
                self.cfg.general.autostart = enabled;
                Ok(enabled)
            }
            Err(err) => {
                let rb = pylaios_win_bridge::restore_autostart_snapshot(&prev_snapshot);
                let now_on = pylaios_win_bridge::is_autostart_enabled(&self.exe_path);
                let extra = match rb {
                    Ok(()) => String::new(),
                    Err(rb_err) => format!("（且回滚注册表快照失败: {rb_err}）"),
                };
                Err((now_on, format!("保存开机自启配置失败: {err}{extra}")))
            }
        }
    }

    fn toggle_incognito(&mut self, enabled: bool) -> Result<(), String> {
        patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                incognito: Some(enabled),
                ..Default::default()
            },
        )
        .map_err(|e| format!("保存无痕模式配置失败: {e}"))?;
        self.cfg.general.incognito = enabled;
        Ok(())
    }

    fn update_modifiers(&mut self, modifiers: ModifierConfig) -> Result<(), String> {
        save_modifiers_config(&self.paths.config_file, &modifiers)
            .map_err(|e| format!("保存修饰键配置失败: {e}"))?;
        self.cfg.modifiers = modifiers;
        Ok(())
    }

    fn update_discovery(&mut self, discovery: DiscoveryConfig) -> Result<(), String> {
        save_discovery_config(&self.paths.config_file, &discovery)
            .map_err(|e| format!("保存应用扫描配置失败: {e}"))?;
        self.cfg.discovery = discovery;
        Ok(())
    }
}

fn run_console(exe_path: &Path, paths: &StoragePaths) -> Result<()> {
    let Some(_single_guard) =
        pylaios_win_bridge::acquire_single_instance("Local\\Pylaios.Console.SingleInstance", "Pylaios")
    else {
        return Ok(());
    };
    let cfg = load_or_create_config(&paths.config_file)?;
    let store = StateStore::open(&paths.state_db)?;
    let mut initial_apps = dedup_apps_by_exec_path(store.list_apps(true)?);
    initial_apps.sort_by_key(|a| a.name.to_lowercase());
    let recent_history = store.list_recent_history(100)?;
    let initial_trusted = store.list_trusted_dir_configs()?;
    drop(store);

    let (com_openwith_installed, com_openwith_error) =
        match pylaios_win_bridge::is_com_openwith_enabled() {
            Ok(v) => (v, None),
            Err(e) => (false, Some(e.to_string())),
        };

    let init = ConsoleInit {
        apps: initial_apps.clone(),
        rules: cfg.rules.clone(),
        url_rules: cfg.url_rules.clone(),
        profiles: cfg.profiles.clone(),
        history: recent_history,
        trusted_dirs: initial_trusted,
        discovery: cfg.discovery.clone(),
        modifiers: cfg.modifiers.clone(),
        theme: cfg.general.theme,
        layout: cfg.general.picker_layout,
        window_pos: cfg.general.window_position,
        active_profile: cfg.general.active_profile.clone(),
        hotkey: cfg.general.hotkey.clone(),
        quick_preview: cfg.general.enable_quick_preview,
        autostart: pylaios_win_bridge::is_autostart_enabled(exe_path),
        incognito: cfg.general.incognito,
        history_keep_days: cfg.general.history_days,
        classic_menu_installed: menu::is_classic_menu_installed(exe_path),
        com_openwith_installed,
        com_openwith_error,
    };

    let actions = DaemonConsoleActions {
        exe_path: exe_path.to_path_buf(),
        paths: paths.clone(),
        cfg,
        initial_apps_for_bg: initial_apps,
    };

    let res = run_console_window(init, actions).map_err(|e| anyhow!("运行管理后台窗口失败: {e}"));
    drop(_single_guard);
    res
}
