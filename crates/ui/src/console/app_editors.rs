use super::*;

impl<A: ConsoleActions> ConsoleView<A> {
    fn category_input(&self, input: &Entity<InputState>, pal: Palette) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_xs()
                    .text_color(pal.ink_secondary)
                    .child("应用分类 · 选择已有分类或输入主分类/子分支（留空为其他）"),
            )
            .child(Input::new(input).cleanable(true))
            .child(div().flex().flex_wrap().gap(px(4.)).children(
                self.category_choices().enumerate().map(|(i, path)| {
                    let input = input.clone();
                    let path = path.to_owned();
                    Button::new(("assign-category", i))
                        .xsmall()
                        .label(path.clone())
                        .on_click(move |_, window, cx| {
                            input.update(cx, |s, cx| s.set_value(path.clone(), window, cx))
                        })
                }),
            ))
            .into_any_element()
    }

    pub(super) fn open_add_app_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("留空则自动使用文件名"));
        let exec_path =
            cx.new(|cx| InputState::new(window, cx).placeholder("如 C:\\Tools\\App\\app.exe"));
        let default_args =
            cx.new(|cx| InputState::new(window, cx).placeholder("可选，如 --new-window"));
        let working_dir =
            cx.new(|cx| InputState::new(window, cx).placeholder("可选，留空沿用目标文件所在目录"));
        let aliases =
            cx.new(|cx| InputState::new(window, cx).placeholder("逗号分隔，如 code, 编辑器"));

        self.close_active_drawer(cx);
        self.bump_page_anim();
        self.app_add_draft = Some(AppAddDraft {
            category: cx.new(|cx| InputState::new(window, cx).placeholder("如 代码与文本/编辑器").default_value(self.category_filter.clone().unwrap_or_default())),
            name,
            exec_path: exec_path.clone(),
            default_args,
            working_dir,
            aliases,
        });
        exec_path.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn render_add_app_body(&self, _cx: &App) -> AnyElement {
        let Some(draft) = self.app_add_draft.as_ref() else {
            return div().into_any_element();
        };
        let pal = palette(self.theme);
        let exec_ent = draft.exec_path.clone();
        let name_ent = draft.name.clone();
        let cwd_ent = draft.working_dir.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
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
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child("可执行文件路径 *"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(Input::new(&draft.exec_path)),
                                    )
                                    .child(div().flex_shrink_0().child(
                                        Button::new("browse-add-exe").label("浏览…").on_click(
                                            move |_, window, cx| {
                                                let receiver =
                                                    cx.prompt_for_paths(PathPromptOptions {
                                                        files: true,
                                                        directories: false,
                                                        multiple: false,
                                                        prompt: Some("选择应用程序".into()),
                                                    });
                                                let exec_ent = exec_ent.clone();
                                                let name_ent = name_ent.clone();
                                                window
                                                    .spawn(cx, async move |cx| {
                                                        if let Ok(Ok(Some(paths))) = receiver.await
                                                            && let Some(p) =
                                                                paths.into_iter().next()
                                                        {
                                                            let path_str =
                                                                p.to_string_lossy().into_owned();
                                                            let stem = p
                                                                .file_stem()
                                                                .and_then(|s| s.to_str())
                                                                .unwrap_or("")
                                                                .to_string();
                                                            let _ = cx.update(|window, cx| {
                                                                exec_ent.update(cx, |s, cx| {
                                                                    s.set_value(
                                                                        path_str, window, cx,
                                                                    );
                                                                });
                                                                if name_ent
                                                                    .read(cx)
                                                                    .value()
                                                                    .trim()
                                                                    .is_empty()
                                                                    && !stem.is_empty()
                                                                {
                                                                    name_ent.update(cx, |s, cx| {
                                                                        s.set_value(
                                                                            stem, window, cx,
                                                                        );
                                                                    });
                                                                }
                                                            });
                                                        }
                                                    })
                                                    .detach();
                                            },
                                        ),
                                    )),
                            ),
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
                                    .child("显示名称"),
                            )
                            .child(Input::new(&draft.name)),
                    )
                    .child(self.category_input(&draft.category, pal))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child("搜索别名"),
                            )
                            .child(Input::new(&draft.aliases)),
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
                    .gap(px(10.))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.ink_secondary)
                            .child("高级启动选项（可选）"),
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
                                    .child("默认启动参数"),
                            )
                            .child(Input::new(&draft.default_args)),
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
                                    .child("工作目录"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(Input::new(&draft.working_dir)),
                                    )
                                    .child(div().flex_shrink_0().child(
                                        Button::new("browse-add-cwd").label("浏览…").on_click(
                                            move |_, window, cx| {
                                                let receiver =
                                                    cx.prompt_for_paths(PathPromptOptions {
                                                        files: false,
                                                        directories: true,
                                                        multiple: false,
                                                        prompt: Some("选择工作目录".into()),
                                                    });
                                                let cwd_ent = cwd_ent.clone();
                                                window
                                                    .spawn(cx, async move |cx| {
                                                        if let Ok(Ok(Some(paths))) = receiver.await
                                                            && let Some(p) =
                                                                paths.into_iter().next()
                                                        {
                                                            let s =
                                                                p.to_string_lossy().into_owned();
                                                            let _ = cx.update(|window, cx| {
                                                                cwd_ent.update(cx, |st, cx| {
                                                                    st.set_value(s, window, cx);
                                                                });
                                                            });
                                                        }
                                                    })
                                                    .detach();
                                            },
                                        ),
                                    )),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn commit_add_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.app_add_draft.clone() else {
            return;
        };
        let input = NewAppInput {
            category: draft.category.read(cx).value().to_string(),
            name: draft.name.read(cx).value().to_string(),
            exec_path: draft.exec_path.read(cx).value().to_string(),
            default_args_raw: draft.default_args.read(cx).value().to_string(),
            working_dir: draft.working_dir.read(cx).value().to_string(),
            aliases_csv: draft.aliases.read(cx).value().to_string(),
        };
        match self.actions.add_manual_app(input) {
            Ok((apps, new_icons)) => {
                self.apps = apps;
                self.icons.extend(cached_icons_into_images(new_icons));
                self.remember_app_categories();
                self.app_add_draft = None;
                self.notify_ok("已添加应用到应用库", window, cx);
                cx.notify();
            }
            Err(err) => self.notify_err(err, window, cx),
        }
    }

    // ---------------- 打开抽屉：完整编辑应用 + 多启动方案 ----------------

    pub(super) fn open_edit_app_sheet(
        &mut self,
        app_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(app) = self.apps.iter().find(|a| a.id == app_id).cloned() else {
            return;
        };
        let name = cx.new(|cx| InputState::new(window, cx).default_value(app.name.clone()));
        let exec_path = cx.new(|cx| {
            InputState::new(window, cx).default_value(app.exec_path.to_string_lossy().into_owned())
        });
        let default_args = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("如 --new-window")
                .default_value(shell_quote_args(&app.default_args))
        });
        let working_dir = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("留空沿用目标文件目录")
                .default_value(
                    app.working_dir
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                )
        });
        let aliases = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("逗号分隔")
                .default_value(app.aliases.join(", "))
        });

        let prof_label =
            cx.new(|cx| InputState::new(window, cx).placeholder("方案名称，如：新窗口 / 隐身模式"));
        let prof_args =
            cx.new(|cx| InputState::new(window, cx).placeholder("启动参数，如 --incognito {path}"));
        let prof_cwd = cx.new(|cx| InputState::new(window, cx).placeholder("可选工作目录"));

        self.close_active_drawer(cx);
        self.bump_page_anim();
        self.app_edit_draft = Some(AppEditDraft {
            category: cx.new(|cx| InputState::new(window, cx).default_value(app.category.clone())),
            app_id: app.id.clone(),
            name,
            exec_path,
            default_args,
            working_dir,
            aliases,
            editing_profile_key: None,
            prof_label,
            prof_args,
            prof_cwd,
            prof_elevate: false,
            prof_multi_file: MultiFileStrategy::Merge,
        });
        cx.notify();
    }

    pub(super) fn render_edit_app_body(&self, view: Entity<Self>, _cx: &App) -> AnyElement {
        let Some(draft) = self.app_edit_draft.as_ref() else {
            return div().into_any_element();
        };
        let pal = palette(self.theme);
        let app_profiles: Vec<(String, LaunchProfile)> = self
            .profiles
            .iter()
            .filter(|(_, p)| p.app_id == draft.app_id)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();

        let v_add_prof = view.clone();
        let v_cancel_prof = view.clone();
        let edit_exec_ent = draft.exec_path.clone();
        let edit_cwd_ent = draft.working_dir.clone();
        let edit_prof_cwd_ent = draft.prof_cwd.clone();
        let editing_key = draft.editing_profile_key.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(4.))
            // 基础属性编辑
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
                            .child("应用属性（支持全字段修改）"),
                    )
                    .child(self.category_input(&draft.category, pal))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(pal.ink_secondary)
                                    .child("显示名称"),
                            )
                            .child(Input::new(&draft.name)),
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
                                    .child("可执行文件路径"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(Input::new(&draft.exec_path)),
                                    )
                                    .child(div().flex_shrink_0().child(
                                        Button::new("browse-edit-exe").label("浏览…").on_click(
                                            move |_, window, cx| {
                                                let receiver =
                                                    cx.prompt_for_paths(PathPromptOptions {
                                                        files: true,
                                                        directories: false,
                                                        multiple: false,
                                                        prompt: Some("选择应用程序".into()),
                                                    });
                                                let exec_ent = edit_exec_ent.clone();
                                                window
                                                    .spawn(cx, async move |cx| {
                                                        if let Ok(Ok(Some(paths))) = receiver.await
                                                            && let Some(p) =
                                                                paths.into_iter().next()
                                                        {
                                                            let s =
                                                                p.to_string_lossy().into_owned();
                                                            let _ = cx.update(|window, cx| {
                                                                exec_ent.update(cx, |st, cx| {
                                                                    st.set_value(s, window, cx);
                                                                });
                                                            });
                                                        }
                                                    })
                                                    .detach();
                                            },
                                        ),
                                    )),
                            ),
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
                                    .child("默认启动参数"),
                            )
                            .child(Input::new(&draft.default_args)),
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
                                    .child("工作目录"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(Input::new(&draft.working_dir)),
                                    )
                                    .child(div().flex_shrink_0().child(
                                        Button::new("browse-edit-cwd").label("浏览…").on_click(
                                            move |_, window, cx| {
                                                let receiver =
                                                    cx.prompt_for_paths(PathPromptOptions {
                                                        files: false,
                                                        directories: true,
                                                        multiple: false,
                                                        prompt: Some("选择工作目录".into()),
                                                    });
                                                let cwd_ent = edit_cwd_ent.clone();
                                                window
                                                    .spawn(cx, async move |cx| {
                                                        if let Ok(Ok(Some(paths))) = receiver.await
                                                            && let Some(p) =
                                                                paths.into_iter().next()
                                                        {
                                                            let s =
                                                                p.to_string_lossy().into_owned();
                                                            let _ = cx.update(|window, cx| {
                                                                cwd_ent.update(cx, |st, cx| {
                                                                    st.set_value(s, window, cx);
                                                                });
                                                            });
                                                        }
                                                    })
                                                    .detach();
                                            },
                                        ),
                                    )),
                            ),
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
                                    .child("搜索别名（逗号分隔）"),
                            )
                            .child(Input::new(&draft.aliases)),
                    ),
            )
            // 多启动方案（LaunchProfile）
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
                            .child(format!("多启动方案（当前 {} 个）", app_profiles.len())),
                    )
                    .when(!app_profiles.is_empty(), |el| {
                        el.child(
                            div().flex().flex_col().gap(px(6.)).children(
                                app_profiles
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (key, prof))| {
                                        let v_run = view.clone();
                                        let v_edit = view.clone();
                                        let v_rm = view.clone();
                                        let k_run = key.clone();
                                        let k_edit = key.clone();
                                        let k_rm = key.clone();
                                        let prof_for_edit = prof.clone();
                                        let is_editing = editing_key.as_deref() == Some(key.as_str());
                                        let aid = prof.app_id.clone();
                                        div()
                                            .p(px(8.))
                                            .rounded(px(8.))
                                            .bg(if is_editing { pal.subtle_bg } else { pal.surface_bg })
                                            .border_1()
                                            .border_color(if is_editing {
                                                pal.primary_bg
                                            } else {
                                                pal.border_subtle
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child(format!(
                                                                "{} · {}{}",
                                                                prof.label,
                                                                multi_file_label(prof.multi_file),
                                                                if prof.elevate {
                                                                    " · 管理员"
                                                                } else {
                                                                    ""
                                                                }
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(pal.ink_muted)
                                                            .truncate()
                                                            .child(if prof.args.is_empty() {
                                                                "无额外参数".to_string()
                                                            } else {
                                                                shell_quote_args(&prof.args)
                                                            }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.))
                                                    .child(
                                                        Button::new(("prof-edit", i))
                                                            .xsmall()
                                                            .label("编辑")
                                                            .tooltip("加载到下方表单修改此启动方案")
                                                            .on_click(move |_, window, cx| {
                                                                v_edit.update(cx, |this, cx| {
                                                                    this.load_profile_into_draft(
                                                                        &k_edit,
                                                                        &prof_for_edit,
                                                                        window,
                                                                        cx,
                                                                    );
                                                                });
                                                            }),
                                                    )
                                                    .child(
                                                        Button::new(("prof-run", i))
                                                            .xsmall()
                                                            .label("测试")
                                                            .tooltip(
                                                                "使用此启动方案的参数直接启动测试",
                                                            )
                                                            .on_click(move |_, window, cx| {
                                                                v_run.update(cx, |this, cx| {
                                                                    if let Err(err) = this
                                                                        .actions
                                                                        .launch_app_directly(
                                                                            &aid,
                                                                            Some(&k_run),
                                                                        )
                                                                    {
                                                                        this.notify_err(
                                                                            err, window, cx,
                                                                        );
                                                                    }
                                                                });
                                                            }),
                                                    )
                                                    .child(
                                                        Button::new(("prof-del", i))
                                                            .xsmall()
                                                            .danger()
                                                            .label("删")
                                                            .tooltip("删除此启动方案")
                                                            .on_click(move |_, window, cx| {
                                                                v_rm.update(cx, |this, cx| {
                                                                    match this
                                                                        .actions
                                                                        .delete_launch_profile(
                                                                            &k_rm,
                                                                        ) {
                                                                        Ok(profs) => {
                                                                            this.profiles = profs;
                                                                            if this
                                                                                .app_edit_draft
                                                                                .as_ref()
                                                                                .and_then(|d| {
                                                                                    d.editing_profile_key
                                                                                        .as_deref()
                                                                                })
                                                                                == Some(k_rm.as_str())
                                                                            {
                                                                                this.reset_profile_draft(
                                                                                    window, cx,
                                                                                );
                                                                            }
                                                                            this.notify_ok(
                                                                                "已删除启动方案",
                                                                                window,
                                                                                cx,
                                                                            );
                                                                            cx.notify();
                                                                        }
                                                                        Err(err) => this
                                                                            .notify_err(
                                                                                err, window, cx,
                                                                            ),
                                                                    }
                                                                });
                                                            }),
                                                    ),
                                            )
                                    }),
                            ),
                        )
                    })
                    .child(
                        div()
                            .pt(px(6.))
                            .border_t_1()
                            .border_color(pal.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if editing_key.is_some() {
                                        pal.ink_primary
                                    } else {
                                        pal.ink_secondary
                                    })
                                    .child(if editing_key.is_some() {
                                        "编辑启动方案（保存将保留原方案标识）"
                                    } else {
                                        "新增启动方案"
                                    }),
                            )
                            .child(Input::new(&draft.prof_label))
                            .child(Input::new(&draft.prof_args))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(Input::new(&draft.prof_cwd)),
                                    )
                                    .child(div().flex_shrink_0().child(
                                        Button::new("browse-prof-cwd").label("浏览…").on_click(
                                            move |_, window, cx| {
                                                let receiver =
                                                    cx.prompt_for_paths(PathPromptOptions {
                                                        files: false,
                                                        directories: true,
                                                        multiple: false,
                                                        prompt: Some("选择启动方案工作目录".into()),
                                                    });
                                                let cwd_ent = edit_prof_cwd_ent.clone();
                                                window
                                                    .spawn(cx, async move |cx| {
                                                        if let Ok(Ok(Some(paths))) = receiver.await
                                                            && let Some(p) =
                                                                paths.into_iter().next()
                                                        {
                                                            let s =
                                                                p.to_string_lossy().into_owned();
                                                            let _ = cx.update(|window, cx| {
                                                                cwd_ent.update(cx, |st, cx| {
                                                                    st.set_value(s, window, cx);
                                                                });
                                                            });
                                                        }
                                                    })
                                                    .detach();
                                            },
                                        ),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child({
                                        let v = view.clone();
                                        Checkbox::new("prof-elev")
                                            .label("管理员提权")
                                            .checked(draft.prof_elevate)
                                            .on_click(move |checked, _, cx| {
                                                let c = *checked;
                                                v.update(cx, |this, cx| {
                                                    if let Some(d) = this.app_edit_draft.as_mut() {
                                                        d.prof_elevate = c;
                                                        cx.notify();
                                                    }
                                                });
                                            })
                                    })
                                    .child(
                                        div().flex().gap(px(4.)).children(
                                            [
                                                MultiFileStrategy::Merge,
                                                MultiFileStrategy::Separate,
                                                MultiFileStrategy::M3u8,
                                            ]
                                            .into_iter()
                                            .enumerate()
                                            .map(
                                                |(i, mf)| {
                                                    let v = view.clone();
                                                    Button::new(("prof-mf", i))
                                                        .xsmall()
                                                        .label(multi_file_label(mf))
                                                        .when(draft.prof_multi_file == mf, |b| {
                                                            b.primary()
                                                        })
                                                        .on_click(move |_, _, cx| {
                                                            v.update(cx, |this, cx| {
                                                                if let Some(d) =
                                                                    this.app_edit_draft.as_mut()
                                                                {
                                                                    d.prof_multi_file = mf;
                                                                    cx.notify();
                                                                }
                                                            });
                                                        })
                                                },
                                            ),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap(px(6.))
                                    .when(editing_key.is_some(), |el| {
                                        el.child(
                                            Button::new("prof-cancel-btn")
                                                .small()
                                                .ghost()
                                                .label("取消编辑")
                                                .on_click(move |_, window, cx| {
                                                    v_cancel_prof.update(cx, |this, cx| {
                                                        this.reset_profile_draft(window, cx);
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                    })
                                    .child(
                                        Button::new("prof-add-btn")
                                            .small()
                                            .when(editing_key.is_some(), |b| b.primary())
                                            .label(if editing_key.is_some() {
                                                "更新启动方案"
                                            } else {
                                                "保存新启动方案"
                                            })
                                            .on_click(move |_, window, cx| {
                                                v_add_prof.update(cx, |this, cx| {
                                                    this.commit_profile(window, cx);
                                                });
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn commit_edit_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.app_edit_draft.clone() else {
            return;
        };
        let input = EditAppInput {
            category: draft.category.read(cx).value().to_string(),
            app_id: draft.app_id,
            name: draft.name.read(cx).value().to_string(),
            exec_path: draft.exec_path.read(cx).value().to_string(),
            default_args_raw: draft.default_args.read(cx).value().to_string(),
            working_dir: draft.working_dir.read(cx).value().to_string(),
            aliases_csv: draft.aliases.read(cx).value().to_string(),
        };
        match self.actions.update_app(input) {
            Ok((apps, new_icons, profiles)) => {
                self.apps = apps;
                self.profiles = profiles;
                self.icons.extend(cached_icons_into_images(new_icons));
                self.remember_app_categories();
                self.app_edit_draft = None;
                self.notify_ok("应用信息已更新", window, cx);
                cx.notify();
            }
            Err(err) => self.notify_err(err, window, cx),
        }
    }

    fn load_profile_into_draft(
        &mut self,
        key: &str,
        prof: &LaunchProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.app_edit_draft.as_mut() else {
            return;
        };
        draft.editing_profile_key = Some(key.to_string());
        draft.prof_elevate = prof.elevate;
        draft.prof_multi_file = prof.multi_file;
        let label = prof.label.clone();
        let args = shell_quote_args(&prof.args);
        let cwd = prof.cwd.clone().unwrap_or_default();
        let prof_label = draft.prof_label.clone();
        let prof_args = draft.prof_args.clone();
        let prof_cwd = draft.prof_cwd.clone();
        prof_label.update(cx, |s, cx| s.set_value(label, window, cx));
        prof_args.update(cx, |s, cx| s.set_value(args, window, cx));
        prof_cwd.update(cx, |s, cx| s.set_value(cwd, window, cx));
        cx.notify();
    }

    fn reset_profile_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.app_edit_draft.as_mut() else {
            return;
        };
        draft.editing_profile_key = None;
        draft.prof_elevate = false;
        draft.prof_multi_file = MultiFileStrategy::Merge;
        let prof_label = draft.prof_label.clone();
        let prof_args = draft.prof_args.clone();
        let prof_cwd = draft.prof_cwd.clone();
        prof_label.update(cx, |s, cx| s.set_value("", window, cx));
        prof_args.update(cx, |s, cx| s.set_value("", window, cx));
        prof_cwd.update(cx, |s, cx| s.set_value("", window, cx));
    }

    fn commit_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.app_edit_draft.clone() else {
            return;
        };
        let label = draft.prof_label.read(cx).value().trim().to_string();
        if label.is_empty() {
            self.notify_err("请填写启动方案名称", window, cx);
            return;
        }
        let args_raw = draft.prof_args.read(cx).value().trim().to_string();
        let args = if args_raw.is_empty() {
            vec![]
        } else {
            match pylaios_discovery::parse_windows_args(&args_raw) {
                Ok(v) => v,
                Err(e) => {
                    self.notify_err(format!("参数格式错误：{e}"), window, cx);
                    return;
                }
            }
        };
        let cwd_raw = draft.prof_cwd.read(cx).value().trim().to_string();
        let is_updating = draft.editing_profile_key.is_some();
        let key = if let Some(existing) = draft.editing_profile_key.clone() {
            existing
        } else {
            let slug: String = label
                .chars()
                .filter(|c| c.is_alphanumeric())
                .take(12)
                .collect();
            let base = format!(
                "{}_{}",
                draft.app_id.chars().take(8).collect::<String>(),
                if slug.is_empty() {
                    "profile".to_string()
                } else {
                    slug
                }
            );
            if !self.profiles.contains_key(&base) {
                base
            } else {
                let mut n = 2usize;
                loop {
                    let cand = format!("{base}_{n}");
                    if !self.profiles.contains_key(&cand) {
                        break cand;
                    }
                    n += 1;
                }
            }
        };
        let existing_env = self
            .profiles
            .get(&key)
            .map(|p| p.env.clone())
            .unwrap_or_default();
        let profile = LaunchProfile {
            app_id: draft.app_id.clone(),
            label,
            args,
            cwd: (!cwd_raw.is_empty()).then_some(cwd_raw),
            env: existing_env,
            elevate: draft.prof_elevate,
            multi_file: draft.prof_multi_file,
        };
        match self.actions.save_launch_profile(key, profile) {
            Ok(profs) => {
                self.profiles = profs;
                self.reset_profile_draft(window, cx);
                self.notify_ok(
                    if is_updating {
                        "已更新启动方案"
                    } else {
                        "已保存启动方案"
                    },
                    window,
                    cx,
                );
                cx.notify();
            }
            Err(err) => self.notify_err(err, window, cx),
        }
    }

    // ---------------- 页面渲染：左侧边栏 ----------------
}
