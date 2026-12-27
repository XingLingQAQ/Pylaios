#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod menu;
mod routing;
mod setup_flow;
mod tray;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand, ValueEnum};
use pylaios_core::category::{self, CategoryChange};
use pylaios_core::{
    AppEntry, AppSourceKind, DiscoveryConfig, GeneralSettingsPatch, LaunchProfile, ModifierConfig,
    PickerLayout, PylaiosConfig, RoutingRule, RuleAction, StoragePaths, ThemeMode, UrlRule,
    WindowPosition, append_routing_rule, append_url_rule, delete_launch_profile,
    delete_routing_rule, delete_url_rule, duplicate_routing_rule, load_or_create_config,
    move_routing_rule, patch_general_settings_ext, save_discovery_config,
    save_launch_profile, set_routing_rule_enabled, set_url_rule_enabled,
    update_routing_rule, update_url_rule,
};
use pylaios_discovery::{
    CachedIcon, HistoryRow, StateStore, TrustedDirConfig, build_pinyin_keys, compute_app_id,
    dedup_apps_by_exec_path, discover_all, fuzzy_search_apps, parse_windows_args,
};
use pylaios_executor::{build_launch_plans, compute_file_sha256, execute_plans};
use pylaios_ipc::{
    IpcError, IpcRequest, IpcResponse, PipeServer, default_pipe_name, picker_host_pipe_name,
    send_request,
};
use pylaios_router::{parse_trusted_dir_config, read_dir_config_in};
use pylaios_ui::{
    ConsoleActions, ConsoleBgEvent, ConsoleInit, EditAppInput, NewAppInput, PickerActions,
    PickerBgEvent, PickerHostCommand, PickerInit, UpdateAppOutcome, UpdateCheckUiInfo,
    build_file_peek, run_console_window_deferred, run_picker_host_window,
    run_picker_window_deferred,
};
use routing::{
    PickerLaunchOptions, RouteDispatchOutcome, apply_picker_candidate_rules, evaluate_and_dispatch,
    now_unix_secs, record_open_history, spawn_picker_process, try_show_via_picker_host,
};
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

#[derive(Parser)]
#[command(name = "pylaios", about = "Pylaios 现代应用选择器与本地意图路由器")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Copy, Clone, ValueEnum)]
enum CliTheme {
    Light,
    Dark,
    System,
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
    /// 通过意图路由引擎打开目标文件（本地直连路由，零二次拉起开销）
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
        /// 目标文件或文件夹路径（预览/快速启动选择器时可省略）
        files: Vec<PathBuf>,
    },
    /// 启动常驻预热隐藏选择器宿主（由守护进程自动拉起）
    #[command(hide = true)]
    PickerHost,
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
    /// 注册当前用户（HKCU）资源管理器右键菜单
    RegisterMenu,
    /// 移除当前用户（HKCU）资源管理器右键菜单
    UnregisterMenu,
    /// 启动 Pylaios 原生安装/更新向导（也支持 `--silent` 静默安装）
    #[command(alias = "install")]
    Setup {
        /// 无界面静默安装/更新（兼容 /S）
        #[arg(short = 'S', long)]
        silent: bool,
        /// 指定安装目录（默认 %LOCALAPPDATA%\Programs\Pylaios）
        #[arg(long)]
        dir: Option<PathBuf>,
        /// 不接管系统“打开方式”与未知后缀
        #[arg(long)]
        no_openwith: bool,
        /// 不注册资源管理器右键菜单
        #[arg(long)]
        no_menu: bool,
        /// 不配置开机自启守护进程
        #[arg(long)]
        no_autostart: bool,
        /// 安装完成后不自动拉起守护进程
        #[arg(long)]
        no_launch: bool,
    },
    /// 启动 Pylaios 原生卸载向导（也支持 `--silent` 静默卸载）
    Uninstall {
        /// 无界面静默卸载
        #[arg(short = 'S', long)]
        silent: bool,
        /// 同时删除 %APPDATA%\Pylaios 中的个人配置、规则与历史
        #[arg(long)]
        purge_data: bool,
    },
    /// 检查 GitHub Releases 最新版本并执行 SHA-256 校验自动更新
    Update {
        /// 仅检查是否有新版本，不下载安装
        #[arg(long)]
        check: bool,
    },
}

fn resolve_storage() -> Result<(PathBuf, StoragePaths)> {
    let exe = std::env::current_exe().context("获取当前可执行文件路径失败")?;
    let exe_dir = exe.parent().context("无法解析可执行文件所在目录")?;
    let paths = StoragePaths::resolve(exe_dir)?;
    paths.ensure_dirs()?;
    Ok((exe, paths))
}

#[cfg(windows)]
pub(crate) fn is_combo_pressed(combo: &str) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
    };
    let mut any = false;
    for part in combo
        .split('+')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
    {
        any = true;
        let vk = match part.as_str() {
            "ctrl" | "control" => VK_CONTROL.0,
            "alt" | "option" => VK_MENU.0,
            "shift" => VK_SHIFT.0,
            _ => return false,
        };
        if unsafe { GetAsyncKeyState(i32::from(vk)) } >= 0 {
            return false;
        }
    }
    any
}

#[cfg(not(windows))]
pub(crate) fn is_combo_pressed(_combo: &str) -> bool {
    false
}

/// 在“无任何附加条件且动作可执行”的规则上接管扩展名默认程序：
/// `open`、筛选/置顶选择器 `filter_picker`/`pin_picker`（需配置候选）以及 `block_warn` 只要不带额外条件，
/// 对该扩展名的路由结果是确定的；带目录/进程/大小/MIME/数量/场景等条件的规则不应改写双击行为，
/// 避免未命中条件的文件不再回落到系统默认程序。
fn sync_rule_ext_takeover(exe_path: &Path, rules: &[RoutingRule]) {
    let exts: Vec<&str> = rules
        .iter()
        .filter(|r| r.is_ext_auto_takeover_eligible())
        .flat_map(|r| r.ext.iter().map(String::as_str))
        .collect();
    match pylaios_win_bridge::sync_router_ext_associations(exe_path, &exts) {
        Ok(report) => {
            if !report.locked_by_user_choice.is_empty() {
                eprintln!(
                    "[Pylaios] 以下扩展名已被 Windows「默认应用」/UserChoice 锁定，仅登记到打开方式列表: {}",
                    report.locked_by_user_choice.join(", ")
                );
            }
        }
        Err(err) => eprintln!("[Pylaios] 同步路由规则扩展名接管失败: {err}"),
    }
}

fn upgrade_legacy_integrations(exe_path: &Path, paths: &StoragePaths) {
    if let Err(err) = menu::upgrade_legacy_classic_menu(exe_path) {
        eprintln!("[Pylaios] 自动升级旧版右键菜单命令失败: {err}");
    }
    if let Err(err) = pylaios_win_bridge::upgrade_legacy_com_openwith_takeover(exe_path) {
        eprintln!("[Pylaios] 自动升级旧版未关联文件接管命令失败: {err}");
    }
    if let Ok(cfg) = load_or_create_config(&paths.config_file) {
        sync_rule_ext_takeover(exe_path, &cfg.rules);
    }
}

/// 以 CLI 子命令调用时附加父终端（PowerShell/CMD），避免 windows_subsystem="windows" 静默吞掉输出；
/// 图形化入口（无参 Console、daemon、pick、route、-Embedding）绝不附加控制台。
#[cfg(windows)]
fn attach_parent_console_if_cli(raw_args: &[std::ffi::OsString]) {
    let Some(first) = raw_args.first().and_then(|s| s.to_str()) else {
        return;
    };
    let lower = first.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "console" | "daemon" | "pick" | "picker-host" | "route" | "-embedding" | "/embedding"
    ) {
        return;
    }
    if matches!(lower.as_str(), "setup" | "install" | "uninstall") {
        let is_silent = raw_args.iter().skip(1).any(|arg| {
            arg.to_str().is_some_and(|s| {
                s.eq_ignore_ascii_case("--silent") || s == "-S" || s.eq_ignore_ascii_case("/S")
            })
        });
        if !is_silent {
            return;
        }
    }
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console_if_cli(_raw_args: &[std::ffi::OsString]) {}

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
        let (exe_path, paths) = resolve_storage()?;
        return run_com_embedding(&exe_path, &paths);
    }

    attach_parent_console_if_cli(&raw_args);
    let (exe_path, paths) = resolve_storage()?;

    // 兼容 Windows 经典安装器习惯：`Pylaios-Setup.exe /S` 或双击 `Pylaios-Setup.exe`
    let is_setup_exe = pylaios_win_bridge::is_setup_binary_name(&exe_path);
    let normalized_args: Vec<std::ffi::OsString> = {
        let mut args = vec![std::env::args_os().next().unwrap_or_else(|| "pylaios".into())];
        let mut injected_setup = false;
        if is_setup_exe
            && raw_args.first().and_then(|s| s.to_str()).is_some_and(|s| {
                s.starts_with('-') || s.eq_ignore_ascii_case("/S")
            })
        {
            args.push("setup".into());
            injected_setup = true;
        }
        for arg in &raw_args {
            if arg.to_str().is_some_and(|s| s.eq_ignore_ascii_case("/S")) {
                args.push("--silent".into());
            } else {
                args.push(arg.clone());
            }
        }
        let _ = injected_setup;
        args
    };
    let cli = Cli::parse_from(normalized_args);

    let default_cmd = if is_setup_exe {
        Commands::Setup {
            silent: false,
            dir: None,
            no_openwith: false,
            no_menu: false,
            no_autostart: false,
            no_launch: false,
        }
    } else {
        Commands::Console
    };

    match cli.command.unwrap_or(default_cmd) {
        Commands::Console => {
            upgrade_legacy_integrations(&exe_path, &paths);
            run_console(&exe_path, &paths)
        }
        Commands::Daemon => {
            upgrade_legacy_integrations(&exe_path, &paths);
            // 将配置中的开机自启偏好同步到注册表，确保用户手动改过自启项后守护进程能自愈
            if let Ok(cfg) = load_or_create_config(&paths.config_file) {
                let actual = pylaios_win_bridge::is_autostart_enabled(&exe_path);
                if cfg.general.autostart != actual
                    && let Err(err) =
                        pylaios_win_bridge::set_autostart_enabled(&exe_path, cfg.general.autostart)
                {
                    eprintln!("[Pylaios] 同步开机自启设置失败: {err}");
                }
            }
            tray::run_daemon_with_tray(&exe_path, &paths)
        }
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
        Commands::PickerHost => run_picker_host(&exe_path, &paths),
        Commands::Scan => run_cli_scan(&paths),
        Commands::Search { query, limit } => run_cli_search(&paths, &query, limit),
        Commands::Open {
            app,
            elevate,
            files,
        } => run_cli_open(&paths, &app, elevate, &files),
        Commands::Theme { mode } => run_cli_theme(&paths, mode),
        Commands::Sha256 { file } => {
            let hash = compute_file_sha256(&file)?;
            println!("{hash}  {}", file.display());
            Ok(())
        }
        Commands::Trust { dir } => run_cli_trust(&paths, &dir),
        Commands::Untrust { dir } => run_cli_untrust(&paths, &dir),
        Commands::Trusted => run_cli_trusted(&paths),
        Commands::Repair { restore_com } => {
            if !restore_com {
                bail!("请指定具体修复项，例如：`pylaios repair --restore-com`");
            }
            pylaios_win_bridge::disable_com_openwith_takeover()
                .context("还原 HKCU COM 原生“打开方式”失败")?;
            println!("已移除 HKCU COM 覆盖并还原 Windows 原生“打开方式”。");
            Ok(())
        }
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
        Commands::Setup {
            silent,
            dir,
            no_openwith,
            no_menu,
            no_autostart,
            no_launch,
        } => {
            if silent {
                let install_dir = dir
                    .or_else(|| {
                        pylaios_win_bridge::detect_existing_installation().map(|i| i.install_dir)
                    })
                    .unwrap_or_else(pylaios_win_bridge::default_install_dir);
                let opts = pylaios_ui::SetupOptions {
                    install_dir,
                    enable_openwith: !no_openwith,
                    enable_context_menu: !no_menu,
                    enable_autostart: !no_autostart,
                    purge_user_data: false,
                };
                setup_flow::run_silent_install(&exe_path, &paths, opts, !no_launch)
            } else {
                setup_flow::run_setup_gui(&exe_path, &paths, dir, false)
            }
        }
        Commands::Uninstall { silent, purge_data } => {
            if silent {
                setup_flow::run_silent_uninstall(&exe_path, &paths, purge_data)
            } else {
                setup_flow::run_setup_gui(&exe_path, &paths, None, true)
            }
        }
        Commands::Update { check } => run_cli_update(&exe_path, &paths, check),
    }
}

fn run_com_embedding(exe_path: &Path, paths: &StoragePaths) -> Result<()> {
    let exe_owned = exe_path.to_path_buf();
    let modifiers = load_or_create_config(&paths.config_file)
        .map(|cfg| cfg.modifiers)
        .unwrap_or_default();
    let _dispatched = pylaios_win_bridge::run_com_embedding_server(
        std::time::Duration::from_secs(15),
        move |files| {
            // 1. 优先通过 Named Pipe 毫秒级转发给常驻守护进程（避免阻塞 COM RPC 返回 Explorer）
            let force_picker = is_combo_pressed(&modifiers.force_picker);
            let elevate = is_combo_pressed(&modifiers.elevate_uac);
            if let Some(utf8_files) = files
                .iter()
                .map(|p| p.to_str().map(str::to_string))
                .collect::<Option<Vec<String>>>()
                && let Ok(pipe_name) = default_pipe_name()
            {
                let req = IpcRequest::OpenTargets {
                    files: utf8_files,
                    force_picker,
                    elevate,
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
            // 2. 守护进程未运行或含非 UTF-8 路径时，异步拉起独立子进程执行 route，不阻塞 COM Execute 返回
            let mut cmd = std::process::Command::new(&exe_owned);
            cmd.arg("route");
            if force_picker {
                cmd.arg("--force-picker");
            }
            if elevate {
                cmd.arg("--elevate");
            }
            cmd.arg("--");
            if let Err(err) = cmd.args(&files).spawn() {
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

fn run_cli_scan(paths: &StoragePaths) -> Result<()> {
    let cfg = load_or_create_config(&paths.config_file)?;
    let started = std::time::Instant::now();
    let outcome = discover_all(&cfg.discovery)?;
    for (kind, err) in &outcome.failed_sources {
        eprintln!(
            "警告：来源 {} 扫描失败，已保留旧记录（{err}）",
            kind.display_label()
        );
    }
    for kind in &outcome.partial_sources {
        eprintln!(
            "警告：来源 {} 存在部分子项读取失败，本次不清理该来源旧记录",
            kind.display_label()
        );
    }
    let mut store = StateStore::open(&paths.state_db)?;
    let report = store.reconcile_scan(&outcome, &cfg)?;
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
    Ok(())
}

fn run_cli_search(paths: &StoragePaths, query: &str, limit: usize) -> Result<()> {
    let store = StateStore::open(&paths.state_db)?;
    let apps = store.list_apps(false)?;
    let hits = fuzzy_search_apps(&apps, query);
    if hits.is_empty() {
        println!("未找到匹配 “{query}” 的应用（如首次使用请先执行 `pylaios scan`）");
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
    Ok(())
}

fn run_cli_open(
    paths: &StoragePaths,
    app: &str,
    elevate: bool,
    files: &[PathBuf],
) -> Result<()> {
    let cfg = load_or_create_config(&paths.config_file)?;
    let store = StateStore::open(&paths.state_db)?;
    let apps = store.list_apps(false)?;
    let hits = fuzzy_search_apps(&apps, app);
    let Some(best) = hits.first() else {
        bail!("未找到匹配 “{app}” 的应用");
    };
    let plans = build_launch_plans(best.app, None, files, elevate)?;
    execute_plans(&plans)?;
    if !cfg.general.incognito {
        record_open_history(&paths.state_db, files, &best.app.id, cfg.general.history_days)?;
    }
    println!("已使用 {} 启动目标（{} 项）", best.app.name, files.len());
    Ok(())
}

fn run_cli_theme(paths: &StoragePaths, mode: CliTheme) -> Result<()> {
    let theme = match mode {
        CliTheme::Light => ThemeMode::Light,
        CliTheme::Dark => ThemeMode::Dark,
        CliTheme::System => ThemeMode::System,
    };
    patch_general_settings_ext(
        &paths.config_file,
        &GeneralSettingsPatch {
            theme: Some(theme),
            ..Default::default()
        },
    )?;
    println!("已将主题更新为 {:?}（{}）", theme, paths.config_file.display());
    Ok(())
}

fn run_cli_trust(paths: &StoragePaths, dir: &Path) -> Result<()> {
    let Some(discovered) = read_dir_config_in(dir)? else {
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
    Ok(())
}

fn run_cli_untrust(paths: &StoragePaths, dir: &Path) -> Result<()> {
    let store = StateStore::open(&paths.state_db)?;
    if store.revoke_dir_config(dir)? {
        println!("已撤销目录 {} 的 .openwith.toml 信任记录", dir.display());
    } else {
        println!("目录 {} 当前不在受信任列表中", dir.display());
    }
    Ok(())
}

fn run_cli_trusted(paths: &StoragePaths) -> Result<()> {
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
    Ok(())
}

fn run_route(
    exe_path: &Path,
    paths: &StoragePaths,
    files: &[PathBuf],
    force_picker: bool,
    elevate: bool,
) -> Result<()> {
    // 直接在本进程内完成规则求值与选择器渲染，避免 IPC 转发到守护进程后再二次冷启动 `pylaios.exe pick`
    let cfg = load_or_create_config(&paths.config_file)?;
    let force_picker = force_picker || is_combo_pressed(&cfg.modifiers.force_picker);
    let elevate = elevate || is_combo_pressed(&cfg.modifiers.elevate_uac);
    match evaluate_and_dispatch(paths, &cfg, files, force_picker, elevate)? {
        RouteDispatchOutcome::SilentOpened(msg) => {
            println!("{msg}");
            Ok(())
        }
        RouteDispatchOutcome::NeedPicker(opts, targets) => {
            if try_show_via_picker_host(&targets, &opts) {
                return Ok(());
            }
            run_picker(exe_path, paths, &targets, opts)
        }
    }
}

struct DaemonPickerActions {
    exe_path: PathBuf,
    paths: StoragePaths,
    files: Vec<PathBuf>,
    apps: Vec<AppEntry>,
    profiles: BTreeMap<String, LaunchProfile>,
    incognito: bool,
    history_days: u32,
    target_ext: Option<String>,
    is_web: bool,
    has_filter: bool,
    enable_quick_preview: bool,
}

impl PickerActions for DaemonPickerActions {
    fn start_icon_loader(&mut self, need_icons: bool) -> Option<Receiver<PickerBgEvent>> {
        let (tx, rx) = mpsc::channel();
        let mut spawned_any = false;

        // 线程 1：仅当本次存在缺少图标的候选应用时，才后台加载应用图标缓存；
        // 预热宿主重复 Show 时复用 UI 已解码的 RenderImage，避免每次弹窗都重开 SQLite 并重传所有图标。
        if need_icons {
            let tx_icons = tx.clone();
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
                let _ = tx_icons.send(ev);
            });
            spawned_any = true;
        }

        // 线程 2：后台并行加载文件快速预览与 Windows 原生推荐，彻底移出弹窗首帧关键路径
        let files_bg = self.files.clone();
        let target_ext_bg = self.target_ext.clone();
        let is_web = self.is_web;
        let has_filter = self.has_filter;
        let enable_quick_preview = self.enable_quick_preview;
        if (!is_web && enable_quick_preview) || !has_filter {
            let tx_meta = tx.clone();
            std::thread::spawn(move || {
                let file_peek = (!is_web && enable_quick_preview).then(|| build_file_peek(&files_bg));
                let win_rec = if has_filter {
                    Default::default()
                } else {
                    target_ext_bg
                        .as_deref()
                        .filter(|ext| *ext != pylaios_core::category::FOLDER_PSEUDO_EXT)
                        .map(pylaios_win_bridge::query_windows_ext_recommendations)
                        .unwrap_or_default()
                };
                let _ = tx_meta.send(PickerBgEvent::MetadataLoaded {
                    file_peek,
                    win_recommended_paths: win_rec.recommended_exe_paths,
                    win_recommended_names: win_rec.recommended_ui_names,
                    win_perceived_type: win_rec.perceived_type,
                });
            });
            spawned_any = true;
        }

        spawned_any.then_some(rx)
    }

    fn launch_app(&mut self, app_id: &str, elevate: bool) -> Result<(), String> {
        let (app, profile, history_id) =
            routing::resolve_target_with_profiles(&self.profiles, &self.apps, app_id)
                .map_err(|e| e.to_string())?;
        let effective_elevate = elevate || profile.is_some_and(|p| p.elevate);
        let plans = build_launch_plans(app, profile, &self.files, effective_elevate)
            .map_err(|e| format!("构造启动计划失败: {e}"))?;
        execute_plans(&plans).map_err(|e| format!("启动失败: {e}"))?;
        if !self.incognito {
            record_open_history(&self.paths.state_db, &self.files, &history_id, self.history_days)
                .map_err(|e| format!("目标已启动，但记录打开历史失败: {e}"))?;
        }
        Ok(())
    }

    fn save_ext_rule(&mut self, ext: &str, app_id: &str) -> Result<(), String> {
        let ext_clean = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        if ext_clean.is_empty() {
            return Err("无法识别文件扩展名".to_string());
        }
        let app_name = if let Some(key) = app_id.strip_prefix("profile:") {
            self.profiles
                .get(key)
                .map(|p| p.label.clone())
                .unwrap_or_else(|| app_id.to_string())
        } else {
            self.apps
                .iter()
                .find(|a| a.id == app_id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| app_id.to_string())
        };
        let rule_name = if ext_clean == pylaios_core::category::FOLDER_PSEUDO_EXT {
            format!("文件夹 默认用 {app_name} 打开")
        } else {
            format!(".{ext_clean} 默认用 {app_name} 打开")
        };
        let rule = RoutingRule {
            name: rule_name,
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
            target: Some(app_id.to_owned()),
            candidates: vec![],
        };
        append_routing_rule(&self.paths.config_file, &rule)
            .map_err(|e| format!("保存默认打开规则失败: {e}"))?;
        // 无附加条件且动作参数完整的规则需要立即同步扩展名接管，调用方无需等待下次启动/设置页刷新。
        if let Ok(reloaded) = load_or_create_config(&self.paths.config_file) {
            sync_rule_ext_takeover(&self.exe_path, &reloaded.rules);
        }
        Ok(())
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
        if self.files.is_empty() {
            return Err("当前没有选中目标文件，无法调用 Windows 原生打开方式。".to_string());
        }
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

fn build_picker_payload(
    exe_path: &Path,
    paths: &StoragePaths,
    files: &[PathBuf],
    opts: PickerLaunchOptions,
    prefetch_cached_icons: bool,
) -> Result<(PickerInit, DaemonPickerActions)> {
    let cfg = load_or_create_config(&paths.config_file)?;
    let store = StateStore::open(&paths.state_db)?;
    let mut visible_apps = dedup_apps_by_exec_path(store.list_apps(false)?);
    visible_apps.sort_by_key(|a| a.name.to_lowercase());

    let first = files.first();
    let web = first
        .and_then(|f| f.to_str())
        .is_some_and(pylaios_router::is_web_url);
    let target_title = match first {
        None => "应用选择器".into(),
        Some(_) if web => "网页链接".into(),
        Some(f) => f
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| f.to_string_lossy().into_owned()),
    };
    let target_subtitle = match first {
        Some(f) => f.to_string_lossy().into_owned(),
        None => "输入应用名、拼音或别名快速启动…".into(),
    };
    let target_ext = match first {
        None => None,
        Some(_) if web => None,
        Some(f) if f.is_dir() => Some(pylaios_core::category::FOLDER_PSEUDO_EXT.to_string()),
        Some(f) => f
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .filter(|s| !s.is_empty()),
    };

    let dir_hash = match first {
        Some(f) if !web => routing::compute_dir_hash(f),
        _ => String::new(),
    };
    let history_scores = target_ext
        .as_deref()
        .or(web.then_some("url"))
        .and_then(|ext| store.query_ext_frecency(ext, &dir_hash, now_unix_secs()).ok())
        .unwrap_or_default();

    let has_filter = !opts.filter_candidates.is_empty();
    let (filtered_apps, pinned_candidates) = apply_picker_candidate_rules(
        &cfg,
        visible_apps,
        &opts.filter_candidates,
        &opts.pin_candidates,
    );
    // 冷启动时只读命中缓存（不触发 Shell/GDI 提取），让首帧直接带图标；
    // 缺失或损坏的条目由窗口打开后的后台加载线程增量补齐。
    let initial_icons = if prefetch_cached_icons {
        store.load_cached_icons(&filtered_apps).unwrap_or_else(|err| {
            eprintln!("[Pylaios] 预取图标缓存失败，将回退后台加载: {err}");
            HashMap::new()
        })
    } else {
        HashMap::new()
    };
    drop(store);

    let init = PickerInit {
        target_title,
        target_subtitle,
        target_ext: target_ext.clone(),
        target_count: files.len(),
        apps: filtered_apps.clone(),
        profiles: cfg.profiles.clone(),
        initial_icons,
        theme: cfg.general.theme,
        layout: cfg.general.picker_layout,
        window_position: cfg.general.window_position,
        elevate: opts.elevate,
        enable_quick_preview: cfg.general.enable_quick_preview,
        rule_banner: opts.rule_banner,
        file_peek: None,
        pinned_candidates,
        history_scores,
        win_recommended_paths: Vec::new(),
        win_recommended_names: Vec::new(),
        win_perceived_type: None,
    };

    let actions = DaemonPickerActions {
        exe_path: exe_path.to_path_buf(),
        paths: paths.clone(),
        files: files.to_vec(),
        apps: filtered_apps,
        profiles: cfg.profiles,
        incognito: cfg.general.incognito,
        history_days: cfg.general.history_days,
        target_ext,
        is_web: web,
        has_filter,
        enable_quick_preview: cfg.general.enable_quick_preview,
    };

    Ok((init, actions))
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
    let exe_bg = exe_path.to_path_buf();
    let paths_bg = paths.clone();
    let files_bg = files.to_vec();
    let res = run_picker_window_deferred(move || {
        build_picker_payload(&exe_bg, &paths_bg, &files_bg, opts, true)
            .map_err(|e| format!("{e:#}"))
    })
    .map_err(|e| anyhow!("运行 Picker 窗口失败: {e}"));
    drop(_single_guard);
    res
}

fn run_picker_host(exe_path: &Path, paths: &StoragePaths) -> Result<()> {
    let pipe_name = picker_host_pipe_name().context("解析选择器宿主 Named Pipe 名称失败")?;
    let mut server = match PipeServer::bind(&pipe_name) {
        Ok(s) => s,
        Err(IpcError::AlreadyRunning) => return Ok(()),
        Err(err) => return Err(anyhow!("绑定选择器宿主 Named Pipe 失败: {err}")),
    };

    let cfg = load_or_create_config(&paths.config_file)?;
    let store = StateStore::open(&paths.state_db)?;
    let mut visible_apps = dedup_apps_by_exec_path(store.list_apps(false)?);
    visible_apps.sort_by_key(|a| a.name.to_lowercase());
    drop(store);

    let initial_init = PickerInit {
        target_title: String::new(),
        target_subtitle: String::new(),
        target_ext: None,
        target_count: 0,
        apps: visible_apps.clone(),
        profiles: cfg.profiles.clone(),
        initial_icons: HashMap::new(),
        theme: cfg.general.theme,
        layout: cfg.general.picker_layout,
        window_position: cfg.general.window_position,
        elevate: false,
        enable_quick_preview: cfg.general.enable_quick_preview,
        rule_banner: None,
        file_peek: None,
        pinned_candidates: Vec::new(),
        history_scores: HashMap::new(),
        win_recommended_paths: Vec::new(),
        win_recommended_names: Vec::new(),
        win_perceived_type: None,
    };
    let initial_actions = DaemonPickerActions {
        exe_path: exe_path.to_path_buf(),
        paths: paths.clone(),
        files: Vec::new(),
        apps: visible_apps,
        profiles: cfg.profiles,
        incognito: cfg.general.incognito,
        history_days: cfg.general.history_days,
        target_ext: None,
        is_web: true,
        has_filter: true,
        enable_quick_preview: false,
    };

    let (cmd_tx, cmd_rx) = mpsc::channel::<PickerHostCommand<DaemonPickerActions>>();
    let stop_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_bg = std::sync::Arc::clone(&stop_flag);
    let exe_bg = exe_path.to_path_buf();
    let paths_bg = paths.clone();

    std::thread::spawn(move || {
        let _ = server.serve_until_stopped(stop_bg, |req| match req {
            IpcRequest::Ping => IpcResponse::Pong {
                pid: std::process::id(),
                version: env!("CARGO_PKG_VERSION").to_string(),
            },
            IpcRequest::ShowPicker {
                files,
                elevate,
                rule_banner,
                filter_candidates,
                pin_candidates,
            } => {
                // 允许空目标列表：管理后台“唤起应用选择器”用于无目标快速启动应用/预览选择器。
                let file_paths: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
                let opts = PickerLaunchOptions {
                    elevate,
                    rule_banner,
                    filter_candidates,
                    pin_candidates,
                };
                match build_picker_payload(&exe_bg, &paths_bg, &file_paths, opts, false) {
                    Ok((init, actions)) => {
                        if cmd_tx
                            .send(PickerHostCommand::Show(Box::new(init), actions))
                            .is_ok()
                        {
                            IpcResponse::Accepted {
                                message: "已毫秒级唤醒选择器".to_string(),
                            }
                        } else {
                            IpcResponse::Error {
                                message: "选择器宿主窗口已关闭".to_string(),
                            }
                        }
                    }
                    Err(err) => IpcResponse::Error {
                        message: format!("准备选择器数据失败: {err:#}"),
                    },
                }
            }
            IpcRequest::Shutdown => {
                let _ = cmd_tx.send(PickerHostCommand::Shutdown);
                IpcResponse::Accepted {
                    message: "选择器宿主正在关闭".to_string(),
                }
            }
            _ => IpcResponse::Error {
                message: "选择器宿主不支持该请求".to_string(),
            },
        });
    });

    let res = run_picker_host_window(initial_init, initial_actions, cmd_rx)
        .map_err(|e| anyhow!("运行预热选择器宿主失败: {e}"));
    stop_flag.store(true, std::sync::atomic::Ordering::Release);
    res
}

struct DaemonConsoleActions {
    exe_path: PathBuf,
    paths: StoragePaths,
    cfg: PylaiosConfig,
    initial_apps_for_bg: Vec<AppEntry>,
}

impl DaemonConsoleActions {
    fn remember_category(&mut self, raw: &str) -> Result<String, String> {
        let path = if raw.trim().is_empty() {
            category::OTHER.into()
        } else {
            category::parse_category(raw).ok_or("分类格式应为主分类或主分类/子分支")?
        };
        if !category::BUILTINS.contains(&path.as_str())
            && !self.cfg.custom_categories.contains(&path)
        {
            self.cfg = pylaios_core::config::change_category(
                &self.paths.config_file,
                &CategoryChange::Add(path.clone()),
            )
            .map_err(|e| format!("保存自定义分类失败: {e}"))?;
        }
        Ok(path)
    }
}

impl ConsoleActions for DaemonConsoleActions {
    fn change_category(
        &mut self,
        change: CategoryChange,
    ) -> Result<(PylaiosConfig, Vec<AppEntry>), String> {
        let mut store = StateStore::open(&self.paths.state_db).map_err(|e| e.to_string())?;
        self.cfg = store
            .change_category(&self.paths.config_file, &change)
            .map_err(|e| e.to_string())?;
        let apps = store.list_apps(true).map_err(|e| e.to_string())?;
        Ok((self.cfg.clone(), apps))
    }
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
        let config_file = self.paths.config_file.clone();
        let history_days = self.cfg.general.history_days;
        let db_path = self.paths.state_db.clone();
        std::thread::spawn(move || {
            let res = (|| -> Result<ConsoleBgEvent> {
                let outcome = discover_all(&discovery_cfg)?;
                let mut store = StateStore::open(&db_path)?;
                let cfg = load_or_create_config(&config_file)?;
                let report = store.reconcile_scan(&outcome, &cfg)?;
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
        // 管理后台预览/快速启动选择器时不带目标文件，避免把配置文件路径误当成待打开目标。
        spawn_picker_process(
            &self.exe_path,
            &[],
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
        let mut store = StateStore::open(&self.paths.state_db)
            .map_err(|e| format!("打开应用库数据库失败: {e}"))?;
        let existing_apps = store
            .list_apps(true)
            .map_err(|e| format!("读取应用库失败: {e}"))?;
        if let Some(dup) = existing_apps.iter().find(|a| a.id == id) {
            return Err(format!(
                "相同可执行文件与默认参数的应用已存在：「{}」（{}），无需重复添加。",
                dup.name, dup.id
            ));
        }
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
            category: self.remember_category(&input.category)?,
            category_manual: true,
            updated_at: now_unix_secs(),
        };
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

    fn update_app(&mut self, input: EditAppInput) -> Result<UpdateAppOutcome, String> {
        let mut store = StateStore::open(&self.paths.state_db)
            .map_err(|e| format!("打开应用库数据库失败: {e}"))?;
        let all_apps = store
            .list_apps(true)
            .map_err(|e| format!("读取应用库失败: {e}"))?;
        let Some(mut existing) = all_apps.iter().find(|a| a.id == input.app_id).cloned() else {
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

        // exec_path / default_args 变化会改变应用 ID：冲突则拒绝，否则在同一事务内迁移主键与配置引用。
        let old_id = existing.id.clone();
        let new_id = compute_app_id(&existing.exec_path, &existing.default_args);
        if new_id != old_id {
            if let Some(dup) = all_apps.iter().find(|a| a.id == new_id && a.id != old_id) {
                return Err(format!(
                    "修改后的可执行文件与默认参数已被应用「{}」占用，请直接编辑该应用。",
                    dup.name
                ));
            }
            existing.id = new_id.clone();
        }
        // 冲突校验通过后再写入自定义分类，避免被拒绝的编辑留下配置副作用。
        existing.category = self.remember_category(&input.category)?;
        existing.category_manual = true;
        store
            .rekey_app(&self.paths.config_file, &old_id, &new_id, &existing)
            .map_err(|e| format!("更新应用记录失败: {e}"))?;
        // 应用 ID 变化时启动方案/规则的引用已在配置中同步改写，重新加载以保持后台与界面一致。
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("应用已更新但重载配置失败: {e}"))?;
        let profiles = reloaded.profiles.clone();
        self.cfg = reloaded;
        let icons = store
            .load_or_extract_icons(std::slice::from_ref(&existing))
            .map(|o| o.icons)
            .unwrap_or_default();
        let latest = store
            .list_apps(true)
            .map_err(|e| format!("刷新应用列表失败: {e}"))?;
        Ok((latest, icons, profiles))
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
        let prof = match profile_key {
            Some(k) => Some(
                self.cfg
                    .profiles
                    .get(k)
                    .ok_or_else(|| format!("未找到启动方案 `{k}`"))?,
            ),
            None => None,
        };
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
        sync_rule_ext_takeover(&self.exe_path, &reloaded.rules);
        let rules = reloaded.rules.clone();
        self.cfg = reloaded;
        Ok(rules)
    }

    fn update_rule(&mut self, index: usize, rule: RoutingRule) -> Result<Vec<RoutingRule>, String> {
        update_routing_rule(&self.paths.config_file, index, &rule)
            .map_err(|e| format!("更新路由规则失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("重载配置失败: {e}"))?;
        sync_rule_ext_takeover(&self.exe_path, &reloaded.rules);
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
        sync_rule_ext_takeover(&self.exe_path, &reloaded.rules);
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
        sync_rule_ext_takeover(&self.exe_path, &reloaded.rules);
        let rules = reloaded.rules.clone();
        self.cfg = reloaded;
        Ok(rules)
    }

    fn delete_rule(&mut self, index: usize) -> Result<Vec<RoutingRule>, String> {
        delete_routing_rule(&self.paths.config_file, index)
            .map_err(|e| format!("删除路由规则失败: {e}"))?;
        let reloaded = load_or_create_config(&self.paths.config_file)
            .map_err(|e| format!("规则已删除但重载配置失败: {e}"))?;
        sync_rule_ext_takeover(&self.exe_path, &reloaded.rules);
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

    fn save_shortcut_settings(
        &mut self,
        hotkey: &str,
        active_profile: &str,
        history_days: u32,
        modifiers: ModifierConfig,
    ) -> Result<(), String> {
        let cfg = pylaios_core::save_shortcut_settings(
            &self.paths.config_file,
            hotkey,
            active_profile,
            history_days,
            &modifiers,
        )
        .map_err(|e| format!("保存快捷键与修饰键设置失败: {e}"))?;
        self.cfg = cfg;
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

    fn toggle_auto_check_updates(&mut self, enabled: bool) -> Result<(), String> {
        patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                auto_check_updates: Some(enabled),
                ..Default::default()
            },
        )
        .map_err(|e| format!("保存自动检查更新配置失败: {e}"))?;
        self.cfg.general.auto_check_updates = enabled;
        Ok(())
    }

    fn toggle_auto_update(&mut self, enabled: bool) -> Result<(), String> {
        patch_general_settings_ext(
            &self.paths.config_file,
            &GeneralSettingsPatch {
                auto_update: Some(enabled),
                ..Default::default()
            },
        )
        .map_err(|e| format!("保存自动更新配置失败: {e}"))?;
        self.cfg.general.auto_update = enabled;
        Ok(())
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

    fn update_discovery(&mut self, discovery: DiscoveryConfig) -> Result<(), String> {
        save_discovery_config(&self.paths.config_file, &discovery)
            .map_err(|e| format!("保存应用扫描配置失败: {e}"))?;
        self.cfg.discovery = discovery;
        Ok(())
    }

    fn check_for_updates(&mut self, silent: bool) -> Receiver<ConsoleBgEvent> {
        let (tx, rx) = mpsc::channel();
        let prefer_setup = !self.paths.portable;
        std::thread::spawn(move || {
            let result = pylaios_win_bridge::check_latest_release(
                env!("CARGO_PKG_VERSION"),
                prefer_setup,
            )
            .map(|info| UpdateCheckUiInfo {
                current_version: info.current_version,
                latest_version: info.latest_version,
                tag_name: info.tag_name,
                release_url: info.release_url,
                notes: info.notes,
                asset_name: info.asset_name,
                asset_url: info.asset_url,
                checksums_url: info.checksums_url,
                has_update: info.has_update,
            })
            .map_err(|e| format!("检查更新失败: {e}"));
            let _ = tx.send(ConsoleBgEvent::UpdateCheckFinished { silent, result });
        });
        rx
    }

    fn apply_update(&mut self, info: UpdateCheckUiInfo) -> Receiver<ConsoleBgEvent> {
        let (tx, rx) = mpsc::channel();
        let exe_path = self.exe_path.clone();
        let is_portable = self.paths.portable;
        std::thread::spawn(move || {
            let bridge_info = pylaios_win_bridge::UpdateInfo {
                current_version: info.current_version,
                latest_version: info.latest_version,
                tag_name: info.tag_name,
                release_url: info.release_url,
                notes: info.notes,
                asset_name: info.asset_name,
                asset_url: info.asset_url,
                checksums_url: info.checksums_url,
                has_update: info.has_update,
            };
            let result =
                pylaios_win_bridge::download_and_apply_update(&bridge_info, &exe_path, is_portable)
                    .map(|res| (res.message, res.should_exit_app))
                    .map_err(|e| format!("自动更新失败: {e}"));
            let _ = tx.send(ConsoleBgEvent::UpdateApplyFinished { result });
        });
        rx
    }
}

fn run_cli_update(exe_path: &Path, paths: &StoragePaths, check_only: bool) -> Result<()> {
    let info = pylaios_win_bridge::check_latest_release(env!("CARGO_PKG_VERSION"), !paths.portable)
        .context("检查远程更新失败")?;
    if !info.has_update {
        println!("当前已是最新版本 v{}。", info.current_version);
        return Ok(());
    }
    println!(
        "发现新版本 v{}（当前 v{}）：{}",
        info.latest_version, info.current_version, info.release_url
    );
    if check_only {
        return Ok(());
    }
    let res = pylaios_win_bridge::download_and_apply_update(&info, exe_path, paths.portable)
        .context("下载并应用更新失败")?;
    println!("{}", res.message);
    Ok(())
}

/// 读取管理后台初始数据（配置、数据库快照与系统关联状态）。
fn build_console_payload(
    exe_path: &Path,
    paths: &StoragePaths,
) -> Result<(ConsoleInit, DaemonConsoleActions)> {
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
        custom_categories: cfg.custom_categories.clone(),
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
        auto_check_updates: cfg.general.auto_check_updates,
        auto_update: cfg.general.auto_update,
        current_version: env!("CARGO_PKG_VERSION").to_string(),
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
    Ok((init, actions))
}

fn run_console(exe_path: &Path, paths: &StoragePaths) -> Result<()> {
    let Some(_single_guard) =
        pylaios_win_bridge::acquire_single_instance("Local\\Pylaios.Console.SingleInstance", "Pylaios")
    else {
        return Ok(());
    };
    let exe_bg = exe_path.to_path_buf();
    let paths_bg = paths.clone();
    let res = run_console_window_deferred(move || {
        build_console_payload(&exe_bg, &paths_bg).map_err(|e| format!("{e:#}"))
    })
    .map_err(|e| anyhow!("运行管理后台窗口失败: {e}"));
    drop(_single_guard);
    res
}
