//! Native animation tracks, scoped to the visible screen.
use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
#[derive(Clone, Copy)]
pub(super) enum Curve {
    Spring(f32, f32),
    Ease(f32, [f32; 4]),
}
pub(super) const SLIDE: Curve = Curve::Spring(520., 42.);
pub(super) const DOOR: Curve = Curve::Ease(0.55, [0.4, 0., 0.2, 1.]);
pub(super) const KNOB: Curve = Curve::Ease(0.2, [0.3, 1.4, 0.5, 1.]);
pub(super) fn ease(seconds: f32) -> Curve {
    Curve::Ease(seconds, [0., 0., 0.58, 1.])
}
// CSS timing curves specify x as time, not the parameter of the cubic.
pub(super) fn bezier(x: f32, [x1, y1, x2, y2]: [f32; 4]) -> f32 {
    if x <= 0. || x >= 1. {
        return x.clamp(0., 1.);
    }
    fn cubic(t: f32, a: f32, b: f32) -> f32 {
        let u = 1. - t;
        t * (3. * u * (u * a + t * b) + t * t)
    }
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..14 {
        let m = (lo + hi) * 0.5;
        if cubic(m, x1, x2) < x { lo = m } else { hi = m }
    }
    cubic((lo + hi) * 0.5, y1, y2)
}
#[derive(Clone, Copy, Default)]
struct Motion {
    from: f32,
    to: f32,
    velocity: f32,
    start: Option<Instant>,
}
impl Motion {
    fn at(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            ..Default::default()
        }
    }
    fn sample(self, now: Instant, curve: Curve) -> (f32, f32, bool) {
        let Some(start) = self.start else {
            return (self.to, 0., false);
        };
        let seconds = now.saturating_duration_since(start).as_secs_f32();
        match curve {
            Curve::Ease(duration, ctrl) if seconds < duration => (
                self.from + (self.to - self.from) * bezier(seconds / duration, ctrl),
                0.,
                true,
            ),
            Curve::Spring(k, d) if seconds < 1.2 => {
                // Exact damped oscillator (unit mass), including critical damping
                // for the 900/60 list highlight. Preserve velocity on reversal.
                let a = d * 0.5;
                let x = self.from - self.to;
                let b = self.velocity + a * x;
                let omega = (k - a * a).max(0.).sqrt();
                let (sin, cos) = if omega > 0. {
                    let (s, c) = (seconds * omega).sin_cos();
                    (s / omega, c)
                } else {
                    (seconds, 1.)
                };
                let decay = (-a * seconds).exp();
                let pos = decay * (x * cos + b * sin);
                let v = decay * (self.velocity * cos - (a * self.velocity + k * x) * sin);
                if pos.abs() > 0.001 || v.abs() > 0.01 {
                    (self.to + pos, v, true)
                } else {
                    (self.to, 0., false)
                }
            }
            _ => (self.to, 0., false),
        }
    }
    fn step(&mut self, goal: f32, curve: Curve, now: Instant, reduce: bool) -> (f32, bool) {
        if reduce {
            *self = Self::at(goal);
            return (goal, false);
        }
        let (value, v, active) = self.sample(now, curve);
        if self.to != goal {
            *self = Self {
                from: value,
                velocity: v,
                to: goal,
                start: Some(now),
            };
            (value, true)
        } else {
            if !active {
                self.start = None;
            }
            (value, active)
        }
    }
}
pub(super) fn sync_motion(cx: &mut App, mode: MotionMode) {
    cx.set_reduce_motion(reduce_motion(mode, system_reduces_motion));
}

fn reduce_motion(mode: MotionMode, system: impl FnOnce() -> bool) -> bool {
    match mode {
        MotionMode::On => false,
        MotionMode::Off => true,
        MotionMode::System => system(),
    }
}

#[cfg(windows)]
fn system_reduces_motion() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut enabled = 1i32;
    // SPI_GETCLIENTAREAANIMATION writes one Win32 BOOL; it never sets a preference.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut enabled).cast()),
            Default::default(),
        )
    }
    .is_ok()
        && enabled == 0
}
#[cfg(not(windows))]
fn system_reduces_motion() -> bool {
    false
}
type Destination = (Bounds<Pixels>, usize);
type Key = (&'static str, usize);
#[derive(Default)]
pub(super) struct Effects {
    now: Option<Instant>,
    reduced: bool,
    requested: Rc<Cell<bool>>,
    values: RefCell<HashMap<Key, (bool, Motion)>>,
    boxes: RefCell<HashMap<Key, Track>>,
}
impl Effects {
    pub fn begin(&mut self, reduced: bool) {
        self.now = Some(Instant::now());
        self.reduced = reduced;
        self.requested.set(false);
        self.values
            .get_mut()
            .retain(|_, (used, _)| std::mem::take(used));
        self.boxes.get_mut().retain(|_, t| t.used.replace(false));
    }
    pub fn value(&self, key: Key, goal: f32, initial: f32, curve: Curve) -> f32 {
        let mut map = self.values.borrow_mut();
        let (used, track) = map
            .entry(key)
            .or_insert_with(|| (true, Motion::at(initial)));
        *used = true;
        let (v, active) = track.step(goal, curve, self.now.unwrap(), self.reduced);
        if active {
            self.requested.set(true)
        }
        v
    }
    pub fn enter(&self, key: Key, seconds: f32) -> f32 {
        self.value(key, 1., 0., ease(seconds))
    }
    // AnimatePresence in wait mode. Never queue intermediate destinations.
    pub fn swap(
        &self,
        key: &'static str,
        current: &mut Option<usize>,
        next: usize,
        duration: f32,
        animate_first: bool,
    ) -> (usize, f32) {
        let shown = *current.get_or_insert(next);
        let fade = self.value(
            (key, shown),
            f32::from(shown == next),
            f32::from(!animate_first),
            ease(duration),
        );
        if shown != next && fade == 0. {
            *current = Some(next);
            (next, self.enter((key, next), duration))
        } else {
            (shown, fade)
        }
    }
    pub fn captions(&self, key: &'static str, prior: &mut Option<usize>, layout: usize) -> f32 {
        let first = prior.replace(layout).is_none();
        let k = self.value(
            (key, layout),
            1.,
            f32::from(first),
            Curve::Ease(0.24, [0.45, 0., 0.55, 1.]),
        );
        ((k - 0.45) / 0.55).max(0.)
    }
    pub fn request_frame(&self) {
        self.requested.set(true);
    }
    pub fn finish(&self, w: &Window) {
        if self.requested.get() {
            w.request_animation_frame()
        }
    }
    pub fn track(&self, key: Key) -> Track {
        let mut map = self.boxes.borrow_mut();
        let track = map.entry(key).or_insert_with(|| Track {
            requested: self.requested.clone(),
            ..Default::default()
        });
        track.used.set(true);
        track.clone()
    }
}
#[derive(Default, Clone)]
pub(super) struct Track {
    used: Rc<Cell<bool>>,
    requested: Rc<Cell<bool>>,
    state: Rc<Cell<Option<RectState>>>,
    target: Rc<Cell<Option<Destination>>>,
}
#[derive(Clone, Copy)]
struct RectState {
    token: usize,
    axes: [Motion; 4],
}
impl Track {
    // Only a selection/layout change should spring. Follow scrolling and resizing directly.
    fn project(
        &self,
        b: Bounds<Pixels>,
        token: usize,
        curve: Curve,
        w: &Window,
        cx: &App,
    ) -> Bounds<Pixels> {
        let mut values = [b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from);
        let mut state = self.state.get().unwrap_or_else(|| RectState {
            token,
            axes: values.map(Motion::at),
        });
        let now = Instant::now();
        let mut active = false;
        for (axis, val) in state.axes.iter_mut().zip(values.iter_mut()) {
            if state.token == token {
                axis.from += *val - axis.to;
                axis.to = *val;
            }
            let (next, moving) = axis.step(*val, curve, now, cx.reduce_motion());
            *val = next;
            active |= moving;
        }
        state.token = token;
        self.state.set(Some(state));
        // Coalesce the many visible icons into a single GPUI frame request.
        if active && !self.requested.replace(true) {
            w.request_animation_frame()
        }
        Bounds::new(
            point(px(values[0]), px(values[1])),
            size(px(values[2].max(0.)), px(values[3].max(0.))),
        )
    }
    pub fn line(self, token: usize, color: Hsla) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |b, _, w, cx| {
                let b = self.project(b, token, SLIDE, w, cx);
                w.paint_quad(fill(b, color));
            },
        )
        .absolute()
        .left_0()
        .bottom_0()
        .w_full()
        .h(px(2.))
    }
    pub fn marker(self, token: usize) -> impl IntoElement {
        canvas(
            move |b, _, _| self.target.set(Some((b, token))),
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0()
    }
    // Measure in prepaint and draw behind every row, never over text or buttons.
    pub fn backdrop(self, color: Hsla, radius: f32, curve: Curve) -> impl IntoElement {
        self.target.set(None);
        canvas(
            |_, _, _| (),
            move |_, _, w, cx| {
                if let Some((b, token)) = self.target.take() {
                    let rect = self.project(b, token, curve, w, cx);
                    w.paint_quad(fill(rect, color).corner_radii(px(radius)));
                } else {
                    self.state.set(None)
                }
            },
        )
        .absolute()
        .inset_0()
    }
    pub fn icon(self, layout: usize, sz: f32, icon: Div) -> impl IntoElement {
        if self.state.get().is_none_or(|state| {
            state.token == layout && state.axes.iter().all(|axis| axis.start.is_none())
        }) {
            // A stationary icon uses ordinary layout. Only save its screen
            // bounds in case the next frame switches layouts.
            return icon
                .size(px(sz))
                .flex_none()
                .relative()
                .child(
                    canvas(
                        move |b, _, _| {
                            self.state.set(Some(RectState {
                                token: layout,
                                axes: [b.origin.x, b.origin.y, b.size.width, b.size.height]
                                    .map(|v| Motion::at(v.into())),
                            }));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .into_any_element();
        }
        canvas(
            move |b, w, cx| {
                let rect = self.project(b, layout, SLIDE, w, cx);
                let mut child = icon.size(rect.size.width).into_any_element();
                child.prepaint_as_root(rect.origin, rect.size.map(AvailableSpace::Definite), w, cx);
                child
            },
            |_, mut child, w, cx| child.paint(w, cx),
        )
        .size(px(sz))
        .flex_none()
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Curve, DOOR, Duration, Effects, Instant, KNOB, Motion, MotionMode, SLIDE, bezier,
        reduce_motion,
    };
    #[test]
    fn only_follow_system_consults_the_os() {
        assert!(!reduce_motion(MotionMode::default(), || panic!(
            "queried OS"
        )));
        assert!(reduce_motion(MotionMode::Off, || panic!("queried OS")));
        assert!(reduce_motion(MotionMode::System, || true));
        assert!(!reduce_motion(MotionMode::System, || false));
    }
    #[test]
    fn timing_matches_design() {
        assert!((bezier(0.5, [0.4, 0., 0.2, 1.]) - 0.77556).abs() < 0.001);
        assert!(bezier(0.5, [0.3, 1.4, 0.5, 1.]) > 1.);
        assert_eq!(bezier(-1., [0.; 4]), 0.);
        assert_eq!(bezier(1., [0.; 4]), 1.);
    }
    #[test]
    fn interrupted_spring_keeps_position_and_velocity() {
        let now = Instant::now();
        let mut a = Motion::at(0.);
        a.step(100., SLIDE, now, false);
        let t = now + Duration::from_millis(70);
        let before = a.sample(t, SLIDE);
        assert!(before.0 > 0. && before.0 < 100. && before.1 > 0.);
        a.step(0., SLIDE, t, false);
        let after = a.sample(t, SLIDE);
        assert!((before.0 - after.0).abs() < 0.001 && (before.1 - after.1).abs() < 0.001);
        assert_eq!(
            a.step(0., SLIDE, t + Duration::from_secs(1), false),
            (0., false)
        );
    }
    #[test]
    fn no_frames_at_rest_or_after_reduced_motion() {
        let now = Instant::now();
        for curve in [DOOR, SLIDE, KNOB, Curve::Spring(900., 60.)] {
            let mut a = Motion::at(0.);
            assert_eq!(a.step(0., curve, now, false), (0., false));
            assert!(a.step(1., curve, now, false).1);
            assert_eq!(a.step(1., curve, now, true), (1., false));
            assert_eq!(a.step(1., curve, now, false), (1., false));
        }
    }
    #[test]
    fn critical_spring_and_door_converge_without_overshoot() {
        let now = Instant::now();
        for curve in [DOOR, Curve::Spring(900., 60.)] {
            let mut a = Motion::at(0.);
            let mut last = 0.;
            for frame in 0..90 {
                let (x, running) =
                    a.step(1., curve, now + Duration::from_millis(frame * 16), false);
                assert!(x >= last && x <= 1.);
                last = x;
                if frame > 60 {
                    assert!(!running);
                }
            }
            assert_eq!(last, 1.);
        }
    }
    #[test]
    fn wizard_visibility_without_an_initial_animation_frame() {
        let mut fx = Effects::default();
        let mut shown = None;
        fx.begin(false);
        assert_eq!(fx.swap("stage", &mut shown, 0, 0.18, false), (0, 1.));
        assert!(!fx.requested.get());
        assert_eq!(fx.swap("stage", &mut shown, 1, 0.18, false), (0, 1.));
        assert!(fx.requested.get());
        fx.now = Some(fx.now.unwrap() + Duration::from_millis(190));
        assert_eq!(fx.swap("stage", &mut shown, 1, 0.18, false), (1, 0.));
        fx.now = Some(fx.now.unwrap() + Duration::from_millis(190));
        assert_eq!(fx.swap("stage", &mut shown, 1, 0.18, false), (1, 1.));
    }
    #[test]
    fn rapid_page_change_enters_only_the_latest_destination() {
        let mut fx = Effects::default();
        let mut shown = None;
        fx.begin(false);
        assert_eq!(fx.swap("page", &mut shown, 0, 0.14, false), (0, 1.));
        assert_eq!(fx.swap("page", &mut shown, 1, 0.14, false), (0, 1.));
        fx.now = Some(fx.now.unwrap() + Duration::from_millis(70));
        let (page, k) = fx.swap("page", &mut shown, 2, 0.14, false);
        assert!(page == 0 && k > 0. && k < 1.);
        fx.now = Some(fx.now.unwrap() + Duration::from_millis(75));
        assert_eq!(fx.swap("page", &mut shown, 2, 0.14, false), (2, 0.));
        fx.begin(true);
        assert_eq!(fx.swap("page", &mut shown, 3, 0.14, false), (3, 1.));
        assert!(!fx.requested.get());
    }
    #[test]
    fn scrolling_discards_unmounted_tracks() {
        let mut fx = Effects::default();
        for i in 0..1000 {
            fx.begin(false);
            fx.track(("icon", i));
            fx.enter(("row", i), 0.1);
        }
        assert_eq!(fx.boxes.borrow().len(), 2);
        assert_eq!(fx.values.borrow().len(), 2);
        fx.begin(true);
        fx.begin(true);
        assert!(fx.boxes.borrow().is_empty());
        assert_eq!(fx.enter(("page", 1), 0.14), 1.);
        assert!(!fx.requested.get());
    }
}
