//! Native desktop host. A serial worker owns the business session. The GPUI
//! thread never waits for SQLite, shell icons, network requests or setup.
use anyhow::Result;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::FluentBuilder as _, *};
use pylaios_core::{AppEntry, MotionMode, WindowPosition, category};
use pylaios_discovery::{StateStore, build_pinyin_keys};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};
mod assets;
mod console;
mod design;
mod motion;
use motion::*;
mod picker;
mod popup;
mod scroll;
mod wizard;
use console::Console;
use design::*;
use picker::Picker;
use wizard::Wizard;

type Cx<'a> = gpui_kit::Context<'a, Screen>;
type Tx = async_channel::Sender<Event>;
#[derive(Clone, Copy, PartialEq)]
pub enum View {
    Console,
    Picker,
    Setup,
}
pub trait Desktop: Send + 'static {
    fn invoke(&mut self, method: &str, args: Value, ctx: &Context) -> Result<Value>;
}
pub enum HostEvent {
    Show(Box<dyn Desktop>),
    Shutdown,
}

enum Event {
    Host(HostEvent),
    Progress(u64, usize),
    Exit,
    Result(
        u64,
        &'static str,
        Result<Value, String>,
        Option<Arc<Library>>,
    ),
    Icons(u64, u64, Vec<(usize, Option<Arc<RenderImage>>)>),
}
enum Job {
    Start(u64, Box<dyn Desktop>),
    Call(&'static str, Value),
    Release,
}
pub struct Context {
    tx: Tx,
    session: u64,
    library: std::cell::RefCell<Option<Arc<Library>>>,
}
impl Context {
    pub fn progress(&self, i: usize) {
        let _ = self.tx.try_send(Event::Progress(self.session, i));
    }
    pub fn exit(&self) {
        let _ = self.tx.try_send(Event::Exit);
    }
    pub fn apps(&self, db: &Path, apps: Vec<AppEntry>) {
        self.library.replace(Some(Arc::new(Library::new(db, apps))));
    }
}
#[derive(Default)]
struct Library {
    db: PathBuf,
    apps: Vec<AppEntry>,
    ids: HashMap<String, usize>,
    search: Vec<String>,
}
impl Library {
    fn new(db: &Path, apps: Vec<AppEntry>) -> Self {
        let ids = apps
            .iter()
            .enumerate()
            .map(|(i, a)| (a.id.clone(), i))
            .collect();
        let search = apps
            .iter()
            .map(|a| {
                let mut fields = format!(
                    "{}\n{}\n{}",
                    a.name,
                    a.exec_path.display(),
                    a.aliases.join("\n")
                )
                .to_lowercase();
                // Names already have persistent search keys. Index only aliases here.
                fields.push('\n');
                fields.push_str(&a.pinyin_full);
                fields.push('\n');
                fields.push_str(&a.pinyin_abbr);
                for field in &a.aliases {
                    let (py, abbr) = build_pinyin_keys(field);
                    fields.push_str(&format!("\n{py}\n{abbr}"));
                }
                fields
            })
            .collect();
        Self {
            db: db.into(),
            apps,
            ids,
            search,
        }
    }
    fn find(&self, id: &str) -> Option<usize> {
        self.ids
            .get(id)
            .or_else(|| self.ids.get(id.strip_prefix("app:")?))
            .copied()
            .or_else(|| self.apps.iter().position(|a| a.matches_name(id)))
    }
    fn matches(&self, i: usize, q: &str) -> bool {
        q.split_whitespace().all(|w| self.search[i].contains(w))
    }
}
fn worker(rx: mpsc::Receiver<Job>, tx: Tx) {
    let mut ctx = Context {
        tx,
        session: 0,
        library: Default::default(),
    };
    let mut handler = None;
    for job in rx {
        let (method, args) = match job {
            Job::Start(id, d) => {
                ctx.session = id;
                handler = Some(d);
                ("load", Value::Null)
            }
            Job::Call(m, a) => (m, a),
            Job::Release => {
                handler = None;
                continue;
            }
        };
        let Some(d) = handler.as_mut() else { continue };
        let result = match method {
            "chooseDir" | "chooseFile" => {
                let dialog = rfd::FileDialog::new();
                Ok(json!(if method == "chooseDir" {
                    dialog.pick_folder()
                } else {
                    dialog.pick_file()
                }))
            }
            _ => d.invoke(method, args, &ctx).map_err(|e| format!("{e:#}")),
        };
        if ctx
            .tx
            .try_send(Event::Result(
                ctx.session,
                method,
                result,
                ctx.library.take(),
            ))
            .is_err()
        {
            break;
        }
    }
}
struct IconJob {
    session: u64,
    generation: u64,
    library: std::sync::Weak<Library>,
    index: usize,
}
fn load_icons(rx: mpsc::Receiver<IconJob>, tx: Tx) {
    let mut store = None;
    for first in &rx {
        let mut jobs = vec![first];
        jobs.extend(rx.try_iter().take(47));
        let newest = jobs.last().unwrap();
        let Some(lib) = newest.library.upgrade() else {
            continue;
        };
        let ids = jobs
            .iter()
            .filter(|j| j.session == newest.session && j.generation == newest.generation)
            .map(|j| j.index)
            .collect::<Vec<_>>();
        if store.as_ref().is_none_or(|(db, _)| db != &lib.db) {
            store = StateStore::open(&lib.db).ok().map(|s| (lib.db.clone(), s));
        }
        let mut cache = store.as_mut().and_then(|(_, s)| {
            s.load_or_extract_icon_refs(ids.iter().map(|&i| &lib.apps[i]))
                .ok()
        });
        let images = ids
            .into_iter()
            .map(|i| {
                let image = cache
                    .as_mut()
                    .and_then(|c| c.icons.remove(&lib.apps[i].id))
                    .and_then(|mut icon| {
                        for p in icon.rgba.as_chunks_mut::<4>().0 {
                            p.swap(0, 2);
                        }
                        let img = image::RgbaImage::from_raw(icon.width, icon.height, icon.rgba)?;
                        Some(Arc::new(RenderImage::new(smallvec::smallvec![
                            image::Frame::new(img)
                        ])))
                    });
                (i, image)
            })
            .collect();
        if tx
            .try_send(Event::Icons(newest.session, newest.generation, images))
            .is_err()
        {
            break;
        }
    }
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn text_list(v: &Value) -> Vec<String> {
    arr(v).iter().map(|v| s(v).to_owned()).collect()
}
fn split(raw: &str) -> Vec<String> {
    raw.split([',', '，', '\n'])
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(String::from)
        .collect()
}
fn opt(raw: &str) -> Option<&str> {
    (!raw.trim().is_empty()).then(|| raw.trim())
}
fn index_text(label: &str) -> String {
    let (p, a) = build_pinyin_keys(label);
    format!("{}\n{p}\n{a}", label.to_lowercase())
}
fn ext_label(ext: &str) -> String {
    match ext {
        "http://" => "网址".into(),
        "folder" => "文件夹".into(),
        "" => "无后缀".into(),
        _ => format!(".{ext}"),
    }
}
fn new_list() -> ListState {
    ListState::new(0, ListAlignment::Top, px(80.))
}
struct Screen {
    view: View,
    hosted: bool,
    visible: bool,
    session: u64,
    shown: Instant,
    activated: bool,
    pending: Option<HostEvent>,
    jobs: mpsc::Sender<Job>,
    icons: mpsc::Sender<IconJob>,
    generation: u64,
    lib: Arc<Library>,
    images: HashMap<usize, Option<Arc<RenderImage>>>,
    visible_icons: HashSet<usize>,
    data: Value,
    busy: &'static str,
    notice: String,
    notice_id: u64,
    theme: Palette,
    fx: Effects,
    focus: FocusHandle,
    focus_next: Option<String>,
    inputs: HashMap<String, (Entity<InputState>, Subscription)>,
    values: HashMap<String, String>,
    picker: Picker,
    console: Console,
    wizard: Wizard,
    choose_key: String,
}
impl Screen {
    fn general(&self) -> &Value {
        &self.data["config"]["general"]
    }
    fn motion_mode(&self) -> MotionMode {
        serde_json::from_value(self.general()["motion"].clone()).unwrap_or_default()
    }
    fn profiles(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.data["config"]["profiles"]
            .as_object()
            .into_iter()
            .flatten()
    }
    fn resolve(&self, id: &str) -> (Option<usize>, String) {
        if let Some(key) = id.strip_prefix("profile:") {
            let p = &self.data["config"]["profiles"][key];
            let i = self.lib.find(s(&p["app_id"]));
            return (
                i,
                i.map(|i| format!("{} · {}", self.lib.apps[i].name, s(&p["label"])))
                    .unwrap_or_else(|| id.into()),
            );
        }
        if let Some(cat) = id.strip_prefix("category:") {
            return (None, cat.into());
        }
        let i = self.lib.find(id);
        (
            i,
            i.map(|i| self.lib.apps[i].name.clone())
                .unwrap_or_else(|| id.into()),
        )
    }
    fn new(
        view: View,
        hosted: bool,
        jobs: mpsc::Sender<Job>,
        icons: mpsc::Sender<IconJob>,
        rx: async_channel::Receiver<Event>,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        if view == View::Picker {
            popup::configure_native_popup_window(w);
            if hosted {
                popup::hide_popup(w);
            }
        }
        let entity = cx.weak_entity();
        w.on_window_should_close(cx, move |w, cx| {
            let _ = entity.update(cx, |this, cx| this.close(w, cx));
            false
        });
        if view != View::Setup {
            let entity = cx.weak_entity();
            let handle = w.window_handle();
            cx.intercept_keystrokes(move |event, w, cx| {
                if w.window_handle() == handle {
                    let _ = entity.update(cx, |this, cx| {
                        if this.visible
                            && !this.data.is_null()
                            && this.is_picker_active()
                            && this.catches_navigation(&event.keystroke)
                        {
                            this.pick_key(&event.keystroke, w, cx);
                        }
                    });
                }
            })
            .detach();
        }
        cx.observe_window_activation(w, |this, w, cx| {
            if !this.visible {
                return;
            }
            if w.is_window_active() {
                sync_motion(cx, this.motion_mode());
                this.activated = true;
                if this.general()["theme"] == "system" && this.theme.dark != system_dark() {
                    this.apply_theme(cx);
                    cx.notify();
                }
                if this.view == View::Console && this.console.page == 2 && this.busy.is_empty() {
                    this.call("history", Value::Null, cx);
                }
            } else if this.view == View::Picker
                && this.activated
                && this.shown.elapsed() > Duration::from_millis(200)
                && this.busy.is_empty()
                && this.picker.warning.is_empty()
            {
                this.close(w, cx);
            }
        })
        .detach();
        cx.spawn_in(w, async move |weak, cx| {
            while let Ok(event) = rx.recv().await {
                if cx
                    .update(|w, cx| weak.update(cx, |this, cx| this.event(event, w, cx)))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            view,
            hosted,
            session: 1,
            visible: !hosted,
            shown: Instant::now(),
            activated: w.is_window_active(),
            pending: None,
            jobs,
            icons,
            generation: 0,
            lib: Default::default(),
            images: Default::default(),
            visible_icons: HashSet::new(),
            data: Value::Null,
            busy: if hosted { "" } else { "load" },
            notice: String::new(),
            notice_id: 0,
            theme: Palette::new(false),
            fx: Effects::default(),
            focus,
            focus_next: None,
            inputs: HashMap::new(),
            values: HashMap::new(),
            picker: Picker::default(),
            console: Console::default(),
            wizard: Wizard::default(),
            choose_key: String::new(),
        }
    }
    fn release(&mut self) {
        self.session += 1;
        self.fx = Effects::default();
        self.visible = false;
        self.activated = false;
        self.focus_next = None;
        self.inputs.clear();
        self.values.clear();
        self.notice.clear();
        self.images = HashMap::new();
        self.visible_icons = HashSet::new();
        self.data = Value::Null;
        self.lib = Default::default();
        self.picker = Picker::default();
        self.busy = "";
        let _ = self.jobs.send(Job::Release);
    }
    fn close(&mut self, w: &mut Window, cx: &mut Cx) {
        if matches!(
            self.busy,
            "setup"
                | "installUpdate"
                | "launch"
                | "systemDefault"
                | "openInstalled"
                | "rules"
                | "urlRules"
                | "general"
                | "integration"
                | "modifiers"
                | "trust"
                | "profile"
                | "category"
                | "hidden"
                | "removeApp"
                | "upsertApp"
                | "discovery"
        ) {
            return;
        }
        if self.hosted {
            self.release();
            popup::hide_popup(w);
            cx.notify();
        } else {
            w.remove_window();
            cx.quit();
        }
    }
    fn call(&mut self, method: &'static str, args: Value, cx: &mut Cx) {
        if !self.busy.is_empty() {
            if method == "history" {
                self.console.refresh_history = true;
            } else if method != self.busy {
                self.note("正在处理上一项操作，请稍后重试", cx);
            }
            return;
        }
        self.busy = method;
        self.notice.clear();
        if self.jobs.send(Job::Call(method, args)).is_err() {
            self.busy = "";
            self.notice = "后台任务已退出".into();
        }
        cx.notify();
    }
    fn note(&mut self, t: impl Into<String>, cx: &mut Cx) {
        self.notice = t.into();
        self.notice_id += 1;
        let id = self.notice_id;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = this.update(cx, |this, cx| {
                if this.notice_id == id {
                    this.notice.clear();
                    cx.notify()
                }
            });
        })
        .detach();
    }
    fn event(&mut self, event: Event, w: &mut Window, cx: &mut Cx) {
        match event {
            Event::Host(e) if matches!(self.busy, "launch" | "systemDefault") => {
                self.pending = Some(e)
            }
            Event::Exit | Event::Host(HostEvent::Shutdown) => {
                w.remove_window();
                cx.quit();
                return;
            }
            Event::Host(HostEvent::Show(d)) => {
                self.release();
                self.busy = "load";
                let _ = self.jobs.send(Job::Start(self.session, d));
            }
            Event::Progress(id, i) if id == self.session => self.wizard.step = i.min(3),
            Event::Icons(id, g, icons) if id == self.session && g == self.generation => {
                self.images.extend(icons);
            }
            Event::Result(id, m, res, lib) if id == self.session => {
                self.busy = "";
                if let Some(lib) = lib {
                    self.generation += 1;
                    self.images.clear();
                    self.lib = lib;
                }
                match res {
                    Err(err) => {
                        if m == "load" {
                            self.notice = err;
                        } else if self.view == View::Setup {
                            self.wizard.error = err;
                        } else {
                            self.note(err, cx);
                        }
                    }
                    Ok(result) => match m {
                        "load" => {
                            self.data = result;
                            sync_motion(cx, self.motion_mode());
                            self.apply_theme(cx);
                            match self.view {
                                View::Picker => {
                                    self.picker.elevate = self.data["picker"]["elevate"] == true;
                                    self.pick_filter();
                                    self.focus_next = Some("pick".into());
                                }
                                View::Console => self.app_filter(),
                                View::Setup => {
                                    self.wizard.options = self.data["setup"]["options"].clone()
                                }
                            }
                        }
                        "general" => {
                            if self.general()["active_profile"] != result["active_profile"] {
                                self.reset_trace();
                            }
                            let theme_changed = self.general()["theme"] != result["theme"];
                            self.data["config"]["general"] = result;
                            sync_motion(cx, self.motion_mode());
                            if theme_changed {
                                self.apply_theme(cx);
                            }
                            if self.view == View::Picker || self.console.dialog == "preview" {
                                self.pick_filter();
                                self.focus_next = Some("pick".into());
                            }
                        }
                        "launch" | "systemDefault" if self.view == View::Picker => {
                            if let Some(msg) = result["warning"].as_str() {
                                self.picker.warning = msg.into();
                            } else {
                                self.close(w, cx);
                            }
                        }
                        "setup" => self.wizard.done = true,
                        "openInstalled" => self.close(w, cx),
                        "chooseDir" | "chooseFile" => {
                            if let Some(path) = result.as_str() {
                                let key = std::mem::take(&mut self.choose_key);
                                match key.as_str() {
                                    "setup" => self.data["setup"]["dir"] = json!(path),
                                    "trust" => self.call("trust", json!({"path":path}), cx),
                                    "scanDir" => self.add_scan_dir(path, cx),
                                    _ => self.set(&key, path),
                                }
                            }
                        }
                        _ => self.console_result(m, result, cx),
                    },
                }
                if m == "load" && self.view == View::Picker {
                    self.visible = true;
                    self.shown = Instant::now();
                    let pos = if self.general()["window_position"] == "cursor_near" {
                        WindowPosition::CursorNear
                    } else {
                        WindowPosition::ScreenCenter
                    };
                    popup::show_and_focus_popup(w, pos);
                    self.picker.pointer = popup::pointer_position(w);
                    self.activated = w.is_window_active();
                }
                if self.busy.is_empty()
                    && std::mem::take(&mut self.console.refresh_history)
                    && self.console.page == 2
                    && m != "history"
                {
                    self.call("history", Value::Null, cx);
                }
                if let Some(next) = self.pending.take() {
                    self.event(Event::Host(next), w, cx);
                }
            }
            _ => return,
        }
        cx.notify();
    }
    fn choose(&mut self, key: &str, file: bool, cx: &mut Cx) {
        if self.busy.is_empty() {
            self.choose_key = key.into();
            self.call(
                if file { "chooseFile" } else { "chooseDir" },
                Value::Null,
                cx,
            )
        }
    }
    fn apply_theme(&mut self, cx: &mut Cx) {
        let dark = match s(&self.general()["theme"]) {
            "dark" => true,
            "system" => system_dark(),
            _ => false,
        };
        self.theme = Palette::new(dark);
        self.theme.install(cx);
    }
    fn val(&self, key: &str) -> &str {
        self.values.get(key).map(String::as_str).unwrap_or_default()
    }
    fn set(&mut self, key: &str, value: impl Into<String>) {
        self.inputs.remove(key);
        self.values.insert(key.into(), value.into());
    }
    fn input(&mut self, key: &str, hint: &str, w: &mut Window, cx: &mut Cx) -> Input {
        if !self.inputs.contains_key(key) {
            let hint = hint.to_owned();
            let value = self.val(key).to_owned();
            let state = cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(hint)
                    .default_value(value)
            });
            let name = key.to_owned();
            let sub = cx.subscribe_in(&state, w, move |this, state, e, w, cx| {
                match e {
                    InputEvent::Change => {
                        this.values
                            .insert(name.clone(), state.read(cx).value().to_string());
                        if name.starts_with("test.") {
                            this.reset_trace();
                        }
                        match name.as_str() {
                            "pick" => {
                                this.picker.selected = 0;
                                this.pick_filter();
                            }
                            "app.aliases"
                                if this.val(&name).contains([',', '，'])
                                    && !state.read(cx).is_composing() =>
                            {
                                this.commit_aliases(w, cx)
                            }
                            "apps" => this.app_results(),
                            "history" => this.history_filter(),
                            "command" => this.console.command = 0,
                            _ => {}
                        }
                    }
                    InputEvent::PressEnter { .. } => {
                        if state.read(cx).is_composing() || this.console_transitioning() {
                            return;
                        }
                        if name == "pick" {
                            this.open_selected(cx)
                        } else {
                            this.enter(&name, w, cx)
                        }
                    }
                    InputEvent::Blur if name == "app.aliases" => this.commit_aliases(w, cx),
                    InputEvent::Blur => this.blur(&name, cx),
                    _ => {}
                }
                cx.notify();
            });
            self.inputs.insert(key.to_owned(), (state, sub));
        }
        let state = &self.inputs[key].0;
        if self.focus_next.as_deref() == Some(key) {
            self.focus_next = None;
            state.focus_handle(cx).focus(w, cx);
        }
        Input::new(state)
            .aria_label(if hint.is_empty() { key } else { hint }.to_owned())
            .appearance(false)
            .bordered(false)
            .focus_bordered(false)
            .p_0()
            .h_full()
            .text_size(px(match key {
                "pick" => 16.,
                "apps" | "command" => 14.,
                _ => 13.,
            }))
    }
    fn is_picker_active(&self) -> bool {
        self.view == View::Picker || self.console.dialog == "preview"
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Cx) {
        if self.data.is_null() {
            if e.keystroke.key == "escape" {
                self.close(w, cx);
            }
            return;
        }
        if self.is_picker_active() {
            if !self.catches_navigation(&e.keystroke) {
                self.pick_key(&e.keystroke, w, cx);
            }
        } else if self.view == View::Console {
            self.console_key(e, w, cx);
        } else if e.keystroke.key == "escape" {
            self.close(w, cx);
        }
    }
}
impl Render for Screen {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        self.fx.begin(cx.reduce_motion());
        if self.visible && !self.data.is_null() {
            let dark = self.theme.dark;
            let goal = f32::from(dark);
            let k = self.fx.value(("theme", 0), goal, goal, DOOR);
            self.theme = if k == goal {
                Palette::new(dark)
            } else {
                Palette::interpolate(k, dark)
            };
        }
        let t = self.theme;
        // Bound decoded icon memory as the user scrolls through large libraries.
        // Keep the current viewport and pending jobs; GPUI reaps unused textures.
        if self.images.len() > 256 {
            self.images
                .retain(|id, image| image.is_none() || self.visible_icons.contains(id));
        }
        self.visible_icons.clear();
        let body = if !self.visible || self.data.is_null() {
            center()
                .size_full()
                .child(if self.notice.is_empty() {
                    ""
                } else {
                    "无法加载数据 · 按 Esc 关闭"
                })
                .into_any_element()
        } else {
            match self.view {
                View::Console => self.console_view(w, cx),
                View::Picker => self.picker_view(w, cx),
                View::Setup => self.setup_view(w, cx),
            }
        };
        self.fx.finish(w);
        col()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(if self.view == View::Console {
                t.paper
            } else {
                t.raised
            })
            .text_color(t.ink)
            .font(Font {
                fallbacks: Some(FontFallbacks::from_fonts(vec![
                    "Noto Sans SC".into(),
                    "Microsoft YaHei UI".into(),
                ])),
                ..font("Hanken Grotesk")
            })
            .text_size(px(14.))
            .line_height(px(22.))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::key))
            .child(body)
            .when(!self.notice.is_empty(), |d| {
                d.child(
                    center().absolute().bottom(px(26.)).w_full().child(
                        div()
                            .max_w(relative(0.9))
                            .px(px(16.))
                            .py(px(9.))
                            .rounded(px(10.))
                            .bg(t.ink)
                            .text_color(t.on)
                            .text_size(px(13.))
                            .hover(|h| h.opacity(0.4))
                            .shadow_lg()
                            .child(self.notice.clone()),
                    ),
                )
            })
    }
}
pub fn run_window(
    view: View,
    desktop: Box<dyn Desktop>,
    host: Option<mpsc::Receiver<HostEvent>>,
) -> Result<()> {
    let hosted = host.is_some();
    let (tx, rx) = async_channel::unbounded();
    let (jobs, jobs_rx) = mpsc::channel();
    let (icons, icons_rx) = mpsc::channel();
    let worker_tx = tx.clone();
    thread::spawn(move || worker(jobs_rx, worker_tx));
    if view != View::Setup {
        let icon_tx = tx.clone();
        thread::spawn(move || load_icons(icons_rx, icon_tx));
    }
    if let Some(host) = host {
        thread::spawn(move || {
            for e in host {
                if tx.try_send(Event::Host(e)).is_err() {
                    break;
                }
            }
        });
    } else {
        jobs.send(Job::Start(1, desktop))
            .map_err(|_| anyhow::anyhow!("无法启动界面"))?;
    }
    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            sync_motion(cx, MotionMode::default());
            let _ = cx
                .text_system()
                .add_fonts(vec![std::borrow::Cow::Borrowed(include_bytes!(
                    "../assets/HankenGrotesk.ttf"
                ))]);
            Palette::new(false).install(cx);
            let (width, height, title) = match view {
                View::Picker => (640., 568., "Pylaios — 选择打开方式"),
                View::Setup => (760., 460., "Pylaios 安装向导"),
                View::Console => (1200., 800., "Pylaios"),
            };
            let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                kind: if view == View::Picker {
                    WindowKind::PopUp
                } else {
                    WindowKind::Normal
                },
                focus: view != View::Picker,
                show: view != View::Picker,
                is_resizable: view == View::Console,
                is_minimizable: view != View::Picker,
                window_min_size: (view == View::Console).then(|| size(px(760.), px(520.))),
                ..Default::default()
            };
            gpui_kit::open_window(opts, cx, move |w, cx| {
                cx.new(|cx| Screen::new(view, hosted, jobs, icons, rx, w, cx))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{AppEntry, Library, Path, ext_label};
    use pylaios_core::AppSourceKind;

    #[test]
    fn shared_index_combines_pinyin_aliases_and_path() {
        let app = AppEntry {
            id: "app:first".into(),
            name: "记事本".into(),
            pinyin_full: "jishiben".into(),
            pinyin_abbr: "jsb".into(),
            exec_path: r"C:\Tools\text.exe".into(),
            aumid: None,
            source: AppSourceKind::Manual,
            default_args: vec![],
            working_dir: None,
            icon_location: None,
            aliases: vec!["速记".into()],
            hidden: false,
            category: "其他".into(),
            category_manual: false,
            updated_at: 0,
        };
        let library = Library::new(Path::new("state.db"), vec![app]);
        assert_eq!(library.find("app:app:first"), Some(0));
        assert_eq!(library.find("速记"), Some(0));
        assert!(library.matches(0, "jsb tools suji"));
        assert!(library.matches(0, "jishiben sj"));
        assert!(!library.matches(0, "jsb paint"));
    }

    #[test]
    fn local_internet_shortcuts_are_not_browser_history() {
        assert_eq!(ext_label("url"), ".url");
        assert_eq!(ext_label("http"), ".http");
        assert_eq!(ext_label("http://"), "网址");
        assert_eq!(ext_label(""), "无后缀");
    }
}
