use super::*;
use crate::theme::{lucide_icon, lucide_icon_spin};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::Disableable as _;

impl<A: ConsoleActions> ConsoleView<A> {
    pub(super) fn render_settings_page(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(32.))
            .py(px(26.))
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                div()
                    .w_full()
                    .max_w(px(720.))
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(22.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.ink_primary)
                            .child("集成与设置"),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(pal.ink_muted)
                            .child("管理系统接管、选择器行为、全局快捷键与本地应用扫描来源"),
                    ),
            )
            .child(
                div()
                    .id("settings-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(720.))
                            .mx_auto()
                            .pb(px(28.))
                            .flex()
                            .flex_col()
                            .gap(px(20.))
                            .child(self.render_settings_integration_card(pal, cx))
                            .child(self.render_settings_picker_card(pal, cx))
                            .child(self.render_settings_discovery_card(pal, cx))
                            .child(self.render_settings_update_card(pal, cx)),
                    ),
            )
            .into_any_element()
    }

    fn render_settings_integration_card(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let view_for_trust = cx.entity().clone();
        div()
            .p(px(16.))
            .rounded(px(12.))
            .bg(pal.surface_bg)
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("系统接管与信任目录"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_sm().child("接管未关联文件的「打开方式」"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_muted)
                                    .child("仅对当前账户生效，关闭即可随时恢复系统默认"),
                            ),
                    )
                    .child(
                        Switch::new("sw-com-openwith")
                            .checked(self.com_openwith_installed)
                            .tooltip("开启后接管系统未关联文件打开方式，关闭即恢复默认")
                            .on_click(cx.listener(|this, checked, window, cx| {
                                match this.actions.toggle_com_openwith(*checked) {
                                    Ok(v) => {
                                        this.com_openwith_installed = v;
                                        this.com_openwith_error = None;
                                        this.notify_ok("打开方式接管状态已更新", window, cx);
                                        cx.notify();
                                    }
                                    Err((v, err_opt, msg)) => {
                                        this.com_openwith_installed = v;
                                        this.com_openwith_error = err_opt;
                                        this.notify_err(msg, window, cx);
                                        cx.notify();
                                    }
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_sm().child("右键菜单添加「使用 Pylaios 打开」"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_muted)
                                    .child("在资源管理器文件、文件夹及目录空白处右键菜单中快速呼出选择器"),
                            ),
                    )
                    .child(
                        Switch::new("sw-classic-menu")
                            .checked(self.classic_menu_installed)
                            .tooltip("在资源管理器右键菜单注册「使用 Pylaios 打开」")
                            .on_click(cx.listener(|this, checked, window, cx| {
                                match this.actions.toggle_classic_menu(*checked) {
                                    Ok(v) => {
                                        this.classic_menu_installed = v;
                                        this.notify_ok("右键菜单状态已更新", window, cx);
                                        cx.notify();
                                    }
                                    Err((v, msg)) => {
                                        this.classic_menu_installed = v;
                                        this.notify_err(msg, window, cx);
                                        cx.notify();
                                    }
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(pal.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().text_color(pal.ink_secondary).child(format!(
                        "已信任项目目录（.openwith.toml）：{} 个",
                        self.trusted_dirs.len()
                    )))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(
                                Button::new("btn-win-defaults")
                                    .xsmall()
                                    .ghost()
                                    .label("系统默认应用设置")
                                    .tooltip("打开 Windows 系统默认应用设置页")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Err(e) = this.actions.open_default_apps_settings() {
                                            this.notify_err(e, window, cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new("btn-trust-dir")
                                    .xsmall()
                                    .label("+ 信任项目目录")
                                    .tooltip("校验并信任该目录下的 .openwith.toml 项目路由配置")
                                    .on_click(move |_, window, cx| {
                                        let rx = cx.prompt_for_paths(PathPromptOptions {
                                            files: false,
                                            directories: true,
                                            multiple: false,
                                            prompt: Some("选择包含 .openwith.toml 的目录".into()),
                                        });
                                        let v = view_for_trust.clone();
                                        window
                                            .spawn(cx, async move |cx| {
                                                if let Ok(Ok(Some(paths))) = rx.await
                                                    && let Some(dir) = paths.into_iter().next()
                                                {
                                                    let s = dir.to_string_lossy().into_owned();
                                                    let _ = cx.update(|window, cx| {
                                                        v.update(cx, |this, cx| {
                                                            match this.actions.trust_directory(&s) {
                                                                Ok((dirs, msg)) => {
                                                                    this.trusted_dirs = dirs;
                                                                    this.notify_ok(msg, window, cx);
                                                                    cx.notify();
                                                                }
                                                                Err(e) => {
                                                                    this.notify_err(e, window, cx)
                                                                }
                                                            }
                                                        });
                                                    });
                                                }
                                            })
                                            .detach();
                                    }),
                            ),
                    ),
            )
            .when(!self.trusted_dirs.is_empty(), |el| {
                el.child(div().flex().flex_col().gap(px(4.)).children(
                    self.trusted_dirs.iter().enumerate().map(|(i, td)| {
                        let raw_dir = td.dir_path.to_string_lossy().into_owned();
                        let raw_rm = raw_dir.clone();
                        div()
                            .px(px(8.))
                            .py(px(6.))
                            .rounded(px(6.))
                            .bg(pal.page_bg)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_xs().truncate().child(raw_dir))
                            .child(
                                Button::new(("revoke-td", i))
                                    .xsmall()
                                    .danger()
                                    .label("撤销")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        match this.actions.revoke_trusted_dir(&raw_rm) {
                                            Ok((dirs, msg)) => {
                                                this.trusted_dirs = dirs;
                                                this.notify_ok(msg, window, cx);
                                                cx.notify();
                                            }
                                            Err(e) => this.notify_err(e, window, cx),
                                        }
                                    })),
                            )
                    }),
                ))
            })
            .into_any_element()
    }

    fn render_settings_picker_card(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let sys_dark = detect_system_dark_mode();
        div()
            .p(px(16.))
            .rounded(px(12.))
            .bg(pal.surface_bg)
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("外观与选择器偏好"),
            )
            // 颜色显示模式（白天模式 / 黑暗模式 / 跟随系统）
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
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("颜色显示模式"),
                                    )
                                    .child(div().text_xs().text_color(pal.ink_muted).child(
                                        "切换纯白/暗色外观，或自动跟随 Windows 11 系统主题",
                                    )),
                            )
                            .when(self.theme == ThemeMode::System, |el| {
                                el.child(
                                    div()
                                        .px(px(8.))
                                        .py(px(2.))
                                        .rounded(px(6.))
                                        .bg(pal.subtle_bg)
                                        .text_xs()
                                        .text_color(pal.ink_muted)
                                        .child(if sys_dark {
                                            "当前系统：深色"
                                        } else {
                                            "当前系统：浅色"
                                        }),
                                )
                            }),
                    )
                    .child(
                        div().w_full().flex().gap(px(10.)).children(
                            [
                                (
                                    ThemeMode::Light,
                                    "白天模式",
                                    "高明度纯白简约",
                                    LucideIcon::Sun,
                                ),
                                (
                                    ThemeMode::Dark,
                                    "黑暗模式",
                                    "低眩光纯黑护眼",
                                    LucideIcon::Moon,
                                ),
                                (
                                    ThemeMode::System,
                                    "跟随系统",
                                    "随系统自动切换",
                                    LucideIcon::Monitor,
                                ),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (mode, title, desc, icon))| {
                                let active = self.theme == mode;
                                let thumb = match mode {
                                    ThemeMode::Light => div()
                                        .h(px(44.))
                                        .w_full()
                                        .rounded(px(8.))
                                        .bg(rgb(0xFFFFFF))
                                        .border_1()
                                        .border_color(rgb(0xE4E4E7))
                                        .overflow_hidden()
                                        .flex()
                                        .child(
                                            div()
                                                .w(px(34.))
                                                .h_full()
                                                .bg(rgb(0xF5F5F5))
                                                .border_r_1()
                                                .border_color(rgb(0xE4E4E7))
                                                .p(px(6.))
                                                .flex()
                                                .flex_col()
                                                .gap(px(4.))
                                                .child(
                                                    div()
                                                        .h(px(4.))
                                                        .w_full()
                                                        .rounded(px(99.))
                                                        .bg(rgb(0xD4D4D8)),
                                                )
                                                .child(
                                                    div()
                                                        .h(px(3.))
                                                        .w(px(16.))
                                                        .rounded(px(99.))
                                                        .bg(rgb(0xE4E4E7)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .p(px(6.))
                                                .flex()
                                                .flex_col()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .h(px(4.))
                                                        .w(px(36.))
                                                        .rounded(px(99.))
                                                        .bg(rgb(0x27272A)),
                                                )
                                                .child(
                                                    div()
                                                        .h(px(3.))
                                                        .w_full()
                                                        .rounded(px(99.))
                                                        .bg(rgb(0xE4E4E7)),
                                                ),
                                        )
                                        .into_any_element(),
                                    ThemeMode::Dark => div()
                                        .h(px(44.))
                                        .w_full()
                                        .rounded(px(8.))
                                        .bg(rgb(0x141418))
                                        .border_1()
                                        .border_color(rgb(0x27272A))
                                        .overflow_hidden()
                                        .flex()
                                        .child(
                                            div()
                                                .w(px(34.))
                                                .h_full()
                                                .bg(rgb(0x0E0E11))
                                                .border_r_1()
                                                .border_color(rgb(0x27272A))
                                                .p(px(6.))
                                                .flex()
                                                .flex_col()
                                                .gap(px(4.))
                                                .child(
                                                    div()
                                                        .h(px(4.))
                                                        .w_full()
                                                        .rounded(px(99.))
                                                        .bg(rgb(0x3F3F46)),
                                                )
                                                .child(
                                                    div()
                                                        .h(px(3.))
                                                        .w(px(16.))
                                                        .rounded(px(99.))
                                                        .bg(rgb(0x27272A)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .p(px(6.))
                                                .flex()
                                                .flex_col()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .h(px(4.))
                                                        .w(px(36.))
                                                        .rounded(px(99.))
                                                        .bg(rgb(0xE4E4E7)),
                                                )
                                                .child(
                                                    div()
                                                        .h(px(3.))
                                                        .w_full()
                                                        .rounded(px(99.))
                                                        .bg(rgb(0x3F3F46)),
                                                ),
                                        )
                                        .into_any_element(),
                                    ThemeMode::System => div()
                                        .h(px(44.))
                                        .w_full()
                                        .rounded(px(8.))
                                        .border_1()
                                        .border_color(pal.border)
                                        .overflow_hidden()
                                        .flex()
                                        .child(
                                            div()
                                                .flex_1()
                                                .h_full()
                                                .bg(rgb(0xFFFFFF))
                                                .p(px(6.))
                                                .flex()
                                                .flex_col()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .h(px(4.))
                                                        .w(px(26.))
                                                        .rounded(px(99.))
                                                        .bg(rgb(0x27272A)),
                                                )
                                                .child(
                                                    div()
                                                        .h(px(3.))
                                                        .w_full()
                                                        .rounded(px(99.))
                                                        .bg(rgb(0xE4E4E7)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .h_full()
                                                .bg(rgb(0x141418))
                                                .p(px(6.))
                                                .flex()
                                                .flex_col()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .h(px(4.))
                                                        .w(px(26.))
                                                        .rounded(px(99.))
                                                        .bg(rgb(0xE4E4E7)),
                                                )
                                                .child(
                                                    div()
                                                        .h(px(3.))
                                                        .w_full()
                                                        .rounded(px(99.))
                                                        .bg(rgb(0x3F3F46)),
                                                ),
                                        )
                                        .into_any_element(),
                                };

                                div()
                                    .id(("theme-card", i))
                                    .flex_1()
                                    .p(px(10.))
                                    .rounded(px(11.))
                                    .cursor_pointer()
                                    .bg(if active { pal.subtle_bg } else { pal.page_bg })
                                    .border_1()
                                    .border_color(if active { pal.primary_bg } else { pal.border })
                                    .when(active, |el| el.shadow_xs())
                                    .hover(|s| {
                                        s.bg(pal.hover_bg)
                                            .border_color(if active {
                                                pal.primary_bg
                                            } else {
                                                pal.ink_muted
                                            })
                                            .shadow_sm()
                                    })
                                    .active(|s| s.opacity(0.82))
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Err(e) = this.actions.select_theme(mode) {
                                            this.notify_err(e, window, cx);
                                        } else {
                                            this.theme = mode;
                                            apply_pylaios_theme(mode, cx);
                                            this.notify_ok(format!("已切换为{title}"), window, cx);
                                            cx.notify();
                                        }
                                    }))
                                    .child(thumb)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.))
                                                    .child(lucide_icon(
                                                        icon,
                                                        13.5,
                                                        pal.ink_secondary,
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(pal.ink_primary)
                                                            .child(title),
                                                    ),
                                            )
                                            .when(active, |el| {
                                                el.child(
                                                    div()
                                                        .size(px(16.))
                                                        .rounded(px(99.))
                                                        .bg(pal.primary_bg)
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .child(lucide_icon(
                                                            LucideIcon::Check,
                                                            10.0,
                                                            pal.primary_fg,
                                                        )),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(pal.ink_muted)
                                            .child(desc),
                                    )
                            }),
                        ),
                    ),
            )
            // 选择器样式（卡片式直选，无需独立预览按钮）
            .child(
                div()
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(pal.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("选择器样式"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_muted)
                                    .child("直接点选偏好的弹窗布局，唤起选择器时自动生效"),
                            ),
                    )
                    .child(
                        div().w_full().flex().gap(px(10.)).children(
                            [
                                (
                                    PickerLayout::List,
                                    "列表样式",
                                    "完整路径与 Alt+数字直达",
                                    LucideIcon::List,
                                ),
                                (
                                    PickerLayout::Grid,
                                    "卡片样式",
                                    "大图标网格，支持方向键",
                                    LucideIcon::LayoutGrid,
                                ),
                                (
                                    PickerLayout::Pie,
                                    "轮盘样式",
                                    "扇区悬停即选，单击直开",
                                    LucideIcon::Compass,
                                ),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (lay, title, desc, icon))| {
                                let active = self.layout == lay;
                                let preview = match lay {
                                    PickerLayout::List => div()
                                        .h(px(62.))
                                        .w_full()
                                        .rounded(px(8.))
                                        .bg(pal.subtle_bg)
                                        .border_1()
                                        .border_color(pal.border_subtle)
                                        .p(px(7.))
                                        .flex()
                                        .flex_col()
                                        .justify_center()
                                        .gap(px(4.))
                                        .children((0..3).map(|row_i| {
                                            div()
                                                .w_full()
                                                .h(px(13.))
                                                .px(px(5.))
                                                .rounded(px(4.))
                                                .bg(pal.page_bg)
                                                .border_1()
                                                .border_color(if row_i == 0 {
                                                    pal.primary_bg
                                                } else {
                                                    pal.border
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(4.))
                                                        .child(
                                                            div().size(px(6.)).rounded(px(2.)).bg(
                                                                if row_i == 0 {
                                                                    pal.primary_bg
                                                                } else {
                                                                    pal.border
                                                                },
                                                            ),
                                                        )
                                                        .child(
                                                            div()
                                                                .h(px(3.))
                                                                .w(px(38.))
                                                                .rounded(px(99.))
                                                                .bg(if row_i == 0 {
                                                                    pal.ink_primary
                                                                } else {
                                                                    pal.border
                                                                }),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .h(px(4.))
                                                        .w(px(14.))
                                                        .rounded(px(2.))
                                                        .bg(pal.subtle_bg),
                                                )
                                        }))
                                        .into_any_element(),
                                    PickerLayout::Grid => div()
                                        .h(px(62.))
                                        .w_full()
                                        .rounded(px(8.))
                                        .bg(pal.subtle_bg)
                                        .border_1()
                                        .border_color(pal.border_subtle)
                                        .p(px(7.))
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(4.))
                                        .children((0..6).map(|cell_i| {
                                            div()
                                                .w(px(28.))
                                                .h(px(21.))
                                                .rounded(px(4.))
                                                .bg(if cell_i == 0 {
                                                    pal.primary_bg
                                                } else {
                                                    pal.page_bg
                                                })
                                                .border_1()
                                                .border_color(if cell_i == 0 {
                                                    pal.primary_bg
                                                } else {
                                                    pal.border
                                                })
                                                .flex()
                                                .flex_col()
                                                .items_center()
                                                .justify_center()
                                                .gap(px(2.))
                                                .child(div().size(px(6.)).rounded(px(2.)).bg(
                                                    if cell_i == 0 {
                                                        pal.primary_fg
                                                    } else {
                                                        pal.border
                                                    },
                                                ))
                                                .child(
                                                    div().h(px(2.)).w(px(14.)).rounded(px(99.)).bg(
                                                        if cell_i == 0 {
                                                            pal.primary_fg
                                                        } else {
                                                            pal.border
                                                        },
                                                    ),
                                                )
                                        }))
                                        .into_any_element(),
                                    PickerLayout::Pie => div()
                                        .h(px(62.))
                                        .w_full()
                                        .rounded(px(8.))
                                        .bg(pal.subtle_bg)
                                        .border_1()
                                        .border_color(pal.border_subtle)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            div()
                                                .size(px(46.))
                                                .rounded(px(23.))
                                                .bg(pal.page_bg)
                                                .border_1()
                                                .border_color(pal.border)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    div()
                                                        .size(px(18.))
                                                        .rounded(px(9.))
                                                        .bg(pal.primary_bg),
                                                ),
                                        )
                                        .into_any_element(),
                                };

                                div()
                                    .id(("layout-card", i))
                                    .flex_1()
                                    .p(px(10.))
                                    .rounded(px(11.))
                                    .cursor_pointer()
                                    .bg(if active { pal.subtle_bg } else { pal.page_bg })
                                    .border_1()
                                    .border_color(if active { pal.primary_bg } else { pal.border })
                                    .when(active, |el| el.shadow_xs())
                                    .hover(|s| {
                                        s.bg(pal.hover_bg)
                                            .border_color(if active {
                                                pal.primary_bg
                                            } else {
                                                pal.ink_muted
                                            })
                                            .shadow_sm()
                                    })
                                    .active(|s| s.opacity(0.82))
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Err(e) = this.actions.select_layout(lay) {
                                            this.notify_err(e, window, cx);
                                        } else {
                                            this.layout = lay;
                                            this.notify_ok(
                                                format!("默认选择器已切换为{title}"),
                                                window,
                                                cx,
                                            );
                                            cx.notify();
                                        }
                                    }))
                                    .child(preview)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.))
                                                    .child(lucide_icon(
                                                        icon,
                                                        13.5,
                                                        pal.ink_secondary,
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(pal.ink_primary)
                                                            .child(title),
                                                    ),
                                            )
                                            .when(active, |el| {
                                                el.child(
                                                    div()
                                                        .size(px(16.))
                                                        .rounded(px(99.))
                                                        .bg(pal.primary_bg)
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .child(lucide_icon(
                                                            LucideIcon::Check,
                                                            10.0,
                                                            pal.primary_fg,
                                                        )),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(pal.ink_muted)
                                            .child(desc),
                                    )
                            }),
                        ),
                    ),
            )
            // 弹窗位置
            .child(
                div()
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(pal.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().child("弹窗出现位置"))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(
                                Button::new("pos-center")
                                    .xsmall()
                                    .label("屏幕居中")
                                    .tooltip("每次唤起选择器时居中显示在当前屏幕")
                                    .when(self.window_pos == WindowPosition::ScreenCenter, |b| {
                                        b.primary()
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Err(e) = this
                                            .actions
                                            .select_window_pos(WindowPosition::ScreenCenter)
                                        {
                                            this.notify_err(e, window, cx);
                                        } else {
                                            this.window_pos = WindowPosition::ScreenCenter;
                                            this.notify_ok("选择器位置已设为屏幕居中", window, cx);
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                Button::new("pos-cursor")
                                    .xsmall()
                                    .label("跟随鼠标")
                                    .tooltip("每次唤起选择器时就近出现在鼠标指针附近")
                                    .when(self.window_pos == WindowPosition::CursorNear, |b| {
                                        b.primary()
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Err(e) = this
                                            .actions
                                            .select_window_pos(WindowPosition::CursorNear)
                                        {
                                            this.notify_err(e, window, cx);
                                        } else {
                                            this.window_pos = WindowPosition::CursorNear;
                                            this.notify_ok("选择器位置已设为跟随鼠标", window, cx);
                                            cx.notify();
                                        }
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        Checkbox::new("chk-preview")
                            .label("文件信息快捷预览")
                            .tooltip("在选择器顶部展示文件类型与体积等元数据")
                            .checked(self.quick_preview)
                            .on_click(cx.listener(|this, checked, window, cx| {
                                if let Err(e) = this.actions.toggle_quick_preview(*checked) {
                                    this.notify_err(e, window, cx);
                                } else {
                                    this.quick_preview = *checked;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Checkbox::new("chk-autostart")
                            .label("开机自动启动")
                            .checked(self.autostart)
                            .on_click(cx.listener(|this, checked, window, cx| {
                                match this.actions.toggle_autostart(*checked) {
                                    Ok(v) => {
                                        this.autostart = v;
                                        cx.notify();
                                    }
                                    Err((v, e)) => {
                                        this.autostart = v;
                                        this.notify_err(e, window, cx);
                                        cx.notify();
                                    }
                                }
                            })),
                    )
                    .child(
                        Checkbox::new("chk-incognito")
                            .label("无痕模式（不记历史）")
                            .tooltip("开启后不再记录文件打开历史与频率排序")
                            .checked(self.incognito)
                            .on_click(cx.listener(|this, checked, window, cx| {
                                if let Err(e) = this.actions.toggle_incognito(*checked) {
                                    this.notify_err(e, window, cx);
                                } else {
                                    this.incognito = *checked;
                                    cx.notify();
                                }
                            })),
                    ),
            )
            // 全局快捷键 / 场景 / 历史天数
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child("全局快捷键"),
                            )
                            .child(Input::new(&self.hotkey_input)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child("当前活跃场景"),
                            )
                            .child(Input::new(&self.profile_input)),
                    )
                    .child(
                        div()
                            .w(px(110.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child("历史保留天数"),
                            )
                            .child(Input::new(&self.history_days_input)),
                    ),
            )
            // 修饰键配置
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child("强制弹选择器修饰键"),
                            )
                            .child(Input::new(&self.mod_force_input)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child("管理员提权修饰键"),
                            )
                            .child(Input::new(&self.mod_elevate_input)),
                    ),
            )
            .child(
                div().flex().justify_end().child(
                    Button::new("btn-save-general")
                        .small()
                        .primary()
                        .label("保存快捷键与修饰键设置")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let hk = this.hotkey_input.read(cx).value().trim().to_string();
                            let prof = this.profile_input.read(cx).value().trim().to_string();
                            let days_raw =
                                this.history_days_input.read(cx).value().trim().to_string();
                            // 先完成全部校验再依次落盘，避免前半部分已保存、后半部分报错导致 UI 与配置不一致。
                            if let Err(msg) = pylaios_core::validate_hotkey(&hk) {
                                this.notify_err(msg, window, cx);
                                return;
                            }
                            if prof.is_empty() {
                                this.notify_err("当前活跃场景不能为空", window, cx);
                                return;
                            }
                            let days = match days_raw.parse::<u32>() {
                                Ok(v) if v <= 3650 => v,
                                _ => {
                                    this.notify_err("历史保留天数需为 0～3650 的整数", window, cx);
                                    return;
                                }
                            };
                            let mods = ModifierConfig {
                                force_picker: this
                                    .mod_force_input
                                    .read(cx)
                                    .value()
                                    .trim()
                                    .to_string(),
                                elevate_uac: this
                                    .mod_elevate_input
                                    .read(cx)
                                    .value()
                                    .trim()
                                    .to_string(),
                            };
                            let res = this.actions.save_shortcut_settings(
                                &hk,
                                &prof,
                                days,
                                mods.clone(),
                            );
                            match res {
                                Ok(()) => {
                                    this.hotkey = hk;
                                    this.active_profile = prof;
                                    this.history_keep_days = days;
                                    this.modifiers = mods;
                                    this.notify_ok("快捷键与修饰键设置已保存", window, cx);
                                    cx.notify();
                                }
                                Err(e) => this.notify_err(e, window, cx),
                            }
                        })),
                ),
            )
            .into_any_element()
    }

    fn render_settings_discovery_card(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let view_for_dirs = cx.entity().clone();
        div()
            .p(px(16.))
            .rounded(px(12.))
            .bg(pal.surface_bg)
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("应用扫描来源与绿色目录"),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(16.))
                    .child(
                        Checkbox::new("sc-start")
                            .label("开始菜单")
                            .checked(self.discovery.scan_start_menu)
                            .on_click(cx.listener(|this, c, _, cx| {
                                this.discovery.scan_start_menu = *c;
                                cx.notify();
                            })),
                    )
                    .child(
                        Checkbox::new("sc-reg")
                            .label("系统安装注册表")
                            .checked(self.discovery.scan_registry)
                            .on_click(cx.listener(|this, c, _, cx| {
                                this.discovery.scan_registry = *c;
                                cx.notify();
                            })),
                    )
                    .child(
                        Checkbox::new("sc-scoop")
                            .label("Scoop 应用")
                            .checked(self.discovery.scan_scoop)
                            .on_click(cx.listener(|this, c, _, cx| {
                                this.discovery.scan_scoop = *c;
                                cx.notify();
                            })),
                    )
                    .child(
                        Checkbox::new("sc-path")
                            .label("PATH 环境变量")
                            .checked(self.discovery.scan_path)
                            .on_click(cx.listener(|this, c, _, cx| {
                                this.discovery.scan_path = *c;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child("自定义绿色软件扫描目录"),
                            )
                            .child(
                                Button::new("add-custom-dir")
                                    .xsmall()
                                    .label("+ 添加目录")
                                    .on_click(move |_, window, cx| {
                                        let rx = cx.prompt_for_paths(PathPromptOptions {
                                            files: false,
                                            directories: true,
                                            multiple: false,
                                            prompt: Some("选择绿色软件目录".into()),
                                        });
                                        let v = view_for_dirs.clone();
                                        window
                                            .spawn(cx, async move |cx| {
                                                if let Ok(Ok(Some(paths))) = rx.await
                                                    && let Some(dir) = paths.into_iter().next()
                                                {
                                                    let _ = cx.update(|_, cx| {
                                                        v.update(cx, |this, cx| {
                                                            if !this
                                                                .discovery
                                                                .custom_dirs
                                                                .iter()
                                                                .any(|d| d.path == dir)
                                                            {
                                                                this.discovery.custom_dirs.push(
                                                                    CustomScanDir {
                                                                        path: dir,
                                                                        max_depth: 2,
                                                                    },
                                                                );
                                                                cx.notify();
                                                            }
                                                        });
                                                    });
                                                }
                                            })
                                            .detach();
                                    }),
                            ),
                    )
                    .children(self.discovery.custom_dirs.iter().enumerate().map(|(i, d)| {
                        div()
                            .px(px(8.))
                            .py(px(6.))
                            .rounded(px(6.))
                            .bg(pal.page_bg)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .truncate()
                                    .child(d.path.to_string_lossy().into_owned()),
                            )
                            .child(
                                Button::new(("rm-cdir", i))
                                    .xsmall()
                                    .danger()
                                    .label("移除")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if i < this.discovery.custom_dirs.len() {
                                            this.discovery.custom_dirs.remove(i);
                                            cx.notify();
                                        }
                                    })),
                            )
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_xs()
                            .text_color(pal.ink_secondary)
                            .child("扫描忽略模式（逗号分隔）"),
                    )
                    .child(Input::new(&self.ignore_patterns_input)),
            )
            .child(
                div().flex().justify_end().child(
                    Button::new("btn-save-disc")
                        .small()
                        .primary()
                        .label("保存扫描配置")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.discovery.ignore_patterns =
                                split_csv(&this.ignore_patterns_input.read(cx).value());
                            match this.actions.update_discovery(this.discovery.clone()) {
                                Ok(()) => {
                                    this.notify_ok("应用扫描配置已保存", window, cx);
                                    cx.notify();
                                }
                                Err(e) => this.notify_err(e, window, cx),
                            }
                        })),
                ),
            )
            .into_any_element()
    }

    fn render_settings_update_card(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let has_update = self
            .update_info
            .as_ref()
            .is_some_and(|info| info.has_update);
        let update_info_clone = self.update_info.clone();
        let checking = self.update_checking;
        let applying = self.update_applying;

        let notes_preview = self.update_info.as_ref().and_then(|info| {
            let trimmed = info.notes.trim();
            if !info.has_update || trimmed.is_empty() {
                return None;
            }
            let snippet: String = trimmed.lines().take(5).collect::<Vec<_>>().join("\n");
            Some(snippet)
        });

        let (status_badge_bg, status_badge_border, status_badge_fg, status_badge_text) =
            if applying {
                (
                    pal.subtle_bg,
                    pal.border,
                    pal.ink_primary,
                    "正在更新…".to_string(),
                )
            } else if checking {
                (
                    pal.subtle_bg,
                    pal.border_subtle,
                    pal.ink_secondary,
                    "检查中…".to_string(),
                )
            } else if let Some(info) = &self.update_info {
                if info.has_update {
                    (
                        pal.primary_bg,
                        pal.primary_bg,
                        pal.primary_fg,
                        format!("新版本 v{}", info.latest_version),
                    )
                } else {
                    (
                        pal.subtle_bg,
                        pal.border_subtle,
                        pal.ink_secondary,
                        "已是最新".to_string(),
                    )
                }
            } else if self
                .update_status_msg
                .as_ref()
                .is_some_and(|(ok, _)| !ok)
            {
                (
                    pal.error_bg,
                    pal.border_subtle,
                    pal.error_text,
                    "检查失败".to_string(),
                )
            } else {
                (
                    pal.subtle_bg,
                    pal.border_subtle,
                    pal.ink_muted,
                    "未检查".to_string(),
                )
            };

        let header_icon = if checking || applying {
            lucide_icon_spin(LucideIcon::RefreshCw, 16.0, pal.ink_primary)
        } else if has_update {
            lucide_icon(LucideIcon::Sparkles, 16.0, pal.primary_fg)
        } else {
            lucide_icon(LucideIcon::RefreshCw, 16.0, pal.ink_secondary)
        };

        div()
            .p(px(18.))
            .rounded(px(12.))
            .bg(pal.surface_bg)
            .border_1()
            .border_color(if has_update {
                pal.ink_muted
            } else {
                pal.border
            })
            .flex()
            .flex_col()
            .gap(px(14.))
            // 顶部版本与状态栏
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .size(px(36.))
                                    .rounded(px(10.))
                                    .bg(if has_update {
                                        pal.primary_bg
                                    } else {
                                        pal.subtle_bg
                                    })
                                    .border_1()
                                    .border_color(if has_update {
                                        pal.primary_bg
                                    } else {
                                        pal.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(header_icon),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(pal.ink_primary)
                                                    .child("软件更新"),
                                            )
                                            .child(
                                                div()
                                                    .px(px(7.))
                                                    .py(px(1.5))
                                                    .rounded(px(6.))
                                                    .bg(status_badge_bg)
                                                    .border_1()
                                                    .border_color(status_badge_border)
                                                    .text_size(px(11.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(status_badge_fg)
                                                    .child(status_badge_text),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(pal.ink_muted)
                                            .child(format!("当前版本 v{}", self.current_version)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                Button::new("btn-check-updates")
                                    .small()
                                    .disabled(checking || applying)
                                    .label(if checking {
                                        "正在检查…"
                                    } else {
                                        "检查更新"
                                    })
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        if this.update_checking || this.update_applying {
                                            return;
                                        }
                                        this.update_checking = true;
                                        this.update_status_msg = None;
                                        let rx = this.actions.check_for_updates(false);
                                        Self::spawn_bg_receiver(rx, cx);
                                        cx.notify();
                                    })),
                            )
                            .when_some(
                                update_info_clone.filter(|_| has_update),
                                |el, info| {
                                    el.child(
                                        Button::new("btn-apply-update")
                                            .small()
                                            .primary()
                                            .disabled(applying || checking)
                                            .label(if applying {
                                                "正在更新…".to_string()
                                            } else {
                                                format!("立即更新 v{}", info.latest_version)
                                            })
                                            .on_click(cx.listener(move |this, _, _window, cx| {
                                                if this.update_applying {
                                                    return;
                                                }
                                                this.update_applying = true;
                                                this.update_status_msg = Some((
                                                    true,
                                                    format!(
                                                        "正在下载 v{} 并校验安装包完整性…",
                                                        info.latest_version
                                                    ),
                                                ));
                                                let rx = this.actions.apply_update(info.clone());
                                                Self::spawn_bg_receiver(rx, cx);
                                                cx.notify();
                                            })),
                                    )
                                },
                            ),
                    ),
            )
            // 状态提示条
            .when_some(self.update_status_msg.clone(), |el, (ok, msg)| {
                el.child(
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .bg(if ok { pal.subtle_bg } else { pal.error_bg })
                        .border_1()
                        .border_color(pal.border_subtle)
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(lucide_icon(
                            if ok {
                                LucideIcon::Check
                            } else {
                                LucideIcon::CircleX
                            },
                            13.0,
                            if ok {
                                pal.ink_secondary
                            } else {
                                pal.error_text
                            },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(if ok {
                                    pal.ink_secondary
                                } else {
                                    pal.error_text
                                })
                                .child(msg),
                        ),
                )
            })
            // 新版本更新日志预览
            .when_some(notes_preview, |el, notes| {
                el.child(
                    div()
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(9.))
                        .bg(pal.subtle_bg)
                        .border_1()
                        .border_color(pal.border_subtle)
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pal.ink_primary)
                                .child("更新内容"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(pal.ink_secondary)
                                .child(notes),
                        ),
                )
            })
            // 分隔线
            .child(div().h(px(1.)).w_full().bg(pal.border_subtle))
            // 开关 1：自动检查更新
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.ink_primary)
                                    .child("自动检查更新"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_muted)
                                    .child("启动时在后台检查新版本，发现更新时弹窗提醒"),
                            ),
                    )
                    .child(
                        Switch::new("sw-auto-check-updates")
                            .checked(self.auto_check_updates)
                            .on_click(cx.listener(|this, checked, window, cx| {
                                match this.actions.toggle_auto_check_updates(*checked) {
                                    Ok(()) => {
                                        this.auto_check_updates = *checked;
                                        this.notify_ok(
                                            if *checked {
                                                "已开启自动检查更新"
                                            } else {
                                                "已关闭自动检查更新"
                                            },
                                            window,
                                            cx,
                                        );
                                        cx.notify();
                                    }
                                    Err(err) => this.notify_err(err, window, cx),
                                }
                            })),
                    ),
            )
            // 开关 2：自动更新（默认关闭）
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.ink_primary)
                                    .child("自动更新"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_muted)
                                    .child("发现新版本后自动下载、校验完整性并安装更新"),
                            ),
                    )
                    .child(
                        Switch::new("sw-auto-update")
                            .checked(self.auto_update)
                            .on_click(cx.listener(|this, checked, window, cx| {
                                match this.actions.toggle_auto_update(*checked) {
                                    Ok(()) => {
                                        this.auto_update = *checked;
                                        this.notify_ok(
                                            if *checked {
                                                "已开启自动更新"
                                            } else {
                                                "已关闭自动更新"
                                            },
                                            window,
                                            cx,
                                        );
                                        cx.notify();
                                    }
                                    Err(err) => this.notify_err(err, window, cx),
                                }
                            })),
                    ),
            )
            .into_any_element()
    }

    /// 发现新版本时的居中弹窗提示（自动更新关闭时展示）。
    pub(super) fn render_update_prompt_modal(
        &self,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.update_prompt_open {
            return None;
        }
        let info = self.update_info.as_ref().filter(|i| i.has_update)?.clone();
        let applying = self.update_applying;
        let notes_text = {
            let trimmed = info.notes.trim();
            if trimmed.is_empty() {
                "包含最新功能改进与问题修复，建议升级到最新版本。".to_string()
            } else {
                trimmed.lines().take(8).collect::<Vec<_>>().join("\n")
            }
        };

        Some(
            div()
                .id("update-prompt-backdrop")
                .absolute()
                .inset_0()
                .bg(rgba(0x00000058))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                    if !this.update_applying {
                        this.update_prompt_open = false;
                        cx.notify();
                    }
                }))
                .child(
                    div()
                        .id("update-prompt-card")
                        .w(px(440.))
                        .p(px(22.))
                        .rounded(px(14.))
                        .bg(pal.surface_bg)
                        .border_1()
                        .border_color(pal.border)
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .justify_between()
                                .gap(px(12.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(12.))
                                        .child(
                                            div()
                                                .size(px(38.))
                                                .rounded(px(10.))
                                                .bg(pal.primary_bg)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .flex_shrink_0()
                                                .child(if applying {
                                                    lucide_icon_spin(
                                                        LucideIcon::RefreshCw,
                                                        17.0,
                                                        pal.primary_fg,
                                                    )
                                                } else {
                                                    lucide_icon(
                                                        LucideIcon::Sparkles,
                                                        17.0,
                                                        pal.primary_fg,
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(3.))
                                                .child(
                                                    div()
                                                        .text_base()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(pal.ink_primary)
                                                        .child("发现新版本"),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(pal.ink_muted)
                                                        .child(format!(
                                                            "v{}  →  v{}",
                                                            info.current_version,
                                                            info.latest_version
                                                        )),
                                                ),
                                        ),
                                )
                                .when(!applying, |el| {
                                    el.child(
                                        div()
                                            .id("update-prompt-close")
                                            .size(px(28.))
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(pal.hover_bg))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.update_prompt_open = false;
                                                cx.notify();
                                            }))
                                            .child(lucide_icon(
                                                LucideIcon::X,
                                                14.0,
                                                pal.ink_secondary,
                                            )),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .p(px(12.))
                                .rounded(px(10.))
                                .bg(pal.subtle_bg)
                                .border_1()
                                .border_color(pal.border_subtle)
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(pal.ink_primary)
                                        .child("更新内容"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(pal.ink_secondary)
                                        .child(notes_text),
                                ),
                        )
                        .when_some(self.update_status_msg.clone(), |el, (ok, msg)| {
                            el.child(
                                div()
                                    .px(px(10.))
                                    .py(px(7.))
                                    .rounded(px(8.))
                                    .bg(if ok { pal.subtle_bg } else { pal.error_bg })
                                    .border_1()
                                    .border_color(pal.border_subtle)
                                    .text_xs()
                                    .text_color(if ok {
                                        pal.ink_secondary
                                    } else {
                                        pal.error_text
                                    })
                                    .child(msg),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    Button::new("btn-modal-update-later")
                                        .small()
                                        .disabled(applying)
                                        .label("稍后提醒")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.update_prompt_open = false;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("btn-modal-update-now")
                                        .small()
                                        .primary()
                                        .disabled(applying)
                                        .label(if applying {
                                            "正在下载并更新…".to_string()
                                        } else {
                                            format!("立即更新到 v{}", info.latest_version)
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.update_applying {
                                                return;
                                            }
                                            this.update_applying = true;
                                            this.update_status_msg = Some((
                                                true,
                                                format!(
                                                    "正在下载 v{} 并校验安装包完整性…",
                                                    info.latest_version
                                                ),
                                            ));
                                            let rx = this.actions.apply_update(info.clone());
                                            Self::spawn_bg_receiver(rx, cx);
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}
