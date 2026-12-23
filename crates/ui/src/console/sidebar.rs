use super::*;
use crate::theme::lucide_icon;
use gpui_kit::assets::IconName as LucideIcon;

impl<A: ConsoleActions> ConsoleView<A> {
    pub(super) fn render_sidebar(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let active_rules_cnt = self.rules.iter().filter(|r| r.enabled).count()
            + self.url_rules.iter().filter(|r| r.enabled).count();
        let enabled_apps_cnt = self.apps.iter().filter(|a| !a.hidden).count();
        let hist_cnt = self.history.len();

        let nav_items = [
            (
                ConsoleTab::Apps,
                "应用库",
                LucideIcon::AppWindow,
                Some(enabled_apps_cnt),
            ),
            (
                ConsoleTab::Rules,
                "路由规则",
                LucideIcon::GitBranch,
                Some(active_rules_cnt),
            ),
            (
                ConsoleTab::History,
                "打开记录",
                LucideIcon::Clock,
                Some(hist_cnt),
            ),
            (
                ConsoleTab::Settings,
                "集成与设置",
                LucideIcon::Settings,
                None,
            ),
        ];
        let active_nav_idx = nav_items
            .iter()
            .position(|(tab, _, _, _)| *tab == self.active_tab)
            .unwrap_or(0);
        let target_indicator_y = active_nav_idx as f32 * 42.0;

        div()
            .w(px(232.))
            .min_w(px(232.))
            .max_w(px(232.))
            .flex_shrink_0()
            .h_full()
            .bg(pal.sidebar_bg)
            .border_r_1()
            .border_color(pal.border)
            .px(px(14.))
            .py(px(18.))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(22.))
                    // 极简品牌头（对齐 React 原型 w-8 h-8 rounded-[10px]）
                    .child(
                        div()
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .size(px(32.))
                                    .rounded(px(10.))
                                    .bg(pal.primary_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(lucide_icon(LucideIcon::Wand, 16.0, pal.primary_fg)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(pal.ink_primary)
                                            .child("Pylaios"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(pal.ink_muted)
                                            .child("v0.2 · 极简工作台"),
                                    ),
                            ),
                    )
                    // 4 个核心导航项（弹簧物理滑动选中背景卡片 + 左侧指示条）
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .h(px(38.))
                                    .rounded(px(10.))
                                    .bg(pal.surface_bg)
                                    .border_1()
                                    .border_color(pal.border)
                                    .shadow_xs()
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px(0.))
                                            .top(px(9.))
                                            .bottom(px(9.))
                                            .w(px(3.))
                                            .rounded_full()
                                            .bg(pal.primary_bg),
                                    )
                                    .with_spring(
                                        "sidebar-active-spring",
                                        SpringAnimation::new(SpringConfig::new(260.0, 22.0, 1.0))
                                            .to(target_indicator_y),
                                        |el, y| el.top(px(y)),
                                    ),
                            )
                            .children(nav_items.into_iter().enumerate().map(
                                |(i, (tab, label, icon, cnt))| {
                                    let active = self.active_tab == tab;
                                    div()
                                        .id(("nav-tab", i))
                                        .relative()
                                        .w_full()
                                        .h(px(38.))
                                        .px(px(12.))
                                        .rounded(px(10.))
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(if active {
                                                transparent_black()
                                            } else {
                                                pal.hover_bg
                                            })
                                        })
                                        .active(|s| s.opacity(0.8))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let changed = this.active_tab != tab;
                                            let had_sub = this.has_active_subpage();
                                            this.active_tab = tab;
                                            if had_sub {
                                                this.close_active_drawer(cx);
                                            }
                                            if changed {
                                                this.trigger_page_anim();
                                                cx.notify();
                                            }
                                        }))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(10.))
                                                .child(lucide_icon(
                                                    icon,
                                                    15.5,
                                                    if active {
                                                        pal.ink_primary
                                                    } else {
                                                        pal.ink_muted
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .text_size(px(13.5))
                                                        .font_weight(if active {
                                                            FontWeight::MEDIUM
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(if active {
                                                            pal.ink_primary
                                                        } else {
                                                            pal.ink_secondary
                                                        })
                                                        .child(label),
                                                ),
                                        )
                                        .when_some(cnt, |el, c| {
                                            el.child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(if active {
                                                        FontWeight::MEDIUM
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .text_color(if active {
                                                        pal.ink_secondary
                                                    } else {
                                                        pal.ink_muted
                                                    })
                                                    .child(c.to_string()),
                                            )
                                        })
                                },
                            )),
                    ),
            )
            // 底部轻量状态与选择器唤起（对齐 React 原型）
            .child(
                div()
                    .pt(px(14.))
                    .border_t_1()
                    .border_color(pal.border)
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .id("sidebar-status-btn")
                            .w_full()
                            .px(px(8.))
                            .py(px(5.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.hover_bg))
                            .active(|s| s.bg(pal.subtle_bg).opacity(0.85))
                            .tooltip(|window, cx| {
                                pylaios_tooltip(
                                    "前往设置查看并管理系统打开方式接管状态",
                                    window,
                                    cx,
                                )
                            })
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let changed = this.active_tab != ConsoleTab::Settings;
                                let had_sub = this.has_active_subpage();
                                this.active_tab = ConsoleTab::Settings;
                                if had_sub {
                                    this.close_active_drawer(cx);
                                }
                                if changed {
                                    this.trigger_page_anim();
                                    cx.notify();
                                }
                            }))
                            .child(div().size(px(8.)).rounded(px(99.)).bg(
                                if self.com_openwith_installed {
                                    pal.success_dot
                                } else {
                                    rgb(0xF59E0B).into()
                                },
                            ))
                            .child(div().text_size(px(12.)).text_color(pal.ink_muted).child(
                                if self.com_openwith_installed {
                                    "打开方式已接管"
                                } else {
                                    "尚未接管系统"
                                },
                            )),
                    )
                    .child(
                        div()
                            .id("sidebar-open-picker")
                            .w_full()
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(10.))
                            .bg(pal.surface_bg)
                            .border_1()
                            .border_color(pal.border)
                            .shadow_xs()
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.hover_bg).border_color(pal.ink_muted))
                            .active(|s| s.bg(pal.subtle_bg).opacity(0.85))
                            .tooltip({
                                let hotkey = self.hotkey.clone();
                                move |window, cx| {
                                    pylaios_tooltip(
                                        format!("立即唤起选择器（快捷键：{hotkey}）"),
                                        window,
                                        cx,
                                    )
                                }
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Err(err) = this.actions.open_picker_now() {
                                    this.notify_err(err, window, cx);
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(lucide_icon(LucideIcon::Compass, 14.0, pal.ink_muted))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.ink_primary)
                                            .child("唤起选择器"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(pal.ink_muted)
                                    .child(self.hotkey.clone()),
                            ),
                    ),
            )
            .into_any_element()
    }
}
