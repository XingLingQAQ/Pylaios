use crate::menu;
use anyhow::{Context, Result};
use pylaios_core::{
    GeneralSettingsPatch, StoragePaths, ThemeMode, load_or_create_config,
    patch_general_settings_ext,
};
use pylaios_ipc::{IpcRequest, default_pipe_name, send_request};
use pylaios_ui::{
    SetupActions, SetupInit, SetupMode, SetupOptions, SetupProgressEvent, run_setup_window,
};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launch {
    None,
    Daemon,
    DaemonAndConsole,
}

impl Launch {
    pub fn for_silent_install(source: &Path, no_launch: bool, reopen_console: bool) -> Self {
        if no_launch {
            Self::None
        } else if reopen_console || pylaios_win_bridge::updater::is_staged_setup(source) {
            Self::DaemonAndConsole
        } else {
            Self::Daemon
        }
    }

    fn start(
        self,
        target: &Path,
        mut spawn: impl FnMut(&Path, &[&str]) -> Result<()>,
    ) -> Result<()> {
        if self == Self::None {
            return Ok(());
        }
        let daemon = spawn(target, &["daemon"]).context("启动 Pylaios 后台服务失败");
        if self == Self::DaemonAndConsole {
            // 管理面板可独立启动，不依赖托盘或命名管道就绪。
            spawn(target, &["console"]).context("重新打开 Pylaios 管理面板失败")?;
        }
        daemon
    }
}

/// 启动图形化安装/更新向导。
pub fn run_setup_gui(
    source_exe: &Path,
    paths: &StoragePaths,
    dir_override: Option<PathBuf>,
    force_uninstall: bool,
) -> Result<()> {
    let existing = pylaios_win_bridge::detect_existing_installation();
    let mode = if force_uninstall {
        SetupMode::Uninstall
    } else if existing.is_some() {
        SetupMode::Update
    } else {
        SetupMode::Install
    };

    let install_dir = dir_override
        .or_else(|| existing.as_ref().map(|info| info.install_dir.clone()))
        .unwrap_or_else(pylaios_win_bridge::default_install_dir);

    let estimated_mb = std::fs::metadata(source_exe)
        .map(|m| m.len().div_ceil(1024 * 1024).max(1))
        .unwrap_or(14);

    let (theme, motion) = load_or_create_config(&paths.config_file)
        .map(|cfg| (cfg.general.theme, cfg.general.motion))
        .unwrap_or((ThemeMode::System, pylaios_core::MotionMode::default()));

    let (open_with, context_menu, autostart) = existing.as_ref().map_or((true, true, true), |e| {
        (
            pylaios_win_bridge::is_com_openwith_enabled().unwrap_or(false),
            menu::is_classic_menu_installed(&e.exe_path),
            pylaios_win_bridge::is_autostart_enabled(&e.exe_path),
        )
    });
    let init = SetupInit {
        mode,
        version: APP_VERSION.to_string(),
        existing_version: existing.and_then(|e| e.version),
        install_dir,
        estimated_mb,
        open_with,
        context_menu,
        autostart,
        theme,
        motion,
    };

    let actions = DaemonSetupActions {
        source_exe: source_exe.to_path_buf(),
        paths: paths.clone(),
        updating: mode == SetupMode::Update,
    };

    run_setup_window(init, actions)
}

/// 静默安装/更新（用于 `/S`、`--silent` 或包管理器集成）。
pub fn run_silent_install(
    source_exe: &Path,
    paths: &StoragePaths,
    opts: SetupOptions,
    launch: Launch,
) -> Result<()> {
    let target_exe = execute_install_steps(source_exe, paths, &opts, launch, false, |_| {})?;
    println!("Pylaios v{APP_VERSION} 已安装到 {}", target_exe.display());
    Ok(())
}

/// 便携版不执行安装注册。只有成功替换原文件后，才从原目录恢复托盘和管理面板。
pub fn apply_portable_update(source: &Path, target: &Path, parent: u32) -> Result<()> {
    pylaios_win_bridge::updater::replace_portable_update(source, target, parent)
        .with_context(|| format!("更新便携程序失败: {}", target.display()))?;
    Launch::DaemonAndConsole.start(target, spawn_detached)
}

/// 静默卸载（用于 `--uninstall --silent` 或 Windows「已安装的应用」静默卸载）。
pub fn run_silent_uninstall(
    current_exe: &Path,
    paths: &StoragePaths,
    purge_user_data: bool,
) -> Result<()> {
    let install_dir = pylaios_win_bridge::detect_existing_installation()
        .map(|info| info.install_dir)
        .unwrap_or_else(pylaios_win_bridge::default_install_dir);
    let opts = SetupOptions {
        install_dir,
        enable_openwith: false,
        enable_context_menu: false,
        enable_autostart: false,
        purge_user_data,
    };
    execute_uninstall_steps(current_exe, paths, &opts, |_| {})?;
    println!("Pylaios 已完成卸载并还原当前用户系统集成。");
    Ok(())
}

struct DaemonSetupActions {
    source_exe: PathBuf,
    paths: StoragePaths,
    updating: bool,
}

impl SetupActions for DaemonSetupActions {
    fn start_install(&self, opts: SetupOptions) -> Receiver<SetupProgressEvent> {
        let (tx, rx) = mpsc::channel();
        let source_exe = self.source_exe.clone();
        let paths = self.paths.clone();
        let updating = self.updating;
        std::thread::spawn(move || {
            let mut last_step = 0usize;
            let result =
                execute_install_steps(&source_exe, &paths, &opts, Launch::Daemon, updating, |ev| {
                    if let SetupProgressEvent::StepStarted { index } = ev {
                        last_step = index;
                    }
                    let _ = tx.send(ev);
                });
            match result {
                Ok(target_exe) => {
                    let _ = tx.send(SetupProgressEvent::Finished {
                        installed_exe: Some(target_exe.clone()),
                        summary: format!(
                            "已安装至 {}，Pylaios 已启动并准备就绪。",
                            target_exe.display()
                        ),
                    });
                }
                Err(err) => {
                    let _ = tx.send(SetupProgressEvent::Failed {
                        step_index: last_step,
                        error: format!("{err:#}"),
                    });
                }
            }
        });
        rx
    }

    fn start_uninstall(&self, opts: SetupOptions) -> Receiver<SetupProgressEvent> {
        let (tx, rx) = mpsc::channel();
        let current_exe = self.source_exe.clone();
        let paths = self.paths.clone();
        std::thread::spawn(move || {
            let mut last_step = 0usize;
            let result = execute_uninstall_steps(&current_exe, &paths, &opts, |ev| {
                if let SetupProgressEvent::StepStarted { index } = ev {
                    last_step = index;
                }
                let _ = tx.send(ev);
            });
            match result {
                Ok(()) => {
                    let summary = if opts.purge_user_data {
                        "系统集成、程序目录及个人配置均已清理完成。".to_string()
                    } else {
                        "程序与系统集成已清理，个人配置与路由规则已为你保留。".to_string()
                    };
                    let _ = tx.send(SetupProgressEvent::Finished {
                        installed_exe: None,
                        summary,
                    });
                }
                Err(err) => {
                    let _ = tx.send(SetupProgressEvent::Failed {
                        step_index: last_step,
                        error: format!("{err:#}"),
                    });
                }
            }
        });
        rx
    }

    fn launch_installed_console(&self, exe_path: &Path) -> Result<(), String> {
        spawn_detached(exe_path, &["console"]).map_err(|e| e.to_string())
    }

    fn open_default_apps(&self) -> Result<(), String> {
        pylaios_win_bridge::open_windows_default_apps_settings().map_err(|e| e.to_string())
    }
}

fn execute_install_steps(
    source_exe: &Path,
    paths: &StoragePaths,
    opts: &SetupOptions,
    launch: Launch,
    remove_unselected: bool,
    mut on_event: impl FnMut(SetupProgressEvent),
) -> Result<PathBuf> {
    // Step 0: 优雅停止旧版后台守护进程与选择器宿主
    on_event(SetupProgressEvent::StepStarted { index: 0 });
    stop_running_daemon(&opts.install_dir);
    if let Some(prev) = pylaios_win_bridge::detect_existing_installation()
        && prev.install_dir != opts.install_dir
    {
        let _ = pylaios_win_bridge::terminate_pylaios_in_dir(&prev.install_dir);
    }
    on_event(SetupProgressEvent::StepDone { index: 0 });

    // Step 1: 原子复制可执行文件到目标安装目录
    on_event(SetupProgressEvent::StepStarted { index: 1 });
    let target_exe = opts.install_dir.join("pylaios.exe");
    pylaios_win_bridge::copy_exe_atomically(source_exe, &target_exe)
        .with_context(|| format!("写入安装文件失败: {}", target_exe.display()))?;
    on_event(SetupProgressEvent::StepDone { index: 1 });

    // Step 2: 创建开始菜单快捷方式与 HKCU 卸载项
    on_event(SetupProgressEvent::StepStarted { index: 2 });
    pylaios_win_bridge::create_start_menu_shortcut(&target_exe)
        .context("创建开始菜单快捷方式失败")?;
    pylaios_win_bridge::register_uninstall_entry(&opts.install_dir, &target_exe, APP_VERSION)
        .context("添加到已安装应用列表失败")?;
    on_event(SetupProgressEvent::StepDone { index: 2 });

    // Step 3: 应用 HKCU 集成与同步已有规则关联
    on_event(SetupProgressEvent::StepStarted { index: 3 });
    if opts.enable_openwith {
        pylaios_win_bridge::enable_com_openwith_takeover(&target_exe)
            .context("配置系统“打开方式”接管失败")?;
    } else if remove_unselected {
        pylaios_win_bridge::disable_com_openwith_takeover().context("还原系统“打开方式”失败")?;
    }
    if opts.enable_context_menu {
        menu::register_classic_menu(&target_exe).context("注册资源管理器右键菜单失败")?;
    } else if remove_unselected {
        menu::unregister_classic_menu().context("移除资源管理器右键菜单失败")?;
    }
    pylaios_win_bridge::set_autostart_enabled(&target_exe, opts.enable_autostart)
        .context("配置开机自启失败")?;
    if let Ok(cfg) = load_or_create_config(&paths.config_file) {
        let _ = patch_general_settings_ext(
            &paths.config_file,
            &GeneralSettingsPatch {
                autostart: Some(opts.enable_autostart),
                ..Default::default()
            },
        );
        let exts: Vec<&str> = cfg
            .rules
            .iter()
            .filter(|r| r.is_ext_auto_takeover_eligible())
            .flat_map(|r| r.ext.iter().map(String::as_str))
            .collect();
        let _ = pylaios_win_bridge::sync_router_ext_associations(&target_exe, &exts);
    }
    on_event(SetupProgressEvent::StepDone { index: 3 });

    // Step 4: 拉起后台守护进程（并自动预热选择器）
    on_event(SetupProgressEvent::StepStarted { index: 4 });
    launch.start(&target_exe, spawn_detached)?;
    on_event(SetupProgressEvent::StepDone { index: 4 });

    Ok(target_exe)
}

fn execute_uninstall_steps(
    current_exe: &Path,
    paths: &StoragePaths,
    opts: &SetupOptions,
    mut on_event: impl FnMut(SetupProgressEvent),
) -> Result<()> {
    // Step 0: 停止后台进程
    on_event(SetupProgressEvent::StepStarted { index: 0 });
    stop_running_daemon(&opts.install_dir);
    on_event(SetupProgressEvent::StepDone { index: 0 });

    // Step 1: 还原 HKCU 系统接管、右键菜单与规则后缀关联
    on_event(SetupProgressEvent::StepStarted { index: 1 });
    let _ = pylaios_win_bridge::disable_com_openwith_takeover();
    let _ = menu::unregister_classic_menu();
    let _ = pylaios_win_bridge::sync_router_ext_associations(current_exe, &[]);
    on_event(SetupProgressEvent::StepDone { index: 1 });

    // Step 2: 清理自启、开始菜单快捷方式与 HKCU 卸载项
    on_event(SetupProgressEvent::StepStarted { index: 2 });
    let _ = pylaios_win_bridge::set_autostart_enabled(current_exe, false);
    let _ = pylaios_win_bridge::remove_start_menu_shortcut();
    let _ = pylaios_win_bridge::unregister_uninstall_entry();
    on_event(SetupProgressEvent::StepDone { index: 2 });

    // Step 3: 清理用户数据（若勾选）与程序安装目录
    on_event(SetupProgressEvent::StepStarted { index: 3 });
    if opts.purge_user_data && !paths.portable {
        let _ = std::fs::remove_dir_all(&paths.config_dir);
        if paths.data_dir != paths.config_dir {
            let _ = std::fs::remove_dir_all(&paths.data_dir);
        }
    }
    if is_safe_install_dir_to_remove(&opts.install_dir) && opts.install_dir.exists() {
        let _ = pylaios_win_bridge::schedule_self_delete_dir(&opts.install_dir);
    }
    on_event(SetupProgressEvent::StepDone { index: 3 });

    Ok(())
}

fn stop_running_daemon(target_dir: &Path) {
    if let Ok(pipe) = default_pipe_name() {
        let _ = send_request(&pipe, &IpcRequest::Shutdown, 1000);
    }
    std::thread::sleep(Duration::from_millis(450));
    let _ = pylaios_win_bridge::terminate_pylaios_in_dir(target_dir);
}

fn is_safe_install_dir_to_remove(dir: &Path) -> bool {
    let name_ok = dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("Pylaios"));
    name_ok && dir.parent().is_some()
}

fn spawn_detached(exe_path: &Path, args: &[&str]) -> Result<()> {
    let mut cmd = Command::new(exe_path);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;
        cmd.creation_flags(CREATE_NO_WINDOW.0);
    }
    cmd.spawn()
        .with_context(|| format!("无法启动进程: {}", exe_path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn silent_install_preserves_deployment_and_recognizes_update_handoff() {
        let name = format!(
            "pylaios-v{APP_VERSION}-{}-setup.exe",
            pylaios_win_bridge::current_arch_tag()
        );
        let legacy = std::env::temp_dir().join("PylaiosUpdate").join(&name);
        let manual = Path::new("Downloads").join(&name);
        for (source, flags, expected) in [
            (&manual, vec![], Launch::Daemon),
            (&manual, vec!["--no-launch"], Launch::None),
            (&manual, vec!["--reopen-console"], Launch::DaemonAndConsole),
            (&legacy, vec![], Launch::DaemonAndConsole),
            (
                &legacy,
                vec!["--no-launch", "--reopen-console"],
                Launch::None,
            ),
        ] {
            let args = ["pylaios", "setup", "--silent"].into_iter().chain(flags);
            let cli = crate::Cli::try_parse_from(args).unwrap();
            let Some(crate::Commands::Setup {
                no_launch,
                reopen_console,
                ..
            }) = cli.command
            else {
                panic!("expected setup command")
            };
            assert_eq!(
                Launch::for_silent_install(source, no_launch, reopen_console),
                expected
            );
        }
    }

    #[test]
    fn update_restarts_both_roles_once_from_the_final_executable() {
        let target = Path::new(r"D:\我的工具 & Apps\Pylaios.exe");
        for (launch, expected) in [
            (Launch::None, vec![]),
            (Launch::Daemon, vec!["daemon"]),
            (Launch::DaemonAndConsole, vec!["daemon", "console"]),
        ] {
            let mut calls = vec![];
            launch
                .start(target, |exe, args| {
                    assert_eq!(exe, target);
                    assert_eq!(args.len(), 1);
                    calls.push(args[0].to_owned());
                    Ok(())
                })
                .unwrap();
            assert_eq!(calls, expected);
        }
    }

    #[test]
    fn daemon_failure_does_not_suppress_the_panel_or_hide_the_error() {
        let mut console = 0;
        let result = Launch::DaemonAndConsole.start(Path::new("pylaios.exe"), |_, args| {
            if args == ["daemon"] {
                anyhow::bail!("daemon failed");
            }
            assert_eq!(args, ["console"]);
            console += 1;
            Ok(())
        });
        assert_eq!(console, 1);
        assert!(result.unwrap_err().to_string().contains("后台服务"));
    }
}
