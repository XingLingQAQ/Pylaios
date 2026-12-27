use super::*;

impl TargetDraft {
    pub(super) fn target(&self) -> Option<String> {
        if self.action == RuleAction::Open {
            self.selected_target.clone()
        } else {
            None
        }
    }

    pub(super) fn candidates(&self) -> Vec<String> {
        if matches!(
            self.action,
            RuleAction::FilterPicker | RuleAction::PinPicker
        ) {
            self.selected_candidates.clone()
        } else {
            vec![]
        }
    }

    fn toggle(&mut self, spec: &str) {
        if self.action == RuleAction::Open {
            if spec.starts_with("category:") {
                if let Some(first) = self.selected_target.take()
                    && !self.selected_candidates.contains(&first)
                {
                    self.selected_candidates.push(first);
                }
                if !self.selected_candidates.iter().any(|s| s == spec) {
                    self.selected_candidates.push(spec.into());
                }
                self.action = RuleAction::FilterPicker;
                self.page = 0;
            } else if self.selected_target.as_deref() == Some(spec) {
                self.selected_target = None;
            } else if let Some(first) = self.selected_target.take() {
                self.selected_candidates.clear();
                self.selected_candidates.push(first);
                self.selected_candidates.push(spec.into());
                self.action = RuleAction::FilterPicker;
            } else {
                self.selected_target = Some(spec.into());
            }
        } else if let Some(i) = self.selected_candidates.iter().position(|s| s == spec) {
            self.selected_candidates.remove(i);
        } else {
            self.selected_candidates.push(spec.into());
        }
    }

    fn set_action(&mut self, next: RuleAction) {
        if self.action == next {
            return;
        }
        match next {
            RuleAction::FilterPicker | RuleAction::PinPicker => {
                if self.selected_candidates.is_empty()
                    && let Some(target) = self.selected_target.take()
                {
                    self.selected_candidates.push(target);
                }
            }
            RuleAction::Open => {
                if let Some(first) = self
                    .selected_candidates
                    .iter()
                    .find(|s| !s.starts_with("category:"))
                    .cloned()
                {
                    self.selected_target = Some(first);
                }
            }
            RuleAction::BlockWarn => {}
        }
        self.action = next;
        self.page = 0;
    }

    fn move_candidate(&mut self, idx: usize, delta: isize) {
        let len = self.selected_candidates.len();
        let next = idx as isize + delta;
        if idx < len && next >= 0 && (next as usize) < len {
            self.selected_candidates.swap(idx, next as usize);
        }
    }
}

fn editor_action_label(action: RuleAction) -> &'static str {
    action.label()
}

struct Choice {
    spec: String,
    kind: &'static str,
    label: String,
    icon: Option<String>,
}

impl<A: ConsoleActions> ConsoleView<A> {
    fn edit_targets(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut TargetDraft)) {
        if let Some(targets) = self
            .rule_draft
            .as_mut()
            .map(|d| &mut d.targets)
            .or_else(|| self.url_rule_draft.as_mut().map(|d| &mut d.targets))
        {
            f(targets);
            cx.notify();
        }
    }

    pub(super) fn new_targets(
        &mut self,
        action: RuleAction,
        target: Option<String>,
        candidates: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TargetDraft {
        let app_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索应用、拼音、启动方案或分类…"));
        self.target_subscription =
            Some(cx.subscribe_in(&app_filter, window, |this, _, ev, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.edit_targets(cx, |d| d.page = 0);
                }
            }));
        let canonical = |s: String| {
            let spec = s.trim();
            if let Some(path) = spec
                .strip_prefix("category:")
                .and_then(category::parse_category)
            {
                format!("category:{path}")
            } else if let Some(app) = self.apps.iter().find(|a| a.matches_id(spec)) {
                app.reference()
            } else {
                spec.to_owned()
            }
        };
        let mut selected_candidates = Vec::new();
        for spec in candidates.into_iter().map(canonical) {
            if !selected_candidates.contains(&spec) {
                selected_candidates.push(spec);
            }
        }
        TargetDraft {
            app_filter,
            action,
            selected_target: target.map(canonical),
            selected_candidates,
            page: 0,
        }
    }

    fn matching_choices(&self, query: &str) -> Vec<Choice> {
        let mut choices = Vec::new();
        let q = query.trim().to_ascii_lowercase();
        for (key, profile) in &self.profiles {
            let Some(app) = self.apps.iter().find(|a| a.matches_id(&profile.app_id)) else {
                continue;
            };
            let label = format!("{} · {}", profile.label, app.name);
            if !app.hidden
                && (label.to_ascii_lowercase().contains(&q)
                    || key.to_ascii_lowercase().contains(&q))
            {
                choices.push(Choice {
                    spec: format!("profile:{key}"),
                    kind: "方案",
                    label,
                    icon: Some(app.id.clone()),
                });
            }
        }
        let apps: Vec<_> = if q.is_empty() {
            self.apps.iter().collect()
        } else {
            fuzzy_search_apps(&self.apps, &q)
                .into_iter()
                .map(|hit| hit.app)
                .collect()
        };
        choices.extend(
            apps.into_iter()
                .filter(|app| !app.hidden)
                .map(|app| Choice {
                    spec: app.reference(),
                    kind: "应用",
                    label: app.name.clone(),
                    icon: Some(app.id.clone()),
                }),
        );
        if !q.is_empty() {
            for path in self
                .category_choices()
                .filter(|s| s.to_ascii_lowercase().contains(&q))
            {
                choices.push(Choice {
                    spec: format!("category:{path}"),
                    kind: "分类",
                    label: path.to_string(),
                    icon: None,
                });
            }
        }
        choices
    }

    pub(super) fn render_targets(
        &self,
        draft: &TargetDraft,
        view: Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let pal = palette(self.theme);
        let mut panel = div()
            .p(px(16.))
            .rounded(px(12.))
            .bg(pal.surface_bg)
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.ink_secondary)
                    .child("命中后执行动作"),
            )
            .child(
                div().flex().flex_wrap().gap(px(8.)).children(
                    [
                        RuleAction::Open,
                        RuleAction::FilterPicker,
                        RuleAction::PinPicker,
                        RuleAction::BlockWarn,
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, action)| {
                        let v = view.clone();
                        let active = draft.action == action;
                        div()
                            .id(("rule-act", i))
                            .px(px(12.))
                            .py(px(6.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .bg(if active {
                                pal.primary_bg
                            } else {
                                pal.surface_bg
                            })
                            .border_1()
                            .border_color(if active {
                                pal.primary_bg
                            } else {
                                pal.border
                            })
                            .when(active, |el| el.shadow_xs())
                            .hover(|s| {
                                if active {
                                    s.opacity(0.9)
                                } else {
                                    s.bg(pal.hover_bg).border_color(pal.ink_muted)
                                }
                            })
                            .active(|s| s.opacity(0.8))
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if active {
                                pal.primary_fg
                            } else {
                                pal.ink_secondary
                            })
                            .on_click(move |_, _, cx| {
                                v.update(cx, |this, cx| {
                                    this.edit_targets(cx, |d| d.set_action(action))
                                })
                            })
                            .child(editor_action_label(action))
                    }),
                ),
            );
        if draft.action == RuleAction::BlockWarn {
            return panel.into_any_element();
        }
        let multi = draft.action != RuleAction::Open;
        let selected = if multi {
            draft.selected_candidates.as_slice()
        } else {
            draft.selected_target.as_slice()
        };
        let v_clear = view.clone();
        let status_hint = match draft.action {
            RuleAction::Open if selected.is_empty() => {
                "点选 1 个应用直接打开；继续点选第 2 个或下方分类将自动切换为「筛选选择器」"
                    .to_string()
            }
            RuleAction::Open => {
                "已选 1 项 · 命中后直接打开（继续点选其他应用或分类可自动切换为多选）".to_string()
            }
            RuleAction::FilterPicker => format!(
                "已选 {} 项 · 命中后仅在选择器展示这些候选（顺序即展示顺序）",
                selected.len()
            ),
            RuleAction::PinPicker => format!(
                "已选 {} 项 · 命中后将这些候选置顶并保留其余应用（顺序即置顶顺序）",
                selected.len()
            ),
            RuleAction::BlockWarn => String::new(),
        };
        let category_pills: Vec<String> = self
            .category_choices()
            .map(ToOwned::to_owned)
            .collect();
        panel =
            panel
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_xs()
                                .text_color(pal.ink_secondary)
                                .child(status_hint),
                        )
                        .when(multi && selected.len() > 1, |row| {
                            row.child(
                                div()
                                    .id("clear-targets")
                                    .px(px(9.))
                                    .py(px(4.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(pal.hover_bg))
                                    .text_xs()
                                    .text_color(pal.ink_muted)
                                    .on_click(move |_, _, cx| {
                                        v_clear.update(cx, |this, cx| {
                                            this.edit_targets(cx, |d| {
                                                d.selected_candidates.clear();
                                            })
                                        })
                                    })
                                    .child("清空已选"),
                            )
                        }),
                )
                .child(div().flex().flex_wrap().gap(px(6.)).children(
                    selected.iter().enumerate().map(|(i, spec)| {
                        let v_rm = view.clone();
                        let v_left = view.clone();
                        let v_right = view.clone();
                        let label = self.resolve_target_display(spec).0;
                        let spec = spec.clone();
                        let total_sel = selected.len();
                        div()
                            .px(px(8.))
                            .py(px(3.))
                            .rounded(px(7.))
                            .bg(pal.accent_bg)
                            .border_1()
                            .border_color(pal.accent_border)
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .text_xs()
                            .text_color(pal.ink_primary)
                            .child(if multi {
                                format!("{}. {label}", i + 1)
                            } else {
                                label
                            })
                            .when(multi && i > 0, |pill| {
                                pill.child(
                                    div()
                                        .id(("move-target-left", i))
                                        .cursor_pointer()
                                        .text_color(pal.ink_muted)
                                        .hover(|s| s.text_color(pal.ink_primary))
                                        .on_click(move |_, _, cx| {
                                            v_left.update(cx, |this, cx| {
                                                this.edit_targets(cx, |d| d.move_candidate(i, -1))
                                            })
                                        })
                                        .child("←"),
                                )
                            })
                            .when(multi && i + 1 < total_sel, |pill| {
                                pill.child(
                                    div()
                                        .id(("move-target-right", i))
                                        .cursor_pointer()
                                        .text_color(pal.ink_muted)
                                        .hover(|s| s.text_color(pal.ink_primary))
                                        .on_click(move |_, _, cx| {
                                            v_right.update(cx, |this, cx| {
                                                this.edit_targets(cx, |d| d.move_candidate(i, 1))
                                            })
                                        })
                                        .child("→"),
                                )
                            })
                            .child(
                                div()
                                    .id(("remove-target", i))
                                    .cursor_pointer()
                                    .text_color(pal.ink_muted)
                                    .hover(|s| s.text_color(pal.ink_primary))
                                    .on_click(move |_, _, cx| {
                                        v_rm.update(cx, |this, cx| {
                                            this.edit_targets(cx, |d| {
                                                if multi {
                                                    d.selected_candidates.retain(|s| s != &spec);
                                                } else {
                                                    d.selected_target = None;
                                                }
                                            })
                                        })
                                    })
                                    .child("×"),
                            )
                    }),
                ))
                .when(!category_pills.is_empty(), |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(pal.ink_muted)
                                    .child("按分类添加："),
                            )
                            .children(category_pills.into_iter().enumerate().map(|(i, path)| {
                                let v = view.clone();
                                let spec = format!("category:{path}");
                                let active = selected.contains(&spec);
                                div()
                                    .id(("cat-quick", i))
                                    .px(px(8.))
                                    .py(px(3.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .bg(if active {
                                        pal.accent_bg
                                    } else {
                                        pal.subtle_bg
                                    })
                                    .border_1()
                                    .border_color(if active {
                                        pal.accent_border
                                    } else {
                                        pal.border_subtle
                                    })
                                    .hover(|s| s.bg(pal.hover_bg).border_color(pal.border))
                                    .active(|s| s.opacity(0.8))
                                    .text_size(px(11.))
                                    .text_color(if active {
                                        pal.accent_text
                                    } else {
                                        pal.ink_secondary
                                    })
                                    .on_click(move |_, _, cx| {
                                        v.update(cx, |this, cx| {
                                            this.edit_targets(cx, |d| d.toggle(&spec))
                                        })
                                    })
                                    .child(if active {
                                        format!("✓ {path}")
                                    } else {
                                        format!("+ {path}")
                                    })
                            })),
                    )
                })
                .child(
                    Input::new(&draft.app_filter)
                        .prefix(IconName::Search)
                        .cleanable(true),
                );

        // The whole editor already scrolls. Bound widget creation without nesting
        // another scroll container or truncating the library to the first N apps.
        const PAGE: usize = 10;
        let choices = self.matching_choices(&draft.app_filter.read(cx).value());
        let pages = choices.len().div_ceil(PAGE);
        let page = draft.page.min(pages.saturating_sub(1));
        if pages > 1 {
            let nav = |id: &'static str, label: &'static str, next: usize| {
                let v = view.clone();
                div()
                    .id(id)
                    .px(px(10.))
                    .py(px(4.))
                    .rounded(px(7.))
                    .bg(pal.surface_bg)
                    .border_1()
                    .border_color(pal.border)
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.hover_bg))
                    .active(|s| s.opacity(0.8))
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.ink_secondary)
                    .on_click(move |_, _, cx| {
                        v.update(cx, |this, cx| this.edit_targets(cx, |d| d.page = next));
                    })
                    .child(label)
            };
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_xs()
                    .text_color(pal.ink_muted)
                    .child(format!("共 {} 项 · {}/{}", choices.len(), page + 1, pages))
                    .when(page > 0, |row| {
                        row.child(nav("choices-prev", "上一页", page - 1))
                    })
                    .when(page + 1 < pages, |row| {
                        row.child(nav("choices-next", "下一页", page + 1))
                    }),
            );
        } else if pages == 0 {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(pal.ink_muted)
                    .child("无匹配候选"),
            );
        }
        panel
            .children(
                choices
                    .into_iter()
                    .enumerate()
                    .skip(page * PAGE)
                    .take(PAGE)
                    .map(|(i, choice)| {
                        let v = view.clone();
                        let checked = selected.contains(&choice.spec);
                        div()
                            .id(("rule-choice", i))
                            .px(px(8.))
                            .py(px(5.))
                            .rounded(px(7.))
                            .cursor_pointer()
                            .bg(if checked {
                                pal.accent_bg
                            } else {
                                pal.surface_bg
                            })
                            .border_1()
                            .border_color(if checked {
                                pal.accent_border
                            } else {
                                pal.border_subtle
                            })
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_xs()
                            .child(
                                div()
                                    .px(px(6.))
                                    .rounded(px(5.))
                                    .bg(pal.subtle_bg)
                                    .text_color(pal.ink_secondary)
                                    .child(choice.kind),
                            )
                            .when_some(choice.icon, |row, id| {
                                row.child(self.render_app_icon_box(&id, &choice.label, 22., pal))
                            })
                            .child(div().flex_1().min_w_0().truncate().child(choice.label))
                            .child(div().text_color(pal.accent_text).child(if checked {
                                "✓ 已选"
                            } else {
                                "+"
                            }))
                            .on_click(move |_, _, cx| {
                                v.update(cx, |this, cx| {
                                    this.edit_targets(cx, |d| d.toggle(&choice.spec))
                                })
                            })
                    }),
            )
            .into_any_element()
    }
}
