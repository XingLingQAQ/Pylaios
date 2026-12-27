use super::*;

pub(super) fn category_tag(path: &str, pal: Palette) -> impl IntoElement {
    div()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(6.))
        .bg(pal.accent_bg)
        .text_size(px(10.5))
        .text_color(pal.accent_text)
        .max_w(px(156.))
        .truncate()
        .child(path.to_owned())
}

impl<A: ConsoleActions> ConsoleView<A> {
    pub(super) fn category_choices(&self) -> impl Iterator<Item = &str> {
        category::BUILTINS
            .into_iter()
            .chain(self.custom_categories.iter().map(String::as_str))
    }

    pub(super) fn remember_app_categories(&mut self) {
        self.custom_categories = category::custom_paths(
            self.custom_categories
                .iter()
                .map(String::as_str)
                .chain(self.apps.iter().map(|a| a.category.as_str())),
        );
    }

    pub(super) fn render_category_bar(
        &self,
        visible: &[usize],
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut counts = HashMap::<&str, usize>::new();
        for &i in visible {
            let path = self.apps[i].category.as_str();
            *counts.entry(path).or_default() += 1;
            if path.contains('/') {
                *counts.entry(category::root(path)).or_default() += 1;
            }
        }
        let selected = self.category_filter.as_deref();
        let parent = selected.map(category::root);
        let pill = |i: usize, path: Option<&str>, label: &str, active: bool| {
            let count = path.map_or(visible.len(), |p| counts.get(p).copied().unwrap_or(0));
            let next = path.map(str::to_owned);
            div()
                .id(("category-filter", i))
                .cursor_pointer()
                .rounded(px(99.))
                .px(px(9.))
                .py(px(3.))
                .bg(if active {
                    pal.primary_bg
                } else {
                    pal.subtle_bg
                })
                .text_color(if active {
                    pal.primary_fg
                } else {
                    pal.ink_secondary
                })
                .text_size(px(11.5))
                .max_w(px(190.))
                .truncate()
                .hover(|s| {
                    if active {
                        s.opacity(0.86)
                    } else {
                        s.bg(pal.hover_bg)
                    }
                })
                .child(format!("{label}  {count}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.category_filter = next.clone();
                    this.bump_list_anim();
                    cx.notify();
                }))
        };
        let mut mains = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(5.))
            .child(pill(0, None, "全部分类", selected.is_none()));
        let mut branches = div().flex().flex_wrap().items_center().gap(px(5.));
        let mut has_branches = false;
        for (i, path) in self.category_choices().enumerate() {
            if let Some((root, child)) = path.split_once('/') {
                if Some(root) == parent {
                    if !has_branches {
                        branches =
                            branches.child(pill(1, Some(root), "全部分支", selected == parent));
                        has_branches = true;
                    }
                    branches =
                        branches.child(pill(i + 2, Some(path), child, selected == Some(path)));
                }
            } else if counts.contains_key(path)
                || parent == Some(path)
                || !category::BUILTINS.contains(&path)
                || self
                    .custom_categories
                    .iter()
                    .any(|p| category::root(p) == path)
            {
                mains = mains.child(pill(i + 2, Some(path), path, parent == Some(path)));
            }
        }
        mains = mains.child(
            Button::new("manage-categories")
                .xsmall()
                .ghost()
                .label("+ 分类")
                .tooltip("管理分类 / 新建分支")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_active_drawer(cx);
                    let initial = this
                        .category_filter
                        .as_deref()
                        .map(|p| format!("{}/", category::root(p)))
                        .unwrap_or_default();
                    let input = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("如 代码与文本/编辑器")
                            .default_value(initial)
                    });
                    input.focus_handle(cx).focus(window, cx);
                    this.category_draft = Some(CategoryDraft {
                        input,
                        editing: None,
                    });
                    this.bump_page_anim();
                    cx.notify();
                })),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(mains)
            .when(has_branches, |el| el.child(branches))
            .into_any_element()
    }

    pub(super) fn render_category_manager(
        &self,
        draft: &CategoryDraft,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let editing = draft.editing.as_deref();
        div().flex().flex_col().gap(px(12.))
            .child(div().text_sm().child(editing.map_or_else(|| "新建分类或分支".into(), |s| format!("重命名 · {s}"))))
            .child(Input::new(&draft.input).cleanable(true))
            .child(div().flex().items_center().gap(px(8.))
                .child(Button::new("category-reset").xsmall().label("切换到新建").on_click(cx.listener(|this, _, window, cx| {
                    if let Some(d) = &mut this.category_draft {
                        d.editing = None;
                        d.input.update(cx, |s, cx| s.set_value("", window, cx));
                        cx.notify();
                    }
                })))
                .when(editing.is_some(), |row| row.child(Button::new("delete-category").danger().xsmall().label("删除所选分类及分支")
                    .on_click(cx.listener(|this, _, window, cx| this.commit_category(true, window, cx))))))
            .child(div().text_xs().text_color(pal.ink_muted).child("选择自定义分类以重命名或删除。删除后应用回到父分类或其他；失去全部候选的规则将停用。"))
            .child(div().flex().flex_wrap().gap(px(6.)).children(self.custom_categories.iter().cloned().enumerate().map(|(i, path)| {
                Button::new(("edit-category", i)).small().label(path.clone()).when(editing == Some(path.as_str()), |b| b.primary())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(d) = &mut this.category_draft {
                            d.editing = Some(path.clone());
                            d.input.update(cx, |s, cx| s.set_value(path.clone(), window, cx));
                            cx.notify();
                        }
                    }))
            })))
            .child(div().text_xs().text_color(pal.ink_muted).child("快速新建分支 · 选择父分类"))
            .child(div().flex().flex_wrap().gap(px(6.)).children(self.category_choices().filter(|p| !p.contains('/')).enumerate().map(|(i, path)| {
                let next = format!("{path}/");
                Button::new(("category-parent", i)).xsmall().label(path.to_owned()).on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(d) = &mut this.category_draft {
                        d.editing = None;
                        d.input.update(cx, |s, cx| s.set_value(next.clone(), window, cx));
                        d.input.focus_handle(cx).focus(window, cx);
                        cx.notify();
                    }
                }))
            }))).into_any_element()
    }

    pub(super) fn commit_category(
        &mut self,
        delete: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = &self.category_draft else {
            return;
        };
        let change = if delete {
            let Some(path) = draft.editing.clone() else {
                return;
            };
            CategoryChange::Delete(path)
        } else {
            let Some(to) = category::parse_category(&draft.input.read(cx).value()) else {
                self.notify_err("请输入主分类或主分类/子分支", window, cx);
                return;
            };
            match draft.editing.clone() {
                Some(from) => CategoryChange::Rename { from, to },
                None => CategoryChange::Add(to),
            }
        };
        match self.actions.change_category(change) {
            Ok((cfg, apps)) => {
                self.custom_categories = cfg.custom_categories;
                self.rules = cfg.rules;
                self.url_rules = cfg.url_rules;
                self.apps = apps;
                self.category_filter = None;
                self.close_active_drawer(cx);
                self.notify_ok("分类已更新", window, cx);
            }
            Err(err) => self.notify_err(err, window, cx),
        }
    }
}
