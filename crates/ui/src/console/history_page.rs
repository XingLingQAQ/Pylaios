use super::*;

impl<A: ConsoleActions> ConsoleView<A> {
    pub(super) fn render_history_page(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let q = self.history_search.trim().to_ascii_lowercase();
        let mut target_names = HashMap::with_capacity(self.apps.len() + self.profiles.len());
        for app in &self.apps {
            target_names.insert(app.id.clone(), app.name.clone());
        }
        for (key, profile) in &self.profiles {
            target_names.insert(format!("profile:{key}"), format!("{} [方案]", profile.label));
        }
        let target_names = std::sync::Arc::new(target_names);
        let rows: Vec<usize> = self
            .history
            .iter()
            .enumerate()
            .filter(|(_, h)| match self.history_filter {
                HistoryFilter::All => true,
                HistoryFilter::WithExt => !h.ext.trim().is_empty(),
                HistoryFilter::NoExt => h.ext.trim().is_empty(),
            })
            .filter(|(_, h)| {
                if q.is_empty() {
                    return true;
                }
                let key = h.app_or_profile_id.as_str();
                let app_name = target_names.get(key).map(String::as_str).unwrap_or(key);
                let ext_clean = h.ext.trim().trim_start_matches('.');
                h.ext.to_ascii_lowercase().contains(&q)
                    || (ext_clean.eq_ignore_ascii_case(pylaios_core::category::FOLDER_PSEUDO_EXT)
                        && ("文件夹".contains(&q) || "目录".contains(&q)))
                    || (ext_clean.eq_ignore_ascii_case("url")
                        && ("网页链接".contains(&q) || "网址".contains(&q)))
                    || h.app_or_profile_id.to_ascii_lowercase().contains(&q)
                    || app_name.to_ascii_lowercase().contains(&q)
            })
            .map(|(index, _)| index)
            .collect();

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .min_w_0()
            .h_full()
            .px(px(28.))
            .py(px(22.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("打开记录"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_muted)
                                    .child("按扩展名与目录指纹匿名记录；可一键启动对应应用，或转为自动路由规则"),
                            ),
                    )
                    .child(
                        Button::new("btn-prune-hist")
                            .small()
                            .label("清理过期记录")
                            .tooltip("按设置中的历史保留天数立即清理过期条目")
                            .on_click(cx.listener(|this, _, window, cx| {
                                match this.actions.prune_history_now() {
                                    Ok((del, fresh)) => {
                                        this.history = fresh;
                                        this.notify_ok(format!("已清理 {del} 条过期记录"), window, cx);
                                        cx.notify();
                                    }
                                    Err(e) => this.notify_err(e, window, cx),
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.history_search_input).prefix(IconName::Search).cleanable(true)),
                    )
                    .child(
                        div()
                            .p(px(3.))
                            .rounded(px(9.))
                            .bg(pal.subtle_bg)
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .children(
                                [
                                    (HistoryFilter::All, "全部"),
                                    (HistoryFilter::WithExt, "文件类型"),
                                    (HistoryFilter::NoExt, "无后缀"),
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(i, (f, label))| {
                                    let active = self.history_filter == f;
                                    div()
                                        .id(("hfilt", i))
                                        .px(px(10.))
                                        .py(px(5.))
                                        .rounded(px(7.))
                                        .cursor_pointer()
                                        .bg(if active { pal.surface_bg } else { transparent_black() })
                                        .when(active, |el| el.shadow_xs())
                                        .hover(|s| {
                                            s.bg(if active {
                                                pal.surface_bg
                                            } else {
                                                pal.hover_bg
                                            })
                                        })
                                        .active(|s| s.opacity(0.8))
                                        .text_xs()
                                        .font_weight(if active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if active {
                                            pal.ink_primary
                                        } else {
                                            pal.ink_muted
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.history_filter != f {
                                                this.history_filter = f;
                                                this.bump_list_anim();
                                                cx.notify();
                                            }
                                        }))
                                        .child(label)
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(if rows.is_empty() {
                        div()
                            .w_full()
                            .py(px(48.))
                            .rounded(px(12.))
                            .bg(pal.surface_bg)
                            .border_1()
                            .border_color(pal.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .text_color(pal.ink_muted)
                            .child("暂无打开记录")
                            .into_any_element()
                    } else {
                        uniform_list(
                            "hist-scroll",
                            rows.len(),
                            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                                range.map(|i| {
                                    let row = &this.history[rows[i]];
                                    let key = row.app_or_profile_id.as_str();
                                    let app_name = target_names
                                        .get(key)
                                        .cloned()
                                        .unwrap_or_else(|| key.to_string());
                                let profile = key.strip_prefix("profile:").map(str::to_owned);
                                let app_launch = profile.as_ref().and_then(|key| this.profiles.get(key))
                                    .map_or_else(|| key.to_owned(), |p| p.app_id.clone());
                                let ext_for_rule = row.ext.clone();
                                let app_for_rule = row.app_or_profile_id.clone();
                                let ext_label = {
                                    let s = row.ext.trim().trim_start_matches('.');
                                    if s.is_empty() {
                                        "无后缀 / 目录".to_string()
                                    } else if s.eq_ignore_ascii_case(
                                        pylaios_core::category::FOLDER_PSEUDO_EXT,
                                    ) {
                                        "文件夹".to_string()
                                    } else if s.eq_ignore_ascii_case("url") {
                                        "网页链接".to_string()
                                    } else {
                                        format!("*.{s}")
                                    }
                                };
                                let dir_short: String = row.dir_hash.chars().take(8).collect();
                                let hist_meta = if dir_short.is_empty() {
                                    format!(
                                        "由 {} 打开 · {}",
                                        app_name,
                                        format_unix_relative(row.timestamp)
                                    )
                                } else {
                                    format!(
                                        "由 {} 打开 · {} · 目录指纹 {}",
                                        app_name,
                                        format_unix_relative(row.timestamp),
                                        dir_short
                                    )
                                };

                                div()
                                    .id(("hist-row", i))
                                    .w_full()
                                    .h(px(62.))
                                    .px(px(10.))
                                    .py(px(8.))
                                    .rounded(px(8.))
                                    .border_b_1()
                                    .border_color(pal.border_subtle)
                                    .hover(|s| s.bg(pal.subtle_bg))
                                    .active(|s| s.bg(pal.hover_bg))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.))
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
                                                    .truncate()
                                                    .child(ext_label),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(pal.ink_muted)
                                                    .child(hist_meta),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(Button::new(("hist-open", i)).xsmall().ghost().label("启动应用").on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    if let Err(e) = this
                                                        .actions
                                                        .launch_app_directly(&app_launch, profile.as_deref())
                                                    {
                                                        this.notify_err(e, window, cx);
                                                    }
                                                }),
                                            ))
                                            .child(Button::new(("hist-rule", i)).xsmall().label("存为规则").tooltip("基于此记录预填扩展名与目标应用新建规则").on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    let ext_clean = {
                                                        let s = ext_for_rule.trim().trim_start_matches('.');
                                                        (!s.is_empty()).then(|| s.to_string())
                                                    };
                                                    if ext_clean.as_deref().is_some_and(|e| e.eq_ignore_ascii_case("url")) {
                                                        this.active_tab = ConsoleTab::Rules;
                                                        this.rules_subtab = RulesSubTab::Urls;
                                                        this.open_url_rule_editor_sheet(
                                                            None,
                                                            window,
                                                            cx,
                                                        );
                                                        return;
                                                    }
                                                    let target_ref = if app_for_rule.starts_with("app:")
                                                        || app_for_rule.starts_with("profile:")
                                                    {
                                                        app_for_rule.clone()
                                                    } else {
                                                        format!("app:{app_for_rule}")
                                                    };
                                                    let rule_name = match ext_clean.as_deref() {
                                                        Some(e) if e.eq_ignore_ascii_case(pylaios_core::category::FOLDER_PSEUDO_EXT) => {
                                                            "文件夹直开".to_string()
                                                        }
                                                        Some(e) => format!(".{e} 文件直开"),
                                                        None => "新规则".to_string(),
                                                    };
                                                    let prefill = RoutingRule {
                                                        name: rule_name,
                                                        enabled: true,
                                                        when_profile: vec![],
                                                        ext: ext_clean.into_iter().collect(),
                                                        dir_paths: vec![],
                                                        dir_recursive: true,
                                                        has_ancestor: vec![],
                                                        when_process_running: None,
                                                        zone_id_min: None,
                                                        min_size: None,
                                                        file_count: None,
                                                        mime_prefix: None,
                                                        action: RuleAction::Open,
                                                        target: Some(target_ref),
                                                        candidates: vec![],
                                                    };
                                                    this.active_tab = ConsoleTab::Rules;
                                                    this.rules_subtab = RulesSubTab::Files;
                                                    this.open_rule_editor_sheet(
                                                        None,
                                                        Some(prefill),
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                            )),
                                    )
                                }).collect::<Vec<_>>()
                            }))
                        .size_full()
                        .flex_1()
                        .with_animation(
                            ("hist-list-enter", self.list_anim_seq & 1),
                            Animation::new(Duration::from_millis(180))
                                .with_easing(ease_out_cubic)
                                .with_max_fps(60.0),
                            |el, t| el.opacity(t),
                        )
                        .into_any_element()
                    }),
            )
            .into_any_element()
    }

    // ---------------- 页面 4：集成与设置 ----------------
}
