//! Mouse-wheel easing for the fixed-height application viewports. Precision
//! gestures and scrollbars continue to use GPUI's direct scroll path.
use super::*;
use gpui_kit::component::{VirtualList, VirtualListScrollHandle};
use std::{cell::Cell, rc::Rc};

const WHEEL_SETTLE: Duration = Duration::from_millis(110);

#[derive(Clone, Copy)]
struct Glide {
    from: Pixels,
    target: Pixels,
    applied: Pixels,
    start: Instant,
}

impl Glide {
    fn sample(self, now: Instant) -> (Pixels, bool) {
        let t =
            now.saturating_duration_since(self.start).as_secs_f32() / WHEEL_SETTLE.as_secs_f32();
        if t >= 1. {
            (self.target, false)
        } else {
            (
                self.from + (self.target - self.from) * (1. - (1. - t).powi(3)),
                true,
            )
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Wheel {
    glide: Option<Glide>,
}

impl Wheel {
    fn push(&mut self, now: Instant, offset: Pixels, delta: Pixels, max: Pixels) -> bool {
        let base = self.glide.map_or(offset, |g| {
            // Coalesce repeated notches. Reverse from the visible position,
            // rather than making the user undo the queued distance first.
            if g.applied == offset && (g.target - offset) * f32::from(delta) >= px(0.) {
                g.target
            } else {
                offset
            }
        });
        let target = (base + delta).clamp(-max, px(0.));
        let moving = target != offset;
        self.glide = moving.then_some(Glide {
            from: offset,
            target,
            applied: offset,
            start: now,
        });
        moving
    }

    fn step(&mut self, now: Instant, offset: Pixels, max: Pixels) -> Option<(Pixels, bool)> {
        let g = self.glide.take()?;
        // A scrollbar drag or another direct change takes over immediately.
        if g.applied != offset {
            return None;
        }
        let (next, active) = g.sample(now);
        let next = next.clamp(-max, px(0.));
        let active = active && next != g.target.clamp(-max, px(0.));
        self.glide = active.then_some(Glide { applied: next, ..g });
        Some((next, active))
    }
}

#[derive(Clone)]
pub(super) struct AppScroll {
    handle: VirtualListScrollHandle,
    wheel: Rc<Cell<Wheel>>,
}

impl Default for AppScroll {
    fn default() -> Self {
        Self {
            handle: VirtualListScrollHandle::new(),
            wheel: Rc::default(),
        }
    }
}

impl AppScroll {
    pub fn handle(&self) -> &VirtualListScrollHandle {
        &self.handle
    }

    pub fn viewport(&self, list: VirtualList) -> VirtualList {
        // Width is imposed by the host, so there is nothing to infer from
        // the first row. Restore scroll tracking after supplying the handle.
        let mut list = list
            .with_scroll_handle(&self.handle)
            .track_scroll(&self.handle);
        list.style().overflow.y = Some(Overflow::Scroll);
        list.style().restrict_scroll_to_axis = Some(true);
        list
    }

    pub fn cancel(&self) {
        self.wheel.set(Wheel::default());
    }

    pub fn set_y(&self, y: Pixels) {
        self.cancel();
        self.handle.set_offset(point(px(0.), y));
    }

    pub fn advance(&self, fx: &Effects, app: &App) {
        if app.reduce_motion() {
            self.cancel();
            return;
        }
        let offset = self.handle.offset();
        let mut wheel = self.wheel.get();
        if let Some((y, active)) = wheel.step(Instant::now(), offset.y, self.handle.max_offset().y)
        {
            self.handle.set_offset(point(offset.x, y));
            if active {
                fx.request_frame();
            }
        }
        self.wheel.set(wheel);
    }

    pub fn wheel_area(&self) -> impl IntoElement {
        let scroll = self.clone();
        // As the first child of the viewport, this handles discrete wheel
        // input before the list's built-in handler. Hit-testing still excludes
        // occluding dialogs. Other gestures are passed through unchanged.
        canvas(
            |b, w, _| w.insert_hitbox(b, HitboxBehavior::Normal),
            move |_, hitbox, w, _| {
                let view = w.current_view();
                // Match the list's direct scrolling. During event dispatch
                // the window's paint-time text style is no longer on the stack.
                let line_height = w.line_height();
                let press_scroll = scroll.clone();
                let press_hitbox = hitbox.clone();
                w.on_mouse_event(move |e: &MouseDownEvent, phase, w, _| {
                    if e.button == MouseButton::Left
                        && phase.capture()
                        && press_hitbox.should_handle_scroll(w)
                    {
                        press_scroll.cancel();
                    }
                });
                w.on_mouse_event(move |event: &ScrollEvent, phase, w, cx| {
                    if !phase.capture() || !hitbox.should_handle_scroll(w) {
                        return;
                    }
                    let delta = event.delta.pixel_delta(line_height);
                    if cx.reduce_motion()
                        || event.delta.precise()
                        || delta.y == px(0.)
                        || delta.x.abs() > delta.y.abs()
                    {
                        scroll.cancel();
                        return;
                    }
                    let mut wheel = scroll.wheel.get();
                    let moving = wheel.push(
                        Instant::now(),
                        scroll.handle.offset().y,
                        delta.y,
                        scroll.handle.max_offset().y,
                    );
                    scroll.wheel.set(wheel);
                    if moving {
                        cx.stop_propagation();
                        cx.notify(view);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, WHEEL_SETTLE, Wheel, px};

    #[test]
    fn repeated_wheel_events_accumulate_and_settle_without_overshoot() {
        let now = Instant::now();
        let mut wheel = Wheel::default();
        let max = px(200.);
        assert!(wheel.push(now, px(0.), px(-66.), max));
        assert!(wheel.push(now, px(0.), px(-66.), max));
        let (y, true) = wheel
            .step(now + Duration::from_millis(30), px(0.), max)
            .unwrap()
        else {
            panic!("jumped in one frame")
        };
        assert!(y < px(0.) && y > px(-132.));
        assert!(wheel.push(now, y, px(-250.), max));
        assert_eq!(
            wheel.step(now + WHEEL_SETTLE, y, max),
            Some((px(-200.), false))
        );
        assert_eq!(wheel.step(now + WHEEL_SETTLE, px(-200.), max), None);
        assert!(!wheel.push(now, px(-200.), px(-66.), max));
    }

    #[test]
    fn reversal_and_direct_drag_take_over_at_the_visible_position() {
        let now = Instant::now();
        let max = px(1000.);
        let mut wheel = Wheel::default();
        wheel.push(now, px(-100.), px(-300.), max);
        let next = now + Duration::from_millis(35);
        let (visible, _) = wheel.step(next, px(-100.), max).unwrap();
        wheel.push(next, visible, px(40.), max);
        let (y, _) = wheel
            .step(next + Duration::from_millis(20), visible, max)
            .unwrap();
        assert!(y > visible && y < visible + px(40.));
        assert_eq!(wheel.step(next, px(-900.), max), None);
    }
}
