use super::*;

impl<A: ConsoleActions> ConsoleView<A> {
    pub(super) fn render_rules_page(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let q = self.rule_search.trim().to_ascii_lowercase();

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(28.))
            .py(px(22.))
            .flex()
            .flex_col()
            .gap(px(16.))
            // 顶栏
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
                                    .text_lg()
                                    .font_weight(FontWeight::BOLD)
                                    .child("路由规则"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_muted)
                                    .child("按从上到下的顺序匹配；支持文件后缀、项目目录、体积、进程、安全拦截与网址分流"),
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
                                    .rounded(px(9.))
                                    .bg(pal.subtle_bg)
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .id("sub-files")
                                            .px(px(11.))
                                            .py(px(5.))
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(if self.rules_subtab == RulesSubTab::Files {
                                                pal.surface_bg
                                            } else {
                                                transparent_black()
                                            })
                                            .when(self.rules_subtab == RulesSubTab::Files, |el| {
                                                el.shadow_xs()
                                            })
                                            .hover(|s| {
                                                s.bg(if self.rules_subtab == RulesSubTab::Files {
                                                    pal.surface_bg
                                                } else {
                                                    pal.hover_bg
                                                })
                                            })
                                            .active(|s| s.opacity(0.8))
                                            .text_xs()
                                            .font_weight(if self.rules_subtab == RulesSubTab::Files {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if self.rules_subtab == RulesSubTab::Files {
                                                pal.ink_primary
                                            } else {
                                                pal.ink_muted
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if this.rules_subtab != RulesSubTab::Files {
                                                    this.rules_subtab = RulesSubTab::Files;
                                                    this.bump_list_anim();
                                                    cx.notify();
                                                }
                                            }))
                                            .child(format!("文件规则 ({})", self.rules.len())),
                                    )
                                    .child(
                                        div()
                                            .id("sub-urls")
                                            .px(px(11.))
                                            .py(px(5.))
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(if self.rules_subtab == RulesSubTab::Urls {
                                                pal.surface_bg
                                            } else {
                                                transparent_black()
                                            })
                                            .when(self.rules_subtab == RulesSubTab::Urls, |el| {
                                                el.shadow_xs()
                                            })
                                            .hover(|s| {
                                                s.bg(if self.rules_subtab == RulesSubTab::Urls {
                                                    pal.surface_bg
                                                } else {
                                                    pal.hover_bg
                                                })
                                            })
                                            .active(|s| s.opacity(0.8))
                                            .text_xs()
                                            .font_weight(if self.rules_subtab == RulesSubTab::Urls {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if self.rules_subtab == RulesSubTab::Urls {
                                                pal.ink_primary
                                            } else {
                                                pal.ink_muted
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if this.rules_subtab != RulesSubTab::Urls {
                                                    this.rules_subtab = RulesSubTab::Urls;
                                                    this.bump_list_anim();
                                                    cx.notify();
                                                }
                                            }))
                                            .child(format!("网址规则 ({})", self.url_rules.len())),
                                    ),
                            )
                            .child(
                                Button::new("btn-new-rule")
                                    .small()
                                    .primary()
                                    .label(if self.rules_subtab == RulesSubTab::Files {
                                        "+ 新建文件规则"
                                    } else {
                                        "+ 新建网址规则"
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if this.rules_subtab == RulesSubTab::Files {
                                            this.open_rule_editor_sheet(None, None, window, cx);
                                        } else {
                                            this.open_url_rule_editor_sheet(None, window, cx);
                                        }
                                    })),
                            ),
                    ),
            )
            // 搜索 + 状态过滤
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.rule_search_input).prefix(IconName::Search).cleanable(true)),
                    )
                    .when(self.rules_subtab == RulesSubTab::Files, |el| {
                        el.child(
                            div()
                                .p(px(3.))
                                .rounded(px(9.))
                                .bg(pal.subtle_bg)
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .children(
                                    [
                                        (RuleFilter::All, "全部"),
                                        (RuleFilter::Enabled, "已启用"),
                                        (RuleFilter::Disabled, "已停用"),
                                        (RuleFilter::Guard, "安全拦截"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (f, label))| {
                                        let active = self.rule_filter == f;
                                        div()
                                            .id(("rfilt", i))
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
                                                if this.rule_filter != f {
                                                    this.rule_filter = f;
                                                    this.bump_list_anim();
                                                    cx.notify();
                                                }
                                            }))
                                            .child(label)
                                    }),
                                ),
                        )
                    }),
            )
            // 规则列表主体（子页签或状态筛选切换带平滑淡入上浮）
            .child(
                div()
                    .id("rules-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .child(if self.rules_subtab == RulesSubTab::Files {
                        self.render_file_rules_list(&q, pal, cx)
                    } else {
                        self.render_url_rules_list(&q, pal, cx)
                    })
                    .with_animation(
                        ("rules-list-enter", self.list_anim_seq & 1),
                        Animation::new(Duration::from_millis(180))
                            .with_easing(ease_out_cubic)
                            .with_max_fps(60.0),
                        |el, t| el.opacity(t),
                    ),
            )
            .into_any_element()
    }

    fn render_file_rules_list(&self, q: &str, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let total = self.rules.len();
        let filtered: Vec<(usize, &RoutingRule)> = self
            .rules
            .iter()
            .enumerate()
            .filter(|(_, r)| match self.rule_filter {
                RuleFilter::All => true,
                RuleFilter::Enabled => r.enabled,
                RuleFilter::Disabled => !r.enabled,
                RuleFilter::Guard => r.action == RuleAction::BlockWarn,
            })
            .filter(|(_, r)| {
                if q.is_empty() {
                    return true;
                }
                r.name.to_ascii_lowercase().contains(q)
                    || r.ext.iter().any(|e| e.to_ascii_lowercase().contains(q))
                    || r.dir_paths
                        .iter()
                        .any(|d| d.to_ascii_lowercase().contains(q))
                    || r.has_ancestor
                        .iter()
                        .any(|a| a.to_ascii_lowercase().contains(q))
                    || r.target
                        .as_deref()
                        .is_some_and(|t| t.to_ascii_lowercase().contains(q))
            })
            .collect();

        if filtered.is_empty() {
            return div()
                .w_full()
                .py(px(48.))
                .rounded(px(12.))
                .bg(pal.surface_bg)
                .border_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child("暂无匹配的文件路由规则"),
                )
                .child(div().text_xs().text_color(pal.ink_muted).child(
                    "点击右上角「+ 新建文件规则」，或在选择器中勾选「记住此类文件」自动生成",
                ))
                .into_any_element();
        }

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(filtered.into_iter().map(|(idx, rule)| {
                let mut cond_tags: Vec<String> = Vec::new();
                if !rule.ext.is_empty() {
                    cond_tags.push(format!(
                        "后缀: {}",
                        rule.ext
                            .iter()
                            .map(|e| format!(".{e}"))
                            .collect::<Vec<_>>()
                            .join(" ")
                    ));
                }
                if !rule.dir_paths.is_empty() {
                    let scope = if rule.dir_recursive {
                        "含子目录"
                    } else {
                        "仅当前"
                    };
                    for d in &rule.dir_paths {
                        cond_tags.push(format!("目录: {d} ({scope})"));
                    }
                }
                if !rule.has_ancestor.is_empty() {
                    cond_tags.push(format!("目录含: {}", rule.has_ancestor.join(", ")));
                }
                if let Some(sz) = &rule.min_size {
                    cond_tags.push(format!("体积 ≥ {sz}"));
                }
                if let Some(fc) = rule.file_count {
                    cond_tags.push(format!("文件数 = {fc}"));
                }
                if let Some(p) = &rule.when_process_running {
                    cond_tags.push(format!("进程: {p}"));
                }
                if let Some(z) = rule.zone_id_min {
                    cond_tags.push(format!("互联网下载 Zone≥{z}"));
                }
                if !rule.when_profile.is_empty() {
                    cond_tags.push(format!("场景: {}", rule.when_profile.join("/")));
                }
                if let Some(m) = &rule.mime_prefix {
                    cond_tags.push(format!("MIME: {m}"));
                }
                if cond_tags.is_empty() {
                    cond_tags.push("匹配所有文件".to_string());
                }

                let target_summary = match rule.action {
                    RuleAction::Open => rule
                        .target
                        .as_deref()
                        .map(|t| self.resolve_target_display(t).0)
                        .unwrap_or_else(|| "未指定目标".to_string()),
                    RuleAction::FilterPicker | RuleAction::PinPicker => rule
                        .candidates
                        .iter()
                        .map(|c| self.resolve_target_display(c).0)
                        .collect::<Vec<_>>()
                        .join("、"),
                    RuleAction::BlockWarn => "弹出安全拦截确认".to_string(),
                };

                div()
                    .p(px(12.))
                    .rounded(px(10.))
                    .bg(pal.surface_bg)
                    .border_1()
                    .border_color(pal.border)
                    .hover(|s| s.border_color(pal.ink_muted).shadow_sm())
                    .opacity(if rule.enabled { 1.0 } else { 0.62 })
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    // 顶行：优先级 + 名称 + 开关 + 操作按钮
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .px(px(6.))
                                            .py(px(2.))
                                            .rounded(px(6.))
                                            .bg(pal.subtle_bg)
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(pal.ink_secondary)
                                            .child(format!("#{}", idx + 1)),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(rule.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .px(px(7.))
                                            .py(px(2.))
                                            .rounded(px(99.))
                                            .bg(if rule.action == RuleAction::BlockWarn {
                                                pal.warning_bg
                                            } else {
                                                pal.accent_bg
                                            })
                                            .text_size(px(11.))
                                            .text_color(if rule.action == RuleAction::BlockWarn {
                                                pal.warning_text
                                            } else {
                                                pal.accent_text
                                            })
                                            .child(action_label(rule.action)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        Switch::new(("rule-en", idx))
                                            .checked(rule.enabled)
                                            .tooltip("启用或暂停此路由规则")
                                            .on_click(cx.listener(
                                                move |this, checked, window, cx| {
                                                    match this
                                                        .actions
                                                        .toggle_rule_enabled(idx, *checked)
                                                    {
                                                        Ok(r) => {
                                                            this.rules = r;
                                                            cx.notify();
                                                        }
                                                        Err(e) => this.notify_err(e, window, cx),
                                                    }
                                                },
                                            )),
                                    )
                                    .when(idx > 0, |el| {
                                        el.child(
                                            Button::new(("rule-up", idx))
                                                .xsmall()
                                                .ghost()
                                                .label("↑")
                                                .tooltip("上移以提高匹配优先级")
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        match this.actions.move_rule(idx, idx - 1) {
                                                            Ok(r) => {
                                                                this.rules = r;
                                                                cx.notify();
                                                            }
                                                            Err(e) => {
                                                                this.notify_err(e, window, cx)
                                                            }
                                                        }
                                                    },
                                                )),
                                        )
                                    })
                                    .when(idx + 1 < total, |el| {
                                        el.child(
                                            Button::new(("rule-dn", idx))
                                                .xsmall()
                                                .ghost()
                                                .label("↓")
                                                .tooltip("下移以降低匹配优先级")
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        match this.actions.move_rule(idx, idx + 1) {
                                                            Ok(r) => {
                                                                this.rules = r;
                                                                cx.notify();
                                                            }
                                                            Err(e) => {
                                                                this.notify_err(e, window, cx)
                                                            }
                                                        }
                                                    },
                                                )),
                                        )
                                    })
                                    .child(
                                        Button::new(("rule-dup", idx))
                                            .xsmall()
                                            .ghost()
                                            .label("复制")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                match this.actions.duplicate_rule(idx) {
                                                    Ok(r) => {
                                                        this.rules = r;
                                                        this.notify_ok("已复制规则", window, cx);
                                                        cx.notify();
                                                    }
                                                    Err(e) => this.notify_err(e, window, cx),
                                                }
                                            })),
                                    )
                                    .child(
                                        Button::new(("rule-ed", idx))
                                            .xsmall()
                                            .label("编辑")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_rule_editor_sheet(
                                                    Some(idx),
                                                    None,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new(("rule-rm", idx))
                                            .xsmall()
                                            .danger()
                                            .label("删除")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                match this.actions.delete_rule(idx) {
                                                    Ok(r) => {
                                                        this.rules = r;
                                                        this.notify_ok("已删除规则", window, cx);
                                                        cx.notify();
                                                    }
                                                    Err(e) => this.notify_err(e, window, cx),
                                                }
                                            })),
                                    ),
                            ),
                    )
                    // 底行：自然语言条件胶囊 → 目标动作
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .child(div().text_xs().text_color(pal.ink_muted).child("当"))
                            .children(cond_tags.into_iter().map(|tag| {
                                div()
                                    .px(px(7.))
                                    .py(px(2.))
                                    .rounded(px(6.))
                                    .bg(pal.subtle_bg)
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child(tag)
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.accent_text)
                                    .child("→"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.ink_primary)
                                    .child(target_summary),
                            ),
                    )
            }))
            .into_any_element()
    }

    fn render_url_rules_list(&self, q: &str, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let filtered: Vec<(usize, &UrlRule)> = self
            .url_rules
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                if q.is_empty() {
                    return true;
                }
                r.name.to_ascii_lowercase().contains(q)
                    || r.host_glob
                        .iter()
                        .any(|h| h.to_ascii_lowercase().contains(q))
            })
            .collect();

        if filtered.is_empty() {
            return div()
                .w_full()
                .py(px(48.))
                .rounded(px(12.))
                .bg(pal.surface_bg)
                .border_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child("暂无网址路由规则"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(pal.ink_muted)
                        .child("可按域名分流不同浏览器，并自动剥离 utm_source / spm 等追踪参数"),
                )
                .into_any_element();
        }

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(filtered.into_iter().map(|(idx, rule)| {
                let target_name = rule
                    .target
                    .as_deref()
                    .map(|t| self.resolve_target_display(t).0)
                    .unwrap_or_else(|| "未指定".to_string());
                div()
                    .p(px(12.))
                    .rounded(px(10.))
                    .bg(pal.surface_bg)
                    .border_1()
                    .border_color(pal.border)
                    .opacity(if rule.enabled { 1.0 } else { 0.62 })
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div().flex().items_center().gap(px(8.)).child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(rule.name.clone()),
                                ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        Switch::new(("url-en", idx))
                                            .checked(rule.enabled)
                                            .tooltip("启用或暂停此网址规则")
                                            .on_click(cx.listener(
                                                move |this, checked, window, cx| {
                                                    match this
                                                        .actions
                                                        .toggle_url_rule_enabled(idx, *checked)
                                                    {
                                                        Ok(r) => {
                                                            this.url_rules = r;
                                                            cx.notify();
                                                        }
                                                        Err(e) => this.notify_err(e, window, cx),
                                                    }
                                                },
                                            )),
                                    )
                                    .child(
                                        Button::new(("url-ed", idx))
                                            .xsmall()
                                            .label("编辑")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_url_rule_editor_sheet(
                                                    Some(idx),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new(("url-rm", idx))
                                            .xsmall()
                                            .danger()
                                            .label("删除")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                match this.actions.delete_url_rule(idx) {
                                                    Ok(r) => {
                                                        this.url_rules = r;
                                                        this.notify_ok(
                                                            "已删除网址规则",
                                                            window,
                                                            cx,
                                                        );
                                                        cx.notify();
                                                    }
                                                    Err(e) => this.notify_err(e, window, cx),
                                                }
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(2.))
                                    .rounded(px(6.))
                                    .bg(pal.subtle_bg)
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child(format!("域名: {}", rule.host_glob.join(", "))),
                            )
                            .when(!rule.strip_query_params.is_empty(), |el| {
                                el.child(
                                    div()
                                        .px(px(7.))
                                        .py(px(2.))
                                        .rounded(px(6.))
                                        .bg(pal.warning_bg)
                                        .text_xs()
                                        .text_color(pal.warning_text)
                                        .child(format!(
                                            "清理参数: {}",
                                            rule.strip_query_params.join(", ")
                                        )),
                                )
                            })
                            .child(div().text_xs().text_color(pal.accent_text).child("→"))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(target_name),
                            ),
                    )
            }))
            .into_any_element()
    }

    // ---------------- 页面 2：应用库 ----------------
}
