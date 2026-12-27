use crate::theme::{
    Palette, PylaiosAssets, apply_pylaios_theme, ease_out_back, ease_out_cubic, load_brand_icon,
    lucide_icon, lucide_icon_hover, lucide_icon_spin, palette, pylaios_tooltip,
};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pylaios_core::ThemeMode;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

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
    pub theme: ThemeMode,
}

/// 后台安装/卸载线程回传给 UI 的真实步骤进度。
#[derive(Debug, Clone)]
pub enum SetupProgressEvent {
    StepStarted { index: usize },
    StepDone { index: usize },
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
pub trait SetupActions: 'static {
    fn start_install(&self, opts: SetupOptions) -> Receiver<SetupProgressEvent>;
    fn start_uninstall(&self, opts: SetupOptions) -> Receiver<SetupProgressEvent>;
    fn launch_installed_console(&self, exe_path: &Path) -> Result<(), String>;
    fn open_default_apps(&self) -> Result<(), String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SetupStage {
    Configure,
    Running,
    Finished,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepState {
    Pending,
    Active,
    Done,
    Failed,
}

struct SetupStepRow {
    label: SharedString,
    state: StepState,
}

struct SetupView<A: SetupActions> {
    mode: SetupMode,
    stage: SetupStage,
    version: SharedString,
    existing_version: Option<SharedString>,
    estimated_mb: u64,
    theme: ThemeMode,
    brand_icon: Option<Arc<RenderImage>>,

    install_dir: PathBuf,
    enable_openwith: bool,
    enable_context_menu: bool,
    enable_autostart: bool,
    purge_user_data: bool,

    steps: Vec<SetupStepRow>,
    rx: Option<Receiver<SetupProgressEvent>>,
    installed_exe: Option<PathBuf>,
    result_summary: SharedString,
    error_message: SharedString,
    stage_anim_seq: u64,

    actions: A,
}

impl<A: SetupActions> SetupView<A> {
    fn new(init: SetupInit, actions: A) -> Self {
        Self {
            mode: init.mode,
            stage: SetupStage::Configure,
            version: init.version.into(),
            existing_version: init.existing_version.map(Into::into),
            estimated_mb: init.estimated_mb.max(1),
            theme: init.theme,
            brand_icon: load_brand_icon(),
            install_dir: init.install_dir,
            enable_openwith: true,
            enable_context_menu: true,
            enable_autostart: true,
            purge_user_data: false,
            steps: Vec::new(),
            rx: None,
            installed_exe: None,
            result_summary: SharedString::default(),
            error_message: SharedString::default(),
            stage_anim_seq: 0,
            actions,
        }
    }

    fn current_options(&self) -> SetupOptions {
        SetupOptions {
            install_dir: self.install_dir.clone(),
            enable_openwith: self.enable_openwith,
            enable_context_menu: self.enable_context_menu,
            enable_autostart: self.enable_autostart,
            purge_user_data: self.purge_user_data,
        }
    }

    fn begin_install(&mut self, cx: &mut Context<Self>) {
        self.steps = vec![
            SetupStepRow {
                label: "停止运行中的后台守护进程与选择器宿主".into(),
                state: StepState::Active,
            },
            SetupStepRow {
                label: "原子写入核心程序到目标目录".into(),
                state: StepState::Pending,
            },
            SetupStepRow {
                label: "创建开始菜单快捷方式并注册卸载项（HKCU）".into(),
                state: StepState::Pending,
            },
            SetupStepRow {
                label: "配置系统“打开方式”、右键菜单与规则关联".into(),
                state: StepState::Pending,
            },
            SetupStepRow {
                label: "启动后台守护进程并预热选择器".into(),
                state: StepState::Pending,
            },
        ];
        self.stage = SetupStage::Running;
        self.stage_anim_seq = self.stage_anim_seq.wrapping_add(1);
        self.error_message = SharedString::default();
        self.rx = Some(self.actions.start_install(self.current_options()));
        self.spawn_progress_poller(cx);
        cx.notify();
    }

    fn begin_uninstall(&mut self, cx: &mut Context<Self>) {
        self.mode = SetupMode::Uninstall;
        self.steps = vec![
            SetupStepRow {
                label: "停止运行中的后台守护进程与选择器宿主".into(),
                state: StepState::Active,
            },
            SetupStepRow {
                label: "还原系统“打开方式”、右键菜单与后缀关联".into(),
                state: StepState::Pending,
            },
            SetupStepRow {
                label: "移除开机自启、开始菜单快捷方式与卸载注册表项".into(),
                state: StepState::Pending,
            },
            SetupStepRow {
                label: if self.purge_user_data {
                    "清理个人配置与程序目录".into()
                } else {
                    "清理程序目录（保留个人配置与规则）".into()
                },
                state: StepState::Pending,
            },
        ];
        self.stage = SetupStage::Running;
        self.stage_anim_seq = self.stage_anim_seq.wrapping_add(1);
        self.error_message = SharedString::default();
        self.rx = Some(self.actions.start_uninstall(self.current_options()));
        self.spawn_progress_poller(cx);
        cx.notify();
    }

    fn spawn_progress_poller(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                let keep_going = this
                    .update(cx, |view, cx| view.drain_progress_events(cx))
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn drain_progress_events(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        let mut done = false;
        if let Some(rx) = self.rx.as_ref() {
            loop {
                match rx.try_recv() {
                    Ok(SetupProgressEvent::StepStarted { index }) => {
                        for (i, step) in self.steps.iter_mut().enumerate() {
                            if i < index && step.state != StepState::Failed {
                                step.state = StepState::Done;
                            } else if i == index {
                                step.state = StepState::Active;
                            }
                        }
                        changed = true;
                    }
                    Ok(SetupProgressEvent::StepDone { index }) => {
                        if let Some(step) = self.steps.get_mut(index) {
                            step.state = StepState::Done;
                        }
                        changed = true;
                    }
                    Ok(SetupProgressEvent::Finished {
                        installed_exe,
                        summary,
                    }) => {
                        for step in &mut self.steps {
                            step.state = StepState::Done;
                        }
                        self.installed_exe = installed_exe;
                        self.result_summary = summary.into();
                        self.stage = SetupStage::Finished;
                        self.stage_anim_seq = self.stage_anim_seq.wrapping_add(1);
                        changed = true;
                        done = true;
                        break;
                    }
                    Ok(SetupProgressEvent::Failed { step_index, error }) => {
                        if let Some(step) = self.steps.get_mut(step_index) {
                            step.state = StepState::Failed;
                        }
                        self.error_message = error.into();
                        self.stage = SetupStage::Failed;
                        self.stage_anim_seq = self.stage_anim_seq.wrapping_add(1);
                        changed = true;
                        done = true;
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        if self.stage == SetupStage::Running {
                            self.error_message = "后台安装线程意外中断".into();
                            self.stage = SetupStage::Failed;
                            changed = true;
                        }
                        done = true;
                        break;
                    }
                }
            }
        } else {
            done = true;
        }
        if done {
            self.rx = None;
        }
        if changed {
            cx.notify();
        }
        !done
    }

    fn progress_ratio(&self) -> f32 {
        if self.steps.is_empty() {
            return 0.0;
        }
        let mut score = 0.0_f32;
        for step in &self.steps {
            match step.state {
                StepState::Done => score += 1.0,
                StepState::Active => score += 0.45,
                StepState::Pending | StepState::Failed => {}
            }
        }
        (score / self.steps.len() as f32).clamp(0.06, 1.0)
    }

    fn render_titlebar(&self, pal: Palette) -> AnyElement {
        let title_text = match self.mode {
            SetupMode::Install => "Pylaios 安装程序",
            SetupMode::Update => "Pylaios 更新与维护",
            SetupMode::Uninstall => "卸载 Pylaios",
        };
        let can_close = self.stage != SetupStage::Running;

        div()
            .w_full()
            .h(px(38.))
            .flex_shrink_0()
            .bg(pal.page_bg)
            .border_b_1()
            .border_color(pal.border_subtle)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .pl(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .window_control_area(WindowControlArea::Drag)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.ink_muted)
                            .child(title_text),
                    ),
            )
            .child(
                div()
                    .id("setup-win-close")
                    .group("setup-win-close-grp")
                    .w(px(44.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(can_close, |el| {
                        el.cursor_pointer()
                            .hover(|s| s.bg(rgb(0xE81123)))
                            .tooltip(|window, cx| pylaios_tooltip("关闭", window, cx))
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_click(|_, window, cx| {
                                cx.stop_propagation();
                                window.remove_window();
                            })
                    })
                    .child(if can_close {
                        lucide_icon_hover(
                            LucideIcon::X,
                            14.0,
                            pal.ink_secondary,
                            "setup-win-close-grp",
                            rgb(0xFFFFFF).into(),
                        )
                    } else {
                        lucide_icon(LucideIcon::X, 14.0, pal.border)
                    }),
            )
            .into_any_element()
    }

    fn render_brand_header(&self, pal: Palette) -> AnyElement {
        let mode_badge = match self.mode {
            SetupMode::Install => "全新安装",
            SetupMode::Update => "升级覆盖",
            SetupMode::Uninstall => "卸载还原",
        };
        let subtitle: SharedString = match self.mode {
            SetupMode::Install => "Windows 11 现代应用选择器与本地意图路由器".into(),
            SetupMode::Update => {
                if let Some(prev) = &self.existing_version {
                    format!("检测到已安装版本 v{prev}，升级过程将完整保留你的规则与配置").into()
                } else {
                    "检测到已安装版本，升级过程将完整保留你的规则与配置".into()
                }
            }
            SetupMode::Uninstall => "卸载后将自动还原当前用户注册表接管，不影响系统组件".into(),
        };

        div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(
                div()
                    .size(px(46.))
                    .rounded(px(12.))
                    .bg(pal.surface_bg)
                    .border_1()
                    .border_color(pal.border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .when_some(self.brand_icon.clone(), |el, icon| {
                        el.child(img(icon).size(px(30.)).rounded(px(6.)))
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.ink_primary)
                                    .child("Pylaios"),
                            )
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(1.5))
                                    .rounded(px(6.))
                                    .bg(pal.subtle_bg)
                                    .border_1()
                                    .border_color(pal.border_subtle)
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child(format!("v{}", self.version)),
                            )
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(1.5))
                                    .rounded(px(6.))
                                    .bg(pal.accent_bg)
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child(mode_badge),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(pal.ink_muted)
                            .truncate()
                            .child(subtitle),
                    ),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_option_row(
        &self,
        pal: Palette,
        id: &'static str,
        title: &'static str,
        desc: &'static str,
        checked: bool,
        on_toggle: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .w_full()
            .px(px(14.))
            .py(px(10.))
            .rounded(px(10.))
            .bg(pal.surface_bg)
            .border_1()
            .border_color(pal.border)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.ink_primary)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(pal.ink_muted)
                            .truncate()
                            .child(desc),
                    ),
            )
            .child(
                Switch::new(id)
                    .checked(checked)
                    .on_click(cx.listener(move |this, val, _window, cx| {
                        on_toggle(this, *val, cx);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_configure_stage(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        if self.mode == SetupMode::Uninstall {
            return self.render_uninstall_configure(pal, cx);
        }

        let dir_display = self.install_dir.to_string_lossy().to_string();
        let view_for_browse = cx.entity().clone();
        let primary_label = if self.mode == SetupMode::Update {
            format!("更新到 v{}", self.version)
        } else {
            "立即安装".to_string()
        };

        div()
            .flex_1()
            .min_h_0()
            .px(px(24.))
            .py(px(20.))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(self.render_brand_header(pal))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(self.render_option_row(
                                pal,
                                "setup-sw-openwith",
                                "接管系统“打开方式”与未知后缀",
                                "纯当前用户 HKCU 写入，无需管理员权限，卸载随时还原",
                                self.enable_openwith,
                                |this, v, _| this.enable_openwith = v,
                                cx,
                            ))
                            .child(self.render_option_row(
                                pal,
                                "setup-sw-menu",
                                "注册资源管理器右键菜单",
                                "在文件、文件夹及目录空白处提供“使用 Pylaios 打开”入口",
                                self.enable_context_menu,
                                |this, v, _| this.enable_context_menu = v,
                                cx,
                            ))
                            .child(self.render_option_row(
                                pal,
                                "setup-sw-autostart",
                                "登录时启动守护进程并预热选择器",
                                "空闲内存约 1–13 MB、0% 空闲 CPU，触发选择器瞬间弹出",
                                self.enable_autostart,
                                |this, v, _| this.enable_autostart = v,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .w_full()
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(9.))
                            .bg(pal.subtle_bg)
                            .border_1()
                            .border_color(pal.border_subtle)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(lucide_icon(LucideIcon::FolderOpen, 14.0, pal.ink_muted))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .text_color(pal.ink_secondary)
                                            .truncate()
                                            .child(dir_display),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_xs()
                                            .text_color(pal.ink_muted)
                                            .child(format!("约 {} MB", self.estimated_mb)),
                                    ),
                            )
                            .child(
                                Button::new("setup-browse-dir")
                                    .xsmall()
                                    .label("更改…")
                                    .on_click(move |_, _window, cx| {
                                        let rx = cx.prompt_for_paths(PathPromptOptions {
                                            files: false,
                                            directories: true,
                                            multiple: false,
                                            prompt: Some("选择 Pylaios 安装目录".into()),
                                        });
                                        let entity = view_for_browse.clone();
                                        cx.spawn(async move |cx| {
                                            if let Ok(Ok(Some(paths))) = rx.await
                                                && let Some(chosen) = paths.into_iter().next()
                                            {
                                                let final_dir = if chosen
                                                    .file_name()
                                                    .and_then(|n| n.to_str())
                                                    .is_some_and(|n| {
                                                        n.eq_ignore_ascii_case("Pylaios")
                                                    }) {
                                                    chosen
                                                } else {
                                                    chosen.join("Pylaios")
                                                };
                                                entity.update(cx, |this, cx| {
                                                    this.install_dir = final_dir;
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .detach();
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(pal.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(lucide_icon(LucideIcon::Shield, 13.0, pal.ink_muted))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_muted)
                                    .child("仅当前用户 · 零 UAC 弹窗"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .when(self.mode == SetupMode::Update, |el| {
                                el.child(
                                    Button::new("setup-switch-uninstall")
                                        .small()
                                        .label("卸载")
                                        .on_click(cx.listener(|this, _, _window, cx| {
                                            this.mode = SetupMode::Uninstall;
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                Button::new("setup-start-install")
                                    .small()
                                    .primary()
                                    .label(primary_label)
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.begin_install(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_uninstall_configure(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_1()
            .min_h_0()
            .px(px(24.))
            .py(px(20.))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(self.render_brand_header(pal))
                    .child(
                        div()
                            .w_full()
                            .p(px(14.))
                            .rounded(px(10.))
                            .bg(pal.surface_bg)
                            .border_1()
                            .border_color(pal.border)
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.ink_primary)
                                    .child("将自动执行以下清理与还原"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child("• 停止后台守护进程与预热选择器宿主"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child("• 完整还原系统原生“打开方式”、右键菜单与规则后缀关联"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child(format!(
                                        "• 移除开机自启、开始菜单快捷方式及目录 {}",
                                        self.install_dir.display()
                                    )),
                            ),
                    )
                    .child(self.render_option_row(
                        pal,
                        "setup-sw-purge",
                        "同时删除个人配置、路由规则与历史记录",
                        "关闭时将保留 %APPDATA%\\Pylaios，方便日后重装直接恢复",
                        self.purge_user_data,
                        |this, v, _| this.purge_user_data = v,
                        cx,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(pal.border_subtle)
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("setup-cancel-uninstall")
                            .small()
                            .label("取消")
                            .on_click(|_, window, _| {
                                window.remove_window();
                            }),
                    )
                    .child(
                        Button::new("setup-confirm-uninstall")
                            .small()
                            .primary()
                            .label("确认卸载")
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.begin_uninstall(cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_running_stage(&self, pal: Palette) -> AnyElement {
        let ratio = self.progress_ratio();
        let bar_width = (512.0 * ratio).clamp(24.0, 512.0);
        let heading = match self.mode {
            SetupMode::Install => "正在安装 Pylaios…",
            SetupMode::Update => "正在更新 Pylaios…",
            SetupMode::Uninstall => "正在卸载 Pylaios…",
        };

        div()
            .flex_1()
            .min_h_0()
            .px(px(24.))
            .py(px(20.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(self.render_brand_header(pal))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.ink_primary)
                                    .child(heading),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_muted)
                                    .child(format!("{}%", (ratio * 100.0).round() as u32)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded(px(99.))
                            .bg(pal.subtle_bg)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(px(bar_width))
                                    .rounded(px(99.))
                                    .bg(pal.primary_bg),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .p(px(14.))
                    .rounded(px(10.))
                    .bg(pal.surface_bg)
                    .border_1()
                    .border_color(pal.border)
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(self.steps.iter().map(|step| {
                        let (icon_el, text_color) = match step.state {
                            StepState::Done => (
                                lucide_icon(LucideIcon::Check, 14.0, pal.success_text),
                                pal.ink_secondary,
                            ),
                            StepState::Active => (
                                lucide_icon_spin(LucideIcon::RefreshCw, 14.0, pal.ink_primary),
                                pal.ink_primary,
                            ),
                            StepState::Pending => (
                                div()
                                    .size(px(14.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .size(px(5.))
                                            .rounded(px(99.))
                                            .bg(pal.border),
                                    )
                                    .into_any_element(),
                                pal.ink_muted,
                            ),
                            StepState::Failed => (
                                lucide_icon(LucideIcon::CircleX, 14.0, pal.error_text),
                                pal.error_text,
                            ),
                        };
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(icon_el)
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(text_color)
                                    .child(step.label.clone()),
                            )
                    })),
            )
            .into_any_element()
    }

    fn render_finished_stage(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let is_uninstall = self.mode == SetupMode::Uninstall;
        let headline = match self.mode {
            SetupMode::Install => "Pylaios 已安装就绪",
            SetupMode::Update => "Pylaios 已更新完成",
            SetupMode::Uninstall => "Pylaios 已卸载完成",
        };
        let installed_exe = self.installed_exe.clone();

        div()
            .flex_1()
            .min_h_0()
            .px(px(24.))
            .py(px(20.))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .size(px(52.))
                            .rounded(px(99.))
                            .bg(pal.success_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(lucide_icon(LucideIcon::Check, 24.0, pal.success_text))
                            .with_animation(
                                ("setup-done-badge", self.stage_anim_seq & 1),
                                Animation::new(Duration::from_millis(260))
                                    .with_easing(ease_out_back)
                                    .with_max_fps(60.0),
                                |el, t| el.opacity(t),
                            ),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.ink_primary)
                            .child(headline),
                    )
                    .child(
                        div()
                            .max_w(px(420.))
                            .text_center()
                            .text_xs()
                            .text_color(pal.ink_muted)
                            .child(self.result_summary.clone()),
                    )
                    .when(!is_uninstall, |el| {
                        el.child(
                            div()
                                .mt(px(4.))
                                .child(
                                    Button::new("setup-open-defaults")
                                        .xsmall()
                                        .label("打开 Windows 默认应用设置")
                                        .on_click(cx.listener(|this, _, _window, _cx| {
                                            let _ = this.actions.open_default_apps();
                                        })),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .w_full()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(pal.border_subtle)
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .when(!is_uninstall, |el| {
                        el.child(
                            Button::new("setup-finish-close")
                                .small()
                                .label("完成")
                                .on_click(|_, window, _| {
                                    window.remove_window();
                                }),
                        )
                    })
                    .child(if let Some(exe) = installed_exe {
                        Button::new("setup-launch-console")
                            .small()
                            .primary()
                            .label("打开 Pylaios")
                            .on_click(cx.listener(move |this, _, window, _cx| {
                                let _ = this.actions.launch_installed_console(&exe);
                                window.remove_window();
                            }))
                    } else {
                        Button::new("setup-finish-only")
                            .small()
                            .primary()
                            .label("关闭")
                            .on_click(|_, window, _| {
                                window.remove_window();
                            })
                    }),
            )
            .into_any_element()
    }

    fn render_failed_stage(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_1()
            .min_h_0()
            .px(px(24.))
            .py(px(20.))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(self.render_brand_header(pal))
                    .child(
                        div()
                            .w_full()
                            .p(px(14.))
                            .rounded(px(10.))
                            .bg(pal.error_bg)
                            .border_1()
                            .border_color(pal.border)
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(lucide_icon(LucideIcon::CircleX, 16.0, pal.error_text))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(pal.error_text)
                                            .child("操作未能完成"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_primary)
                                    .child(self.error_message.clone()),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(pal.border_subtle)
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("setup-fail-close")
                            .small()
                            .label("关闭")
                            .on_click(|_, window, _| {
                                window.remove_window();
                            }),
                    )
                    .child(
                        Button::new("setup-fail-retry")
                            .small()
                            .primary()
                            .label("返回重试")
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.stage = SetupStage::Configure;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl<A: SetupActions> Render for SetupView<A> {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = palette(self.theme);
        let body = match self.stage {
            SetupStage::Configure => self.render_configure_stage(pal, cx),
            SetupStage::Running => self.render_running_stage(pal),
            SetupStage::Finished => self.render_finished_stage(pal, cx),
            SetupStage::Failed => self.render_failed_stage(pal, cx),
        };

        div()
            .w_full()
            .h_full()
            .bg(pal.page_bg)
            .text_color(pal.ink_primary)
            .flex()
            .flex_col()
            .child(self.render_titlebar(pal))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(body)
                    .with_animation(
                        ("setup-stage", self.stage_anim_seq & 1),
                        Animation::new(Duration::from_millis(200))
                            .with_easing(ease_out_cubic)
                            .with_max_fps(60.0),
                        |el, t| el.opacity(t),
                    ),
            )
    }
}

/// 启动 Pylaios 原生 GPUI 安装/更新/卸载向导窗口。
pub fn run_setup_window<A: SetupActions>(init: SetupInit, actions: A) -> Result<(), String> {
    let theme = init.theme;
    let title = match init.mode {
        SetupMode::Install => "安装 Pylaios",
        SetupMode::Update => "更新 Pylaios",
        SetupMode::Uninstall => "卸载 Pylaios",
    };
    let init_cell = std::cell::RefCell::new(Some((init, actions)));

    gpui_kit::application()
        .with_assets(PylaiosAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(false);
            apply_pylaios_theme(theme, cx);

            let bounds = Bounds::centered(None, size(px(560.), px(440.)), cx);
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                is_resizable: false,
                is_minimizable: true,
                focus: true,
                show: true,
                window_min_size: Some(size(px(560.), px(440.))),
                ..Default::default()
            };

            let pair = init_cell.borrow_mut().take();
            gpui_kit::open_window(opts, cx, move |_window, cx| {
                let (init, actions) = pair.expect("setup init consumed once");
                cx.new(move |_| SetupView::new(init, actions))
            })
            .detach_and_log_err(cx);
        });

    Ok(())
}
