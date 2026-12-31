use super::*;
use pylaios_core::PylaiosConfig;
use pylaios_router::{
    DiagnosticSeverity, diagnose_file_rules, diagnose_url_rules, parse_size_threshold,
};
#[derive(Default)]
pub(super) struct Rules {
    pub draft: Option<Value>,
    pub trace: Value,
    pub pending_trace: bool,
    pub tester_open: bool,
    pub started: Option<Instant>,
    reached: usize,
    pub diagnostics: Option<Vec<Vec<pylaios_router::RuleDiagnostic>>>,
    scroll: ScrollHandle,
    pub(super) url: bool,
    filter: usize,
    index: Option<usize>,
    refs: Vec<String>,
    advanced: bool,
    menu_index: usize,
    targets: Option<ListState>,
    sample: usize,
    downloaded: bool,
    preview: Value,
    drag_epoch: u64,
    // Saved source indices identify rows even when several rules share a name.
    pending_order: Vec<Option<usize>>,
    row_keys: Vec<usize>,
    next_key: usize,
}
const RULE_HEIGHT: f32 = 62.;
const MENU_HEIGHT: f32 = 32.;
const FALLBACK_HEIGHT: f32 = 54.;
const FIRST_NODE: f32 = 16. + RULE_HEIGHT / 2.;

// Interpolate between the actual row centers, including the expanded actions
// and the shorter final row. All coordinates are local to the scrolling list.
fn node_y(position: f32, count: usize, menu: Option<usize>) -> f32 {
    let expanded = menu.map_or(0., |i| (position - i as f32).clamp(0., 1.));
    let last = (position - count as f32 + 1.).clamp(0., 1.);
    FIRST_NODE
        + position * RULE_HEIGHT
        + expanded * MENU_HEIGHT
        + last * (FALLBACK_HEIGHT - RULE_HEIGHT) / 2.
}
const ACTIONS: [&str; 4] = ["open", "filter_picker", "pin_picker", "block_warn"];
const LABELS: [&str; 4] = ["静默直开", "筛选选择器", "置顶候选", "安全拦截"];
const SAMPLES: [&str; 6] = [
    "Rust 源码",
    "Markdown",
    "两个文件",
    "下载的脚本",
    "大日志",
    "图片",
];
const URLS: [(&str, &str); 4] = [
    ("GitHub", "https://github.com/XingLingQAQ/Pylaios"),
    (
        "B 站视频",
        "https://www.bilibili.com/video/BV1xx411c7mD?spm_id_from=333.1007&vd_source=abc&t=42",
    ),
    ("内网", "https://wiki.corp.example/onboarding"),
    ("其他网站", "https://linux.do/latest"),
];
fn action(r: &Value) -> usize {
    ACTIONS.iter().position(|v| r["action"] == *v).unwrap_or(0)
}
fn refs(r: &Value) -> Vec<String> {
    if action(r) == 0 {
        r["target"]
            .as_str()
            .map(|s| vec![s.into()])
            .unwrap_or_default()
    } else {
        text_list(&r["candidates"])
    }
}
fn condition(r: &Value, url: bool) -> String {
    if url {
        return text_list(&r["host_glob"]).join("、");
    }
    let mut parts: Vec<_> = arr(&r["ext"]).iter().map(|v| ext_label(s(v))).collect();
    for key in ["dir_paths", "when_profile", "has_ancestor"] {
        parts.extend(text_list(&r[key]));
    }
    for (key, name) in [
        ("when_process_running", "进程 "),
        ("min_size", "≥ "),
        ("mime_prefix", "类型 "),
    ] {
        if let Some(v) = r[key].as_str() {
            parts.push(format!("{name}{v}"));
        }
    }
    if !r["file_count"].is_null() {
        parts.push(format!("{} 个文件", r["file_count"]));
    }
    if !r["zone_id_min"].is_null() {
        parts.push("来自网络".into());
    }
    if parts.is_empty() {
        "所有文件".into()
    } else {
        parts.join(" · ")
    }
}
fn sample_size(raw: &str) -> Option<u64> {
    if let Some(n) = parse_size_threshold(raw) {
        return Some(n);
    }
    let (raw, unit) = raw
        .trim()
        .split_at(raw.trim().find(|c: char| !c.is_ascii_digit() && c != '.')?);
    let v = raw.parse::<f64>().ok()? * parse_size_threshold(&format!("1{}", unit.trim()))? as f64;
    (v.is_finite() && v >= 0. && v < u64::MAX as f64).then_some(v.round() as u64)
}
struct DragRule {
    index: usize,
    epoch: u64,
    name: String,
    t: Palette,
}
impl Render for DragRule {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        label(self.name.clone(), 14., self.t.ink)
            .bg(self.t.raised)
            .rounded(px(10.))
            .p(px(10.))
            .shadow_lg()
    }
}
impl Screen {
    fn rules_key(&self) -> &'static str {
        if self.console.rules.url {
            "url_rules"
        } else {
            "rules"
        }
    }
    pub(super) fn rules(&self) -> &[Value] {
        arr(&self.data["config"][self.rules_key()])
    }
    fn ordered(&self) -> Vec<(Option<usize>, Value)> {
        self.rules()
            .iter()
            .enumerate()
            .map(|(i, r)| (Some(i), r.clone()))
            .collect()
    }
    pub(super) fn apply_order(&mut self, count: usize) {
        let state = &mut self.console.rules;
        let old = std::mem::take(&mut state.row_keys);
        state.row_keys = (0..count)
            .map(|i| {
                state
                    .pending_order
                    .get(i)
                    .copied()
                    .flatten()
                    .and_then(|src| old.get(src).copied())
                    .unwrap_or_else(|| {
                        state.next_key += 1;
                        state.next_key
                    })
            })
            .collect();
        state.pending_order.clear();
    }
    fn commit_rules(&mut self, next: Vec<(Option<usize>, Value)>, cx: &mut Cx) {
        if !self.busy.is_empty() {
            self.note("请等待上一项操作完成", cx);
            return;
        }
        self.console.rules.pending_order = next.iter().map(|(i, _)| *i).collect();
        self.console.rules.drag_epoch += 1;
        self.call(
            if self.console.rules.url {
                "urlRules"
            } else {
                "rules"
            },
            json!({"expected":self.rules(),"next":next}),
            cx,
        );
    }
    fn reorder(&mut self, i: usize, j: usize, cx: &mut Cx) {
        let mut rules = self.ordered();
        if i == j || i >= rules.len() || j >= rules.len() {
            return;
        }
        let moved = rules.remove(i);
        rules.insert(j, moved);
        self.commit_rules(rules, cx);
    }
    pub(super) fn remove_rule(&mut self, cx: &mut Cx) {
        let mut all = self.ordered();
        if self.console.rules.menu_index < all.len() {
            all.remove(self.console.rules.menu_index);
            self.commit_rules(all, cx);
        }
    }
    fn switch_rules(&mut self, url: bool) {
        self.console.rules.row_keys.clear();
        self.console.rules.pending_order.clear();
        self.console.rules.url = url;
        self.console.rules.diagnostics = None;
        self.console.rules.scroll = ScrollHandle::default();
        self.console.rules.drag_epoch += 1;
        self.console.rules.draft = None;
        self.console.rules.filter = 0;
        self.console.menu.clear();
        self.set("rules", "");
        self.sample(0);
    }
    pub(super) fn rule_seed(&mut self, ext: &str, id: &str, cx: &mut Cx) {
        self.go(1, cx);
        self.switch_rules(ext == "http://");
        self.edit_rule(None);
        self.set(
            "rule.name",
            format!("{} 用 {}", ext_label(ext), self.resolve(id).1),
        );
        if ext.is_empty() {
            self.console.rules.draft.as_mut().unwrap()["no_ext"] = json!(true);
        } else if ext != "http://" {
            self.set("rule.ext", ext);
        }
        self.console.rules.refs = vec![id.into()];
    }
    fn edit_rule(&mut self, index: Option<usize>) {
        let mut r = index.and_then(|i|self.rules().get(i)).cloned().unwrap_or_else(|| json!({
            "name": "", "enabled": true, "dir_recursive": true, "action": "open", "candidates": []
        }));
        self.console.rules.refs = refs(&r);
        self.console.rules.index = index;
        for key in ["name", "min_size", "when_process_running", "mime_prefix"] {
            self.set(&format!("rule.{key}"), s(&r[key]));
        }
        for key in [
            "ext",
            "dir_paths",
            "has_ancestor",
            "when_profile",
            "host_glob",
            "strip_query_params",
        ] {
            self.set(
                &format!("rule.{key}"),
                text_list(&r[key])
                    .into_iter()
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        self.set(
            "rule.file_count",
            r["file_count"]
                .as_u64()
                .map(|v| v.to_string())
                .unwrap_or_default(),
        );
        self.set("rule.dir", "");
        r["no_ext"] = json!(arr(&r["ext"]).iter().any(|v| v == ""));
        self.console.rules.advanced = [
            "min_size",
            "file_count",
            "when_process_running",
            "mime_prefix",
            "zone_id_min",
        ]
        .iter()
        .any(|k| !r[k].is_null())
            || !arr(&r["has_ancestor"]).is_empty()
            || !arr(&r["when_profile"]).is_empty();
        self.console.rules.draft = Some(r);
        self.console.menu.clear();
        self.focus_next = Some("rule.name".into());
    }
    fn build_rule(&self) -> Result<Value, String> {
        let mut r = self.console.rules.draft.clone().ok_or("未选择规则")?;
        r["name"] = json!(opt(self.val("rule.name")).ok_or("请输入规则名称")?);
        let refs = &self.console.rules.refs;
        if action(&r) == 0 {
            r["target"] = json!(refs.first());
            r["candidates"] = json!([]);
        } else {
            r["target"] = Value::Null;
            r["candidates"] = json!(refs);
        }
        let no_ext = r["no_ext"] == true;
        r.as_object_mut().unwrap().remove("no_ext");
        if self.console.rules.url {
            for k in ["host_glob", "strip_query_params"] {
                r[k] = json!(split(self.val(&format!("rule.{k}"))));
            }
            if arr(&r["host_glob"]).is_empty() {
                return Err("请输入域名".into());
            }
        } else {
            let mut exts = split(self.val("rule.ext"))
                .iter()
                .map(|e| {
                    e.trim_start_matches("*.")
                        .trim_start_matches('.')
                        .to_lowercase()
                })
                .filter(|e| !e.is_empty())
                .collect::<Vec<_>>();
            if no_ext {
                exts.push(String::new());
            }
            r["ext"] = json!(exts);
            for k in ["has_ancestor", "when_profile"] {
                r[k] = json!(split(self.val(&format!("rule.{k}"))));
            }
            let mut dirs = text_list(&r["dir_paths"]);
            if let Some(dir) = opt(self.val("rule.dir")) {
                dirs.push(dir.into());
            }
            r["dir_paths"] = json!(dirs);
            for k in ["min_size", "when_process_running", "mime_prefix"] {
                r[k] = json!(opt(self.val(&format!("rule.{k}"))));
            }
            if let Some(raw) = r["min_size"].as_str()
                && parse_size_threshold(raw).is_none()
            {
                return Err("体积请输入整数，例如 50MB".into());
            }
            r["file_count"] = if let Some(raw) = opt(self.val("rule.file_count")) {
                json!(
                    raw.parse::<usize>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or("选中文件数必须是正整数")?
                )
            } else {
                Value::Null
            };
        }
        Ok(r)
    }
    fn save_rule(&mut self, cx: &mut Cx) {
        let r = match self.build_rule() {
            Ok(r) => r,
            Err(e) => return self.note(e, cx),
        };
        let mut ordered = self.ordered();
        let index = self.console.rules.index.unwrap_or(ordered.len());
        if index > ordered.len() {
            return self.note("规则已经变化，请重新选择", cx);
        }
        if index == ordered.len() {
            ordered.push((None, r));
        } else {
            ordered[index].1 = r;
        }
        let mut config = self.data["config"].clone();
        config[self.rules_key()] = Value::Array(ordered.iter().map(|(_, v)| v.clone()).collect());
        let cfg = match serde_json::from_value::<PylaiosConfig>(config) {
            Ok(c) => c,
            Err(e) => return self.note(e.to_string(), cx),
        };
        let diagnostics = if self.console.rules.url {
            diagnose_url_rules(&cfg.url_rules, &self.lib.apps, &cfg.profiles)
        } else {
            diagnose_file_rules(&cfg.rules, &self.lib.apps, &cfg.profiles)
        };
        if let Some(error) = diagnostics[index]
            .iter()
            .find(|d| d.severity == DiagnosticSeverity::Error)
        {
            return self.note(error.message.clone(), cx);
        }
        self.commit_rules(ordered, cx);
    }
    pub(super) fn sample(&mut self, i: usize) {
        self.console.rules.sample = i;
        self.reset_trace();
        if self.console.rules.url {
            self.set("test.url", URLS[i].1);
            return;
        }
        let (path, sz) = [
            (r"D:\Projects\Pylaios\crates\core\src\model.rs", "15.4 KB"),
            (r"D:\Notes\2026\周报.md", "3.8 KB"),
            (r"D:\Data\before.json", "9.2 KB"),
            (r"D:\Downloads\install_helper.ps1", "2.2 KB"),
            (r"D:\Logs\production.log", "48 MB"),
            (r"D:\Design\封面.png", "1.76 MB"),
        ][i];
        self.set("test.path", path);
        self.set("test.size", sz);
        self.set("test.count", if i == 2 { "2" } else { "1" });
        self.set(
            "test.ancestors",
            if i == 0 { "Cargo.toml, .git" } else { "" },
        );
        self.set("test.processes", "");
        self.console.rules.downloaded = i == 3;
    }
    pub(super) fn trace(&mut self, cx: &mut Cx) {
        let url = self.console.rules.url;
        let (size, n) = if url {
            (None, 1)
        } else {
            let Some(n) = self
                .val("test.count")
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=99).contains(n))
            else {
                return self.note("选中文件数需在 1～99 之间", cx);
            };
            let size = sample_size(self.val("test.size"));
            if size.is_none() && !self.val("test.size").is_empty() {
                return self.note("请输入体积，例如 1.5MB", cx);
            }
            (size, n)
        };
        let raw = self.val(if url { "test.url" } else { "test.path" }).trim();
        let ext = if url {
            "http://"
        } else if raw.ends_with(['\\', '/']) {
            "folder"
        } else {
            Path::new(raw)
                .extension()
                .and_then(|v| v.to_str())
                .unwrap_or_default()
        };
        let target = json!({
            "paths": vec![raw;n], "size": size, "ext": ext,
            "ancestors": split(self.val("test.ancestors")),
            "processes": split(self.val("test.processes")),
            "zone_id": self.console.rules.downloaded.then_some(3),
            "mime_type": null
        });
        if !self.busy.is_empty() {
            return;
        }
        self.reset_trace();
        self.console.rules.pending_trace = true;
        self.console.rules.preview = target.clone();
        self.set("rules", "");
        self.console.rules.filter = 0;
        self.call(
            "traceRoute",
            json!({"subject":target,"kind":if url{"url"}else{"file"},"config":self.data["config"]}),
            cx,
        );
    }
    fn preview(&mut self) {
        let mut info = self.console.rules.preview.clone();
        for (key, v) in self.console.rules.trace["picker"]
            .as_object()
            .into_iter()
            .flatten()
        {
            info[key] = v.clone();
        }
        self.data["picker"] = info;
        self.picker = Picker::default();
        self.sub(None);
        self.dialog("preview");
    }
    fn tester(&mut self, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let t = self.theme;
        let url = self.console.rules.url;
        let mut view = col()
            .id("tester")
            .size_full()
            .p(px(20.))
            .overflow_y_scroll()
            .child(bold("试走一遍", 14., t.ink))
            .child(
                label(
                    if url {
                        "看看网址会停在哪条规则，不会真的打开。"
                    } else {
                        "看看一个文件会停在哪条规则，不会真的打开。"
                    },
                    13.,
                    t.sub,
                )
                .mt(px(4.)),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(px(6.))
                    .mt(px(16.))
                    .mb(px(16.))
                    .children((0..if url { 4 } else { 6 }).map(|i| {
                        click(("sample", i), cx, move |this, _, _| this.sample(i))
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .when(self.console.rules.sample == i, |d| d.bg(t.strong))
                            .hover(move |d| d.bg(t.wash))
                            .child(label(if url { URLS[i].0 } else { SAMPLES[i] }, 13., t.ink))
                    })),
            );
        if url {
            view = view.child(self.form_field("test.url", "网址", "https://", w, cx));
        } else {
            view = view.child(
                col()
                    .gap(px(12.))
                    .flex_none()
                    .child(self.form_field("test.path", "文件路径", "输入要试走的路径", w, cx))
                    .child(
                        row()
                            .gap(px(12.))
                            .child(space().child(self.form_field(
                                "test.size",
                                "体积",
                                "如 1.5MB",
                                w,
                                cx,
                            )))
                            .child(space().child(self.form_field(
                                "test.count",
                                "选中文件数",
                                "1",
                                w,
                                cx,
                            ))),
                    )
                    .child(self.form_field(
                        "test.ancestors",
                        "上级目录里有",
                        ".git, Cargo.toml",
                        w,
                        cx,
                    ))
                    .child(self.form_field("test.processes", "正在运行的进程", "Code.exe", w, cx))
                    .child(
                        click("downloaded", cx, |this, _, _| {
                            this.console.rules.downloaded = !this.console.rules.downloaded;
                            this.reset_trace();
                        })
                        .gap(px(8.))
                        .child(tick(t, self.console.rules.downloaded))
                        .child(label("从网上下载", 13., t.ink)),
                    ),
            );
        }
        view = view.child(
            button("test", t, true, cx, |this, _, cx| this.trace(cx))
                .mt(px(16.))
                .child(icon("Play", 12., t.on))
                .child("开始试走"),
        );
        if self.console.rules.started.is_none()
            && let Some(hit) = self.console.rules.trace["hit"].as_i64()
        {
            let rule = self.rules().get(hit as usize).cloned();
            let preview = self.console.rules.preview.clone();
            let path = s(&preview["paths"][0]);
            let mut icons = row()
                .gap(px(12.))
                .child(file_glyph(s(&preview["ext"]), 36., t))
                .child(icon("ArrowRight", 16., t.gate));
            let (title, desc) = if let Some(r) = &rule {
                let targets = refs(r);
                for id in targets.iter().take(4) {
                    if let Some(a) = self.resolve(id).0 {
                        icons = icons.child(self.app_icon(a, 30.));
                    }
                }
                let labels = targets
                    .iter()
                    .map(|id| self.resolve(id).1)
                    .collect::<Vec<_>>()
                    .join("、");
                (
                    format!("停在第 {} 条「{}」", hit + 1, s(&r["name"])),
                    if action(r) == 0 {
                        let name = if url {
                            pylaios_router::web_host(path).unwrap_or_else(|| "网址".into())
                        } else {
                            Path::new(path)
                                .file_name()
                                .and_then(|v| v.to_str())
                                .unwrap_or(path)
                                .to_owned()
                        };
                        format!("直接用 {labels} 打开 {name}。")
                    } else {
                        format!(
                            "{}：{}",
                            LABELS[action(r)],
                            if labels.is_empty() {
                                "确认后才能打开"
                            } else {
                                &labels
                            }
                        )
                    },
                )
            } else {
                icons = icons.child(label("系统默认程序", 13., t.sub));
                (
                    "没有规则命中".into(),
                    "交给系统记住的默认程序；没有默认程序时弹出选择器。".into(),
                )
            };
            let fade = self.fx.enter(("result", 0), 0.18);
            let cleaned = s(&self.console.rules.trace["cleaned"]);
            view = view.child(
                col()
                    .flex_none()
                    .mt(px(20.))
                    .relative()
                    .opacity(fade)
                    .top(px(10. * (1. - fade)))
                    .pt(px(20.))
                    .border_t_1()
                    .border_color(t.line)
                    .child(icons)
                    .child(bold(title, 14., t.ink).mt(px(12.)))
                    .child(label(desc, 13., t.sub).mt(px(2.)))
                    .when(!cleaned.is_empty() && cleaned != path, |d| {
                        d.child(label(format!("实际打开  {cleaned}"), 13., t.sub))
                    })
                    .when(rule.as_ref().is_none_or(|r| action(r) != 0), |d| {
                        d.child(
                            button("preview", t, false, cx, |this, _, _| this.preview())
                                .mt(px(12.))
                                .child("看看弹出的选择器"),
                        )
                    }),
            );
        }
        view.into_any_element()
    }
    fn target_options(&self) -> Vec<(String, String, Option<usize>)> {
        let q = self.val("targets").trim().to_lowercase();
        let mut out = Vec::new();
        for (k, p) in self.profiles() {
            let id = format!("profile:{k}");
            let (i, n) = self.resolve(&id);
            if !p.is_null() && index_text(&n).contains(&q) {
                out.push((id, n, i));
            }
        }
        for c in self.categories() {
            if index_text(&c).contains(&q) {
                out.push((format!("category:{c}"), format!("分类 · {c}"), None));
            }
        }
        for (i, a) in self.lib.apps.iter().enumerate() {
            if !a.hidden && self.lib.matches(i, &q) {
                out.push((a.id.clone(), a.name.clone(), Some(i)));
            }
        }
        out
    }
    fn select_target(&mut self, id: &str) {
        let r = &mut self.console.rules;
        if let Some(i) = r.refs.iter().position(|v| v == id) {
            r.refs.remove(i);
        } else {
            r.refs.push(id.to_owned());
            if let Some(d) = &mut r.draft
                && action(d) == 0
                && (id.starts_with("category:") || r.refs.len() > 1)
            {
                d["action"] = json!("filter_picker");
            }
        }
    }
    pub(super) fn select_first_target(&mut self, _cx: &mut Cx) {
        if let Some((id, _, _)) = self.target_options().first() {
            self.select_target(id);
            self.dialog("");
        }
    }
    pub(super) fn targets_dialog(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let t = self.theme;
        let options = self.target_options();
        let count = options.len();
        let handle = self
            .console
            .rules
            .targets
            .get_or_insert_with(new_list)
            .clone();
        if handle.item_count() != count {
            handle.reset_with_uniform_height(count, px(40.));
        }
        col()
            .w(px(460.))
            .p(px(16.))
            .gap(px(12.))
            .child(self.dialog_title("选择应用、启动方案或分类", cx))
            .child(self.search("targets", "名称、拼音或别名", true, w, cx))
            .child(
                div()
                    .relative()
                    .h(px(290.))
                    .child(
                        list(
                            handle.clone(),
                            cx.processor(move |this, i: usize, _, cx| {
                                let (id, title, app) = options[i].clone();
                                let on = this.console.rules.refs.contains(&id);
                                let img = app.map(|i| this.app_icon(i, 22.)).unwrap_or_else(|| {
                                    center().size(px(22.)).child(icon("Stack", 18., t.sub))
                                });
                                click(("target", i), cx, move |this, _, _| this.select_target(&id))
                                    .w(px(418.))
                                    .h(px(40.))
                                    .gap(px(10.))
                                    .rounded(px(8.))
                                    .px(px(10.))
                                    .hover(move |d| d.bg(t.wash))
                                    .child(img)
                                    .child(label(title, 13., t.ink).flex_1().truncate())
                                    .child(tick(t, on))
                                    .into_any_element()
                            }),
                        )
                        .size_full(),
                    )
                    .child(scrollbar(&handle, t)),
            )
            .child(
                row()
                    .justify_between()
                    .child(label(format!("{count} 个结果"), 12., t.muted))
                    .child(
                        button("confirm", t, true, cx, |this, _, _| this.dialog("")).child("完成"),
                    ),
            )
    }
    fn editor(&mut self, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let t = self.theme;
        let url = self.console.rules.url;
        let r = self.console.rules.draft.clone().unwrap();
        let new = self.console.rules.index.is_none();
        let title = format!(
            "{}{}规则",
            if new { "新建" } else { "编辑" },
            if url { "网址" } else { "文件" }
        );
        let mut form = col()
            .gap(px(14.))
            .px(px(20.))
            .pb(px(20.))
            .id("rule-editor")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .child(self.form_field("rule.name", "规则名称", "如 Rust 源码直开", w, cx))
            .child(bold(
                if url {
                    "当网址满足"
                } else {
                    "当文件满足"
                },
                14.,
                t.ink,
            ));
        if url {
            form = form
                .child(self.form_field("rule.host_glob", "域名", "github.com, *.github.com", w, cx))
                .child(self.form_field(
                    "rule.strip_query_params",
                    "去掉这些追踪参数",
                    "utm_*, spm",
                    w,
                    cx,
                ))
                .child(
                    button("trackers", t, false, cx, |this, _, _| {
                        let mut a = split(this.val("rule.strip_query_params"));
                        for x in [
                            "utm_*",
                            "spm",
                            "spm_id_from",
                            "vd_source",
                            "fbclid",
                            "gclid",
                        ] {
                            if !a.iter().any(|v| v == x) {
                                a.push(x.into());
                            }
                        }
                        this.set("rule.strip_query_params", a.join(", "));
                    })
                    .child("添加常见追踪参数"),
                );
        } else {
            let check = |cx: &Cx, key: &'static str, n: &'static str| {
                let on = if key == "zone_id_min" {
                    !r[key].is_null()
                } else {
                    r[key] == true
                };
                click(key, cx, move |this, _, _| {
                    if let Some(r) = &mut this.console.rules.draft {
                        r[key] = if key == "zone_id_min" {
                            json!((!on).then_some(3))
                        } else {
                            json!(!on)
                        };
                    }
                })
                .gap(px(8.))
                .child(tick(t, on))
                .child(label(n, 13., t.ink))
            };
            form = form
                .child(self.form_field("rule.ext", "后缀", "rs, toml；文件夹填 folder", w, cx))
                .child(check(cx, "no_ext", "包括无后缀文件"))
                .children(
                    text_list(&r["dir_paths"])
                        .into_iter()
                        .enumerate()
                        .map(|(i, n)| {
                            row()
                                .child(label(n, 13., t.ink).flex_1().truncate())
                                .child(tool(
                                    ("del-dir", i),
                                    "X",
                                    "移除目录",
                                    t,
                                    cx,
                                    move |this, _, _| {
                                        if let Some(d) = &mut this.console.rules.draft {
                                            d["dir_paths"].as_array_mut().unwrap().remove(i);
                                        }
                                    },
                                ))
                        }),
                )
                .child(self.form_field("rule.dir", "限定目录", "不限目录，回车添加", w, cx))
                .child(check(cx, "dir_recursive", "包括子目录"))
                .child(
                    click("advanced", cx, |this, _, _| {
                        this.console.rules.advanced = !this.console.rules.advanced
                    })
                    .gap(px(6.))
                    .child(label(
                        if self.console.rules.advanced {
                            "收起更多条件"
                        } else {
                            "更多条件"
                        },
                        13.,
                        t.sub,
                    ))
                    .child(icon("CaretDown", 13., t.muted)),
                );
            let show = self.console.rules.advanced;
            let k = self
                .fx
                .value(("advanced", 0), f32::from(show), f32::from(show), ease(0.2));
            if k > 0. {
                let fields = col()
                    .gap(px(12.))
                    .flex_none()
                    .opacity(k)
                    .overflow_hidden()
                    .when(k < 1., |d| d.max_h(px(350. * k)))
                    .child(self.form_field(
                        "rule.has_ancestor",
                        "上级目录里有",
                        ".git, Cargo.toml",
                        w,
                        cx,
                    ))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(space().child(self.form_field(
                                "rule.min_size",
                                "体积不小于",
                                "50MB",
                                w,
                                cx,
                            )))
                            .child(space().child(self.form_field(
                                "rule.file_count",
                                "选中文件数",
                                "不限",
                                w,
                                cx,
                            ))),
                    )
                    .child(self.form_field(
                        "rule.when_process_running",
                        "正在运行的进程",
                        "Code.exe",
                        w,
                        cx,
                    ))
                    .child(self.form_field("rule.mime_prefix", "内容类型", "text/", w, cx))
                    .child(self.form_field(
                        "rule.when_profile",
                        "适用场景",
                        "不限场景，如 dev, work",
                        w,
                        cx,
                    ))
                    .child(check(cx, "zone_id_min", "从网上下载"));
                form = form.child(fields);
            }
        }
        let a = action(&r);
        form = form
            .child(bold("就这样打开", 14., t.ink))
            .child(
                col()
                    .relative()
                    .child(
                        self.fx
                            .track(("rule-action", 0))
                            .backdrop(t.wash, 8., SLIDE),
                    )
                    .gap(px(6.))
                    .children((0..2).map(|j| {
                        row().gap(px(6.)).children((j * 2..j * 2 + 2).map(|i| {
                            click(("action", i), cx, move |this, _, _| {
                                if let Some(d) = &mut this.console.rules.draft {
                                    d["action"] = json!(ACTIONS[i]);
                                }
                                if i == 0 {
                                    this.console
                                        .rules
                                        .refs
                                        .retain(|v| !v.starts_with("category:"));
                                    this.console.rules.refs.truncate(1);
                                }
                            })
                            .flex_1()
                            .justify_center()
                            .h(px(36.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(if i == a { t.ink } else { t.edge })
                            .when(i == a, |d| {
                                d.relative()
                                    .child(self.fx.track(("rule-action", 0)).marker(i))
                            })
                            .child(label(LABELS[i], 13., t.ink))
                        }))
                    })),
            )
            .child(label(
                [
                    "直接使用所选应用打开。",
                    "只显示下方候选，按顺序排列。",
                    "把这些候选放在选择器最前面。",
                    "先提醒确认来源，再选择应用。",
                ][a],
                12.,
                t.muted,
            ));
        for (i, id) in self.console.rules.refs.clone().into_iter().enumerate() {
            let (idx, n) = self.resolve(&id);
            form = form.child(
                row()
                    .gap(px(6.))
                    .when_some(idx, |d, i| d.child(self.app_icon(i, 22.)))
                    .child(label(n, 13., t.ink).flex_1().truncate())
                    .when(i > 0, |d| {
                        d.child(tool(
                            ("raise", i),
                            "ArrowUp",
                            "上移",
                            t,
                            cx,
                            move |this, _, _| this.console.rules.refs.swap(i, i - 1),
                        ))
                    })
                    .child(tool(
                        ("del-ref", i),
                        "X",
                        "移除",
                        t,
                        cx,
                        move |this, _, _| {
                            this.console.rules.refs.remove(i);
                        },
                    )),
            );
        }
        form = form.child(
            button("targets", t, false, cx, |this, _, _| {
                this.set("targets", "");
                this.dialog("targets");
                this.focus_next = Some("targets".into());
            })
            .child(icon("Plus", 14., t.ink))
            .child("选择应用、方案或分类"),
        );
        col()
            .size_full()
            .child(
                row()
                    .p(px(20.))
                    .justify_between()
                    .child(bold(title, 14., t.ink))
                    .child(tool(
                        "close-rule",
                        "X",
                        "关闭编辑",
                        t,
                        cx,
                        |this, _, _| this.console.rules.draft = None,
                    )),
            )
            .child(form)
            .child(
                row()
                    .justify_end()
                    .p(px(16.))
                    .border_t_1()
                    .border_color(t.line)
                    .gap(px(8.))
                    .child(
                        button("cancel-rule", t, false, cx, |this, _, _| {
                            this.console.rules.draft = None
                        })
                        .child("取消"),
                    )
                    .child(
                        button("save-rule", t, true, cx, |this, _, cx| this.save_rule(cx))
                            .child("保存规则"),
                    ),
            )
            .into_any_element()
    }
    pub(super) fn add_rule_dir(&mut self) {
        if let Some(v) = opt(self.val("rule.dir")).map(String::from)
            && let Some(r) = &mut self.console.rules.draft
        {
            let mut dirs = text_list(&r["dir_paths"]);
            dirs.push(v);
            r["dir_paths"] = json!(dirs);
            self.set("rule.dir", "");
            self.focus_next = Some("rule.dir".into());
        }
    }
    fn update_diagnostics(&mut self) {
        if self.console.rules.diagnostics.is_some() {
            return;
        }
        if let Ok(cfg) = serde_json::from_value::<PylaiosConfig>(self.data["config"].clone()) {
            self.console.rules.diagnostics = Some(if self.console.rules.url {
                diagnose_url_rules(&cfg.url_rules, &self.lib.apps, &cfg.profiles)
            } else {
                diagnose_file_rules(&cfg.rules, &self.lib.apps, &cfg.profiles)
            });
        }
    }
    fn rule_row(&mut self, i: usize, n: usize, cx: &Cx) -> Div {
        let r = &self.rules()[i];
        let t = self.theme;
        let state = &self.console.rules;
        let reached = state.started.is_none() || i < state.reached;
        let hit = reached && state.trace["hit"].as_u64() == Some(i as u64);
        let tested = reached
            && state.trace["hit"]
                .as_i64()
                .is_some_and(|index| index < 0 || index as usize >= i);
        let verdict = &state.trace["verdicts"][i];
        let key = state.row_keys[i];
        let target = i as f32 * RULE_HEIGHT;
        let offset = self.fx.value(("rule-row", key), target, target, SLIDE) - target;
        let enabled = r["enabled"] == true;
        let dim = !enabled || !state.trace.is_null() && !hit && reached;
        let menu = self.console.menu == "rule" && state.menu_index == i;
        let name = s(&r["name"]).to_owned();
        let epoch = state.drag_epoch;
        let summary = condition(r, state.url);
        let a = action(r);
        let reason = if !tested {
            String::new()
        } else if hit {
            "命中".into()
        } else {
            s(&verdict["reason"]).to_owned()
        };
        let diagnostics = state
            .diagnostics
            .as_ref()
            .and_then(|d| d.get(i))
            .filter(|d| !d.is_empty())
            .cloned();
        let display = refs(r).first().and_then(|v| self.resolve(v).0);
        let circle = center()
            .size(px(27.))
            .rounded_full()
            .bg(if hit { t.gate } else { t.paper })
            .border_1()
            .border_color(if tested { t.gate } else { t.edge })
            .child(label(
                (i + 1).to_string(),
                12.,
                if hit { rgb(0xffffff).into() } else { t.sub },
            ));
        let actions = row()
            .gap(px(5.))
            .when_some(display, |d, idx| d.child(self.app_icon(idx, 20.)))
            .child(
                click(("enable", i), cx, move |this, _, cx| {
                    let mut rules = this.ordered();
                    rules[i].1["enabled"] = json!(!enabled);
                    this.commit_rules(rules, cx);
                })
                .ml(px(9.))
                .child(self.fx.toggle(
                    (
                        if self.console.rules.url {
                            "web-rule"
                        } else {
                            "file-rule"
                        },
                        key,
                    ),
                    t,
                    enabled,
                )),
            )
            .child(
                tool(
                    ("menu", i),
                    "DotsThree",
                    "更多操作",
                    t,
                    cx,
                    move |this, _, _| {
                        this.console.rules.menu_index = i;
                        this.console.menu = if menu { String::new() } else { "rule".into() };
                    },
                )
                .size(px(26.)),
            )
            .child(
                row()
                    .id(("drag", i))
                    .cursor_move()
                    .child(icon("DotsSixVertical", 14., t.muted))
                    .on_drag(
                        DragRule {
                            index: i,
                            epoch,
                            name: name.clone(),
                            t,
                        },
                        |r, _, _, cx| {
                            cx.new(|_| DragRule {
                                index: r.index,
                                epoch: r.epoch,
                                name: r.name.clone(),
                                t: r.t,
                            })
                        },
                    ),
            );
        let content = click(("rule", i), cx, move |this, _, _| this.edit_rule(Some(i)))
            .flex_1()
            .min_w_0()
            .h(px(RULE_HEIGHT))
            .px(px(12.))
            .gap(px(8.))
            .rounded(px(12.))
            .when(
                self.console.rules.index == Some(i) && self.console.rules.draft.is_some(),
                |d| d.bg(t.strong),
            )
            .when(hit, |d| d.bg(t.tint))
            .when(dim, |d| d.opacity(0.5))
            .hover(move |d| d.bg(t.wash))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(label(name, 14., t.ink).truncate())
                    .child(label(summary, 12., t.muted).truncate()),
            )
            .when_some(diagnostics, |d, issues| {
                let color = if issues
                    .iter()
                    .any(|v| v.severity == DiagnosticSeverity::Error)
                {
                    t.error
                } else {
                    t.warn
                };
                let message = issues
                    .iter()
                    .map(|v| v.message.as_str())
                    .collect::<Vec<_>>()
                    .join("；");
                d.child(
                    row()
                        .id(("diagnosis", i))
                        .child(icon("Warning", 16., color))
                        .tooltip(move |w, cx| {
                            component::tooltip::Tooltip::new(message.clone()).build(w, cx)
                        }),
                )
            })
            .when(!reason.is_empty(), |d| {
                let k = self.fx.enter(("reason", i), 0.16);
                d.child(
                    label(reason, 12., if hit { t.accent } else { t.muted })
                        .relative()
                        .left(px(-8. * (1. - k)))
                        .opacity(k)
                        .mr(px(70.))
                        .max_w(relative(0.22))
                        .truncate(),
                )
            })
            .child(label(LABELS[a], 12., t.sub))
            .child(actions);
        let item = row()
            .gap(px(16.))
            .child(circle)
            .child(content)
            .drag_over::<DragRule>(move |d, _, _, _| d.bg(t.tint))
            .on_drop(cx.listener(move |this, r: &DragRule, _, cx| {
                if r.epoch == this.console.rules.drag_epoch {
                    this.reorder(r.index, i, cx);
                }
            }));
        col()
            .flex_none()
            .relative()
            .top(px(offset))
            .child(item)
            .when(menu, |d| {
                d.child(
                    row().h(px(MENU_HEIGHT)).justify_end().gap(px(6.)).children(
                        ["上移", "下移", "复制", "删除"]
                            .into_iter()
                            .enumerate()
                            .map(|(j, nm)| {
                                button(("rule-op", j), t, false, cx, move |this, _, cx| {
                                    this.console.menu.clear();
                                    match j {
                                        0 if i > 0 => this.reorder(i, i - 1, cx),
                                        1 if i + 1 < n => this.reorder(i, i + 1, cx),
                                        2 => {
                                            this.edit_rule(Some(i));
                                            this.console.rules.index = None;
                                            this.set(
                                                "rule.name",
                                                format!("{} 副本", this.val("rule.name")),
                                            );
                                        }
                                        3 => this.dialog("removeRule"),
                                        _ => {}
                                    }
                                })
                                .child(nm)
                            }),
                    ),
                )
            })
    }
    pub(super) fn rules_view(&mut self, width: f32, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let t = self.theme;
        let url = self.console.rules.url;
        let editing = self.console.rules.draft.is_some();
        let wide = width >= 1024.;
        self.update_diagnostics();
        let mut main = col()
            .h_full()
            .flex_1()
            .min_w_0()
            .pt(px(20.))
            .px(px(24.))
            .child(
                row()
                    .items_start()
                    .child(
                        col().flex_1().child(bold("路由规则", 21., t.ink)).child(
                            label(
                                "从上往下逐条比对，第一条命中的规则生效。拖动可以调整顺序。",
                                13.,
                                t.sub,
                            )
                            .mt(px(4.)),
                        ),
                    )
                    .when(!wide, |d| {
                        d.child(
                            button("test-panel", t, false, cx, |this, _, _| {
                                this.console.rules.draft = None;
                                this.console.rules.tester_open = true;
                            })
                            .mr(px(8.))
                            .child(icon("Path", 14., t.ink))
                            .child("试走"),
                        )
                    })
                    .child(
                        button("new-rule", t, false, cx, |this, _, _| this.edit_rule(None))
                            .child(icon("Plus", 14., t.ink))
                            .child("新建规则"),
                    ),
            );
        let tabs = row()
            .h(px(42.))
            .mt(px(8.))
            .gap(px(16.))
            .border_b_1()
            .border_color(t.line)
            .children(["文件", "网址"].into_iter().enumerate().map(|(i, n)| {
                self.fx
                    .tab(("type", i), n, url == (i == 1), t, cx, move |this, _, _| {
                        this.switch_rules(i == 1)
                    })
                    .child(label(
                        arr(&self.data["config"][if i == 0 { "rules" } else { "url_rules" }])
                            .len()
                            .to_string(),
                        12.,
                        t.muted,
                    ))
            }))
            .child(space())
            .child(
                self.search("rules", "规则、后缀或应用", false, w, cx)
                    .w(px(if wide { 208. } else { 152. })),
            )
            .map(|d| {
                d.children(
                    ["全部", "启用", "停用", "拦截"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, n)| {
                            self.fx.tab(
                                ("status", i),
                                n,
                                self.console.rules.filter == i,
                                t,
                                cx,
                                move |this, _, _| this.console.rules.filter = i,
                            )
                        }),
                )
            });
        let mut rows = col()
            .min_h_0()
            .flex_1()
            .relative()
            .pt(px(16.))
            .id("rules-list")
            .track_scroll(&self.console.rules.scroll)
            .overflow_y_scroll();
        let q = self.val("rules").trim().to_lowercase();
        let filter = self.console.rules.filter;
        let n = self.rules().len();
        if self.console.rules.row_keys.len() != n {
            self.apply_order(n);
        }
        // Reveal each verdict when its node is reached. Long lists finish in
        // bounded time; filtering or reduced motion reveals the result at once.
        let state = &mut self.console.rules;
        let menu =
            (self.console.menu == "rule" && state.menu_index < n).then_some(state.menu_index);
        let progress = state.trace["hit"].as_i64().map(|hit| {
            let end = usize::try_from(hit).unwrap_or(n).min(n);
            let duration = (end as f32 * 0.17).min(1.5);
            let mut position = end as f32;
            if let Some(start) = state.started {
                let elapsed = start.elapsed().as_secs_f32();
                if !cx.reduce_motion() && filter == 0 && q.is_empty() && elapsed < duration {
                    position *= elapsed / duration;
                    state.reached = position.floor() as usize + 1;
                    w.request_animation_frame();
                } else {
                    state.started = None;
                }
                if filter == 0 && q.is_empty() {
                    let height = f32::from(state.scroll.bounds().size.height);
                    let y = node_y(position, n, menu);
                    let offset = -f32::from(state.scroll.offset().y);
                    if height >= RULE_HEIGHT {
                        let pad = RULE_HEIGHT / 2.;
                        let top = offset.clamp((y + pad - height).max(0.), y - pad);
                        if top != offset {
                            state.scroll.set_offset(point(px(0.), px(-top)));
                        }
                    }
                }
            }
            node_y(position, n, menu)
        });
        let missed = state.started.is_none() && state.trace["hit"] == -1;
        if n > 0 && q.is_empty() && filter == 0 {
            rows = rows.child(
                div()
                    .absolute()
                    .left(px(13.))
                    .top(px(FIRST_NODE))
                    .h(px(node_y(n as f32, n, menu) - FIRST_NODE))
                    .w(px(1.))
                    .bg(t.edge),
            );
            if let Some(y) = progress {
                rows = rows.child(
                    div()
                        .absolute()
                        .left(px(12.))
                        .top(px(FIRST_NODE))
                        .w(px(3.))
                        .h(px(y - FIRST_NODE))
                        .rounded_full()
                        .bg(t.gate),
                );
            }
        }
        let mut shown = 0;
        for i in 0..n {
            let r = &self.rules()[i];
            if match filter {
                1 => r["enabled"] != true,
                2 => r["enabled"] == true,
                3 => action(r) != 3,
                _ => false,
            } {
                continue;
            }
            if !q.is_empty()
                && !index_text(&format!(
                    "{} {} {}",
                    s(&r["name"]),
                    condition(r, url),
                    refs(r)
                        .iter()
                        .map(|id| self.resolve(id).1)
                        .collect::<Vec<_>>()
                        .join(" ")
                ))
                .contains(&q)
            {
                continue;
            }
            shown += 1;
            rows = rows.child(self.rule_row(i, n, cx));
        }
        if shown == 0 {
            let (title, hint) = if n > 0 {
                ("没有符合条件的规则", "换个关键词或筛选条件。")
            } else if url {
                (
                    "还没有网址规则",
                    "可以按域名分流到不同浏览器，并去掉追踪参数。",
                )
            } else {
                (
                    "还没有文件规则",
                    "新建一条，或在选择器里勾选「以后都用它」自动生成。",
                )
            };
            rows = rows.child(
                col()
                    .items_center()
                    .mt(px(56.))
                    .gap(px(6.))
                    .child(bold(title, 14., t.ink))
                    .child(label(hint, 13., t.muted)),
            );
        } else if q.is_empty() && filter == 0 {
            rows = rows.child(
                row()
                    .gap(px(16.))
                    .h(px(FALLBACK_HEIGHT))
                    .flex_none()
                    .child(
                        center()
                            .size(px(27.))
                            .rounded_full()
                            .bg(t.paper)
                            .border_1()
                            .border_color(if missed { t.gate } else { t.edge })
                            .child(div().size(px(8.)).rounded_full().bg(if missed {
                                t.gate
                            } else {
                                t.edge
                            })),
                    )
                    .child(label(
                        "都没命中：交给系统默认程序；没有默认程序时弹出选择器。",
                        13.,
                        t.sub,
                    )),
            );
        }
        if let Some(y) = progress
            && self.console.rules.started.is_some()
        {
            let k = self.fx.value(("trace-dot", 0), 1., 0., SLIDE);
            let diameter = (14. * k).max(0.1);
            rows = rows.child(
                div()
                    .absolute()
                    .left(px(13.5 - diameter * 0.5))
                    .top(px(y - diameter * 0.5))
                    .size(px(diameter))
                    .rounded_full()
                    .bg(t.gate)
                    .border_2()
                    .border_color(t.paper),
            );
        }
        let scroll = &self.console.rules.scroll;
        main = main.child(tabs).child(
            col()
                .min_h_0()
                .flex_1()
                .relative()
                .child(rows)
                .child(scrollbar(scroll, t)),
        );
        let page = row().size_full().relative().child(main);
        if !wide && !editing && !self.console.rules.tester_open {
            return page.into_any_element();
        }
        let side = if editing {
            self.editor(w, cx)
        } else {
            self.tester(w, cx)
        };
        let fade = if editing {
            self.fx.enter(
                ("edit-rule", self.console.rules.index.unwrap_or(usize::MAX)),
                0.16,
            )
        } else {
            1.
        };
        let panel = div()
            .w(px(372.))
            .flex_none()
            .relative()
            .h_full()
            .bg(t.paper)
            .border_l_1()
            .border_color(t.line)
            .child(
                div()
                    .size_full()
                    .relative()
                    .opacity(fade)
                    .left(px(12. * (1. - fade)))
                    .child(side),
            )
            .when(!wide, |d| {
                d.absolute().right_0().top_0().shadow_lg().occlude()
            })
            .when(!wide && !editing, |d| {
                d.child(
                    tool("hide-test", "X", "收起", t, cx, |this, _, _| {
                        this.console.rules.tester_open = false
                    })
                    .absolute()
                    .top(px(12.))
                    .right(px(12.)),
                )
            });
        page.child(panel).into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::{node_y, sample_size};
    #[test]
    fn trace_follows_expanded_actions_and_shorter_fallback() {
        assert_eq!(node_y(0., 3, Some(0)), 47.);
        assert_eq!(node_y(0.5, 3, Some(0)), 94.);
        assert_eq!(node_y(1., 3, Some(0)), 141.);
        assert_eq!(node_y(1., 3, Some(1)), 109.);
        assert_eq!(node_y(3., 3, None), 229.);
        assert_eq!(node_y(2.5, 3, Some(2)), 216.);
        assert_eq!(node_y(3., 3, Some(2)), 261.);
    }
    #[test]
    fn sample_allows_fractional_sizes_but_not_invalid_units() {
        assert_eq!(sample_size("3.8 KB"), Some(3891));
        assert_eq!(sample_size("1.5MB"), Some(1572864));
        assert_eq!(sample_size("1xb"), None);
    }
}
