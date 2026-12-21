use super::*;
use crate::theme::lucide_icon;
use gpui_kit::assets::IconName as LucideIcon;

impl<A: ConsoleActions> ConsoleView<A> {
    pub(super) fn render_apps_page(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let q = self.app_search.trim();
        let enabled_cnt = self.apps.iter().filter(|a| !a.hidden).count();
        let manual_cnt = self
            .apps
            .iter()
            .filter(|a| !a.hidden && a.source == AppSourceKind::Manual)
            .count();
        let profiles_cnt = self
            .apps
            .iter()
            .filter(|a| !a.hidden && self.profiles.values().any(|p| p.app_id == a.id))
            .count();
        let hidden_cnt = self.apps.iter().filter(|a| a.hidden).count();

        let pool: Vec<AppEntry> = self
            .apps
            .iter()
            .filter(|a| match self.app_filter {
                AppFilter::All => !a.hidden,
                AppFilter::Manual => a.source == AppSourceKind::Manual && !a.hidden,
                AppFilter::WithProfiles => {
                    !a.hidden && self.profiles.values().any(|p| p.app_id == a.id)
                }
                AppFilter::Hidden => a.hidden,
            })
            .cloned()
            .collect();

        let visible: Vec<AppEntry> = if q.is_empty() {
            pool
        } else {
            fuzzy_search_apps(&pool, q)
                .into_iter()
                .map(|m| m.app.clone())
                .collect()
        };

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(32.))
            .py(px(26.))
            .flex()
            .flex_col()
            .gap(px(20.))
            // 顶部标题与主操作按钮（对齐 React 原型）
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(22.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.ink_primary)
                                    .child("应用库"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(pal.ink_muted)
                                    .child(format!(
                                        "共索引 {} 个本地应用 · 点击任意应用可编辑参数与多启动方案",
                                        self.apps.len()
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .id("btn-rescan")
                                    .px(px(13.))
                                    .py(px(7.))
                                    .rounded(px(10.))
                                    .bg(pal.surface_bg)
                                    .border_1()
                                    .border_color(pal.border)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(pal.hover_bg))
                                    .tooltip(|window, cx| {
                                        pylaios_tooltip(
                                            "重新扫描开始菜单、注册表、Scoop 与自定义目录",
                                            window,
                                            cx,
                                        )
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if this.scanning {
                                            return;
                                        }
                                        match this.actions.trigger_rescan() {
                                            Ok(rx) => {
                                                this.scanning = true;
                                                Self::spawn_bg_receiver(rx, cx);
                                                this.notify_ok("已启动全机应用扫描", window, cx);
                                                cx.notify();
                                            }
                                            Err(err) => this.notify_err(err, window, cx),
                                        }
                                    }))
                                    .child(lucide_icon(LucideIcon::RefreshCw, 13.5, pal.ink_muted))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.ink_secondary)
                                            .child(if self.scanning { "扫描中…" } else { "重新扫描" }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-add-app")
                                    .px(px(14.))
                                    .py(px(7.))
                                    .rounded(px(10.))
                                    .bg(pal.primary_bg)
                                    .shadow_xs()
                                    .cursor_pointer()
                                    .tooltip(|window, cx| {
                                        pylaios_tooltip("手动登记本地可执行文件或脚本", window, cx)
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_add_app_sheet(window, cx);
                                    }))
                                    .child(lucide_icon(LucideIcon::Plus, 14.5, pal.primary_fg))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.primary_fg)
                                            .child("添加应用"),
                                    ),
                            ),
                    ),
            )
            // 搜索框 + 带计数分段筛选 + 列表/网格切换（对齐 React 原型）
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .max_w(px(380.))
                            .child(
                                Input::new(&self.app_search_input)
                                    .prefix(IconName::Search)
                                    .cleanable(true),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .p(px(3.))
                                    .rounded(px(10.))
                                    .bg(pal.subtle_bg)
                                    .border_1()
                                    .border_color(pal.border_subtle)
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .children(
                                        [
                                            (AppFilter::All, "已启用", enabled_cnt),
                                            (AppFilter::Manual, "手动添加", manual_cnt),
                                            (AppFilter::WithProfiles, "多方案", profiles_cnt),
                                            (AppFilter::Hidden, "已隐藏", hidden_cnt),
                                        ]
                                        .into_iter()
                                        .enumerate()
                                        .map(|(i, (f, label, cnt))| {
                                            let active = self.app_filter == f;
                                            div()
                                                .id(("afilt", i))
                                                .px(px(10.))
                                                .py(px(5.))
                                                .rounded(px(7.))
                                                .cursor_pointer()
                                                .bg(if active {
                                                    pal.surface_bg
                                                } else {
                                                    transparent_black()
                                                })
                                                .when(active, |el| el.shadow_xs())
                                                .flex()
                                                .items_center()
                                                .gap(px(5.))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.app_filter = f;
                                                    cx.notify();
                                                }))
                                                .child(
                                                    div()
                                                        .text_size(px(12.))
                                                        .font_weight(if active {
                                                            FontWeight::MEDIUM
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(if active {
                                                            pal.ink_primary
                                                        } else {
                                                            pal.ink_muted
                                                        })
                                                        .child(label),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(if active {
                                                            pal.ink_secondary
                                                        } else {
                                                            pal.ink_muted
                                                        })
                                                        .child(cnt.to_string()),
                                                )
                                        }),
                                    ),
                            )
                            // 列表 / 网格视图切换
                            .child(
                                div()
                                    .p(px(3.))
                                    .rounded(px(10.))
                                    .bg(pal.subtle_bg)
                                    .border_1()
                                    .border_color(pal.border_subtle)
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .id("app-view-list")
                                            .p(px(6.))
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(if self.app_view_mode == AppViewMode::List {
                                                pal.surface_bg
                                            } else {
                                                transparent_black()
                                            })
                                            .when(self.app_view_mode == AppViewMode::List, |el| {
                                                el.shadow_xs()
                                            })
                                            .tooltip(|window, cx| {
                                                pylaios_tooltip("列表视图", window, cx)
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.app_view_mode = AppViewMode::List;
                                                cx.notify();
                                            }))
                                            .child(lucide_icon(
                                                LucideIcon::List,
                                                14.0,
                                                if self.app_view_mode == AppViewMode::List {
                                                    pal.ink_primary
                                                } else {
                                                    pal.ink_muted
                                                },
                                            )),
                                    )
                                    .child(
                                        div()
                                            .id("app-view-grid")
                                            .p(px(6.))
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(if self.app_view_mode == AppViewMode::Grid {
                                                pal.surface_bg
                                            } else {
                                                transparent_black()
                                            })
                                            .when(self.app_view_mode == AppViewMode::Grid, |el| {
                                                el.shadow_xs()
                                            })
                                            .tooltip(|window, cx| {
                                                pylaios_tooltip("网格视图", window, cx)
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.app_view_mode = AppViewMode::Grid;
                                                cx.notify();
                                            }))
                                            .child(lucide_icon(
                                                LucideIcon::LayoutGrid,
                                                14.0,
                                                if self.app_view_mode == AppViewMode::Grid {
                                                    pal.ink_primary
                                                } else {
                                                    pal.ink_muted
                                                },
                                            )),
                                    ),
                            ),
                    ),
            )
            // 应用列表 / 卡片网格区
            .child(if visible.is_empty() {
                div()
                    .flex_1()
                    .rounded(px(14.))
                    .border_1()
                    .border_color(pal.border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.5))
                    .text_color(pal.ink_muted)
                    .child("当前筛选下暂无应用")
                    .into_any_element()
            } else if self.app_view_mode == AppViewMode::List {
                div()
                    .id("apps-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .border_t_1()
                            .border_color(pal.border_subtle)
                            .flex()
                            .flex_col()
                            .children(visible.into_iter().enumerate().map(|(i, app)| {
                                let prof_cnt = self
                                    .profiles
                                    .values()
                                    .filter(|p| p.app_id == app.id)
                                    .count();
                                let id_row = app.id.clone();
                                let id_launch = app.id.clone();
                                let id_hide = app.id.clone();
                                let id_edit = app.id.clone();
                                let is_hidden = app.hidden;

                                div()
                                    .id(("app-row", i))
                                    .px(px(10.))
                                    .py(px(11.))
                                    .rounded(px(11.))
                                    .border_b_1()
                                    .border_color(pal.border_subtle)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(pal.subtle_bg))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(14.))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_edit_app_sheet(&id_row, window, cx);
                                    }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(13.))
                                            .child(self.render_app_icon_box(
                                                &app.id, &app.name, 38.0, pal,
                                            ))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(7.))
                                                            .child(
                                                                div()
                                                                    .text_size(px(14.))
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(pal.ink_primary)
                                                                    .truncate()
                                                                    .child(app.name.clone()),
                                                            )
                                                            .when(
                                                                app.source == AppSourceKind::Manual,
                                                                |el| {
                                                                    el.child(
                                                                        div()
                                                                            .px(px(6.))
                                                                            .py(px(1.))
                                                                            .rounded(px(5.))
                                                                            .bg(pal.subtle_bg)
                                                                            .text_size(px(10.5))
                                                                            .font_weight(
                                                                                FontWeight::MEDIUM,
                                                                            )
                                                                            .text_color(
                                                                                pal.ink_secondary,
                                                                            )
                                                                            .child("手动"),
                                                                    )
                                                                },
                                                            )
                                                            .when(prof_cnt > 0, |el| {
                                                                el.child(
                                                                    div()
                                                                        .px(px(6.))
                                                                        .py(px(1.))
                                                                        .rounded(px(5.))
                                                                        .bg(pal.success_bg)
                                                                        .text_size(px(10.5))
                                                                        .font_weight(
                                                                            FontWeight::MEDIUM,
                                                                        )
                                                                        .text_color(
                                                                            pal.success_text,
                                                                        )
                                                                        .child(format!(
                                                                            "{prof_cnt} 个启动方案"
                                                                        )),
                                                                )
                                                            }),
                                                    )
                                                    .child({
                                                        let full_path = app
                                                            .exec_path
                                                            .to_string_lossy()
                                                            .into_owned();
                                                        let tip_path = full_path.clone();
                                                        div()
                                                            .id(("app-path", i))
                                                            .text_size(px(12.))
                                                            .text_color(pal.ink_muted)
                                                            .truncate()
                                                            .tooltip(move |window, cx| {
                                                                pylaios_tooltip(
                                                                    tip_path.clone(),
                                                                    window,
                                                                    cx,
                                                                )
                                                            })
                                                            .child(full_path)
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .id(("app-run", i))
                                                    .px(px(9.))
                                                    .py(px(5.))
                                                    .rounded(px(8.))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(pal.hover_bg))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.))
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            if let Err(e) = this
                                                                .actions
                                                                .launch_app_directly(&id_launch, None)
                                                            {
                                                                this.notify_err(e, window, cx);
                                                            }
                                                        },
                                                    ))
                                                    .child(lucide_icon(
                                                        LucideIcon::Play,
                                                        11.5,
                                                        pal.ink_secondary,
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_size(px(12.))
                                                            .text_color(pal.ink_secondary)
                                                            .child("启动"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id(("app-hide", i))
                                                    .px(px(9.))
                                                    .py(px(5.))
                                                    .rounded(px(8.))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(pal.hover_bg))
                                                    .tooltip(move |window, cx| {
                                                        pylaios_tooltip(
                                                            if is_hidden {
                                                                "恢复在选择器中显示"
                                                            } else {
                                                                "在选择器中隐藏此应用"
                                                            },
                                                            window,
                                                            cx,
                                                        )
                                                    })
                                                    .text_size(px(12.))
                                                    .text_color(pal.ink_muted)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            let next = !is_hidden;
                                                            if let Err(e) =
                                                                this.actions.set_app_hidden(&id_hide, next)
                                                            {
                                                                this.notify_err(e, window, cx);
                                                            } else {
                                                                if let Some(a) = this
                                                                    .apps
                                                                    .iter_mut()
                                                                    .find(|x| x.id == id_hide)
                                                                {
                                                                    a.hidden = next;
                                                                }
                                                                cx.notify();
                                                            }
                                                        },
                                                    ))
                                                    .child(if is_hidden { "恢复" } else { "隐藏" }),
                                            )
                                            .child(
                                                div()
                                                    .id(("app-edit", i))
                                                    .px(px(10.))
                                                    .py(px(5.))
                                                    .rounded(px(8.))
                                                    .bg(pal.surface_bg)
                                                    .border_1()
                                                    .border_color(pal.border)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(pal.hover_bg))
                                                    .text_size(px(12.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(pal.ink_secondary)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.open_edit_app_sheet(
                                                                &id_edit, window, cx,
                                                            );
                                                        },
                                                    ))
                                                    .child("编辑"),
                                            ),
                                    )
                            })),
                    )
                    .into_any_element()
            } else {
                // 网格视图（对齐 React 原型 rounded-2xl border p-4 卡片）
                div()
                    .id("apps-grid-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .w_full()
                            .pb(px(16.))
                            .flex()
                            .flex_wrap()
                            .gap(px(12.))
                            .children(visible.into_iter().enumerate().map(|(i, app)| {
                                let prof_cnt = self
                                    .profiles
                                    .values()
                                    .filter(|p| p.app_id == app.id)
                                    .count();
                                let id_card = app.id.clone();
                                let id_launch = app.id.clone();
                                let id_edit = app.id.clone();

                                div()
                                    .id(("app-card", i))
                                    .w(px(248.))
                                    .p(px(14.))
                                    .rounded(px(14.))
                                    .bg(pal.surface_bg)
                                    .border_1()
                                    .border_color(pal.border)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(pal.hover_bg))
                                    .flex()
                                    .flex_col()
                                    .gap(px(12.))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_edit_app_sheet(&id_card, window, cx);
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_start()
                                            .justify_between()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(10.))
                                                    .child(self.render_app_icon_box(
                                                        &app.id, &app.name, 40.0, pal,
                                                    ))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .text_size(px(13.5))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(pal.ink_primary)
                                                            .truncate()
                                                            .child(app.name.clone()),
                                                    ),
                                            )
                                            .when(prof_cnt > 0, |el| {
                                                el.child(
                                                    div()
                                                        .px(px(7.))
                                                        .py(px(1.))
                                                        .rounded(px(99.))
                                                        .bg(pal.success_bg)
                                                        .text_size(px(10.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(pal.success_text)
                                                        .child(format!("{prof_cnt} 方案")),
                                                )
                                            }),
                                    )
                                    .child({
                                        let full_path =
                                            app.exec_path.to_string_lossy().into_owned();
                                        let tip_path = full_path.clone();
                                        div()
                                            .id(("app-card-path", i))
                                            .text_size(px(11.5))
                                            .text_color(pal.ink_muted)
                                            .truncate()
                                            .tooltip(move |window, cx| {
                                                pylaios_tooltip(tip_path.clone(), window, cx)
                                            })
                                            .child(full_path)
                                    })
                                    .child(
                                        div()
                                            .pt(px(8.))
                                            .border_t_1()
                                            .border_color(pal.border_subtle)
                                            .flex()
                                            .items_center()
                                            .justify_end()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .id(("app-card-run", i))
                                                    .p(px(5.))
                                                    .rounded(px(7.))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(pal.subtle_bg))
                                                    .tooltip(|window, cx| {
                                                        pylaios_tooltip("直接启动该应用", window, cx)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            if let Err(e) = this
                                                                .actions
                                                                .launch_app_directly(&id_launch, None)
                                                            {
                                                                this.notify_err(e, window, cx);
                                                            }
                                                        },
                                                    ))
                                                    .child(lucide_icon(
                                                        LucideIcon::Play,
                                                        13.0,
                                                        pal.ink_muted,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id(("app-card-edit", i))
                                                    .p(px(5.))
                                                    .rounded(px(7.))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(pal.subtle_bg))
                                                    .tooltip(|window, cx| {
                                                        pylaios_tooltip(
                                                            "编辑路径、参数与启动方案",
                                                            window,
                                                            cx,
                                                        )
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.open_edit_app_sheet(
                                                                &id_edit, window, cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(lucide_icon(
                                                        LucideIcon::Pencil,
                                                        13.0,
                                                        pal.ink_muted,
                                                    )),
                                            ),
                                    )
                            })),
                    )
                    .into_any_element()
            })
            .into_any_element()
    }
}
