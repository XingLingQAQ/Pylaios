#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desktop;
mod menu;
mod routing;
mod setup_flow;
mod tray;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use desktop::{run_console, run_picker, run_picker_host};
use pylaios_core::{
    GeneralSettingsPatch, RoutingRule, StoragePaths, ThemeMode, load_or_create_config,
    patch_general_settings_ext,
};
use pylaios_discovery::{StateStore, discover_all, fuzzy_search_apps};
use pylaios_executor::{build_launch_plans, compute_file_sha256, execute_plans};
use pylaios_ipc::{IpcRequest, IpcResponse, default_pipe_name, send_request};
use pylaios_router::{parse_trusted_dir_config, read_dir_config_in};
use routing::{
    PickerLaunchOptions, RouteDispatchOutcome, evaluate_and_dispatch, now_unix_secs,
    record_open_history, try_show_via_picker_host,
};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    name = "pylaios",
    version,
    about = "Pylaios 现代应用选择器与本地意图路由器"
)]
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
    /// 切换界面主题（浅色 / 深色 / 跟随系统）并无损写回 config.toml
    Theme {
        #[arg(value_enum)]
        mode: CliTheme,
    },
    /// 显示 Pylaios 及内置界面资源的许可声明
    Licenses,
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
        /// 内置更新器在安装成功后恢复管理面板，普通静默部署不弹窗。
        #[arg(long, hide = true, requires = "silent")]
        reopen_console: bool,
    },
    /// 由已校验的单文件更新包接替旧进程。
    #[command(hide = true)]
    ApplyPortableUpdate { target: PathBuf, parent: u32 },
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

fn resolve_storage(exe: &Path) -> Result<StoragePaths> {
    let exe_dir = exe.parent().context("无法解析可执行文件所在目录")?;
    let paths = StoragePaths::resolve(exe_dir)?;
    paths.ensure_dirs()?;
    Ok(paths)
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
    let exe_path = std::env::current_exe().context("获取当前可执行文件路径失败")?;
    if is_com_embedding {
        let paths = resolve_storage(&exe_path)?;
        return run_com_embedding(&exe_path, &paths);
    }

    attach_parent_console_if_cli(&raw_args);

    // 兼容 Windows 经典安装器习惯：`Pylaios-Setup.exe /S` 或双击 `Pylaios-Setup.exe`
    let is_setup_exe = pylaios_win_bridge::is_setup_binary_name(&exe_path);
    let normalized_args: Vec<std::ffi::OsString> = {
        let mut args = vec![
            std::env::args_os()
                .next()
                .unwrap_or_else(|| "pylaios".into()),
        ];
        let mut injected_setup = false;
        if is_setup_exe
            && raw_args
                .first()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.starts_with('-') || s.eq_ignore_ascii_case("/S"))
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

    // 便携更新助手位于临时目录，不应按该目录推断存储模式或创建安装版数据目录。
    if let Some(Commands::ApplyPortableUpdate { target, parent }) = &cli.command {
        return setup_flow::apply_portable_update(&exe_path, target, *parent);
    }
    let paths = resolve_storage(&exe_path)?;

    let default_cmd = if is_setup_exe {
        Commands::Setup {
            silent: false,
            dir: None,
            no_openwith: false,
            no_menu: false,
            no_autostart: false,
            no_launch: false,
            reopen_console: false,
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
        Commands::Licenses => {
            print!(
                "Pylaios\n{}\nHanken Grotesk\n{}\nPhosphor Icons\n{}",
                include_str!("../../../LICENSE"),
                include_str!("../../../crates/ui/assets/HankenGrotesk-LICENSE.txt"),
                include_str!("../../../crates/ui/assets/Phosphor-LICENSE"),
            );
            Ok(())
        }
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
            reopen_console,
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
                let launch =
                    setup_flow::Launch::for_silent_install(&exe_path, no_launch, reopen_console);
                setup_flow::run_silent_install(&exe_path, &paths, opts, launch)
            } else {
                setup_flow::run_setup_gui(&exe_path, &paths, dir, false)
            }
        }
        Commands::ApplyPortableUpdate { .. } => unreachable!("已在解析存储路径前处理"),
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

fn run_cli_open(paths: &StoragePaths, app: &str, elevate: bool, files: &[PathBuf]) -> Result<()> {
    let cfg = load_or_create_config(&paths.config_file)?;
    let mut store = StateStore::open(&paths.state_db)?;
    let apps = store.list_apps(false)?;
    let hits = fuzzy_search_apps(&apps, app);
    let Some(best) = hits.first() else {
        bail!("未找到匹配 “{app}” 的应用");
    };
    let plans = build_launch_plans(best.app, None, files, elevate)?;
    execute_plans(&plans)?;
    if !cfg.general.incognito {
        record_open_history(&mut store, files, &best.app.id, cfg.general.history_days)?;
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
    println!(
        "已将主题更新为 {:?}（{}）",
        theme,
        paths.config_file.display()
    );
    Ok(())
}

fn run_cli_trust(paths: &StoragePaths, dir: &Path) -> Result<()> {
    let Some(discovered) = read_dir_config_in(dir)? else {
        bail!("目录 {} 下未找到 .openwith.toml", dir.display());
    };
    let parsed = parse_trusted_dir_config(&discovered.raw_bytes).with_context(|| {
        format!(
            "解析 {} 失败，拒绝信任无效配置",
            discovered.file_path.display()
        )
    })?;
    let store = StateStore::open(&paths.state_db)?;
    store.trust_dir_config(
        &discovered.dir_path,
        &discovered.sha256_hex,
        now_unix_secs(),
    )?;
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
