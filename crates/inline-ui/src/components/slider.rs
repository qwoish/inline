//! A slider: a sunk track, filled up to a knob that follows the mouse.

use std::rc::Rc;

use gpui::{
    App, Bounds, DispatchPhase, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div,
};

use super::{keyboard_target, motion};
use crate::theme::{self, Palette};

/// Where it is now, from 0 to 1, and whether you've let go of it.
type OnSlide = Rc<dyn Fn(&(f32, bool), &mut Window, &mut App)>;

const TALL: f32 = 28.0;
const KNOB: f32 = 16.0;
const TRACK: f32 = 6.0;
/// What an arrow key moves it by.
const STEP: f32 = 0.05;

#[derive(IntoElement)]
pub struct Slider {
    id: SharedString,
    /// From 0 to 1.
    at: f32,
    palette: Palette,
    on: Option<OnSlide>,
}

impl Slider {
    pub fn new(id: impl Into<SharedString>, at: f32, palette: Palette) -> Self {
        Self {
            id: id.into(),
            at: at.clamp(0.0, 1.0),
            palette,
            on: None,
        }
    }

    /// Called at every move, and once more when it's let go.
    pub fn on_slide(mut self, f: impl Fn(&(f32, bool), &mut Window, &mut App) + 'static) -> Self {
        self.on = Some(Rc::new(f));
        self
    }
}

/// How far along the track the mouse is. The knob's middle is what's under it.
fn along(x: Pixels, track: Bounds<Pixels>, knob: Pixels) -> f32 {
    let room = f32::from(track.size.width - knob).max(1.0);
    (f32::from(x - track.origin.x - knob / 2.0) / room).clamp(0.0, 1.0)
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let at = self.at;
        let key = |what: &str| SharedString::from(format!("{}-{what}", self.id));
        let held = window.use_keyed_state(key("held"), cx, |_, _| false);
        let place = window.use_keyed_state(key("place"), cx, |_, _| Bounds::<Pixels>::default());
        let (h, on_hover) = motion::hover(key("hover"), window, cx);
        let is_held = *held.read(cx);
        let knob = theme::r(KNOB).to_pixels(window.rem_size());

        let watch = {
            let (held, place, on) = (held.clone(), place.clone(), self.on.clone());
            canvas(
                move |b, _, cx| {
                    place.update(cx, |p, _| *p = b);
                    b
                },
                move |b, _, window, _| {
                    let (go, moving) = (on.clone(), held.clone());
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                        if phase == DispatchPhase::Bubble
                            && *moving.read(cx)
                            && let Some(go) = &go
                        {
                            go(&(along(e.position.x, b, knob), false), w, cx);
                        }
                    });
                    window.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                        if phase == DispatchPhase::Bubble && *held.read(cx) {
                            held.update(cx, |h, cx| {
                                *h = false;
                                cx.notify();
                            });
                            if let Some(on) = &on {
                                on(&(along(e.position.x, b, knob), true), w, cx);
                            }
                        }
                    });
                },
            )
            .absolute()
            .size_full()
        };
        let (down, press) = (self.on.clone(), held);
        let keys = self.on;
        let rail = |wide: gpui::Length| {
            div()
                .absolute()
                .top(theme::r((TALL - TRACK) / 2.0))
                .left_0()
                .h(theme::r(TRACK))
                .w(wide)
                .rounded(theme::r(TRACK))
        };
        // Its knob stays inside the track at both ends.
        let line = theme::hairline(window);
        keyboard_target(div().id(self.id.clone()), pal, window)
            .relative()
            .w_full()
            .h(theme::r(TALL))
            .rounded(theme::r(TRACK))
            .cursor_pointer()
            .on_hover(on_hover)
            .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                press.update(cx, |h, cx| {
                    *h = true;
                    cx.notify();
                });
                if let Some(on) = &down {
                    on(&(along(e.position.x, *place.read(cx), knob), false), w, cx);
                }
            })
            .on_key_down(move |e: &KeyDownEvent, w, cx| {
                let by = match e.keystroke.key.as_str() {
                    "left" | "down" => -STEP,
                    "right" | "up" => STEP,
                    _ => return,
                };
                cx.stop_propagation();
                if let Some(on) = &keys {
                    on(&((at + by).clamp(0.0, 1.0), true), w, cx);
                }
            })
            .child(watch)
            .child(
                rail(gpui::relative(1.0).into())
                    .bg(pal.well)
                    .border(line)
                    .border_color(pal.line_strong),
            )
            .child(rail(gpui::relative(at).into()).bg(theme::mix(pal.muted, pal.text, h)))
            .child(
                // As wide as the room the knob has, so its place is a share of it.
                div()
                    .absolute()
                    .top(theme::r((TALL - KNOB) / 2.0))
                    .left_0()
                    .right(theme::r(KNOB))
                    .h(theme::r(KNOB))
                    .child(
                        div()
                            .absolute()
                            .left(gpui::relative(at))
                            .size(theme::r(KNOB))
                            .rounded(theme::r(KNOB))
                            .bg(if is_held { pal.accent } else { pal.text })
                            .border(theme::r(2.0))
                            .border_color(pal.shell),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, px, size};

    use super::*;

    #[test]
    fn the_knob_is_under_the_mouse_and_stays_on_the_track() {
        let track = Bounds {
            origin: point(px(100.0), px(0.0)),
            size: size(px(216.0), px(28.0)),
        };
        let at = |x: f32| along(px(x), track, px(16.0));
        assert_eq!((at(0.0), at(108.0), at(208.0)), (0.0, 0.0, 0.5));
        assert_eq!((at(308.0), at(900.0)), (1.0, 1.0));
    }
}
