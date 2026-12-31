use super::*;
mod apps;
mod history;
mod rules;
mod settings;
use apps::Apps;
use history::History;
use rules::Rules;
use settings::Settings;
const PAGES: [&str; 4] = ["应用库", "路由规则", "打开记录", "设置"];
#[derive(Default)]
pub(super) struct Console {
    pub page: usize,
    visible_page: Option<usize>,
    pub refresh_history: bool,
    pub command: usize,
    leaving: &'static str,
    pub dialog: &'static str,
    apps: Apps,
    rules: Rules,
    settings: Settings,
    history: History,
    menu: String,
    command_scroll: ScrollHandle,
}
impl Screen {
    pub(super) fn reset_trace(&mut self) {
        self.console.rules.trace = Value::Null;
        self.console.rules.pending_trace = false;
        self.console.rules.started = None;
    }
    pub(in crate::window) fn invalidate_rules(&mut self) {
        self.reset_trace();
        self.console.rules.diagnostics = None;
    }
    fn go(&mut self, page: usize, cx: &mut Cx) {
        self.console.dialog = "";
        self.console.leaving = "";
        self.console.settings.recording = false;
        self.console.menu.clear();
        self.console.page = page;
        self.focus_next = None;
        if page == 2 {
            self.call("history", Value::Null, cx);
        }
        if page == 1 && self.val("test.path").is_empty() {
            self.sample(0);
        }
        cx.notify();
    }
    pub(in crate::window) fn dialog(&mut self, name: &'static str) {
        self.console.menu.clear();
        if name.is_empty() && !self.console.dialog.is_empty() {
            self.console.leaving = self.console.dialog;
        } else if !name.is_empty() {
            self.console.leaving = "";
        }
        self.console.dialog = name;
        self.focus_next = None;
        if name == "preview" {
            self.focus_next = Some("pick".into());
        }
        if name == "command" {
            self.console.command = 0;
            self.set("command", "");
            self.focus_next = Some("command".into());
        }
    }
    pub(super) fn console_result(&mut self, m: &str, mut result: Value, cx: &mut Cx) {
        if matches!(
            m,
            "rules"
                | "urlRules"
                | "profile"
                | "category"
                | "hidden"
                | "removeApp"
                | "upsertApp"
                | "rescan"
        ) {
            self.invalidate_rules();
        }
        match m {
            "history" => {
                self.data["history"] = result;
                self.history_filter();
            }
            "prune" => {
                self.data["history"] = result["history"].take();
                self.history_filter();
                self.note(format!("已清理 {} 条过期记录", result["count"]), cx);
            }
            "integration" | "trust" => self.data["integration"] = result,
            "discovery" | "modifiers" => {
                if m == "discovery" {
                    self.set("ignore", "");
                    self.values.retain(|k, _| !k.starts_with("depth:"));
                    self.inputs.retain(|k, _| !k.starts_with("depth:"));
                }
                self.data["config"][m] = result;
            }
            "rules" | "urlRules" => {
                self.data["config"][if m == "rules" { "rules" } else { "url_rules" }] = result;
                if self.console.rules.url == (m == "urlRules") {
                    self.apply_order(self.rules().len());
                    self.console.rules.draft = None;
                }
                self.console.rules.trace = Value::Null;
                self.console.menu.clear();
                self.note("规则已保存", cx);
            }
            "traceRoute" if self.console.rules.pending_trace => {
                self.console.rules.pending_trace = false;
                self.console.rules.started = Some(Instant::now());
                self.console.rules.trace = result;
            }
            "rescan" => {
                self.console.apps.edit = None;
                self.app_filter();
                let issues = text_list(&result["issues"]);
                self.note(
                    if issues.is_empty() {
                        format!("扫描完成，共 {} 个应用", self.lib.apps.len())
                    } else {
                        issues.join("；")
                    },
                    cx,
                );
            }
            "upsertApp" => {
                self.data = result["state"].take();
                self.console.history = History::default();
                self.app_filter();
                self.edit_app(s(&result["id"]));
                self.note("应用信息已保存", cx);
            }
            "removeApp" | "hidden" | "category" => {
                self.data = result;
                self.console.history = History::default();
                self.console.apps.edit = None;
                self.console.menu.clear();
                if m == "category" {
                    self.set("cat.name", "");
                    self.console.apps.rename.clear();
                    self.console.apps.category.clear();
                } else {
                    self.dialog("");
                }
                self.app_filter();
            }
            "profile" => {
                self.data["config"]["profiles"] = result;
                self.dialog("");
                self.app_filter();
                self.note("启动方案已更新", cx);
            }
            "checkUpdate" => {
                self.console.settings.checked = true;
                self.console.settings.update = result;
            }
            "installUpdate" => self.note(s(&result), cx),
            "launch" => self.note(result["warning"].as_str().unwrap_or("已启动"), cx),
            _ => {}
        }
    }
    pub(super) fn console_transitioning(&self) -> bool {
        !self.console.leaving.is_empty()
            || self
                .console
                .visible_page
                .is_some_and(|page| page != self.console.page)
    }
    pub(super) fn enter(&mut self, key: &str, w: &mut Window, cx: &mut Cx) {
        match key {
            "app.aliases" => self.commit_aliases(w, cx),
            "rule.dir" => self.add_rule_dir(),
            "command" => self.run_command(self.console.command, cx),
            "cat.name" => self.save_category(cx),
            "profile.env" => self.add_env(cx),
            "ignore" => self.add_pattern(cx),
            "test.path" | "test.url" => self.trace(cx),
            "targets" => self.select_first_target(cx),
            _ => self.blur(key, cx),
        }
    }
    pub(super) fn console_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Cx) {
        let k = e.keystroke.key.as_str();
        if self.console.settings.recording {
            self.record(e, cx);
        } else if k == "escape" {
            if !self.console.menu.is_empty() {
                self.console.menu.clear();
            } else if !self.console.dialog.is_empty() {
                self.dialog("");
            } else {
                self.console.apps.edit = None;
                self.console.rules.draft = None;
                self.console.rules.tester_open = false;
            }
        } else if e.keystroke.modifiers.control && k == "k" {
            self.dialog(if self.console.dialog == "command" {
                ""
            } else {
                "command"
            });
        } else if e.keystroke.modifiers.control
            && let Ok(i @ 1..=4) = k.parse::<usize>()
        {
            self.go(i - 1, cx);
        } else if k == "backspace"
            && self.console.dialog.is_empty()
            && self.console.page == 0
            && self.console.apps.edit.is_some()
            && self.remove_last_alias(w, cx)
        {
            w.prevent_default();
        } else if self.console.dialog == "command" && matches!(k, "down" | "up") {
            let n = self.commands().len().max(1);
            self.console.command = (self.console.command + if k == "down" { 1 } else { n - 1 }) % n;
            self.console
                .command_scroll
                .scroll_to_item(self.console.command);
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }
    fn commands(&self) -> Vec<(Option<usize>, usize, String)> {
        let q = self.val("command").trim().to_lowercase();
        let mut out: Vec<_> = self
            .lib
            .apps
            .iter()
            .enumerate()
            .filter(|(i, a)| !a.hidden && self.lib.matches(*i, &q))
            .take(if q.is_empty() { 5 } else { 12 })
            .map(|(i, a)| (Some(i), 0, a.name.clone()))
            .collect();
        for (i, n) in [
            "前往应用库",
            "前往路由规则",
            "前往打开记录",
            "前往设置",
            "唤起选择器",
            "重新扫描应用",
            "打开安装与卸载向导",
        ]
        .iter()
        .enumerate()
        {
            if index_text(n).contains(&q) {
                out.push((None, i, n.to_string()));
            }
        }
        out
    }
    fn run_command(&mut self, i: usize, cx: &mut Cx) {
        if let Some((app, k, _)) = self.commands().get(i) {
            self.dialog("");
            if let Some(a) = app {
                self.call("launch", json!({"ref":self.lib.apps[*a].id}), cx);
            } else if *k < 4 {
                self.go(*k, cx);
            } else {
                self.call(
                    ["openPicker", "rescan", "openSetup"][k - 4],
                    Value::Null,
                    cx,
                );
            }
        }
    }
    fn command_view(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let t = self.theme;
        let commands = self.commands();
        let empty = commands.is_empty();
        let mut items = col()
            .id("results")
            .track_scroll(&self.console.command_scroll)
            .overflow_y_scroll()
            .max_h(w.viewport_size().height * 0.52)
            .p(px(8.))
            .border_t_1()
            .border_color(t.line);
        for (i, (app, k, name)) in commands.into_iter().enumerate() {
            let (image, right) = if let Some(a) = app {
                (
                    self.app_icon(a, 20.).into_any_element(),
                    label(self.lib.apps[a].category.clone(), 12., t.muted),
                )
            } else {
                (
                    icon(
                        match k {
                            4 => "Compass",
                            5 => "ArrowsClockwise",
                            6 => "DoorOpen",
                            _ => "ArrowRight",
                        },
                        16.,
                        t.sub,
                    )
                    .into_any_element(),
                    if k < 4 {
                        kbd(format!("Ctrl {}", k + 1), t)
                    } else if k == 4 {
                        kbd(s(&self.general()["hotkey"]).to_owned(), t)
                    } else {
                        div()
                    },
                )
            };
            items = items.child(
                click(("cmd", i), cx, move |this, _, cx| this.run_command(i, cx))
                    .flex_none()
                    .h(px(40.))
                    .rounded(px(8.))
                    .px(px(10.))
                    .gap(px(12.))
                    .when(i == self.console.command, |d| d.bg(t.strong))
                    .hover(move |d| d.bg(t.wash))
                    .child(image)
                    .child(label(name, 13., t.ink).flex_1().truncate())
                    .child(right),
            );
        }
        col()
            .w(px(576.))
            .child(
                row()
                    .h(px(56.))
                    .px(px(20.))
                    .text_size(px(17.))
                    .child(self.input("command", "应用名、拼音首字母或命令", w, cx)),
            )
            .child(items.when(empty, |d| {
                d.child(
                    label(format!("没有找到「{}」", self.val("command")), 13., t.muted).p(px(28.)),
                )
            }))
    }
    fn topbar(&self, width: f32, cx: &Cx) -> Div {
        let t = self.theme;
        let on = self.data["integration"]["open_with"] == true;
        let gate_open = self.fx.value(
            ("brand", 0),
            f32::from(on),
            f32::from(on),
            Curve::Spring(140., 16.),
        );
        row()
            .flex_none()
            .h(px(52.))
            .border_b_1()
            .border_color(t.line)
            .pl(px(12.))
            .child(
                click("brand", cx, |this, _, _| this.dialog("gate"))
                    .h(px(36.))
                    .px(px(8.))
                    .gap(px(8.))
                    .rounded(px(8.))
                    .hover(move |d| d.bg(t.wash))
                    .child(gate(t, 24., gate_open, !on))
                    .when(width >= 800., |d| d.child(bold("Pylaios", 14., t.ink))),
            )
            .child(
                row()
                    .ml(px(if width < 850. { 4. } else { 17. }))
                    .h_full()
                    .gap(px(4.))
                    .children(PAGES.into_iter().enumerate().map(|(i, n)| {
                        let selected = self.console.page == i;
                        click(("page", i), cx, move |this, _, cx| this.go(i, cx))
                            .h_full()
                            .px(px(if width < 900. { 7. } else { 12. }))
                            .child(
                                row()
                                    .h_full()
                                    .mb(px(-1.))
                                    .relative()
                                    .when(selected, |d| {
                                        d.child(self.fx.track(("nav", 0)).line(i, t.gate))
                                    })
                                    .text_color(if selected { t.ink } else { t.muted })
                                    .hover(move |d| d.text_color(t.ink))
                                    .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                                    .child(n),
                            )
                    })),
            )
            .child(drag().h_full().flex_1())
            .child(
                click("find", cx, |this, _, _| this.dialog("command"))
                    .gap(px(8.))
                    .rounded(px(8.))
                    .h(px(32.))
                    .px(px(12.))
                    .hover(move |d| d.bg(t.wash))
                    .child(icon("MagnifyingGlass", 15., t.muted))
                    .when(width > 900., |d| {
                        d.child(label("查找", 13., t.sub)).child(kbd("Ctrl K", t))
                    }),
            )
            .child(
                button("pick", t, true, cx, |this, _, cx| {
                    this.call("openPicker", Value::Null, cx)
                })
                .child("唤起选择器")
                .when(width > 900., |d| {
                    d.child(label(
                        s(&self.general()["hotkey"]).to_owned(),
                        12.,
                        t.on.opacity(0.65),
                    ))
                }),
            )
            .child(
                row()
                    .h_full()
                    .ml(px(12.))
                    .border_l_1()
                    .border_color(t.line)
                    .children(
                        ["Minus", "ArrowsOut", "X"]
                            .into_iter()
                            .enumerate()
                            .map(|(i, n)| {
                                click(("window", i), cx, move |this, w, cx| match i {
                                    0 => w.minimize_window(),
                                    1 => w.zoom_window(),
                                    _ => this.close(w, cx),
                                })
                                .w(px(44.))
                                .h_full()
                                .justify_center()
                                .hover(move |d| d.bg(if i == 2 { t.tint } else { t.wash }))
                                .child(icon(n, 14., t.sub))
                            }),
                    ),
            )
    }
    fn dialog_title(&self, name: impl Into<SharedString>, cx: &Cx) -> Div {
        let t = self.theme;
        row()
            .justify_between()
            .child(bold(name, 16., t.ink))
            .child(tool("dismiss", "X", "关闭", t, cx, |this, _, _| {
                this.dialog("")
            }))
    }
    fn modal(&mut self, w: &mut Window, cx: &mut Cx) -> Stateful<Div> {
        let t = self.theme;
        let exiting = self.console.dialog.is_empty();
        let kind = if exiting {
            self.console.leaving
        } else {
            self.console.dialog
        };
        let amount = self
            .fx
            .value((kind, 0), f32::from(!exiting), 0., SLIDE)
            .clamp(0., 1.);
        let shade = self
            .fx
            .value(("shade", 0), f32::from(!exiting), 0., ease(0.14));
        let body = match kind {
            "command" => self.command_view(w, cx),
            "gate" => {
                let on = self.data["integration"]["open_with"] == true;
                let gate_open = self.fx.value(
                    ("brand", 0),
                    f32::from(on),
                    f32::from(on),
                    Curve::Spring(140., 16.),
                );
                let explanation = if on {
                    "未关联的文件会先经过 Pylaios，再交给合适的应用。"
                } else {
                    "未关联的文件使用 Windows 自带的打开方式。单独接管的后缀仍按规则处理。"
                };
                let switch = click("takeover", cx, move |this, _, cx| {
                    this.call("integration", json!({"open_with":!on}), cx);
                })
                .child(self.fx.toggle(("gate-toggle", 0), t, on));
                let title = row()
                    .justify_between()
                    .child(bold(if on { "门开着" } else { "门关着" }, 14., t.ink))
                    .child(switch);
                row()
                    .w(px(304.))
                    .items_start()
                    .p(px(16.))
                    .gap(px(12.))
                    .child(gate(t, 44., gate_open, !on))
                    .child(col().flex_1().gap(px(4.)).child(title).child(label(
                        explanation,
                        13.,
                        t.sub,
                    )))
            }
            "categories" => self.categories_dialog(w, cx),
            "profile" => self.profile_dialog(w, cx),
            "targets" => self.targets_dialog(w, cx),
            "preview" => div().w(px(640.)).h(px(568.)).child(self.picker_view(w, cx)),
            "update" => self.update_dialog(w, cx),
            _ => self.remove_dialog(kind, cx),
        };
        let lift = if kind == "gate" { -4. } else { 8. };
        let scale = if exiting {
            0.98 + amount * 0.02
        } else {
            0.96 + amount * 0.04
        };
        let (width, pad) = match kind {
            "gate" => (304., 16.),
            "command" => (576., 0.),
            "categories" | "update" => (480., 20.),
            "targets" => (460., 16.),
            "profile" => (460., 20.),
            "preview" => (640., 0.),
            _ => (400., 20.),
        };
        center()
            .absolute()
            .inset_0()
            .id("shade")
            .occlude()
            .bg(t
                .paper
                .opacity(shade * if kind == "gate" { 0.01 } else { 0.6 }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.dialog("");
                    cx.notify();
                }),
            )
            .when(kind == "gate", |d| {
                d.items_start().justify_start().pt(px(48.)).pl(px(12.))
            })
            .when(kind == "command", |d| {
                d.items_start().pt(w.viewport_size().height * 0.12)
            })
            .child(
                body.id("modal")
                    .relative()
                    .top(px(lift * (1. - amount)))
                    .opacity(amount)
                    .w(px(width * scale))
                    .when(pad > 0., |d| d.py(px(pad * scale)))
                    .max_h(w.viewport_size().height - px(36.))
                    .overflow_y_scroll()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .bg(t.raised)
                    .rounded(px(16.))
                    .border_1()
                    .border_color(t.line)
                    .shadow_lg(),
            )
            .when(exiting, |d| d.child(div().absolute().inset_0().occlude()))
    }
    pub(super) fn console_view(&mut self, w: &mut Window, cx: &mut Cx) -> AnyElement {
        if self.console.dialog.is_empty()
            && !self.console.leaving.is_empty()
            && !self.focus.is_focused(w)
        {
            self.focus.focus(w, cx);
        }
        let width = f32::from(w.viewport_size().width);
        let bar = self.topbar(width, cx);
        let (shown, fade) = self.fx.swap(
            "page",
            &mut self.console.visible_page,
            self.console.page,
            0.14,
            false,
        );
        let outgoing = shown != self.console.page;
        let page = match shown {
            0 => self.apps_view(width, w, cx),
            1 => self.rules_view(width, w, cx),
            2 => self.history_view(w, cx),
            _ => self.settings_view(w, cx),
        };
        let exiting = self.console.dialog.is_empty() && !self.console.leaving.is_empty();
        if exiting && self.fx.value((self.console.leaving, 0), 0., 0., SLIDE) <= 0.001 {
            self.console.leaving = "";
        }
        col()
            .size_full()
            .relative()
            .child(bar)
            .child(
                space()
                    .min_h_0()
                    .overflow_hidden()
                    .relative()
                    .when(!outgoing, |d| d.top(px(6. * (1. - fade))))
                    .opacity(fade)
                    .child(page)
                    .when(outgoing, |d| d.child(div().absolute().inset_0().occlude())),
            )
            .when(
                !self.console.dialog.is_empty() || !self.console.leaving.is_empty(),
                |d| d.child(self.modal(w, cx)),
            )
            .into_any_element()
    }
}
