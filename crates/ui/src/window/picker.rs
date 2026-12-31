use super::*;
use gpui_kit::component::v_virtual_list;
use scroll::AppScroll;
use std::{
    cell::Cell,
    f32::consts::{FRAC_PI_4, TAU},
    rc::Rc,
};
#[derive(Clone)]
struct Item {
    app: usize,
    // Only profiles and the "default way" sub-item need custom labels.
    // Plain rows refer directly to the session's shared library.
    custom: Option<Box<CustomItem>>,
    profiles: usize,
}
#[derive(Clone)]
struct CustomItem {
    id: String,
    title: String,
    detail: String,
}
impl Item {
    fn id<'a>(&'a self, lib: &'a Library) -> &'a str {
        self.custom
            .as_ref()
            .map_or(&lib.apps[self.app].id, |v| &v.id)
    }
    fn title<'a>(&'a self, lib: &'a Library) -> &'a str {
        self.custom
            .as_ref()
            .map_or(&lib.apps[self.app].name, |v| &v.title)
    }
    fn detail(&self, lib: &Library) -> String {
        self.custom.as_ref().map_or_else(
            || lib.apps[self.app].exec_path.display().to_string(),
            |v| v.detail.clone(),
        )
    }
}
pub(super) struct Picker {
    items: Vec<Item>,
    pub selected: usize,
    lead: usize,
    sub: Option<usize>,
    list: AppScroll,
    row_sizes: Rc<Vec<Size<Pixels>>>,
    pub elevate: bool,
    remember: bool,
    trusted: bool,
    peek: bool,
    pub warning: String,
    center: Rc<Cell<Point<Pixels>>>,
    wheel: Option<Instant>,
    rotation: Option<f32>,
    shake: Option<Instant>,
    hub: Option<(usize, Option<usize>)>,
    last_layout: Option<usize>,
    labels: f32,
    pub(super) pointer: Option<Point<Pixels>>,
}
impl Default for Picker {
    fn default() -> Self {
        Self {
            items: vec![],
            selected: 0,
            lead: 0,
            sub: None,
            list: AppScroll::default(),
            row_sizes: Rc::default(),
            elevate: false,
            remember: false,
            trusted: false,
            peek: false,
            warning: String::new(),
            center: Default::default(),
            wheel: None,
            rotation: None,
            shake: None,
            hub: None,
            last_layout: None,
            labels: 1.,
            pointer: None,
        }
    }
}
impl Picker {
    // A stationary pointer must not override a keyboard selection on redraw.
    fn moved(&mut self, position: Point<Pixels>) -> bool {
        self.pointer.replace(position).is_some_and(|old| {
            (old.x - position.x).abs() >= px(0.5) || (old.y - position.y).abs() >= px(0.5)
        })
    }
}
fn picker_row_height(grid: bool, row: usize, lead: usize) -> Pixels {
    if grid {
        px(112. + if row == 0 { 12. } else { 0. })
    } else {
        px(52.
            + if row == 0 { 10. } else { 0. }
            + if lead == 0 {
                0.
            } else if row == 0 {
                26.
            } else if row == lead {
                34.
            } else {
                0.
            })
    }
}
fn picker_navigation(key: &Keystroke, query_empty: bool) -> bool {
    key.modifiers.number_of_modifiers() == 0
        && (matches!(
            key.key.as_str(),
            "up" | "down" | "pageup" | "pagedown" | "page_up" | "page_down"
        ) || query_empty && matches!(key.key.as_str(), "home" | "end" | "left" | "right"))
}
const LAYOUTS: [&str; 3] = ["list", "grid", "pie"];
fn pie_hit(x: f32, y: f32, click: bool) -> Option<usize> {
    let r = x.hypot(y);
    if (click && !(70.0..=166.).contains(&r)) || r < 26. {
        return None;
    }
    Some(((x.atan2(-y) / FRAC_PI_4).round() as i32).rem_euclid(8) as usize)
}
fn radial(r: f32, a: f32) -> Point<Pixels> {
    point(px(r * a.sin()), px(-r * a.cos()))
}
fn paint_ring(origin: Point<Pixels>, a: f32, t: Palette, w: &mut Window) {
    let arc = |b: &mut PathBuilder, r: f32, from: f32, to: f32, n: usize, start: bool| {
        for i in 0..=n {
            let p = origin + radial(r, from + (to - from) * i as f32 / n as f32);
            if i == 0 && start {
                b.move_to(p);
            } else {
                b.line_to(p);
            }
        }
    };
    let mut b = PathBuilder::stroke(px(1.));
    for r in [70., 166.] {
        arc(&mut b, r, 0., TAU, 160, true);
    }
    for i in 0..8 {
        let angle = (i as f32 + 0.5) * FRAC_PI_4;
        b.move_to(origin + radial(78., angle));
        b.line_to(origin + radial(158., angle));
    }
    if let Ok(p) = b.build() {
        w.paint_path(p, t.line);
    }
    let h = FRAC_PI_4 / 2.;
    let mut b = PathBuilder::fill();
    arc(&mut b, 166., a - h, a + h, 28, true);
    arc(&mut b, 70., a + h, a - h, 18, false);
    b.close();
    if let Ok(p) = b.build() {
        w.paint_path(p, t.strong);
    }
    let mut b = PathBuilder::stroke(px(3.));
    arc(&mut b, 166., a - 0.349, a + 0.349, 30, true);
    if let Ok(p) = b.build() {
        w.paint_path(p, t.gate);
    }
}
impl Screen {
    fn close_picker(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.view == View::Console {
            self.dialog("");
        } else {
            self.close(w, cx);
        }
    }
    fn layout(&self) -> usize {
        LAYOUTS
            .iter()
            .position(|&v| self.general()["picker_layout"] == v)
            .unwrap_or(0)
    }
    pub(super) fn pick_filter(&mut self) {
        let target = &self.data["picker"];
        let filter = target["filter"].as_array();
        let lead = filter
            .map(|a| a.as_slice())
            .unwrap_or_else(|| arr(&target["lead"]));
        let allowed: HashSet<_> = lead.iter().map(s).collect();
        let permit = |id: &str| filter.is_none() || allowed.contains(id);
        let q = self.val("pick").trim().to_lowercase();
        let mut items = vec![];
        let mut n = 0;
        let profiles = self
            .profiles()
            .filter_map(|(k, p)| {
                let id = format!("profile:{k}");
                if !permit(&id) {
                    return None;
                }
                Some((self.lib.find(s(&p["app_id"]))?, id, p))
            })
            .collect::<Vec<_>>();
        if let Some(i) = self.picker.sub {
            let app = &self.lib.apps[i];
            let mut push = |id: String, title: &str, args: Vec<String>| {
                if !permit(&id) || !index_text(title).contains(&q) {
                    return;
                }
                let detail = if args.is_empty() {
                    "不带额外参数".into()
                } else {
                    pylaios_executor::join_windows_args(&args)
                };
                items.push(Item {
                    app: i,
                    custom: Some(Box::new(CustomItem {
                        id,
                        title: title.into(),
                        detail,
                    })),
                    profiles: 0,
                });
            };
            push(app.id.clone(), "默认方式", app.default_args.clone());
            for (app, id, p) in profiles {
                if app == i {
                    push(id, s(&p["label"]), text_list(&p["args"]));
                }
            }
        } else {
            let mut counts = HashMap::new();
            for (i, _, _) in profiles {
                *counts.entry(i).or_insert(0) += 1;
            }
            // Only pinned/filtered entries require ID resolution; don't build a
            // new map and duplicate paths for the entire library per keystroke.
            let mut seen = HashSet::with_capacity(lead.len());
            for id in lead.iter().map(s) {
                if !seen.insert(id) {
                    continue;
                }
                let (Some(i), title) = self.resolve(id) else {
                    continue;
                };
                let a = &self.lib.apps[i];
                let profile = id.starts_with("profile:");
                if a.hidden
                    || !(self.lib.matches(i, &q) || profile && index_text(&title).contains(&q))
                {
                    continue;
                }
                items.push(Item {
                    app: i,
                    custom: profile.then(|| {
                        Box::new(CustomItem {
                            id: id.into(),
                            title,
                            detail: a.exec_path.display().to_string(),
                        })
                    }),
                    profiles: if profile {
                        0
                    } else {
                        *counts.get(&i).unwrap_or(&0)
                    },
                });
            }
            n = items.len();
            if filter.is_none() {
                for (i, a) in self.lib.apps.iter().enumerate() {
                    if !a.hidden && !seen.contains(a.id.as_str()) && self.lib.matches(i, &q) {
                        items.push(Item {
                            app: i,
                            custom: None,
                            profiles: *counts.get(&i).unwrap_or(&0),
                        });
                    }
                }
            }
        }
        self.picker.lead = if n == items.len() { 0 } else { n };
        self.picker.selected = self.picker.selected.min(items.len().saturating_sub(1));
        let grid = self.layout() == 1;
        let rows = if grid {
            items.len().div_ceil(5)
        } else {
            items.len()
        };
        self.picker.row_sizes = Rc::new(
            (0..rows)
                .map(|i| size(px(0.), picker_row_height(grid, i, self.picker.lead)))
                .collect(),
        );
        self.picker.list.set_y(px(0.));
        self.picker.hub = None;
        self.picker.rotation = None;
        self.picker.items = items;
        self.reveal_pick();
    }
    fn reveal_pick(&self) {
        self.picker.list.cancel();
        if !self.picker.items.is_empty() {
            self.picker.list.handle().scroll_to_item(
                self.picker.selected / if self.layout() == 1 { 5 } else { 1 },
                ScrollStrategy::Nearest,
            );
        }
    }
    pub(super) fn sub(&mut self, i: Option<usize>) {
        self.picker.sub = i;
        self.set("pick", "");
        self.picker.selected = 0;
        self.focus_next = Some("pick".into());
        self.pick_filter();
    }
    fn blocked(&self) -> bool {
        self.data["picker"]["blocked"] == true && !self.picker.trusted
    }
    pub(super) fn open_selected(&mut self, cx: &mut Cx) {
        if !self.picker.warning.is_empty() {
            return;
        }
        if self.blocked() {
            self.picker.shake = Some(Instant::now());
            self.note("请先确认文件来源可信", cx);
            return;
        }
        if self.view == View::Console {
            self.note("试走预览，不会实际打开文件", cx);
            return;
        }
        if let Some(item) = self.picker.items.get(self.picker.selected) {
            self.call(
                "launch",
                json!({
                    "ref":item.id(&self.lib), "elevate":self.picker.elevate,
                    "confirmed":self.picker.trusted, "remember":self.picker.remember
                }),
                cx,
            );
        }
    }
    pub(super) fn catches_navigation(&self, key: &Keystroke) -> bool {
        // The search field binds these keys before GPUI dispatches raw key
        // handlers. Keep text editing intact while the user has a query.
        picker_navigation(key, self.val("pick").is_empty())
    }

    pub(super) fn pick_key(&mut self, key: &Keystroke, w: &mut Window, cx: &mut Cx) {
        self.picker.pointer = Some(w.mouse_position());
        let alt = key.modifiers.alt;
        let key = key.key.as_str();
        let n = self.picker.items.len();
        let i = self.picker.selected;
        let layout = self.layout();
        let free = self.val("pick").is_empty();
        if !self.picker.warning.is_empty() {
            if matches!(key, "escape" | "enter") {
                self.close_picker(w, cx);
            }
            return;
        }
        if key == "escape" {
            if self.picker.sub.is_some() || !free {
                self.sub(None);
            } else {
                self.close_picker(w, cx);
            }
        } else if n == 0 {
            return;
        } else if alt && let Ok(k @ 1..=9) = key.parse::<usize>() {
            if k <= n {
                self.picker.selected = k - 1;
                self.open_selected(cx);
            }
        } else {
            let step = if layout == 1 { 5 } else { 1 };
            let height = f32::from(self.picker.list.handle().bounds().size.height);
            let page = match layout {
                1 => ((height / 112.) as usize).max(1) * 5,
                2 => 8,
                _ => ((height / 52.) as usize).max(1),
            };
            let current = &self.picker.items[i];
            self.picker.selected = match key {
                "down" if i + step < n => i + step,
                "up" if i >= step => i - step,
                "down" if step == 1 => 0,
                "up" if step == 1 => n - 1,
                "pagedown" | "page_down" => (i + page).min(n - 1),
                "pageup" | "page_up" => i.saturating_sub(page),
                "home" if free => 0,
                "end" if free => n - 1,
                "right" if free && layout != 0 => (i + 1) % n,
                "left" if free && layout != 0 => (i + n - 1) % n,
                "right" if free && current.profiles > 0 => {
                    self.sub(Some(current.app));
                    0
                }
                "left" if free && self.picker.sub.is_some() => {
                    self.sub(None);
                    0
                }
                _ => return,
            };
            self.reveal_pick();
        }
        cx.stop_propagation();
        cx.notify();
    }
    fn pick_tile(&mut self, i: usize, grid: bool, cx: &Cx) -> AnyElement {
        let t = self.theme;
        let item = self.picker.items[i].clone();
        let sel = i == self.picker.selected;
        let base = click(("tile", i), cx, move |this, _, cx| {
            this.picker.selected = i;
            this.open_selected(cx);
        })
        .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
            if this.picker.moved(e.position) && this.picker.selected != i {
                this.picker.selected = i;
                cx.notify();
            }
        }))
        .relative()
        .rounded(px(12.))
        .when(sel, |d| {
            d.child(
                self.fx
                    .track(("picked", 0))
                    .marker(i * 2 + usize::from(grid)),
            )
        });
        if grid {
            return base
                .relative()
                .flex_col()
                .pt(px(16.))
                .gap(px(8.))
                .h(px(108.))
                .w(px(120.))
                .px(px(6.))
                .child(
                    self.fx
                        .track(("pick-icon", i))
                        .icon(1, 44., self.app_icon(item.app, 44.)),
                )
                .child(
                    label(item.title(&self.lib).to_owned(), 13., t.ink)
                        .opacity(self.picker.labels)
                        .max_w_full()
                        .truncate(),
                )
                .when(i < 9, |d| {
                    d.child(
                        label((i + 1).to_string(), 12., t.muted)
                            .opacity(self.picker.labels)
                            .absolute()
                            .right(px(10.))
                            .top(px(8.)),
                    )
                })
                .into_any_element();
        }
        let heading = if self.picker.lead != 0 && i == 0 {
            Some("推荐")
        } else if self.picker.lead != 0 && i == self.picker.lead {
            Some("其他应用")
        } else {
            None
        };
        col()
            .w(px(630.))
            .h(picker_row_height(false, i, self.picker.lead))
            .px(px(10.))
            .when(i == 0, |d| d.pt(px(10.)))
            .when_some(heading, |d, n| {
                d.child(
                    label(n, 12., t.muted)
                        .opacity(self.picker.labels)
                        .pl(px(10.))
                        .mt(px(if i == 0 { 2. } else { 10. }))
                        .h(px(24.)),
                )
            })
            .child(
                base.w_full()
                    .h(px(52.))
                    .pl(px(10.))
                    .pr(px(10.))
                    .gap(px(12.))
                    .child(self.fx.track(("pick-icon", i)).icon(
                        0,
                        30.,
                        self.app_icon(item.app, 30.),
                    ))
                    .child(
                        col()
                            .opacity(self.picker.labels)
                            .flex_1()
                            .min_w_0()
                            .child(
                                label(item.title(&self.lib).to_owned(), 14., t.ink)
                                    .font_weight(if sel {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .truncate(),
                            )
                            .child(label(item.detail(&self.lib), 12., t.muted).truncate()),
                    )
                    .when(item.profiles > 0, |d| {
                        d.child(
                            click(("sub", i), cx, move |this, _, _| this.sub(Some(item.app)))
                                .opacity(self.picker.labels)
                                .h(px(30.))
                                .px(px(6.))
                                .gap(px(3.))
                                .rounded(px(6.))
                                .hover(move |d| d.bg(t.raised))
                                .child(label(format!("{} 个方案", item.profiles), 12., t.sub))
                                .child(icon("CaretRight", 12., t.sub)),
                        )
                    })
                    .when(i < 9, |d| {
                        d.child(kbd(format!("Alt {}", i + 1), t).opacity(self.picker.labels))
                    }),
            )
            .into_any_element()
    }
    fn pie(&mut self, _w: &Window, cx: &Cx) -> AnyElement {
        let t = self.theme;
        let sel = self.picker.selected;
        let n = self.picker.items.len();
        let page = sel / 8;
        let pages = n.div_ceil(8);
        let slot = sel % 8;
        let center_pos = self.picker.center.clone();
        let target = slot as f32 * FRAC_PI_4;
        let goal = self.picker.rotation.map_or(target, |prev| {
            let delta = shortest_turn(prev, target);
            if delta.abs() < 0.0001 {
                prev
            } else {
                prev + delta
            }
        });
        self.picker.rotation = Some(goal);
        let angle = self
            .fx
            .value(("wheel", 0), goal, goal, Curve::Spring(620., 44.));
        let mut wheel = div()
            .size(px(340.))
            .flex_none()
            .relative()
            .cursor_pointer()
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        let origin = b.origin + point(px(170.), px(170.));
                        center_pos.set(origin);
                        paint_ring(origin, angle, t, w);
                    },
                )
                .absolute()
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    let p = e.position - this.picker.center.get();
                    if let Some(k) = pie_hit(p.x.into(), p.y.into(), true)
                        && page * 8 + k < n
                    {
                        this.picker.selected = page * 8 + k;
                        this.open_selected(cx);
                    }
                }),
            );
        for i in page * 8..n.min(page * 8 + 8) {
            let p = radial(119., (i % 8) as f32 * FRAC_PI_4);
            let item = self.picker.items[i].clone();
            wheel = wheel.child(
                col()
                    .absolute()
                    .items_center()
                    .w(px(80.))
                    .gap(px(4.))
                    .left(px(130.) + p.x)
                    .top(px(143.) + p.y)
                    .child(self.fx.track(("pick-icon", i)).icon(
                        2,
                        32.,
                        self.app_icon(item.app, 32.),
                    ))
                    .child(
                        label(
                            item.title(&self.lib).to_owned(),
                            12.,
                            if i == sel { t.ink } else { t.sub },
                        )
                        .max_w_full()
                        .opacity(self.picker.labels)
                        .truncate(),
                    ),
            );
        }
        let previous = match self.picker.hub {
            Some((old, _)) if old != sel => Some(old),
            Some((_, prev)) => prev,
            None => None,
        };
        let k = self.fx.value(
            ("hub", sel),
            1.,
            if self.picker.hub.is_none() { 1. } else { 0. },
            ease(0.12),
        );
        self.picker.hub = Some((sel, previous.filter(|_| k < 1.)));
        for (idx, alpha) in previous
            .filter(|_| k < 1.)
            .map(|old| (old, 1. - k))
            .into_iter()
            .chain([(sel, k)])
        {
            let item = self.picker.items[idx].clone();
            let scale = 0.85 + 0.15 * alpha;
            wheel = wheel.child(
                col()
                    .absolute()
                    .opacity(alpha * self.picker.labels)
                    .items_center()
                    .justify_center()
                    .gap(px(6. * scale))
                    .left(px(114.))
                    .top(px(110.))
                    .w(px(112.))
                    .h(px(120.))
                    .child(self.app_icon(item.app, 36. * scale))
                    .child(
                        bold(item.title(&self.lib).to_owned(), 13. * scale, t.ink)
                            .truncate()
                            .max_w_full(),
                    )
                    .when(idx < 9, |d| d.child(kbd(format!("Alt {}", idx + 1), t))),
            );
        }
        col()
            .size_full()
            .justify_center()
            .items_center()
            .gap(px(4.))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if !this.picker.moved(e.position) {
                    return;
                }
                let p = e.position - this.picker.center.get();
                if let Some(k) = pie_hit(p.x.into(), p.y.into(), false)
                    && page * 8 + k < n
                    && k != slot
                {
                    this.picker.selected = page * 8 + k;
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                let dy = f32::from(e.delta.pixel_delta(px(20.)).y);
                if pages > 1
                    && dy.abs() > 8.
                    && this
                        .picker
                        .wheel
                        .is_none_or(|last| last.elapsed() > Duration::from_millis(260))
                {
                    let p = if dy > 0. {
                        (page + pages - 1) % pages
                    } else {
                        (page + 1) % pages
                    };
                    this.picker.selected = (p * 8 + slot).min(n - 1);
                    this.picker.wheel = Some(Instant::now());
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(wheel)
            .when(pages > 1, |d| {
                d.child(row().h(px(24.)).children(
                    (page.saturating_sub(7)..pages.min(page + 8)).map(|p| {
                        click(("dot", p), cx, move |this, _, _| {
                            this.picker.selected = p * 8
                        })
                        .h(px(24.))
                        .px(px(4.))
                        .child(
                            div()
                                .rounded_full()
                                .h(px(6.))
                                .w(px(if p == page { 20. } else { 6. }))
                                .bg(if p == page { t.ink } else { t.edge }),
                        )
                    }),
                ))
            })
            .into_any_element()
    }
    pub(super) fn picker_view(&mut self, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let t = self.theme;
        if self.view == View::Console {
            self.picker.pointer.get_or_insert(w.mouse_position());
        }
        let layout = self.layout();
        // Do not animate on the initial launch. When switching layouts, let
        // the moving icons clear the labels before revealing the new captions.
        self.picker.labels = self
            .fx
            .captions("captions", &mut self.picker.last_layout, layout);
        let target = &self.data["picker"];
        let paths = arr(&target["paths"]);
        let file = !paths.is_empty();
        let raw = paths.first().map(s).unwrap_or_default();
        let path = Path::new(raw);
        let ext = s(&target["ext"]);
        let web = ext == "http://";
        let active = self.picker.items.get(self.picker.selected);
        let n = self.picker.items.len();
        let sub = self.picker.sub;
        if !self.picker.warning.is_empty() {
            return col()
                .size_full()
                .justify_center()
                .items_center()
                .gap(px(16.))
                .px(px(40.))
                .child(icon("ShieldWarning", 32., t.accent))
                .child(self.picker.warning.clone())
                .child(button("ack", t, true, cx, Self::close_picker).child("知道了"))
                .into_any_element();
        }
        let (title, meta) = if !file {
            ("启动应用".into(), "没有选中文件".into())
        } else if web {
            (
                pylaios_router::web_host(raw).unwrap_or_else(|| "网址".into()),
                raw.to_owned(),
            )
        } else {
            let mut title = path
                .file_name()
                .and_then(|p| p.to_str())
                .unwrap_or(raw)
                .to_owned();
            if paths.len() > 1 {
                title.push_str(&format!(" 等 {} 个文件", paths.len()));
            }
            let mut meta = target["size"]
                .as_u64()
                .map(|b| format!("{} · ", crate::format_human_size(b)))
                .unwrap_or_default();
            meta.push_str(&path.parent().unwrap_or(path).display().to_string());
            (title, meta)
        };
        let preview =
            target["preview"].is_array() && self.general()["enable_quick_preview"] == true;
        let warning = target["blocked"] == true;
        let blocked = self.blocked();
        let elevated = target["elevate"] == true;
        let header = drag()
            .px(px(20.))
            .pt(px(16.))
            .gap(px(12.))
            .flex_none()
            .child(if file {
                file_glyph(ext, 40., t)
            } else {
                div()
                    .w(px(32.))
                    .h(px(40.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(t.edge)
            })
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(bold(title, 14., t.ink).truncate())
                    .child(label(meta, 12., t.muted).truncate()),
            )
            .child(
                row()
                    .gap(px(4.))
                    .when(preview, |d| {
                        d.child(
                            tool("peek", "Eye", "文件速览", t, cx, |this, _, _| {
                                this.picker.peek = !this.picker.peek
                            })
                            .when(self.picker.peek, |d| d.bg(t.strong)),
                        )
                    })
                    .child(self.fx.segment(
                        "layout",
                        &["List", "SquaresFour", "ChartPieSlice"],
                        layout,
                        t,
                        cx,
                        |this, i, cx| this.call("general", json!({"picker_layout":LAYOUTS[i]}), cx),
                    ))
                    .child(tool("exit", "X", "关闭 (Esc)", t, cx, Self::close_picker)),
            );
        let mut page = col().size_full().child(header);
        let reveal = self.fx.value(
            ("peek", 0),
            f32::from(preview && self.picker.peek),
            0.,
            ease(0.18),
        );
        if preview && reveal > 0. {
            page = page.child(
                label(text_list(&target["preview"]).join("\n"), 12., t.sub)
                    .mx(px(20.))
                    .mt(px(12. * reveal))
                    .opacity(reveal)
                    .px(px(12.))
                    .py(px(8. * reveal))
                    .max_h(px(128. * reveal))
                    .font_family("Consolas")
                    .rounded(px(8.))
                    .bg(t.wash)
                    .id("preview")
                    .overflow_y_scroll(),
            );
        }
        if warning || (!s(&target["banner"]).is_empty() && sub.is_none()) {
            let mut offset = 0.;
            if let Some(start) = self.picker.shake {
                let k = start.elapsed().as_secs_f32() / 0.35;
                if k < 1. && blocked && !cx.reduce_motion() {
                    let stops = [0., -7., 6., -4., 2., 0.];
                    let i = ((k * 5.) as usize).min(4);
                    offset = stops[i] + (stops[i + 1] - stops[i]) * (k * 5. - i as f32);
                    w.request_animation_frame();
                } else {
                    self.picker.shake = None;
                }
            }
            let banner = if warning && !blocked {
                "已确认来源，可以打开了。"
            } else {
                target["banner"].as_str().unwrap_or("确认来源可信再打开。")
            };
            page = page.child(
                row()
                    .relative()
                    .left(px(offset))
                    .mx(px(20.))
                    .mt(px(12.))
                    .px(px(12.))
                    .py(px(8.))
                    .gap(px(10.))
                    .rounded(px(8.))
                    .bg(if warning { t.tint } else { t.wash })
                    .when(warning, |d| d.child(icon("ShieldWarning", 18., t.accent)))
                    .child(label(banner.to_owned(), 13., t.sub).flex_1())
                    .when(blocked, |d| {
                        d.child(
                            button("trusted", t, false, cx, |this, _, _| {
                                this.picker.trusted = true;
                                this.focus_next = Some("pick".into());
                            })
                            .h(px(28.))
                            .bg(t.raised)
                            .border_color(t.accent.opacity(0.4))
                            .child("来源可信"),
                        )
                    }),
            );
        }
        let current = active
            .map(|it| {
                if sub.is_some() {
                    it.title(&self.lib)
                } else {
                    &self.lib.apps[it.app].name
                }
            })
            .unwrap_or_default();
        let action = if file {
            format!("用 {current} 打开")
        } else {
            format!("启动 {current}")
        };
        let remember = match ext {
            "http://" => "以后这个网站都用它".into(),
            "folder" => "以后文件夹都用它".into(),
            _ => format!("以后 {} 都用它", ext_label(ext)),
        };
        let admin = click("elevate", cx, move |this, _, _| {
            this.picker.elevate = elevated || !this.picker.elevate;
        })
        .gap(px(6.))
        .child(tick(t, self.picker.elevate))
        .child(icon("ShieldCheck", 15., t.ink))
        .child(label("管理员", 13., t.ink));
        let system = click("system", cx, |this, _, cx| {
            if this.view == View::Console {
                this.note("试走预览，不会实际打开文件", cx);
            } else if !this.blocked() {
                this.call(
                    "systemDefault",
                    json!({"confirmed":this.picker.trusted,"elevate":this.picker.elevate}),
                    cx,
                );
            }
        })
        .px(px(10.))
        .h(px(32.))
        .rounded(px(8.))
        .hover(move |d| d.bg(t.wash))
        .child(label("系统默认", 13., t.sub))
        .when(blocked || !self.busy.is_empty(), |d| d.opacity(0.45));
        let launch = button("launch", t, true, cx, |this, _, cx| this.open_selected(cx))
            .max_w(px(224.))
            .min_w_0()
            .flex_shrink_1()
            .px(px(14.))
            .when(blocked || n == 0 || !self.busy.is_empty(), |d| {
                d.opacity(0.45)
            })
            .child(div().truncate().child(action))
            .child(label("↵", 12., t.on.opacity(0.7)));
        let footer = row()
            .flex_none()
            .h(px(60.))
            .px(px(20.))
            .gap(px(16.))
            .border_t_1()
            .border_color(t.line)
            .child(admin)
            .when(file && self.view == View::Picker && !warning, |d| {
                d.child(
                    click("remember", cx, |this, _, _| {
                        this.picker.remember = !this.picker.remember
                    })
                    .gap(px(8.))
                    .child(tick(t, self.picker.remember))
                    .child(label(remember, 13., t.ink)),
                )
            })
            .child(space())
            .child(
                row()
                    .gap(px(4.))
                    .min_w_0()
                    .when(file, |d| d.child(system))
                    .child(launch),
            );
        let prefix = if let Some(i) = sub {
            click("back", cx, |this, _, _| this.sub(None))
                .gap(px(6.))
                .child(icon("ArrowLeft", 15., t.ink))
                .child(label(self.lib.apps[i].name.clone(), 13., t.ink))
                .into_any_element()
        } else {
            icon("MagnifyingGlass", 17., t.muted).into_any_element()
        };
        page = page.child(
            row()
                .flex_none()
                .mx(px(20.))
                .mt(px(12.))
                .h(px(44.))
                .border_b_1()
                .border_color(t.ink)
                .gap(px(10.))
                .child(prefix)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(16.))
                        .child(self.input(
                            "pick",
                            if sub.is_some() {
                                "选择启动方案"
                            } else {
                                "应用名、拼音或别名"
                            },
                            w,
                            cx,
                        )),
                )
                .child(label(format!("{n} 个"), 12., t.muted)),
        );
        let body = if n == 0 {
            let q = self.val("pick");
            col()
                .size_full()
                .justify_center()
                .items_center()
                .gap(px(12.))
                .child(if !q.is_empty() {
                    format!("没有找到「{q}」")
                } else if self.data["picker"]["filter"].is_array() {
                    "规则没有可用的候选应用".into()
                } else {
                    "应用库里还没有可用的应用".into()
                })
                .when(!q.is_empty(), |d| {
                    d.child(
                        button("clear", t, false, cx, |this, _, _| {
                            this.sub(this.picker.sub)
                        })
                        .child("清空搜索"),
                    )
                })
                .into_any_element()
        } else if layout == 2 {
            // Banners and the file peek reduce the available viewport. Keep the
            // wheel and its page buttons reachable without clipping a sector.
            let minimum = if n > 8 { 384. } else { 356. };
            div()
                .id("pie-viewport")
                .size_full()
                .overflow_y_scroll()
                .child(div().h_full().min_h(px(minimum)).child(self.pie(w, cx)))
                .into_any_element()
        } else {
            self.picker.list.advance(&self.fx, cx);
            let list = v_virtual_list(
                cx.entity(),
                "picker-rows",
                self.picker.row_sizes.clone(),
                move |this, visible, _, cx| {
                    visible
                        .map(|i| {
                            if layout == 0 {
                                return this.pick_tile(i, false, cx);
                            }
                            row()
                                .w_full()
                                .h(picker_row_height(true, i, 0))
                                .gap(px(4.))
                                .px(px(12.))
                                .when(i == 0, |d| d.pt(px(12.)))
                                .pb(px(4.))
                                .children(
                                    (i * 5..(i * 5 + 5).min(n))
                                        .map(|j| this.pick_tile(j, true, cx)),
                                )
                                .into_any_element()
                        })
                        .collect()
                },
            );
            self.picker.list.viewport(list).into_any_element()
        };
        page.child(
            div()
                .min_h_0()
                .flex_1()
                .overflow_hidden()
                .relative()
                .when(layout != 2 && n > 0, |d| {
                    d.child(self.fx.track(("picked", 0)).backdrop(
                        t.strong,
                        12.,
                        if layout == 0 {
                            Curve::Spring(900., 60.)
                        } else {
                            Curve::Spring(700., 48.)
                        },
                    ))
                })
                .when(layout != 2 && n > 0, |d| {
                    d.child(self.picker.list.wheel_area())
                })
                .child(body)
                .when(layout != 2 && n > 0, |d| {
                    d.child(scrollbar(self.picker.list.handle(), t))
                }),
        )
        .child(footer)
        .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::{Keystroke, Picker, picker_navigation, picker_row_height, pie_hit, point, px};

    #[test]
    fn keyboard_navigation_leaves_query_editing_and_modified_keys_to_input() {
        for key in ["home", "end", "left", "right"] {
            let key = Keystroke::parse(key).unwrap();
            assert!(picker_navigation(&key, true));
            assert!(!picker_navigation(&key, false));
        }
        for key in ["up", "down", "pageup", "pagedown"] {
            assert!(picker_navigation(&Keystroke::parse(key).unwrap(), false));
        }
        for key in ["shift-end", "ctrl-home", "alt-left", "enter", "escape"] {
            assert!(!picker_navigation(&Keystroke::parse(key).unwrap(), true));
        }
    }

    #[test]
    fn row_sizes_include_margins_and_recommended_headers_once() {
        let heights = |grid, lead| {
            (0..4)
                .map(|row| picker_row_height(grid, row, lead))
                .collect::<Vec<_>>()
        };
        assert_eq!(heights(false, 0), [62., 52., 52., 52.].map(px));
        assert_eq!(heights(false, 2), [88., 52., 86., 52.].map(px));
        assert_eq!(heights(true, 2), [124., 112., 112., 112.].map(px));
    }

    #[test]
    fn stationary_pointer_cannot_undo_keyboard_navigation() {
        let mut picker = Picker::default();
        let pos = point(px(45.), px(87.));
        assert!(!picker.moved(pos));
        assert!(!picker.moved(pos));
        assert!(picker.moved(point(px(48.), px(91.))));
    }
    #[test]
    fn pie_selects_clockwise_and_rejects_center() {
        assert_eq!(pie_hit(0., -110., true), Some(0));
        assert_eq!(pie_hit(90., 0., true), Some(2));
        assert_eq!(pie_hit(-90., -90., true), Some(7));
        assert_eq!(pie_hit(1., 1., false), None);
        assert_eq!(pie_hit(180., 0., true), None);
    }
}
