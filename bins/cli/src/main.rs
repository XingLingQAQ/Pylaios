use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use pylaios_core::{StoragePaths, ThemeMode, load_or_create_config, patch_general_settings};
use pylaios_discovery::{StateStore, discover_all, fuzzy_search_apps, scanner::normalize_path_key_bytes};
use pylaios_executor::{build_launch_plans, compute_file_sha256, execute_plans};
use pylaios_router::{parse_trusted_dir_config, read_dir_config_in};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Parser)]
#[command(name = "pyl", about = "Pylaios 命令行工具（应用检索、意图路由与快速启动）")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Copy, Clone, ValueEnum)]
enum CliTheme {
    Light,
    Dark,
    System,
}

#[derive(Subcommand)]
enum Commands {
    /// 扫描全机应用并刷新本地 SQLite 索引
    Scan,
    /// 使用中英文或拼音首字母模糊搜索已索引应用
    Search {
        /// 搜索关键词（如 vsc / jsb / typora）
        query: String,
        /// 最多显示条数
        #[arg(short, long, default_value_t = 12)]
        limit: usize,
    },
    /// 使用指定应用（按名称/拼音匹配首位）打开一个或多个目标文件
    Open {
        /// 应用名称或搜索关键词
        #[arg(short, long)]
        app: String,
        /// 是否以管理员身份提权启动 (UAC)
        #[arg(long)]
        elevate: bool,
        /// 目标文件路径
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// 切换界面主题（极简纯白 / 液态玻璃）并无损写回 config.toml
    Theme {
        #[arg(value_enum)]
        mode: CliTheme,
    },
    /// 计算文件 SHA256 摘要（内置微命令）
    Sha256 { file: PathBuf },
    /// 显式信任指定目录下的 .openwith.toml 规则（绑定当前 SHA-256 摘要）
    Trust {
        /// 包含 .openwith.toml 的项目目录（默认当前目录）
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// 撤销对指定目录 .openwith.toml 的信任
    Untrust {
        /// 目录路径（默认当前目录）
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// 列出所有当前受信任的目录级 .openwith.toml 记录
    Trusted,
    /// 系统集成急救与修复（如一键还原 HKCU COM 原生“打开方式”）
    Repair {
        /// 移除 HKCU COM LocalServer32 覆盖，立即还原 Windows 原生“打开方式”
        #[arg(long)]
        restore_com: bool,
    },
}

fn resolve_storage() -> Result<StoragePaths> {
    let exe = std::env::current_exe().context("获取当前可执行文件路径失败")?;
    let exe_dir = exe.parent().context("无法解析可执行文件所在目录")?;
    let paths = StoragePaths::resolve(exe_dir)?;
    paths.ensure_dirs()?;
    Ok(paths)
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn compute_dir_hash(target: &Path) -> String {
    let Some(parent) = target.parent() else {
        return String::new();
    };
    let key_bytes = normalize_path_key_bytes(parent);
    let mut hasher = Sha256::new();
    hasher.update(&key_bytes);
    format!("{:x}", hasher.finalize())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let paths = resolve_storage()?;

    match cli.command {
        Commands::Scan => {
            let cfg = load_or_create_config(&paths.config_file)?;
            let started = Instant::now();
            let outcome = discover_all(&cfg.discovery)?;
            for (kind, err) in &outcome.failed_sources {
                eprintln!("警告：来源 {} 扫描失败，已保留旧记录（{err}）", kind.display_label());
            }
            for kind in &outcome.partial_sources {
                eprintln!("警告：来源 {} 存在部分子项读取失败，本次不清理该来源旧记录", kind.display_label());
            }
            let mut store = StateStore::open(&paths.state_db)?;
            let report = store.reconcile_apps(&outcome.apps, &outcome.succeeded_sources)?;
            if cfg.general.history_days > 0 {
                let _ = store.prune_history(cfg.general.history_days, now_unix_secs())?;
            }
            println!(
                "扫描完成：已同步 {} 个应用（清理失效 {} 个），耗时 {} ms（数据库：{}）",
                report.upserted,
                report.removed,
                started.elapsed().as_millis(),
                paths.state_db.display()
            );
        }
        Commands::Search { query, limit } => {
            let store = StateStore::open(&paths.state_db)?;
            let apps = store.list_apps(false)?;
            let hits = fuzzy_search_apps(&apps, &query);
            if hits.is_empty() {
                println!("未找到匹配 “{query}” 的应用（如首次使用请先执行 `pyl scan`）");
                return Ok(());
            }
            for (idx, hit) in hits.into_iter().take(limit).enumerate() {
                println!(
                    "{:>2}. {:<24} [{}] ({})  {}",
                    idx + 1,
                    hit.app.name,
                    hit.app.source.display_label(),
                    hit.app.pinyin_abbr,
                    hit.app.exec_path.display()
                );
            }
        }
        Commands::Open {
            app,
            elevate,
            files,
        } => {
            let cfg = load_or_create_config(&paths.config_file)?;
            let mut store = StateStore::open(&paths.state_db)?;
            let apps = store.list_apps(false)?;
            let hits = fuzzy_search_apps(&apps, &app);
            let Some(best) = hits.first() else {
                bail!("未找到匹配 “{app}” 的应用");
            };
            let plans = build_launch_plans(best.app, None, &files, elevate)?;
            execute_plans(&plans)?;

            if !cfg.general.incognito {
                let entries: Vec<(String, String)> = files
                    .iter()
                    .map(|target| {
                        let ext = target
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(str::to_ascii_lowercase)
                            .unwrap_or_default();
                        let dir_hash = compute_dir_hash(target);
                        (ext, dir_hash)
                    })
                    .collect();
                let now = now_unix_secs();
                store.record_opens(&entries, &best.app.id, now)?;
                if cfg.general.history_days > 0 {
                    let _ = store.prune_history(cfg.general.history_days, now)?;
                }
            }
            println!("已使用 {} 启动目标（{} 项）", best.app.name, files.len());
        }
        Commands::Theme { mode } => {
            let theme = match mode {
                CliTheme::Light => ThemeMode::Light,
                CliTheme::Dark => ThemeMode::Dark,
                CliTheme::System => ThemeMode::System,
            };
            patch_general_settings(&paths.config_file, Some(theme), None, None, None, None)?;
            println!(
                "已将主题更新为 {:?}（{}）",
                theme,
                paths.config_file.display()
            );
        }
        Commands::Sha256 { file } => {
            let hash = compute_file_sha256(&file)?;
            println!("{hash}  {}", file.display());
        }
        Commands::Trust { dir } => {
            let Some(discovered) = read_dir_config_in(&dir)? else {
                bail!("目录 {} 下未找到 .openwith.toml", dir.display());
            };
            let parsed = parse_trusted_dir_config(&discovered.raw_bytes)
                .with_context(|| format!("解析 {} 失败，拒绝信任无效配置", discovered.file_path.display()))?;
            let store = StateStore::open(&paths.state_db)?;
            store.trust_dir_config(&discovered.dir_path, &discovered.sha256_hex, now_unix_secs())?;
            println!(
                "已信任 {}（{} 条规则，SHA-256: {}）",
                discovered.file_path.display(),
                parsed.rules.len(),
                discovered.sha256_hex
            );
        }
        Commands::Untrust { dir } => {
            let store = StateStore::open(&paths.state_db)?;
            if store.revoke_dir_config(&dir)? {
                println!("已撤销目录 {} 的 .openwith.toml 信任记录", dir.display());
            } else {
                println!("目录 {} 当前不在受信任列表中", dir.display());
            }
        }
        Commands::Trusted => {
            let store = StateStore::open(&paths.state_db)?;
            let records = store.list_trusted_dir_configs()?;
            if records.is_empty() {
                println!("当前没有受信任的目录级 .openwith.toml 记录");
                return Ok(());
            }
            for (idx, rec) in records.iter().enumerate() {
                let short_hash: String = rec.config_sha256.chars().take(12).collect();
                println!(
                    "{:>2}. {}  [sha256:{}...]  (trusted_at={})",
                    idx + 1,
                    rec.dir_path.display(),
                    short_hash,
                    rec.trusted_at
                );
            }
        }
        Commands::Repair { restore_com } => {
            if !restore_com {
                bail!("请指定具体修复项，例如：`pyl repair --restore-com`");
            }
            pylaios_win_bridge::disable_com_openwith_takeover()
                .context("还原 HKCU COM 原生“打开方式”失败")?;
            println!("已移除 HKCU COM 覆盖并还原 Windows 原生“打开方式”。");
        }
    }

    Ok(())
}
