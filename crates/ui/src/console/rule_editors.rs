use super::*;

impl<A: ConsoleActions> ConsoleView<A> {
    pub(super) fn open_rule_editor_sheet(
        &mut self,
        editing_index: Option<usize>,
        prefill: Option<RoutingRule>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = prefill.or_else(|| editing_index.and_then(|i| self.rules.get(i).cloned()));
        let r = initial.unwrap_or(RoutingRule {
            name: String::new(),
            enabled: true,
            when_profile: vec![],
            ext: vec![],
            dir_paths: vec![],
            dir_recursive: true,
            has_ancestor: vec![],
            when_process_running: None,
            zone_id_min: None,
            min_size: None,
            file_count: None,
            mime_prefix: None,
            action: RuleAction::Open,
            target: None,
            candidates: vec![],
        });

        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如：Rust 项目源码直开")
                .default_value(r.name.clone())
        });
        let exts = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("逗号分隔，如 rs, toml, md")
                .default_value(r.ext.join(", "))
        });
        let dir_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(r"输入目录路径或点击右侧选择，如 D:\Project\OpenFlow")
        });
        let ancestors = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("祖先目录标记文件，如 .git, Cargo.toml")
                .default_value(r.has_ancestor.join(", "))
        });
        let profiles = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("留空表示全部场景，如 dev, work")
                .default_value(r.when_profile.join(", "))
        });
        let min_size = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如 50MB / 100KB")
                .default_value(r.min_size.clone().unwrap_or_default())
        });
        let file_count = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如 2（精确文件数）")
                .default_value(r.file_count.map(|c| c.to_string()).unwrap_or_default())
        });
        let proc_running = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如 Code.exe")
                .default_value(r.when_process_running.clone().unwrap_or_default())
        });
        let mime_prefix = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如 text/ 或 image/")
                .default_value(r.mime_prefix.clone().unwrap_or_default())
        });
        let app_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选应用或启动方案…"));

        self.close_active_drawer(cx);
        self.bump_page_anim();
        self.rule_draft = Some(RuleEditorDraft {
            editing_index,
            enabled: r.enabled,
            name: name.clone(),
            exts,
            dir_input,
            dir_paths: r.dir_paths.clone(),
            dir_recursive: r.dir_recursive,
            ancestors,
            profiles,
            min_size,
            file_count,
            proc_running,
            mime_prefix,
            app_filter,
            action: r.action,
            zone_id_enabled: r.zone_id_min.is_some_and(|z| z >= 3),
            selected_target: r.target.clone(),
            selected_candidates: r.candidates.clone(),
        });
        name.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn render_rule_editor_body(&self, view: Entity<Self>, cx: &App) -> AnyElement {
        let Some(draft) = self.rule_draft.as_ref() else {
            return div().into_any_element();
        };
        let pal = palette(self.theme);
        let filter_q = draft.app_filter.read(cx).value().to_string();
        let filtered_apps: Vec<AppEntry> = if filter_q.trim().is_empty() {
            self.apps
                .iter()
                .filter(|app| !app.hidden)
                .take(24)
                .cloned()
                .collect()
        } else {
            let pool: Vec<AppEntry> = self
                .apps
                .iter()
                .filter(|app| !app.hidden)
                .cloned()
                .collect();
            fuzzy_search_apps(&pool, filter_q.trim())
                .into_iter()
                .take(24)
                .map(|m| m.app.clone())
                .collect()
        };

        let quick_exts = ["md", "json", "rs", "pdf", "zip", "log", "png"];

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(4.))
            // 基础信息卡片
            .child(
                div()
                    .p(px(16.))
                    .rounded(px(12.))
                    .bg(pal.surface_bg)
                    .border_1()
                    .border_color(pal.border)
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.ink_secondary)
                            .child("基础信息与执行动作"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_xs().text_color(pal.ink_secondary).child("规则名称 *"))
                            .child(Input::new(&draft.name)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(div().text_xs().text_color(pal.ink_secondary).child("命中后执行动作"))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(6.))
                                    .children(
                                        [
                                            RuleAction::Open,
                                            RuleAction::FilterPicker,
                                            RuleAction::PinPicker,
                                            RuleAction::BlockWarn,
                                        ]
                                        .into_iter()
                                        .enumerate()
                                        .map(|(i, act)| {
                                            let active = draft.action == act;
                                            let v = view.clone();
                                            Button::new(("rule-act", i))
                                                .xsmall()
                                                .label(action_label(act))
                                                .when(active, |b| b.primary())
                                                .on_click(move |_, _, cx| {
                                                    v.update(cx, |this, cx| {
                                                        if let Some(d) = this.rule_draft.as_mut() {
                                                            d.action = act;
                                                            cx.notify();
                                                        }
                                                    });
                                                })
                                        }),
                                    ),
                            ),
                    ),
            )
            // 目标应用选择器（非 BlockWarn 时展示）
            .when(draft.action != RuleAction::BlockWarn, |el| {
                let is_single = draft.action == RuleAction::Open;
                el.child(
                    div()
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
                                .child(if is_single {
                                    "目标应用 / 启动方案（单选）*"
                                } else {
                                    "候选应用列表（可多选）*"
                                }),
                        )
                        .child(Input::new(&draft.app_filter).prefix(IconName::Search).cleanable(true))
                        .child(
                            div()
                                .max_h(px(156.))
                                .overflow_y_scrollbar()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .children(filtered_apps.into_iter().enumerate().map(|(i, app)| {
                                    let target_val = format!("app:{}", app.id);
                                    let selected = if is_single {
                                        draft.selected_target.as_deref() == Some(target_val.as_str())
                                            || draft.selected_target.as_deref() == Some(app.id.as_str())
                                    } else {
                                        draft
                                            .selected_candidates
                                            .iter()
                                            .any(|c| c == &target_val || c == &app.id)
                                    };
                                    let v = view.clone();
                                    let tv = target_val.clone();
                                    div()
                                        .id(("rule-pick-app", i))
                                        .px(px(8.))
                                        .py(px(6.))
                                        .rounded(px(7.))
                                        .cursor_pointer()
                                        .bg(if selected { pal.accent_bg } else { pal.surface_bg })
                                        .border_1()
                                        .border_color(if selected {
                                            pal.accent_border
                                        } else {
                                            pal.border_subtle
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.))
                                        .on_click(move |_, _, cx| {
                                            v.update(cx, |this, cx| {
                                                if let Some(d) = this.rule_draft.as_mut() {
                                                    if is_single {
                                                        d.selected_target = Some(tv.clone());
                                                    } else if let Some(pos) = d
                                                        .selected_candidates
                                                        .iter()
                                                        .position(|c| c == &tv)
                                                    {
                                                        d.selected_candidates.remove(pos);
                                                    } else {
                                                        d.selected_candidates.push(tv.clone());
                                                    }
                                                    cx.notify();
                                                }
                                            });
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .min_w_0()
                                                .child(self.render_app_icon_box(&app.id, &app.name, 22.0, pal))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .truncate()
                                                        .child(app.name.clone()),
                                                ),
                                        )
                                        .when(selected, |row| {
                                            row.child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(pal.accent_text)
                                                    .child("已选"),
                                            )
                                        })
                                })),
                        ),
                )
            })
            // 匹配条件卡片
            .child(
                div()
                    .p(px(16.))
                    .rounded(px(12.))
                    .bg(pal.surface_bg)
                    .border_1()
                    .border_color(pal.border)
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.ink_secondary)
                            .child("匹配条件（留空表示不限制）"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_xs().text_color(pal.ink_secondary).child("文件扩展名"))
                            .child(Input::new(&draft.exts))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(4.))
                                    .children(quick_exts.into_iter().enumerate().map(|(i, ext)| {
                                        let exts_ent = draft.exts.clone();
                                        Button::new(("qext", i))
                                            .xsmall()
                                            .ghost()
                                            .label(format!(".{ext}"))
                                            .on_click(move |_, window, cx| {
                                                exts_ent.update(cx, |s, cx| {
                                                    let cur = s.value().trim().to_string();
                                                    let next = if cur.is_empty() {
                                                        ext.to_string()
                                                    } else {
                                                        format!("{cur}, {ext}")
                                                    };
                                                    s.set_value(next, window, cx);
                                                });
                                            })
                                    })),
                            ),
                    )
                    // 限定特定目录路由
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
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.ink_secondary)
                                            .child("限定特定目录路由"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .child({
                                                let v = view.clone();
                                                Button::new("dir-rec-on")
                                                    .xsmall()
                                                    .label("包含子目录")
                                                    .when(draft.dir_recursive, |b| b.primary())
                                                    .on_click(move |_, _, cx| {
                                                        v.update(cx, |this, cx| {
                                                            if let Some(d) = this.rule_draft.as_mut() {
                                                                d.dir_recursive = true;
                                                                cx.notify();
                                                            }
                                                        });
                                                    })
                                            })
                                            .child({
                                                let v = view.clone();
                                                Button::new("dir-rec-off")
                                                    .xsmall()
                                                    .label("仅当前目录")
                                                    .when(!draft.dir_recursive, |b| b.primary())
                                                    .on_click(move |_, _, cx| {
                                                        v.update(cx, |this, cx| {
                                                            if let Some(d) = this.rule_draft.as_mut() {
                                                                d.dir_recursive = false;
                                                                cx.notify();
                                                            }
                                                        });
                                                    })
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(div().flex_1().child(Input::new(&draft.dir_input)))
                                    .child({
                                        let v = view.clone();
                                        let dir_ent = draft.dir_input.clone();
                                        Button::new("rule-dir-add").xsmall().label("添加").on_click(
                                            move |_, window, cx| {
                                                let raw = dir_ent
                                                    .read(cx)
                                                    .value()
                                                    .trim()
                                                    .replace('/', "\\");
                                                let norm = if raw.len() > 3 {
                                                    raw.trim_end_matches('\\').to_string()
                                                } else {
                                                    raw
                                                };
                                                if norm.is_empty() {
                                                    return;
                                                }
                                                v.update(cx, |this, cx| {
                                                    if let Some(d) = this.rule_draft.as_mut()
                                                        && !d.dir_paths.iter().any(|p| p.eq_ignore_ascii_case(&norm))
                                                    {
                                                        d.dir_paths.push(norm.clone());
                                                    }
                                                    cx.notify();
                                                });
                                                dir_ent.update(cx, |s, cx| {
                                                    s.set_value(String::new(), window, cx);
                                                });
                                            },
                                        )
                                    })
                                    .child({
                                        let v = view.clone();
                                        Button::new("rule-dir-browse")
                                            .xsmall()
                                            .label("选择目录")
                                            .on_click(move |_, window, cx| {
                                                let rx = cx.prompt_for_paths(PathPromptOptions {
                                                    files: false,
                                                    directories: true,
                                                    multiple: false,
                                                    prompt: Some("选择要限定路由的本地目录".into()),
                                                });
                                                let v_inner = v.clone();
                                                window
                                                    .spawn(cx, async move |cx| {
                                                        if let Ok(Ok(Some(paths))) = rx.await
                                                            && let Some(dir) = paths.into_iter().next()
                                                        {
                                                            let raw = dir
                                                                .to_string_lossy()
                                                                .trim()
                                                                .replace('/', "\\");
                                                            let norm = if raw.len() > 3 {
                                                                raw.trim_end_matches('\\').to_string()
                                                            } else {
                                                                raw
                                                            };
                                                            if !norm.is_empty() {
                                                                let _ = cx.update(|_, cx| {
                                                                    v_inner.update(cx, |this, cx| {
                                                                        if let Some(d) = this.rule_draft.as_mut()
                                                                            && !d
                                                                                .dir_paths
                                                                                .iter()
                                                                                .any(|p| p.eq_ignore_ascii_case(&norm))
                                                                        {
                                                                            d.dir_paths.push(norm);
                                                                        }
                                                                        cx.notify();
                                                                    });
                                                                });
                                                            }
                                                        }
                                                    })
                                                    .detach();
                                            })
                                    }),
                            )
                            .child(if draft.dir_paths.is_empty() {
                                div()
                                    .text_size(px(11.))
                                    .text_color(pal.ink_muted)
                                    .child("留空表示匹配任意目录；添加后仅对指定路径下的文件生效")
                                    .into_any_element()
                            } else {
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(6.))
                                    .children(draft.dir_paths.iter().cloned().enumerate().map(|(i, dir)| {
                                        let v = view.clone();
                                        let dir_rm = dir.clone();
                                        div()
                                            .px(px(8.))
                                            .py(px(3.))
                                            .rounded(px(7.))
                                            .bg(pal.subtle_bg)
                                            .border_1()
                                            .border_color(pal.border)
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(pal.ink_primary)
                                                    .child(dir),
                                            )
                                            .child(
                                                div()
                                                    .id(("rm-dir", i))
                                                    .cursor_pointer()
                                                    .text_xs()
                                                    .text_color(pal.ink_muted)
                                                    .hover(|s| s.text_color(pal.ink_primary))
                                                    .on_click(move |_, _, cx| {
                                                        v.update(cx, |this, cx| {
                                                            if let Some(d) = this.rule_draft.as_mut() {
                                                                d.dir_paths.retain(|p| p != &dir_rm);
                                                                cx.notify();
                                                            }
                                                        });
                                                    })
                                                    .child("×"),
                                            )
                                    }))
                                    .into_any_element()
                            }),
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
                                    .child("祖先目录标记文件（如 .git, Cargo.toml）"),
                            )
                            .child(Input::new(&draft.ancestors)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(div().text_xs().text_color(pal.ink_secondary).child("最小体积"))
                                    .child(Input::new(&draft.min_size)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(div().text_xs().text_color(pal.ink_secondary).child("文件数量"))
                                    .child(Input::new(&draft.file_count)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(div().text_xs().text_color(pal.ink_secondary).child("运行中进程"))
                                    .child(Input::new(&draft.proc_running)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(div().text_xs().text_color(pal.ink_secondary).child("适用场景"))
                                    .child(Input::new(&draft.profiles)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_xs().text_color(pal.ink_secondary).child("MIME 前缀"))
                            .child(Input::new(&draft.mime_prefix)),
                    )
                    .child({
                        let v = view.clone();
                        Checkbox::new("rule-zone-id")
                            .label("仅匹配互联网下载文件（NTFS Zone.Identifier ≥ 3）")
                            .checked(draft.zone_id_enabled)
                            .on_click(move |checked, _, cx| {
                                let checked = *checked;
                                v.update(cx, |this, cx| {
                                    if let Some(d) = this.rule_draft.as_mut() {
                                        d.zone_id_enabled = checked;
                                        cx.notify();
                                    }
                                });
                            })
                    }),
            )
            .into_any_element()
    }

    pub(super) fn commit_rule_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.rule_draft.clone() else {
            return;
        };
        let file_count_raw = draft.file_count.read(cx).value().trim().to_string();
        let file_count = if file_count_raw.is_empty() {
            None
        } else {
            match file_count_raw.parse::<usize>() {
                Ok(n) if n > 0 => Some(n),
                _ => {
                    self.notify_err("文件数量必须是大于 0 的整数", window, cx);
                    return;
                }
            }
        };
        let min_size_raw = draft.min_size.read(cx).value().trim().to_string();
        let proc_raw = draft.proc_running.read(cx).value().trim().to_string();
        let mime_raw = draft.mime_prefix.read(cx).value().trim().to_string();

        let mut dir_paths = draft.dir_paths.clone();
        let pending_dir = draft.dir_input.read(cx).value().trim().replace('/', "\\");
        let pending_norm = if pending_dir.len() > 3 {
            pending_dir.trim_end_matches('\\').to_string()
        } else {
            pending_dir
        };
        if !pending_norm.is_empty()
            && !dir_paths
                .iter()
                .any(|p| p.eq_ignore_ascii_case(&pending_norm))
        {
            dir_paths.push(pending_norm);
        }

        let rule = RoutingRule {
            name: draft.name.read(cx).value().trim().to_string(),
            enabled: draft.enabled,
            when_profile: split_csv(&draft.profiles.read(cx).value()),
            ext: split_csv(&draft.exts.read(cx).value()),
            dir_paths,
            dir_recursive: draft.dir_recursive,
            has_ancestor: split_csv(&draft.ancestors.read(cx).value()),
            when_process_running: (!proc_raw.is_empty()).then_some(proc_raw),
            zone_id_min: draft.zone_id_enabled.then_some(3),
            min_size: (!min_size_raw.is_empty()).then_some(min_size_raw),
            file_count,
            mime_prefix: (!mime_raw.is_empty()).then_some(mime_raw),
            action: draft.action,
            target: if draft.action == RuleAction::Open {
                draft.selected_target.clone()
            } else {
                None
            },
            candidates: if matches!(
                draft.action,
                RuleAction::FilterPicker | RuleAction::PinPicker
            ) {
                draft.selected_candidates.clone()
            } else {
                vec![]
            },
        };

        let res = match draft.editing_index {
            Some(idx) => self.actions.update_rule(idx, rule),
            None => self.actions.add_rule(rule),
        };
        match res {
            Ok(updated) => {
                self.rules = updated;
                self.close_active_drawer(cx);
                self.notify_ok("路由规则已保存", window, cx);
            }
            Err(err) => self.notify_err(err, window, cx),
        }
    }

    // ---------------- 打开抽屉：网址路由规则编辑器 ----------------

    pub(super) fn open_url_rule_editor_sheet(
        &mut self,
        editing_index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = editing_index
            .and_then(|i| self.url_rules.get(i).cloned())
            .unwrap_or(UrlRule {
                name: String::new(),
                enabled: true,
                host_glob: vec![],
                strip_query_params: vec![],
                action: RuleAction::Open,
                target: None,
                candidates: vec![],
            });

        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如：GitHub 用开发浏览器打开")
                .default_value(r.name.clone())
        });
        let host_glob = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("逗号分隔域名通配符，如 *.github.com, gitlab.internal")
                .default_value(r.host_glob.join(", "))
        });
        let strip_params = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("可选，逗号分隔，如 utm_source, spm, fbclid")
                .default_value(r.strip_query_params.join(", "))
        });
        let app_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索浏览器或目标应用…"));

        self.close_active_drawer(cx);
        self.bump_page_anim();
        self.url_rule_draft = Some(UrlRuleEditorDraft {
            editing_index,
            enabled: r.enabled,
            name: name.clone(),
            host_glob,
            strip_params,
            app_filter,
            action: r.action,
            selected_target: r.target.clone(),
            selected_candidates: r.candidates.clone(),
        });
        name.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn render_url_rule_editor_body(&self, view: Entity<Self>, cx: &App) -> AnyElement {
        let Some(draft) = self.url_rule_draft.as_ref() else {
            return div().into_any_element();
        };
        let pal = palette(self.theme);
        let filter_q = draft.app_filter.read(cx).value().to_string();
        let filtered_apps: Vec<AppEntry> = if filter_q.trim().is_empty() {
            self.apps
                .iter()
                .filter(|app| !app.hidden)
                .take(24)
                .cloned()
                .collect()
        } else {
            let pool: Vec<AppEntry> = self
                .apps
                .iter()
                .filter(|app| !app.hidden)
                .cloned()
                .collect();
            fuzzy_search_apps(&pool, filter_q.trim())
                .into_iter()
                .take(24)
                .map(|m| m.app.clone())
                .collect()
        };
        let strip_ent = draft.strip_params.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(4.))
            .child(
                div()
                    .p(px(16.))
                    .rounded(px(12.))
                    .bg(pal.surface_bg)
                    .border_1()
                    .border_color(pal.border)
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_xs().text_color(pal.ink_secondary).child("规则名称 *"))
                            .child(Input::new(&draft.name)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_xs().text_color(pal.ink_secondary).child("域名通配符 *"))
                            .child(Input::new(&draft.host_glob)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(pal.ink_secondary)
                                            .child("自动剥离追踪参数"),
                                    )
                                    .child(
                                        Button::new("fill-trackers")
                                            .xsmall()
                                            .ghost()
                                            .label("填入常见追踪参数")
                                            .on_click(move |_, window, cx| {
                                                strip_ent.update(cx, |s, cx| {
                                                    s.set_value(
                                                        "utm_source, utm_medium, utm_campaign, fbclid, gclid, spm",
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    ),
                            )
                            .child(Input::new(&draft.strip_params)),
                    ),
            )
            .child(
                div()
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
                            .child("目标浏览器 / 应用 *"),
                    )
                    .child(Input::new(&draft.app_filter).prefix(IconName::Search).cleanable(true))
                    .child(
                        div()
                            .max_h(px(180.))
                            .overflow_y_scrollbar()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .children(filtered_apps.into_iter().enumerate().map(|(i, app)| {
                                let tv = format!("app:{}", app.id);
                                let selected = draft.selected_target.as_deref() == Some(tv.as_str())
                                    || draft.selected_target.as_deref() == Some(app.id.as_str());
                                let v = view.clone();
                                div()
                                    .id(("url-pick-app", i))
                                    .px(px(8.))
                                    .py(px(6.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .bg(if selected { pal.accent_bg } else { pal.surface_bg })
                                    .border_1()
                                    .border_color(if selected {
                                        pal.accent_border
                                    } else {
                                        pal.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .on_click(move |_, _, cx| {
                                        v.update(cx, |this, cx| {
                                            if let Some(d) = this.url_rule_draft.as_mut() {
                                                d.selected_target = Some(tv.clone());
                                                cx.notify();
                                            }
                                        });
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(self.render_app_icon_box(&app.id, &app.name, 22.0, pal))
                                            .child(div().text_xs().child(app.name.clone())),
                                    )
                                    .when(selected, |row| {
                                        row.child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(pal.accent_text)
                                                .child("已选"),
                                        )
                                    })
                            })),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn commit_url_rule_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.url_rule_draft.clone() else {
            return;
        };
        let rule = UrlRule {
            name: draft.name.read(cx).value().trim().to_string(),
            enabled: draft.enabled,
            host_glob: split_csv(&draft.host_glob.read(cx).value()),
            strip_query_params: split_csv(&draft.strip_params.read(cx).value()),
            action: draft.action,
            target: draft.selected_target.clone(),
            candidates: draft.selected_candidates.clone(),
        };
        let res = match draft.editing_index {
            Some(idx) => self.actions.update_url_rule(idx, rule),
            None => self.actions.add_url_rule(rule),
        };
        match res {
            Ok(updated) => {
                self.url_rules = updated;
                self.close_active_drawer(cx);
                self.notify_ok("网址路由规则已保存", window, cx);
            }
            Err(err) => self.notify_err(err, window, cx),
        }
    }

    // ---------------- 打开抽屉：手动添加应用 ----------------
}
