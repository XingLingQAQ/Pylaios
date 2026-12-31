use super::*;
use crate::window::scroll::AppScroll;
use gpui_kit::component::v_virtual_list;
use pylaios_core::AppSourceKind;
use pylaios_discovery::scanner::parse_windows_args;
use pylaios_executor::join_windows_args;
use std::rc::Rc;
#[derive(Default)]
pub(super) struct Apps {
    pub edit: Option<String>,
    displayed: Option<String>,
    initial: Vec<(&'static str, String)>,
    aliases: Vec<String>,
    total: usize,
    last_total: Option<usize>,
    old_total: usize,
    pub category: String,
    pub rename: String,
    grid: bool,
    last_layout: Option<usize>,
    labels: f32,
    cols: usize,
    rows_grid: bool,
    scale: Option<f32>,
    filter: usize,
    groups: Vec<(String, Vec<usize>)>,
    rows: Vec<(String, Vec<usize>)>,
    list: AppScroll,
    row_sizes: Rc<Vec<Size<Pixels>>>,
    counts: [usize; 4],
    cats: Vec<(String, usize)>,
    profiles: HashMap<usize, usize>,
    profile_key: String,
    env: Vec<String>,
    multi: usize,
    elevate: bool,
    remove: String,
}
// Only tokenize new input. Existing aliases are opaque strings, even if
// they contain spaces, commas or quotes from an older configuration.
fn append_aliases(aliases: &mut Vec<String>, draft: &str) {
    for name in draft.split(|c: char| c.is_whitespace() || matches!(c, ',' | '，')) {
        if !name.is_empty() && !aliases.iter().any(|v| v == name) {
            aliases.push(name.into());
        }
    }
}

// CommandLineToArgvW accepts an unterminated string. In the editor this
// usually means a pasted path would silently swallow the next argument.
fn unclosed_quote(raw: &str) -> bool {
    let mut quoted = false;
    let mut escaped = false;
    for ch in raw.chars() {
        if ch == '"' && !escaped {
            quoted = !quoted;
        }
        escaped = ch == '\\' && !escaped;
    }
    quoted
}

fn app_row_height(grid: bool, heading: bool) -> Pixels {
    px(if grid { 110. } else { 56. }) + if heading { px(40.) } else { px(0.) }
}

// Match GPUI's per-row device-pixel quantization when changing layouts.
fn snapped(height: Pixels, scale: f32) -> Pixels {
    px((f32::from(height) * scale - 0.5).ceil() / scale)
}

fn anchored_y(
    old: &[(String, Vec<usize>)],
    sizes: &[Size<Pixels>],
    old_scale: f32,
    mut y: Pixels,
    new: &[(String, Vec<usize>)],
    new_sizes: &[Size<Pixels>],
    scale: f32,
) -> Pixels {
    for ((_, apps), size) in old.iter().zip(sizes) {
        let height = snapped(size.height, old_scale);
        if y >= height {
            y -= height;
            continue;
        }
        let Some(app) = apps.first() else { break };
        if let Some(i) = new.iter().position(|(_, apps)| apps.contains(app)) {
            let top: Pixels = new_sizes[..i]
                .iter()
                .map(|s| snapped(s.height, scale))
                .sum();
            return top + y.clamp(px(0.), snapped(new_sizes[i].height, scale) - px(1.));
        }
        break;
    }
    px(0.)
}

impl Screen {
    pub(super) fn categories(&self) -> Vec<String> {
        let mut cats: Vec<_> = category::BUILTINS.into_iter().map(String::from).collect();
        for c in arr(&self.data["config"]["custom_categories"])
            .iter()
            .map(s)
            .chain(self.lib.apps.iter().map(|a| a.category.as_str()))
        {
            let root = category::root(c);
            if !cats.iter().any(|v| v == root) {
                cats.push(root.into());
            }
            if root != c && !cats.iter().any(|v| v == c) {
                let i = cats
                    .iter()
                    .rposition(|v| category::root(v) == root)
                    .unwrap();
                cats.insert(i + 1, c.to_owned());
            }
        }
        cats
    }
    pub(in crate::window) fn app_filter(&mut self) {
        let mut profiles = HashMap::new();
        for (_, p) in self.profiles() {
            if let Some(i) = self.lib.find(s(&p["app_id"])) {
                *profiles.entry(i).or_insert(0) += 1;
            }
        }
        // Rebuild counts and category buckets only when the library, profiles
        // or active tab changes, never for each keystroke or grid resize.
        let mut totals = HashMap::<&str, usize>::new();
        let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut counts = [0; 4];
        for (i, a) in self.lib.apps.iter().enumerate() {
            let flags = [
                !a.hidden,
                !a.hidden && a.source == AppSourceKind::Manual,
                !a.hidden && profiles.contains_key(&i),
                a.hidden,
            ];
            for (j, on) in flags.iter().enumerate() {
                counts[j] += usize::from(*on);
            }
            if flags[self.console.apps.filter] {
                let root = category::root(&a.category);
                *totals.entry(root).or_default() += 1;
                if root != a.category {
                    *totals.entry(&a.category).or_default() += 1;
                }
                groups.entry(root).or_default().push(i);
            }
        }
        let cats: Vec<_> = self
            .categories()
            .into_iter()
            .map(|c| {
                let n = totals.get(c.as_str()).copied().unwrap_or(0);
                (c, n)
            })
            .collect();
        let state = &mut self.console.apps;
        state.groups = cats
            .iter()
            .filter_map(|(c, _)| groups.remove(c.as_str()).map(|group| (c.clone(), group)))
            .collect();
        state.profiles = profiles;
        state.cats = cats;
        state.counts = counts;
        self.app_results();
    }
    pub(in crate::window) fn app_results(&mut self) {
        self.rebuild_app_rows(None);
    }
    fn rebuild_app_rows(&mut self, anchor_scale: Option<f32>) {
        let q = self.val("apps").trim().to_lowercase();
        let state = &self.console.apps;
        let cols = if state.grid { state.cols.max(1) } else { 1 };
        let mut rows = vec![];
        for (c, group) in &state.groups {
            if !state.category.is_empty() && c != category::root(&state.category) {
                continue;
            }
            let mut count = 0usize;
            for &i in group {
                if !state.category.is_empty()
                    && !category::contains(&state.category, &self.lib.apps[i].category)
                    || !q.is_empty() && !self.lib.matches(i, &q)
                {
                    continue;
                }
                if count.is_multiple_of(cols) {
                    let title = if count == 0 && state.category.is_empty() {
                        c.clone()
                    } else {
                        String::new()
                    };
                    rows.push((title, Vec::with_capacity(cols)));
                }
                rows.last_mut().unwrap().1.push(i);
                count += 1;
            }
        }
        let sizes = rows
            .iter()
            .map(|(heading, _)| size(px(0.), app_row_height(state.grid, !heading.is_empty())))
            .collect::<Vec<_>>();
        let scroll_y = anchor_scale.map_or(px(0.), |scale| {
            anchored_y(
                &state.rows,
                &state.row_sizes,
                state.scale.unwrap_or(scale),
                -state.list.handle().offset().y,
                &rows,
                &sizes,
                scale,
            )
        });
        let state = &mut self.console.apps;
        state.list.set_y(-scroll_y);
        state.row_sizes = Rc::new(sizes);
        state.rows_grid = state.grid;
        state.total = rows.iter().map(|(_, r)| r.len()).sum();
        state.rows = rows;
    }
    pub(super) fn edit_app(&mut self, id: &str) {
        let a = self.lib.ids.get(id).map(|&i| &self.lib.apps[i]);
        let fields = vec![
            ("app.name", a.map(|a| a.name.clone()).unwrap_or_default()),
            (
                "app.path",
                a.map(|a| a.exec_path.display().to_string())
                    .unwrap_or_default(),
            ),
            (
                "app.cwd",
                a.and_then(|a| a.working_dir.as_ref())
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
            (
                "app.args",
                a.map(|a| join_windows_args(&a.default_args))
                    .unwrap_or_default(),
            ),
            (
                "app.cat",
                a.map(|a| a.category.as_str())
                    .unwrap_or(category::OTHER)
                    .to_owned(),
            ),
        ];
        self.console.apps.aliases = a.map(|a| a.aliases.clone()).unwrap_or_default();
        self.set("app.aliases", "");
        for (key, v) in &fields {
            self.set(key, v);
        }
        self.console.apps.initial = fields;
        self.console.apps.edit = Some(id.into());
        self.console.menu.clear();
        if id.is_empty() {
            self.focus_next = Some("app.path".into());
        }
    }
    pub(in crate::window) fn commit_aliases(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(draft) = self.values.get_mut("app.aliases").filter(|s| !s.is_empty()) else {
            return;
        };
        append_aliases(&mut self.console.apps.aliases, draft);
        draft.clear();
        // Keep the same input entity and focus, including on rapid comma entry.
        if let Some((input, _)) = self.inputs.get("app.aliases") {
            input.update(cx, |input, cx| input.set_value("", w, cx));
        }
    }
    pub(super) fn remove_last_alias(&mut self, w: &Window, cx: &Cx) -> bool {
        self.val("app.aliases").is_empty()
            && self.inputs.get("app.aliases").is_some_and(|(input, _)| {
                input.focus_handle(cx).is_focused(w) && !input.read(cx).is_composing()
            })
            && self.console.apps.aliases.pop().is_some()
    }
    fn alias_field(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let t = self.theme;
        let hint = if self.console.apps.aliases.is_empty() {
            "回车添加，如 code"
        } else {
            ""
        };
        let input = self
            .input("app.aliases", hint, w, cx)
            .aria_label("搜索别名");
        let focused = self.inputs["app.aliases"].0.focus_handle(cx).is_focused(w);
        let tags = self
            .console
            .apps
            .aliases
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let k = self.fx.value(("alias", i), 1., 0., SLIDE).clamp(0., 1.);
                row()
                    .h(px(24.))
                    .max_w_full()
                    .rounded(px(6.))
                    .bg(t.strong)
                    .pl(px(8.))
                    .gap(px(2.))
                    .opacity(k)
                    .child(
                        label(name.clone(), 13. * (0.8 + k * 0.2), t.ink)
                            .min_w_0()
                            .truncate(),
                    )
                    .child(
                        click(("remove-alias", i), cx, move |this, _, _| {
                            if i < this.console.apps.aliases.len() {
                                this.console.apps.aliases.remove(i);
                            }
                        })
                        .size(px(20.))
                        .flex_none()
                        .justify_center()
                        .rounded(px(4.))
                        .hover(move |d| d.bg(t.wash))
                        .child(icon("X", 11., t.sub)),
                    )
            });
        col()
            .flex_none()
            .gap(px(4.))
            .child(label("搜索别名", 13., t.sub))
            .child(
                row()
                    .flex_wrap()
                    .p(px(3.))
                    .gap(px(4.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if focused { t.ink } else { t.edge })
                    .children(tags)
                    .child(
                        row()
                            .flex_1()
                            .min_w(px(48.))
                            .h(px(24.))
                            .px(px(6.))
                            .child(input),
                    ),
            )
    }
    fn save_app(&mut self, cx: &mut Cx) {
        if self.console.apps.edit.is_none()
            || self.val("app.path").trim().is_empty()
            || !self.busy.is_empty()
        {
            return;
        }
        if unclosed_quote(self.val("app.args")) {
            return self.note("引号没有成对", cx);
        }
        let mut aliases = self.console.apps.aliases.clone();
        append_aliases(&mut aliases, self.val("app.aliases"));
        let args = match parse_windows_args(self.val("app.args")) {
            Ok(a) => a,
            Err(e) => return self.note(e.to_string(), cx),
        };
        let id = self.console.apps.edit.as_deref().filter(|s| !s.is_empty());
        self.call(
            "upsertApp",
            json!({
                "id":id,
                "app":{
                    "name":self.val("app.name").trim(),
                    "exec_path":self.val("app.path").trim(),
                    "working_dir":opt(self.val("app.cwd")),
                    "category":self.val("app.cat").trim(),
                    "aliases":aliases,
                    "default_args":args
                }
            }),
            cx,
        );
    }
    fn app_row(&mut self, i: usize, cx: &Cx) -> AnyElement {
        let t = self.theme;
        let grid = self.console.apps.grid;
        let labels = self.console.apps.labels;
        let image = self
            .app_icon(i, if grid { 44. } else { 30. })
            .when(self.lib.apps[i].hidden, |d| d.opacity(0.45));
        let a = &self.lib.apps[i];
        let id = a.id.clone();
        let hidden = a.hidden;
        let sel = self.console.apps.edit.as_ref() == Some(&id);
        let n = self.console.apps.profiles.get(&i).copied().unwrap_or(0);
        let name = a.name.clone();
        let path = a.exec_path.display().to_string();
        let base = click(("app", i), cx, move |this, _, _| this.edit_app(&id))
            .group("app-row")
            .rounded(px(12.))
            .gap(px(12.))
            .when(sel, |d| d.bg(t.strong))
            .when(!sel, |d| d.hover(move |d| d.bg(t.wash)))
            .child(self.fx.track(("app-icon", i)).icon(
                usize::from(grid),
                if grid { 44. } else { 30. },
                image,
            ));
        if grid {
            return base
                .flex_col()
                .justify_center()
                .w(relative(1. / self.console.apps.cols as f32))
                .h(px(106.))
                .px(px(6.))
                .child(
                    label(name, 13., t.ink)
                        .opacity(labels)
                        .max_w_full()
                        .truncate(),
                )
                .into_any_element();
        }
        base.w_full()
            .h(px(56.))
            .px(px(12.))
            .child(
                col()
                    .opacity(labels)
                    .flex_1()
                    .min_w_0()
                    .child(
                        row()
                            .gap(px(8.))
                            .child(
                                label(name, 14., t.ink)
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate(),
                            )
                            .when(n > 0, |d| {
                                d.child(label(format!("{n} 个方案"), 12., t.muted).flex_none())
                            }),
                    )
                    .child(label(path, 12., t.muted).truncate()),
            )
            .child(
                row()
                    .when(!hidden, |d| {
                        d.invisible().group_hover("app-row", |d| d.visible())
                    })
                    .child(tool(
                        ("hide", i),
                        if hidden { "Eye" } else { "EyeSlash" },
                        if hidden {
                            "恢复显示"
                        } else {
                            "在选择器中隐藏"
                        },
                        t,
                        cx,
                        move |this, _, cx| {
                            this.call(
                                "hidden",
                                json!({"id":this.lib.apps[i].id,"hidden":!hidden}),
                                cx,
                            )
                        },
                    ))
                    .child(tool(
                        ("launch", i),
                        "Play",
                        "启动",
                        t,
                        cx,
                        move |this, _, cx| {
                            this.call("launch", json!({"ref":this.lib.apps[i].id}), cx)
                        },
                    )),
            )
            .into_any_element()
    }
    pub(super) fn apps_view(&mut self, width: f32, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let t = self.theme;
        let editing = self.console.apps.edit.is_some();
        let progress = self
            .fx
            .value(("inspector", 0), f32::from(editing), 0., SLIDE)
            .clamp(0., 1.);
        if editing || progress == 0. {
            self.console
                .apps
                .displayed
                .clone_from(&self.console.apps.edit);
        }
        let sidebar = width >= 1024.;
        if !sidebar && !self.console.apps.category.is_empty() {
            self.console.apps.category.clear();
            self.app_results();
        }
        let available = width - if sidebar { 192. } else { 0. };
        // Compute grid membership once per target width, not every animation frame.
        let cols = (((available - 372. * f32::from(editing) - 28.) / 116.) as usize).max(1);
        let state = &mut self.console.apps;
        let scale = w.scale_factor();
        let regroup = state.rows_grid != state.grid
            || state.grid && state.cols != cols
            || state.scale.is_some_and(|old| old != scale);
        state.cols = cols;
        if regroup {
            self.rebuild_app_rows(Some(scale));
        }
        self.console.apps.scale = Some(scale);
        let state = &mut self.console.apps;
        state.labels = self.fx.captions(
            "apps-captions",
            &mut state.last_layout,
            usize::from(state.grid),
        );
        let total = state.total;
        match state.last_total.replace(total) {
            None => state.old_total = total,
            Some(old) if old != total => state.old_total = old,
            _ => {}
        }
        let state = &self.console.apps;
        let grid = state.grid;
        let mut categories = col()
            .flex_1()
            .min_h_0()
            .gap(px(1.))
            .id("categories")
            .relative()
            .child(self.fx.track(("category", 0)).backdrop(t.strong, 8., SLIDE))
            .overflow_y_scroll();
        for (i, (path, n)) in std::iter::once((String::new(), state.counts[state.filter]))
            .chain(state.cats.iter().cloned())
            .enumerate()
        {
            let selected = state.category == path;
            let name = if i == 0 {
                "全部".into()
            } else {
                path.rsplit('/').next().unwrap().to_owned()
            };
            let sub = path.contains('/');
            categories = categories.child(
                click(("cat", i), cx, move |this, _, _| {
                    this.console.apps.category = path.clone();
                    this.app_results();
                })
                .flex_none()
                .justify_between()
                .h(px(32.))
                .px(px(10.))
                .rounded(px(8.))
                .when(sub, |d| d.pl(px(24.)))
                .when(selected, |d| {
                    d.relative().child(self.fx.track(("category", 0)).marker(i))
                })
                .when(!selected, |d| d.hover(move |d| d.bg(t.wash)))
                .child(label(name, 13., if selected { t.ink } else { t.sub }).truncate())
                .when(n != 0, |d| d.child(label(n.to_string(), 12., t.muted))),
            );
        }
        let side = col()
            .w(px(192.))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(t.line)
            .p(px(12.))
            .child(categories)
            .child(
                click("manage", cx, |this, _, _| {
                    this.dialog("categories");
                    this.console.apps.rename.clear();
                    this.set("cat.name", "");
                })
                .gap(px(6.))
                .h(px(32.))
                .px(px(10.))
                .rounded(px(8.))
                .hover(move |d| d.bg(t.wash))
                .child(icon("FolderPlus", 14., t.sub))
                .child(label("管理分类", 13., t.ink)),
            );
        let prev = state.old_total;
        let k = self
            .fx
            .value(("total", total), 1., f32::from(prev == total), ease(0.26));
        let delta = if prev > total { -20. } else { 20. };
        let count = div()
            .relative()
            .flex_none()
            .h(px(20.))
            .overflow_hidden()
            .child(
                label(total.to_string(), 16., t.muted)
                    .line_height(px(20.))
                    .relative()
                    .when(prev != total, |d| d.top(px((1. - k) * delta)).opacity(k)),
            )
            .when(k < 1. && prev != total, |d| {
                d.child(
                    label(prev.to_string(), 16., t.muted)
                        .line_height(px(20.))
                        .absolute()
                        .top(px(-k * delta))
                        .opacity(1. - k),
                )
            });
        let top = row()
            .h(px(34.))
            .gap(px(8.))
            .child(
                bold(
                    if state.category.is_empty() {
                        "应用库"
                    } else {
                        state.category.rsplit('/').next().unwrap_or(&state.category)
                    }
                    .to_owned(),
                    21.,
                    t.ink,
                )
                .truncate(),
            )
            .child(count)
            .child(space())
            .when(!sidebar, |d| {
                d.child(tool(
                    "manage-small",
                    "FolderPlus",
                    "管理分类",
                    t,
                    cx,
                    |this, _, _| this.dialog("categories"),
                ))
            })
            .when(self.busy == "rescan", |d| {
                d.child(label("扫描中…", 12., t.muted))
            })
            .child(tool(
                "rescan",
                "ArrowsClockwise",
                "重新扫描",
                t,
                cx,
                |this, _, cx| this.call("rescan", Value::Null, cx),
            ))
            .child(
                button("add-app", t, false, cx, |this, _, _| this.edit_app(""))
                    .child(icon("Plus", 14., t.ink))
                    .child("添加应用"),
            );
        let filters = row()
            .mt(px(7.))
            .h(px(45.))
            .gap(px(if width < 1050. && editing { 8. } else { 16. }))
            .border_b_1()
            .border_color(t.line)
            .children(
                ["已启用", "手动添加", "多方案", "已隐藏"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, n)| {
                        self.fx
                            .tab(
                                ("filter", i),
                                n,
                                i == state.filter,
                                t,
                                cx,
                                move |this, _, _| {
                                    this.console.apps.filter = i;
                                    this.app_filter();
                                },
                            )
                            .when(width > 1050. || !editing, |d| {
                                d.child(label(state.counts[i].to_string(), 12., t.muted))
                            })
                    }),
            )
            .child(space())
            .child(self.fx.segment(
                "mode",
                &["List", "SquaresFour"],
                usize::from(grid),
                t,
                cx,
                |this, i, _| {
                    this.console.apps.grid = i == 1;
                },
            ));
        state.list.advance(&self.fx, cx);
        let scroll = state.list.clone();
        // Row heights are fixed by the design, independent of the sliding
        // inspector. A width animation must never invalidate the whole list.
        let results = v_virtual_list(
            cx.entity(),
            "app-rows",
            state.row_sizes.clone(),
            move |this, visible, _, cx| {
                visible
                    .map(|i| {
                        let (heading, items) = this.console.apps.rows[i].clone();
                        col()
                            .w_full()
                            .h(app_row_height(grid, !heading.is_empty()))
                            .pl(px(24.))
                            .pr(px(34.))
                            .when(!heading.is_empty(), |d| {
                                d.child(
                                    label(heading, 12., t.muted)
                                        .pt(px(16.))
                                        .h(px(40.))
                                        .flex_none(),
                                )
                            })
                            .child(
                                row()
                                    .mx(px(if grid { -8. } else { -12. }))
                                    .when(grid, |d| d.py(px(2.)))
                                    .children(items.into_iter().map(|idx| this.app_row(idx, cx))),
                            )
                    })
                    .collect()
            },
        );
        let results = scroll.viewport(results);
        let main = col()
            .flex_1()
            .h_full()
            .min_w_0()
            .child(
                col()
                    .px(px(24.))
                    .pt(px(20.))
                    .child(top)
                    .child(
                        self.search("apps", "名称、拼音、路径或别名", true, w, cx)
                            .mt(px(11.)),
                    )
                    .child(filters),
            )
            .child(
                space()
                    .min_h_0()
                    .relative()
                    .when(total > 0, |d| {
                        d.child(scroll.wheel_area())
                            .child(results)
                            .child(scrollbar(scroll.handle(), t))
                    })
                    .when(total == 0, |d| {
                        d.child(center().size_full().child(label(
                            if self.lib.apps.is_empty() {
                                "还没有应用，点击重新扫描或添加应用"
                            } else {
                                "没有符合条件的应用"
                            },
                            14.,
                            t.muted,
                        )))
                    }),
            );
        row()
            .size_full()
            .when(sidebar, |d| d.child(side))
            .child(main)
            .when(editing || progress > 0., |d| {
                let panel = self.inspector(w, cx);
                d.child(
                    div()
                        .relative()
                        .h_full()
                        .flex_none()
                        .w(px(372. * progress))
                        .overflow_hidden()
                        .child(panel)
                        .when(!editing, |d| d.child(div().absolute().inset_0().occlude())),
                )
            })
            .into_any_element()
    }
    pub(super) fn form_field(
        &mut self,
        key: &'static str,
        title: &'static str,
        hint: &'static str,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let t = self.theme;
        let path = matches!(key, "app.path" | "app.cwd" | "profile.cwd" | "rule.dir");
        col()
            .flex_none()
            .gap(px(4.))
            .child(label(title, 13., t.sub))
            .child(
                row()
                    .gap(px(6.))
                    .child(space().child(self.field(key, hint, w, cx)))
                    .when(path, |d| {
                        d.child(
                            tool(
                                SharedString::from(format!("browse:{key}")),
                                "FolderOpen",
                                "浏览",
                                t,
                                cx,
                                move |this, _, cx| this.choose(key, key == "app.path", cx),
                            )
                            .border_1()
                            .border_color(t.edge),
                        )
                    }),
            )
    }
    fn inspector(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let t = self.theme;
        let i = self
            .console
            .apps
            .displayed
            .as_deref()
            .and_then(|id| self.lib.ids.get(id).copied());
        let image = i.map(|i| self.app_icon(i, 44.)).unwrap_or_else(|| {
            center()
                .size(px(44.))
                .rounded(px(11.))
                .bg(t.strong)
                .child(icon("Plus", 20., t.sub))
        });
        let a = i.map(|i| &self.lib.apps[i]);
        let manual = a.is_some_and(|a| a.source == AppSourceKind::Manual);
        let hidden = a.is_some_and(|a| a.hidden);
        let state = &self.console.apps;
        let changed = |(key, old): &(&str, String)| self.val(key) != old;
        let dirty = a.is_none_or(|app| state.aliases != app.aliases)
            || !self.val("app.aliases").trim().is_empty()
            || state.initial.iter().any(changed);
        let custom = !manual
            && state
                .initial
                .iter()
                .any(|field| field.0 != "app.cat" && changed(field));
        let invalid_args = unclosed_quote(self.val("app.args"));
        let valid = dirty
            && !invalid_args
            && !self.val("app.path").trim().is_empty()
            && self.busy.is_empty();
        let height = self
            .fx
            .value(("app-save", 0), f32::from(dirty), f32::from(dirty), SLIDE)
            .clamp(0., 1.)
            * 57.;
        let header = row()
            .p(px(20.))
            .pb(px(16.))
            .gap(px(12.))
            .child(image)
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        bold(
                            a.map(|a| a.name.as_str()).unwrap_or("添加应用").to_owned(),
                            14.,
                            t.ink,
                        )
                        .truncate(),
                    )
                    .child(label(
                        a.map(|a| a.source.display_label())
                            .unwrap_or("登记一个本地程序或脚本")
                            .to_owned(),
                        12.,
                        t.muted,
                    )),
            )
            .when(i.is_some(), |d| {
                d.child(tool(
                    "more",
                    "DotsThree",
                    "更多操作",
                    t,
                    cx,
                    |this, _, _| {
                        this.console.menu = if this.console.menu == "app" {
                            String::new()
                        } else {
                            "app".into()
                        }
                    },
                ))
            })
            .child(tool("close-edit", "X", "关闭", t, cx, |this, _, _| {
                this.console.apps.edit = None;
                this.console.menu.clear();
            }));
        let mut body = col()
            .id("inspector")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .px(px(20.))
            .pb(px(24.))
            .gap(px(16.));
        if let Some(i) = i {
            if self.console.menu == "app" {
                body = body.child(
                    row()
                        .gap(px(8.))
                        .child(
                            button("visibility", t, false, cx, move |this, _, cx| {
                                this.call(
                                    "hidden",
                                    json!({"id":this.lib.apps[i].id,"hidden":!hidden}),
                                    cx,
                                )
                            })
                            .child(if hidden {
                                "恢复显示"
                            } else {
                                "在选择器中隐藏"
                            }),
                        )
                        .when(manual, |d| {
                            d.child(
                                button("delete-app", t, false, cx, |this, _, _| {
                                    this.dialog("removeApp")
                                })
                                .text_color(t.error)
                                .child("删除应用"),
                            )
                        }),
                );
            }
            body = body.child(
                button("launch-app", t, false, cx, move |this, _, cx| {
                    this.call("launch", json!({"ref":this.lib.apps[i].id}), cx)
                })
                .child(icon("Play", 13., t.ink))
                .child("启动"),
            );
        }
        body = body
            .child(self.form_field("app.path", "程序路径", r"C:\Tools\App\app.exe", w, cx))
            .child(self.form_field("app.name", "显示名称", "留空则用文件名", w, cx))
            .child(
                col().gap(px(4.)).child(label("分类", 13., t.sub)).child(
                    click("category", cx, |this, _, _| {
                        this.console.menu = if this.console.menu == "cat" {
                            String::new()
                        } else {
                            "cat".into()
                        }
                    })
                    .h(px(32.))
                    .border_1()
                    .border_color(t.edge)
                    .rounded(px(8.))
                    .px(px(10.))
                    .justify_between()
                    .child(label(self.val("app.cat").to_owned(), 13., t.ink))
                    .child(icon("CaretDown", 14., t.muted)),
                ),
            );
        if self.console.menu == "cat" {
            body = body.child(
                col()
                    .id("cat-options")
                    .flex_none()
                    .max_h(px(176.))
                    .overflow_y_scroll()
                    .children(self.categories().into_iter().enumerate().map(|(i, n)| {
                        let value = n.clone();
                        click(("choose-cat", i), cx, move |this, _, _| {
                            this.set("app.cat", value.clone());
                            this.console.menu.clear();
                        })
                        .h(px(30.))
                        .flex_none()
                        .px(px(8.))
                        .hover(move |d| d.bg(t.wash))
                        .child(label(n, 13., t.ink))
                    })),
            );
        }
        body = body
            .child(self.alias_field(w, cx))
            .child(
                self.form_field("app.args", "默认启动参数", "--new-window", w, cx)
                    .when(invalid_args, |d| {
                        d.child(label("引号没有成对", 12., t.error))
                    }),
            )
            .child(self.form_field("app.cwd", "工作目录", "留空则用文件所在目录", w, cx));
        if let Some(i) = i {
            if custom {
                body = body.child(label(
                    "保存后归入「手动添加」，重新扫描不会覆盖这些修改。",
                    12.,
                    t.muted,
                ));
            }
            body = body.child(
                row()
                    .justify_between()
                    .child(bold("启动方案", 14., t.ink))
                    .child(tool(
                        "new-profile",
                        "Plus",
                        "添加方案",
                        t,
                        cx,
                        |this, _, _| this.edit_profile(""),
                    )),
            );
            for (k, p) in self
                .profiles()
                .filter(|(_, p)| self.lib.find(s(&p["app_id"])) == Some(i))
            {
                let key = k.clone();
                let id = format!("profile:{k}");
                let delete = k.clone();
                body = body.child(
                    row()
                        .gap(px(4.))
                        .child(
                            click(SharedString::from(k.clone()), cx, move |this, _, _| {
                                this.edit_profile(&key)
                            })
                            .flex_1()
                            .min_w_0()
                            .child(
                                col()
                                    .min_w_0()
                                    .child(label(s(&p["label"]).to_owned(), 13., t.ink).truncate())
                                    .child(
                                        label(
                                            join_windows_args(&text_list(&p["args"])),
                                            12.,
                                            t.muted,
                                        )
                                        .truncate(),
                                    ),
                            ),
                        )
                        .child(tool(
                            SharedString::from(format!("run:{k}")),
                            "Play",
                            "试运行",
                            t,
                            cx,
                            move |this, _, cx| this.call("launch", json!({"ref":id}), cx),
                        ))
                        .child(tool(
                            SharedString::from(format!("del:{k}")),
                            "Trash",
                            "删除方案",
                            t,
                            cx,
                            move |this, _, _| {
                                this.console.apps.remove = delete.clone();
                                this.dialog("removeProfile");
                            },
                        )),
                );
            }
        }
        col()
            .w(px(372.))
            .flex_none()
            .h_full()
            .border_l_1()
            .border_color(t.line)
            .child(header)
            .child(body)
            .when(height > 0., |d| {
                d.child(
                    div().flex_none().h(px(height)).overflow_hidden().child(
                        row()
                            .h(px(57.))
                            .justify_end()
                            .px(px(20.))
                            .border_t_1()
                            .border_color(t.line)
                            .gap(px(8.))
                            .child(
                                click("cancel-app", cx, |this, _, _| {
                                    if let Some(id) =
                                        this.console.apps.edit.clone().filter(|id| !id.is_empty())
                                    {
                                        this.edit_app(&id);
                                    } else {
                                        this.console.apps.edit = None;
                                        this.console.menu.clear();
                                    }
                                })
                                .h(px(32.))
                                .px(px(12.))
                                .rounded(px(8.))
                                .hover(move |d| d.bg(t.wash))
                                .child(label(
                                    if i.is_some() {
                                        "放弃修改"
                                    } else {
                                        "取消"
                                    },
                                    13.,
                                    t.ink,
                                )),
                            )
                            .child(
                                button("save-app", t, true, cx, move |this, _, cx| {
                                    if valid {
                                        this.save_app(cx)
                                    }
                                })
                                .when(!valid, |d| d.opacity(0.45).cursor_default())
                                .child(if i.is_some() {
                                    "保存"
                                } else {
                                    "添加应用"
                                }),
                            ),
                    ),
                )
            })
    }
    fn edit_profile(&mut self, key: &str) {
        let p = self.data["config"]["profiles"][key].clone();
        self.console.apps.profile_key = key.into();
        self.console.apps.multi = match s(&p["multi_file"]) {
            "separate" => 1,
            "m3u8" => 2,
            _ => 0,
        };
        self.console.apps.elevate = p["elevate"] == true;
        self.console.apps.env = p["env"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| format!("{k}={}", s(v)))
            .collect();
        self.set("profile.name", s(&p["label"]));
        self.set("profile.args", join_windows_args(&text_list(&p["args"])));
        self.set("profile.cwd", s(&p["cwd"]));
        self.set("profile.env", "");
        self.dialog("profile");
        self.focus_next = Some("profile.name".into());
    }
    pub(super) fn add_env(&mut self, cx: &mut Cx) {
        let text = self.val("profile.env").to_owned();
        if text.is_empty() {
            return;
        }
        let Some((k, _)) = text.split_once('=') else {
            return self.note("请按 NAME=value 输入环境变量", cx);
        };
        if k.trim().is_empty()
            || self.console.apps.env.iter().any(|v| {
                v.split_once('=')
                    .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case(k.trim()))
            })
        {
            return self.note("环境变量名不能为空或重复", cx);
        }
        self.console.apps.env.push(text);
        self.set("profile.env", "");
        self.focus_next = Some("profile.env".into());
    }
    fn save_profile(&mut self, cx: &mut Cx) {
        self.add_env(cx);
        if !self.val("profile.env").is_empty() {
            return;
        }
        let state = &self.console.apps;
        let Some(app) = state.edit.as_ref() else {
            return;
        };
        let label = self.val("profile.name").trim();
        if label.is_empty() {
            return self.note("请输入方案名称", cx);
        }
        let key = if state.profile_key.is_empty() {
            format!("{app}_{label}")
        } else {
            state.profile_key.clone()
        };
        if self.profiles().any(|(k, p)| {
            k != &state.profile_key
                && (k == &key
                    || self.lib.find(s(&p["app_id"])) == self.lib.find(app)
                        && s(&p["label"]).eq_ignore_ascii_case(label))
        }) {
            return self.note("方案名称已使用，请换一个名称", cx);
        }
        if unclosed_quote(self.val("profile.args")) {
            return self.note("引号没有成对", cx);
        }
        let args = match parse_windows_args(self.val("profile.args")) {
            Ok(v) => v,
            Err(e) => return self.note(e.to_string(), cx),
        };
        let env: HashMap<_, _> = state
            .env
            .iter()
            .filter_map(|v| v.split_once('='))
            .map(|(k, v)| (k.trim(), v))
            .collect();
        self.call(
            "profile",
            json!({
                "key":key,
                "profile":{
                    "app_id":app,
                    "label":label,
                    "args":args,
                    "cwd":opt(self.val("profile.cwd")),
                    "env":env,
                    "multi_file":(["merge", "separate", "m3u8"][state.multi]),
                    "elevate":state.elevate
                }
            }),
            cx,
        );
    }
    pub(super) fn profile_dialog(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let t = self.theme;
        col()
            .w(px(460.))
            .p(px(20.))
            .gap(px(14.))
            .child(self.dialog_title(
                if self.console.apps.profile_key.is_empty() {
                    "添加启动方案"
                } else {
                    "编辑启动方案"
                },
                cx,
            ))
            .child(self.form_field("profile.name", "方案名称", "如 隐身窗口", w, cx))
            .child(
                self.form_field("profile.args", "启动参数", "--incognito {path}", w, cx)
                    .when(unclosed_quote(self.val("profile.args")), |d| {
                        d.child(label("引号没有成对", 12., t.error))
                    })
                    .child(label(
                        "{path} 单个文件，{paths} 全部文件，{git_root} 仓库根目录",
                        12.,
                        t.muted,
                    )),
            )
            .child(self.form_field("profile.cwd", "工作目录", "可选", w, cx))
            .child(self.form_field("profile.env", "环境变量", "NAME=value，回车添加", w, cx))
            .children(self.console.apps.env.iter().enumerate().map(|(i, v)| {
                row()
                    .rounded(px(6.))
                    .bg(t.wash)
                    .px(px(8.))
                    .child(label(v.clone(), 13., t.ink).flex_1().truncate())
                    .child(tool(
                        ("del-env", i),
                        "X",
                        "移除",
                        t,
                        cx,
                        move |this, _, _| {
                            this.console.apps.env.remove(i);
                        },
                    ))
            }))
            .child(
                row()
                    .justify_between()
                    .child(label("多文件策略", 13., t.sub))
                    .child(self.fx.segment(
                        "multi",
                        &["合并", "分开", "播放列表"],
                        self.console.apps.multi,
                        t,
                        cx,
                        |this, i, _| this.console.apps.multi = i,
                    )),
            )
            .child(
                click("profile-admin", cx, |this, _, _| {
                    this.console.apps.elevate = !this.console.apps.elevate
                })
                .gap(px(8.))
                .child(tick(t, self.console.apps.elevate))
                .child(label("以管理员身份启动", 13., t.ink)),
            )
            .child(
                row()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("cancel", t, false, cx, |this, _, _| this.dialog("")).child("取消"),
                    )
                    .child(
                        button("save", t, true, cx, |this, _, cx| this.save_profile(cx))
                            .child("保存方案"),
                    ),
            )
    }
    pub(super) fn save_category(&mut self, cx: &mut Cx) {
        let name = self.val("cat.name").trim();
        if name.is_empty() {
            return self.note("请输入分类名称", cx);
        }
        let from = &self.console.apps.rename;
        let args = if from.is_empty() {
            json!({"from":name,"add":true})
        } else {
            json!({"from":from,"to":name})
        };
        self.call("category", args, cx);
    }
    pub(super) fn categories_dialog(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let t = self.theme;
        col()
            .w(px(480.))
            .p(px(20.))
            .gap(px(12.))
            .child(self.dialog_title("管理分类", cx))
            .child(label(
                "内置的 7 个主分类固定不变，可以在下面加分支。",
                13.,
                t.sub,
            ))
            .child(
                row()
                    .gap(px(8.))
                    .child(space().child(self.field("cat.name", "如 办公与文档/合同", w, cx)))
                    .child(
                        button("save-cat", t, true, cx, |this, _, cx| {
                            this.save_category(cx)
                        })
                        .child(if self.console.apps.rename.is_empty() {
                            "添加"
                        } else {
                            "重命名"
                        }),
                    ),
            )
            .children(self.categories().into_iter().enumerate().map(|(i, n)| {
                let custom = !category::BUILTINS.contains(&n.as_str());
                let name = n.clone();
                row()
                    .h(px(32.))
                    .flex_none()
                    .child(label(n.clone(), 13., t.ink).flex_1().truncate())
                    .when(custom, |d| {
                        d.child(tool(
                            ("rename", i),
                            "PencilSimple",
                            "重命名",
                            t,
                            cx,
                            move |this, _, _| {
                                this.console.apps.rename = name.clone();
                                this.set("cat.name", name.clone());
                                this.focus_next = Some("cat.name".into());
                            },
                        ))
                        .child(tool(
                            ("remove-cat", i),
                            "Trash",
                            "删除",
                            t,
                            cx,
                            move |this, _, _| {
                                this.console.apps.remove = n.clone();
                                this.dialog("removeCategory");
                            },
                        ))
                    })
            }))
    }
    pub(super) fn remove_dialog(&self, kind: &'static str, cx: &Cx) -> Div {
        let t = self.theme;
        let (title, info) = match kind {
            "removeCategory" => (
                format!("删除分类「{}」？", self.console.apps.remove),
                "分类下的应用不会被删除。",
            ),
            "removeProfile" => (
                "删除这个启动方案？".into(),
                "引用它的规则将需要重新选择目标。",
            ),
            "removeRule" => ("删除这条规则？".into(), "之后将继续匹配列表中的其他规则。"),
            _ => (
                "删除这个应用？".into(),
                "启动方案会一起删除，引用它的规则会显示错误提示。",
            ),
        };
        col()
            .w(px(400.))
            .p(px(20.))
            .gap(px(16.))
            .child(self.dialog_title(title, cx))
            .child(label(info, 13., t.sub))
            .child(
                row()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("cancel", t, false, cx, |this, _, _| this.dialog("")).child("取消"),
                    )
                    .child(
                        button("remove", t, true, cx, move |this, _, cx| match kind {
                            "removeCategory" => {
                                this.dialog("categories");
                                this.call("category", json!({"from":this.console.apps.remove}), cx);
                            }
                            "removeProfile" => this.call(
                                "profile",
                                json!({"key":this.console.apps.remove,"profile":null}),
                                cx,
                            ),
                            "removeRule" => {
                                this.dialog("");
                                this.remove_rule(cx);
                            }
                            _ => this.call("removeApp", json!({"id":this.console.apps.edit}), cx),
                        })
                        .bg(t.error)
                        .text_color(rgb(0xffffff))
                        .child("删除"),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        anchored_y, app_row_height, append_aliases, join_windows_args, px, size, unclosed_quote,
    };

    #[test]
    fn regroup_keeps_the_first_visible_app_with_fractional_dpi() {
        let old = [
            ("Utilities".into(), vec![0]),
            (String::new(), vec![1]),
            (String::new(), vec![2]),
        ];
        let new = [("Utilities".into(), vec![0, 1]), (String::new(), vec![2])];
        let old_sizes =
            [true, false, false].map(|heading| size(px(0.), app_row_height(false, heading)));
        let new_sizes = [true, false].map(|heading| size(px(0.), app_row_height(true, heading)));
        // At 125%, 150 logical pixels snap to 187 device pixels, or 149.6 logical pixels.
        assert!(
            (f32::from(anchored_y(
                &old,
                &old_sizes,
                1.,
                px(162.),
                &new,
                &new_sizes,
                1.25
            )) - 159.6)
                .abs()
                < 0.001
        );
        assert!(
            (f32::from(anchored_y(
                &new,
                &new_sizes,
                1.25,
                px(159.6),
                &old,
                &old_sizes,
                1.
            )) - 162.)
                .abs()
                < 0.001
        );
    }

    #[test]
    fn only_new_aliases_are_tokenized() {
        let mut tags = vec!["name,1".to_string(), "my tool".to_string()];
        append_aliases(&mut tags, "one，one,two 代码  ");
        append_aliases(&mut tags, "two");
        assert_eq!(tags, ["name,1", "my tool", "one", "two", "代码"]);
    }
    #[test]
    fn quoted_args_accept_literal_quotes_and_paths() {
        assert!(unclosed_quote("--file \"unfinished"));
        let args = ["", "say \"hi\"", r"folder name\", r#"literal\""#].map(String::from);
        assert!(!unclosed_quote(&join_windows_args(&args)));
    }
}
