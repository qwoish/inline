//! Motion primitives: a tween kept per element across frames, used for
//! animated hovers and for rules opening in place. Every duration comes from `theme` and is
//! zero when Windows' Reduce motion is on.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, ElementId, Entity, Global, IntoElement, ParentElement, Pixels, Styled,
    Window, canvas, div,
};

use crate::theme;

/// Whether Windows' Reduce motion is on, read once at startup and kept as a global so every
/// component can ask without threading it through.
#[derive(Debug, Clone, Copy, Default)]
pub struct MotionPrefs {
    pub reduce: bool,
}

impl Global for MotionPrefs {}

pub fn reduce_motion(cx: &App) -> bool {
    cx.try_global::<MotionPrefs>().is_some_and(|m| m.reduce)
}

/// A duration from `theme`, zero under Reduce motion.
pub fn duration(ms: u64, cx: &App) -> Duration {
    theme::motion_duration(ms, reduce_motion(cx))
}

/// A one-shot gpui `Animation` with our easing. Under Reduce motion it lasts 1 ms, which
/// finishes on the first frame (gpui divides by the duration, so it must not be zero).
pub fn animation(ms: u64, cx: &App) -> gpui::Animation {
    let dur = duration(ms, cx).max(Duration::from_millis(1));
    gpui::Animation::new(dur).with_easing(theme::ease)
}

/// A value easing between 0 and 1 toward a boolean target.
#[derive(Debug, Clone)]
pub struct Tween {
    target: bool,
    from: f32,
    changed: Option<Instant>,
}

impl Tween {
    pub fn new(target: bool) -> Self {
        Self {
            target,
            from: if target { 1.0 } else { 0.0 },
            changed: None,
        }
    }

    /// A tween that starts at `from` and is already heading for `target`.
    pub fn starting(from: bool, target: bool) -> Self {
        Self {
            target,
            from: if from { 1.0 } else { 0.0 },
            changed: (from != target).then(Instant::now),
        }
    }

    /// Current eased value for a duration.
    pub fn value(&self, dur: Duration) -> f32 {
        let end = if self.target { 1.0 } else { 0.0 };
        let Some(changed) = self.changed else {
            return end;
        };
        if dur.is_zero() {
            return end;
        }
        let t = changed.elapsed().as_secs_f32() / dur.as_secs_f32();
        if t >= 1.0 {
            end
        } else {
            theme::lerp(self.from, end, theme::ease(t))
        }
    }

    pub fn is_running(&self, dur: Duration) -> bool {
        self.changed
            .is_some_and(|c| !dur.is_zero() && c.elapsed() < dur)
    }

    pub fn target(&self) -> bool {
        self.target
    }

    /// Points the tween at a new target, starting from wherever it is now.
    pub fn set(&mut self, target: bool, dur: Duration) {
        if self.target == target {
            return;
        }
        self.from = self.value(dur);
        self.target = target;
        self.changed = Some(Instant::now());
    }
}

/// A tween stored per element id. Returns the entity (to update from event handlers) and the
/// current value, and keeps frames coming while it runs.
pub fn use_tween(
    id: impl Into<ElementId>,
    initial: impl FnOnce() -> Tween,
    dur: Duration,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<Tween>, f32) {
    let state = window.use_keyed_state(id, cx, |_, _| initial());
    let tw = state.read(cx);
    let value = tw.value(dur);
    if tw.is_running(dur) {
        window.request_animation_frame();
    }
    (state, value)
}

/// Animated hover: returns a 0..1 value for the element with `id` and a handler for its
/// `on_hover`.
pub fn hover(
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut App,
) -> (f32, impl Fn(&bool, &mut Window, &mut App) + 'static) {
    let dur = duration(theme::T_HOVER_MS, cx);
    let (state, value) = use_tween(id, || Tween::new(false), dur, window, cx);
    let handler = move |hovered: &bool, _: &mut Window, cx: &mut App| {
        let h = *hovered;
        state.update(cx, |tw, cx| {
            tw.set(h, dur);
            cx.notify();
        });
    };
    (value, handler)
}

/// Opens or closes `content` in place: the height follows the content's own measured height
/// and the opacity follows along, so the rows below are pushed down smoothly. The content
/// keeps its width while it moves, so nothing inside reflows.
pub fn reveal(
    id: impl Into<ElementId>,
    open: bool,
    content: AnyElement,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let dur = duration(theme::T_OPEN_MS, cx);
    let id: ElementId = id.into();
    let measured = window.use_keyed_state(
        ElementId::NamedChild(Box::new(id.clone()), "measure".into()),
        cx,
        |_, _| Rc::new(Cell::new(None::<Pixels>)),
    );
    let measured = measured.read(cx).clone();
    let (state, value) = use_tween(id, || Tween::starting(false, open), dur, window, cx);
    if state.read(cx).target() != open {
        state.update(cx, |tw, _| tw.set(open, dur));
        window.request_animation_frame();
    }

    let recorder = {
        let measured = measured.clone();
        canvas(
            move |bounds: Bounds<Pixels>, _, _| measured.set(Some(bounds.size.height)),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    };
    let inner = div()
        .relative()
        .flex_shrink_0()
        .w_full()
        .child(content)
        .child(recorder);

    if value >= 0.999 {
        return div().w_full().child(inner).into_any_element();
    }
    let height = match measured.get() {
        Some(h) => h * value,
        None => {
            window.request_animation_frame();
            Pixels::ZERO
        }
    };
    div()
        .w_full()
        .h(height)
        .overflow_hidden()
        .opacity(value)
        .child(inner)
        .into_any_element()
}

/// A value that eases toward `target` whenever `target` changes (an underline appearing on
/// the open tab, a selected row's fill).
pub fn follow(
    id: impl Into<ElementId>,
    target: bool,
    ms: u64,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let dur = duration(ms, cx);
    let (state, value) = use_tween(id, || Tween::new(target), dur, window, cx);
    if state.read(cx).target() != target {
        state.update(cx, |tw, _| tw.set(target, dur));
        window.request_animation_frame();
    }
    value
}

/// A number easing from where it was to a new target, for things that slide (a sidebar
/// place moving aside while another is dragged past it).
#[derive(Debug, Clone, Copy)]
pub struct Glide {
    from: f32,
    to: f32,
    started: Option<Instant>,
}

impl Glide {
    pub fn at(v: f32) -> Self {
        Self {
            from: v,
            to: v,
            started: None,
        }
    }

    pub fn value(&self, dur: Duration) -> f32 {
        let Some(t0) = self.started else {
            return self.to;
        };
        if dur.is_zero() {
            return self.to;
        }
        let t = (t0.elapsed().as_secs_f32() / dur.as_secs_f32()).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * theme::ease(t)
    }

    pub fn is_running(&self, dur: Duration) -> bool {
        self.started.is_some_and(|t0| t0.elapsed() < dur)
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    /// Heads for `to` from wherever it is now.
    pub fn set(&mut self, to: f32, dur: Duration) {
        if (to - self.to).abs() < f32::EPSILON {
            return;
        }
        self.from = self.value(dur);
        self.to = to;
        self.started = Some(Instant::now());
    }

    /// Jumps to `from` and eases to `to` (something dropped into a new place).
    pub fn from_to(&mut self, from: f32, to: f32) {
        self.from = from;
        self.to = to;
        self.started = Some(Instant::now());
    }
}
