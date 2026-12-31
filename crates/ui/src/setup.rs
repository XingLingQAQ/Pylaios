use pylaios_core::ThemeMode;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

/// 安装程序初始运行模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupMode {
    Install,
    Update,
    Uninstall,
}

/// 用户在配置页勾选的安装/卸载选项。
#[derive(Debug, Clone)]
pub struct SetupOptions {
    pub install_dir: PathBuf,
    pub enable_openwith: bool,
    pub enable_context_menu: bool,
    pub enable_autostart: bool,
    pub purge_user_data: bool,
}

/// 安装向导初始化快照。
#[derive(Debug, Clone)]
pub struct SetupInit {
    pub mode: SetupMode,
    pub version: String,
    pub existing_version: Option<String>,
    pub install_dir: PathBuf,
    pub estimated_mb: u64,
    pub open_with: bool,
    pub context_menu: bool,
    pub autostart: bool,
    pub theme: ThemeMode,
    pub motion: pylaios_core::MotionMode,
}

/// 后台安装/卸载线程回传给 UI 的真实步骤进度。
#[derive(Debug, Clone)]
pub enum SetupProgressEvent {
    StepStarted {
        index: usize,
    },
    StepDone {
        index: usize,
    },
    Finished {
        installed_exe: Option<PathBuf>,
        summary: String,
    },
    Failed {
        step_index: usize,
        error: String,
    },
}

/// 安装程序后台执行回调。
pub trait SetupActions: Send + 'static {
    fn start_install(&self, opts: SetupOptions) -> Receiver<SetupProgressEvent>;
    fn start_uninstall(&self, opts: SetupOptions) -> Receiver<SetupProgressEvent>;
    fn launch_installed_console(&self, exe_path: &Path) -> Result<(), String>;
    fn open_default_apps(&self) -> Result<(), String>;
}

use crate::{Context, Desktop, View, run_window};
use anyhow::{Result as AnyResult, anyhow, bail};
use serde_json::{Value, json};

struct Wizard<A> {
    init: SetupInit,
    actions: A,
    installed: Option<PathBuf>,
    finished: bool,
}

impl<A: SetupActions> Desktop for Wizard<A> {
    fn invoke(&mut self, method: &str, args: Value, ctx: &Context) -> AnyResult<Value> {
        let init = &self.init;
        match method {
            "load" => Ok(json!({
                "version": init.version,
                "config": { "general": { "theme": init.theme,"motion":init.motion } },
                "setup": { "mode": match init.mode { SetupMode::Install => "install", SetupMode::Update => "upgrade", SetupMode::Uninstall => "uninstall" },
                    "dir": init.install_dir, "size": init.estimated_mb, "existing": init.existing_version,
                    "options": { "openWith": init.open_with, "menu": init.context_menu, "autostart": init.autostart } }
            })),
            "setup" if !self.finished => {
                let opts = SetupOptions {
                    install_dir: if init.mode == SetupMode::Install {
                        serde_json::from_value(args["dir"].clone())?
                    } else {
                        init.install_dir.clone()
                    },
                    enable_openwith: args["openWith"] == true,
                    enable_context_menu: args["menu"] == true,
                    enable_autostart: args["autostart"] == true,
                    purge_user_data: init.mode == SetupMode::Uninstall && args["purge"] == true,
                };
                if !opts.install_dir.is_absolute() {
                    bail!("请选择有效的安装目录")
                }
                let events = match init.mode {
                    SetupMode::Uninstall => self.actions.start_uninstall(opts),
                    _ => self.actions.start_install(opts),
                };
                for e in events {
                    match e {
                        SetupProgressEvent::StepStarted { index } => {
                            ctx.progress(match init.mode {
                                SetupMode::Install => index.saturating_sub(1),
                                SetupMode::Update => {
                                    if index > 2 {
                                        index - 1
                                    } else {
                                        index
                                    }
                                }
                                SetupMode::Uninstall => index,
                            })
                        }
                        SetupProgressEvent::StepDone { .. } => (),
                        SetupProgressEvent::Finished {
                            installed_exe,
                            summary,
                        } => {
                            self.installed = installed_exe;
                            self.finished = true;
                            return Ok(json!(summary));
                        }
                        SetupProgressEvent::Failed { error, .. } => bail!("{error}"),
                    }
                }
                bail!("安装任务意外终止")
            }
            "openInstalled" if self.installed.is_some() => {
                self.actions
                    .launch_installed_console(self.installed.as_ref().unwrap())
                    .map_err(|e| anyhow!(e))?;
                Ok(Value::Null)
            }
            _ => bail!("不支持的安装向导操作"),
        }
    }
}

pub fn run_setup_window(init: SetupInit, actions: impl SetupActions) -> AnyResult<()> {
    run_window(
        View::Setup,
        Box::new(Wizard {
            init,
            actions,
            installed: None,
            finished: false,
        }),
        None,
    )
}
