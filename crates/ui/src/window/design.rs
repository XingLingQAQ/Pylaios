use super::*;
use gpui_kit::component::{Theme, ThemeMode, tooltip::Tooltip};
#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub dark: bool,
    pub paper: Hsla,
    pub raised: Hsla,
    pub wash: Hsla,
    pub strong: Hsla,
    pub line: Hsla,
    pub edge: Hsla,
    pub ink: Hsla,
    pub sub: Hsla,
    pub muted: Hsla,
    pub on: Hsla,
    pub gate: Hsla,
    pub accent: Hsla,
    pub tint: Hsla,
    pub error: Hsla,
    pub warn: Hsla,
}
impl Palette {
    pub fn new(dark: bool) -> Self {
        let c = |l, d| Hsla::from(rgb(if dark { d } else { l }));
        Self {
            dark,
            paper: c(0xffffff, 0x131417),
            raised: c(0xffffff, 0x1b1c20),
            wash: c(0xf7f7f8, 0x1b1c20),
            strong: c(0xeeeef1, 0x282a2f),
            line: c(0xebebee, 0x26282d),
            edge: c(0xd6d7dc, 0x41444c),
            ink: c(0x17181b, 0xf1f1f3),
            sub: c(0x53565f, 0xb4b7bf),
            muted: c(0x6a6d77, 0x969aa4),
            on: c(0xffffff, 0x131417),
            gate: c(0xe04e26, 0xf0673f),
            accent: c(0xbb3a15, 0xff8a66),
            tint: c(0xfdf2ed, 0x2e1c16),
            error: c(0xb4123a, 0xff8098),
            warn: c(0x8a5a00, 0xe6b34d),
        }
    }
    pub fn interpolate(amount: f32, dark: bool) -> Self {
        let (a, b) = (Self::new(false), Self::new(true));
        Self {
            dark,
            paper: a.paper.blend(b.paper.opacity(amount)),
            raised: a.raised.blend(b.raised.opacity(amount)),
            wash: a.wash.blend(b.wash.opacity(amount)),
            strong: a.strong.blend(b.strong.opacity(amount)),
            line: a.line.blend(b.line.opacity(amount)),
            edge: a.edge.blend(b.edge.opacity(amount)),
            ink: a.ink.blend(b.ink.opacity(amount)),
            sub: a.sub.blend(b.sub.opacity(amount)),
            muted: a.muted.blend(b.muted.opacity(amount)),
            on: a.on.blend(b.on.opacity(amount)),
            gate: a.gate.blend(b.gate.opacity(amount)),
            accent: a.accent.blend(b.accent.opacity(amount)),
            tint: a.tint.blend(b.tint.opacity(amount)),
            error: a.error.blend(b.error.opacity(amount)),
            warn: a.warn.blend(b.warn.opacity(amount)),
        }
    }
    pub fn install(self, cx: &mut App) {
        Theme::change(
            if self.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            None,
            cx,
        );
        let theme = Theme::global_mut(cx);
        theme.radius = px(8.);
        theme.shadow = false;
        let c = &mut theme.colors;
        c.background = self.paper;
        c.foreground = self.ink;
        c.muted_foreground = self.muted;
        c.input = self.edge;
        c.border = self.line;
        c.primary = self.gate;
        c.ring = self.gate;
    }
}
pub(super) fn scrollbar(
    handle: &(impl component::scroll::ScrollbarHandle + Clone),
    t: Palette,
) -> component::scroll::Scrollbar {
    use component::scroll::{Scrollbar, ScrollbarMode};
    Scrollbar::vertical(handle)
        .mode(ScrollbarMode::Always)
        .styles(|styles| {
            styles
                .track(|d| d.bg(transparent_black()))
                .thumb(|d| d.bg(t.edge).width(px(6.)).inset(px(2.)))
                .thumb_hover(|d| d.bg(t.muted))
        })
}
pub(super) fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub(super) fn col() -> Div {
    div().flex().flex_col()
}
pub(super) fn center() -> Div {
    row().justify_center()
}
pub(super) fn space() -> Div {
    div().flex_1().min_w_0()
}
pub(super) fn label(v: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size + 6.))
        .text_color(color)
        .child(v.into())
}
pub(super) fn bold(v: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    label(v, size, color).font_weight(FontWeight::SEMIBOLD)
}
pub(super) fn icon(n: &'static str, size: f32, c: Hsla) -> Svg {
    svg().path(n).size(px(size)).flex_none().text_color(c)
}
pub(super) fn drag() -> Div {
    row()
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
}
pub(super) fn click(
    id: impl Into<ElementId>,
    cx: &Cx,
    f: impl Fn(&mut Screen, &mut Window, &mut Cx) + 'static,
) -> Stateful<Div> {
    row()
        .id(id)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, w, cx| {
            cx.stop_propagation();
            f(this, w, cx);
            cx.notify();
        }))
}
pub(super) fn button(
    id: impl Into<ElementId>,
    t: Palette,
    primary: bool,
    cx: &Cx,
    f: impl Fn(&mut Screen, &mut Window, &mut Cx) + 'static,
) -> Stateful<Div> {
    click(id, cx, f)
        .flex_none()
        .justify_center()
        .gap(px(6.))
        .h(px(32.))
        .px(px(12.))
        .rounded(px(8.))
        .text_size(px(13.))
        .font_weight(if primary {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .when(primary, |d| {
            d.bg(t.ink).text_color(t.on).hover(|d| d.opacity(0.86))
        })
        .when(!primary, |d| {
            d.border_1()
                .border_color(t.edge)
                .hover(move |d| d.bg(t.wash))
        })
}
pub(super) fn tool(
    id: impl Into<ElementId>,
    n: &'static str,
    tip: &'static str,
    t: Palette,
    cx: &Cx,
    f: impl Fn(&mut Screen, &mut Window, &mut Cx) + 'static,
) -> Stateful<Div> {
    click(id, cx, f)
        .flex_none()
        .size(px(32.))
        .justify_center()
        .rounded(px(8.))
        .hover(move |d| d.bg(t.strong))
        .child(icon(n, 16., t.sub))
        .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
}
pub(super) fn tick(t: Palette, on: bool) -> Div {
    center()
        .size(px(16.))
        .flex_none()
        .rounded(px(4.))
        .border_1()
        .border_color(if on { t.ink } else { t.edge })
        .when(on, |d| d.bg(t.ink).child(icon("Check", 12., t.on)))
}
impl Effects {
    pub fn toggle(&self, key: (&'static str, usize), t: Palette, on: bool) -> Div {
        let goal = f32::from(on);
        let k = self.value(key, goal, goal, KNOB);
        row()
            .flex_none()
            .w(px(36.))
            .h(px(20.))
            .px(px(2.))
            .rounded_full()
            .bg(t.edge.blend(t.ink.opacity(k.clamp(0., 1.))))
            .child(
                div()
                    .flex_none()
                    .ml(px(16. * k))
                    .size(px(16.))
                    .bg(t.on)
                    .rounded_full(),
            )
    }
}
pub(super) fn kbd(text: impl Into<SharedString>, t: Palette) -> Div {
    label(text, 12., t.muted)
        .flex_none()
        .rounded(px(5.))
        .bg(t.paper)
        .border_1()
        .border_color(t.edge)
        .px(px(4.))
}
impl Effects {
    pub fn tab(
        &self,
        id: (&'static str, usize),
        name: impl Into<SharedString>,
        selected: bool,
        t: Palette,
        cx: &Cx,
        f: impl Fn(&mut Screen, &mut Window, &mut Cx) + 'static,
    ) -> Stateful<Div> {
        click(id, cx, f)
            .h_full()
            .gap(px(6.))
            .flex_none()
            .mb(px(-1.))
            .text_size(px(13.))
            .text_color(if selected { t.ink } else { t.sub })
            .hover(move |d| d.text_color(t.ink))
            .when(selected, |d| {
                d.font_weight(FontWeight::MEDIUM)
                    .relative()
                    .child(self.track((id.0, 0)).line(id.1, t.ink))
            })
            .child(name.into())
    }
    pub fn segment(
        &self,
        id: &'static str,
        items: &[&'static str],
        selected: usize,
        t: Palette,
        cx: &Cx,
        f: impl Fn(&mut Screen, usize, &mut Cx) + 'static,
    ) -> Div {
        let f = std::rc::Rc::new(f);
        row()
            .rounded(px(8.))
            .bg(t.strong)
            .relative()
            .child(
                self.track((id, 0))
                    .backdrop(if t.dark { t.edge } else { t.paper }, 6., SLIDE),
            )
            .p(px(2.))
            .children(items.iter().enumerate().map(|(i, &n)| {
                let f = f.clone();
                let c = if i == selected { t.ink } else { t.muted };
                click((id, i), cx, move |this, _, cx| f(this, i, cx))
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .when(i == selected, |d| {
                        d.relative().child(self.track((id, 0)).marker(i))
                    })
                    .when(i != selected, |d| d.hover(move |d| d.bg(t.wash)))
                    .child(if matches!(n, "List" | "SquaresFour" | "ChartPieSlice") {
                        icon(n, 15., c).into_any_element()
                    } else {
                        label(n, 13., c).into_any_element()
                    })
            }))
    }
}
pub(super) fn file_glyph(ext: &str, sz: f32, t: Palette) -> Div {
    let d = center().relative().flex_none().w(px(sz * 0.8)).h(px(sz));
    match ext {
        "http://" => d.child(icon("Globe", sz * 0.72, t.ink)),
        "folder" => d.child(icon("FolderSimple", sz * 0.72, t.ink)),
        _ => d.child(icon("Paper", sz, t.edge).w(px(sz * 0.8))).child(
            bold(
                ext.chars().take(4).collect::<String>().to_uppercase(),
                sz * if ext.len() > 3 { 0.21 } else { 0.25 },
                t.ink,
            )
            .absolute()
            .top(px(sz * 0.46))
            .line_height(px(sz * 0.4)),
        ),
    }
}
pub(super) fn gate(t: Palette, sz: f32, open: f32, muted: bool) -> Div {
    let color = if muted { t.muted } else { t.gate };
    let k = sz / 64.;
    div()
        .size(px(sz))
        .relative()
        .flex_none()
        .child(
            canvas(
                |_, _, _| (),
                move |b, _, w, _| {
                    let mut path = PathBuilder::fill();
                    let pt = |x: f32, y: f32| b.origin + point(px(x * k), px(y * k));
                    let right = 43.5 - 10.5 * open;
                    path.move_to(pt(20.5, 20.5));
                    path.line_to(pt(right, 20.5 + 7. * open));
                    path.line_to(pt(right, 57. - 6.5 * open));
                    path.line_to(pt(20.5, 57.));
                    path.close();
                    if let Ok(p) = path.build() {
                        w.paint_path(p, color);
                    }
                },
            )
            .absolute()
            .size_full(),
        )
        .child(
            div()
                .absolute()
                .left(px((37.5 - 8.4 * open) * k))
                .top(px((37.5 + 0.4 * open) * k))
                .size(px(3. * k))
                .rounded_full()
                .bg(rgb(0xffffff)),
        )
        .child(icon("Gate", sz, t.ink))
}
impl Screen {
    pub(super) fn app_icon(&mut self, i: usize, sz: f32) -> Div {
        let t = self.theme;
        let frame = center().size(px(sz)).rounded(px(sz * 0.24)).flex_none();
        self.visible_icons.insert(i);
        let entry = self.images.entry(i).or_insert_with(|| {
            let _ = self.icons.send(IconJob {
                session: self.session,
                generation: self.generation,
                library: Arc::downgrade(&self.lib),
                index: i,
            });
            None
        });
        if let Some(image) = entry {
            frame
                .when(t.dark, |d| d.p(px(sz * 0.10)).bg(rgb(0xf4f4f6)))
                .child(
                    img(image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
        } else {
            frame.bg(t.strong).child(bold(
                self.lib.apps[i]
                    .name
                    .chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .to_string(),
                sz * 0.46,
                t.sub,
            ))
        }
    }
    pub(super) fn field(&mut self, key: &str, hint: &str, w: &mut Window, cx: &mut Cx) -> Div {
        let t = self.theme;
        let input = self.input(key, hint, w, cx);
        let focused = self.inputs[key].0.focus_handle(cx).is_focused(w);
        row()
            .px(px(9.))
            .h(px(32.))
            .min_w_0()
            .flex_none()
            .rounded(px(8.))
            .border_1()
            .border_color(if focused { t.ink } else { t.edge })
            .text_size(px(13.))
            .child(input)
    }
    pub(super) fn search(
        &mut self,
        key: &str,
        hint: &str,
        large: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let t = self.theme;
        row()
            .h(px(if large { 40. } else { 32. }))
            .rounded(px(if large { 12. } else { 8. }))
            .px(px(12.))
            .gap(px(9.))
            .bg(t.wash)
            .child(icon(
                "MagnifyingGlass",
                if large { 16. } else { 14. },
                t.muted,
            ))
            .child(self.input(key, hint, w, cx))
    }
}
#[cfg(windows)]
pub(super) fn system_dark() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;

    let mut value: u32 = 1;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut std::ffi::c_void),
            Some(&mut size),
        )
    };
    status.is_ok() && value == 0
}

#[cfg(not(windows))]
pub(super) fn system_dark() -> bool {
    false
}

pub(super) fn shortest_turn(from: f32, to: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (to - from + PI).rem_euclid(TAU) - PI
}
#[cfg(test)]
mod tests {
    use super::shortest_turn;
    use std::f32::consts::FRAC_PI_4;
    #[test]
    fn pie_does_not_spin_a_full_turn_across_north() {
        let a = 7. * FRAC_PI_4;
        assert!((shortest_turn(a, 0.) - FRAC_PI_4).abs() < 1e-5);
        assert!((shortest_turn(0., a) + FRAC_PI_4).abs() < 1e-5);
    }
}
