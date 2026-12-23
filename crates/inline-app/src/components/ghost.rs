//! The Ghost: a picture you see through, or a script that scrolls, floating over other apps.
//! Its page has the thing itself on a stage with its choices beside it; [`GhostPane`] is what
//! floats.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Entity, ExternalPaths, InteractiveElement, IntoElement,
    MouseButton, ObjectFit, ParentElement, RenderOnce, ScrollHandle, ScrollWheelEvent,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div,
    prelude::FluentBuilder,
};
use gpui_component::input::{Input, InputState};
use gpui_component::scroll::Scrollbar;
use inline_core::{GhostChoices, GhostKind, GhostSlider};

use crate::assets;
use crate::components::unmade_stage::fits;
use crate::components::{
    Button, ButtonKind, Slider, Toggle, icon_button, keyboard_target, tooltip_view,
};
use crate::theme::{self, Palette, TextStyled};

/// The choices beside the stage, and from how wide a page they stand there.
const SIDE_PX: f32 = 300.0;
const SIDE_FROM_PX: f32 = 780.0;
/// Between the stage's edge and the picture.
const MARGIN: f32 = 28.0;
const CLIP_PX: f32 = 62.0;

#[derive(Debug, Clone, PartialEq)]
pub enum GhostEvent {
    /// Shows it over everything, or puts it away.
    Flip,
    Choose,
    Pick(PathBuf),
    /// A slider's there now; `true` once it's let go.
    Slide(GhostSlider, f32, bool),
    Through,
    LeftOut,
    /// The script goes on, or waits.
    Play,
    /// From its first line.
    Again,
    /// The mouse was pressed on what floats, to move it.
    Drag,
    /// The wheel over what floats, in lines.
    Wheel(f32),
}

pub type GhostHandler = Rc<dyn Fn(&GhostEvent, &mut Window, &mut App)>;

/// A picture that can be shown, and its size.
pub type GhostPicture = (PathBuf, (u32, u32));

#[derive(IntoElement)]
pub struct GhostPage {
    pub palette: Palette,
    pub choices: GhostChoices,
    pub picture: Option<GhostPicture>,
    /// What's wrong with the picture that was picked.
    pub trouble: Option<String>,
    pub script: Option<Entity<InputState>>,
    pub has_script: bool,
    /// Pictures copied lately, small.
    pub copied: Vec<(PathBuf, PathBuf)>,
    pub showing: bool,
    pub hotkey: Option<String>,
    pub width_px: f32,
    pub on: GhostHandler,
}

fn doing(
    on: &GhostHandler,
    e: GhostEvent,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let on = on.clone();
    move |_, w, cx| on(&e, w, cx)
}

impl GhostPage {
    fn slider(&self, name: &'static str, s: GhostSlider) -> AnyElement {
        let pal = self.palette;
        let on = self.on.clone();
        div()
            .w_full()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(
                        div()
                            .text_token(theme::BODY_MEDIUM)
                            .text_color(pal.text)
                            .child(name),
                    )
                    .child(
                        div()
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child(SharedString::from(self.choices.words(s))),
                    ),
            )
            .child(
                Slider::new(format!("ghost-{s:?}"), self.choices.at(s), pal).on_slide(
                    move |(at, done), w, cx| on(&GhostEvent::Slide(s, *at, *done), w, cx),
                ),
            )
            .into_any_element()
    }

    fn toggle(
        &self,
        name: &'static str,
        about: &'static str,
        now: bool,
        e: GhostEvent,
        window: &Window,
    ) -> AnyElement {
        let pal = self.palette;
        keyboard_target(div().id(name), pal, window)
            .w_full()
            .rounded(theme::r_ctl())
            .flex()
            .items_center()
            .gap(theme::s12())
            .cursor_pointer()
            .on_click(doing(&self.on, e))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_token(theme::BODY_MEDIUM)
                            .text_color(pal.text)
                            .child(name),
                    )
                    .child(
                        div()
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child(about),
                    ),
            )
            .child(Toggle::new(format!("ghost-{name}"), now, pal))
            .into_any_element()
    }

    fn side(&self, window: &Window) -> AnyElement {
        let pal = self.palette;
        let c = &self.choices;
        let is_picture = c.kind == GhostKind::Picture;
        let ready = match c.kind {
            GhostKind::Picture => self.picture.is_some(),
            GhostKind::Script => self.has_script,
        };
        let says = match (self.showing, &self.hotkey) {
            (true, _) => "Put it away",
            _ => "Show it over everything",
        };
        let show = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(theme::s8())
            .child(
                Button::new("ghost-show", says, pal)
                    .kind(ButtonKind::Main)
                    .keyboard()
                    .on_click(doing(&self.on, GhostEvent::Flip)),
            )
            .children(self.hotkey.as_ref().map(|k| {
                div()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(SharedString::from(format!("Or {k}, from any app")))
            }));
        let mut column = div()
            .flex()
            .flex_col()
            .gap(theme::s20())
            .when(ready, |el| el.child(show));
        if is_picture {
            column = column
                .child(self.slider("How solid", GhostSlider::Solid))
                .child(self.slider("Size", GhostSlider::Size))
                .child(self.toggle(
                    "Clicks go through it",
                    "You work in what's under it. The key puts it away.",
                    c.through,
                    GhostEvent::Through,
                    window,
                ));
        } else {
            column = column
                .child(self.slider("Speed", GhostSlider::Pace))
                .child(self.slider("Letters", GhostSlider::Text))
                .child(self.slider("Width", GhostSlider::Width))
                .child(self.slider("Paper", GhostSlider::Paper));
        }
        column
            .child(self.toggle(
                "Leave it out of recordings",
                "You see it. Your video and your screenshots don't.",
                c.left_out,
                GhostEvent::LeftOut,
                window,
            ))
            .into_any_element()
    }

    fn stage(&self, room: (f32, f32), window: &Window) -> AnyElement {
        let pal = self.palette;
        let stage = div()
            .id("ghost-stage")
            .relative()
            .w_full()
            .h(theme::r(room.1))
            .rounded(theme::r_panel())
            .bg(pal.well)
            .border(theme::hairline(window))
            .border_color(pal.line)
            .overflow_hidden();
        if self.choices.kind == GhostKind::Script {
            return stage
                .p(theme::s12())
                .children(self.script.as_ref().map(|s| {
                    div()
                        .size_full()
                        .text_color(pal.text)
                        .child(Input::new(s).appearance(false).h_full())
                }))
                .into_any_element();
        }
        let stage = stage
            .flex()
            .items_center()
            .justify_center()
            .drag_over::<ExternalPaths>(move |el, _, _, _| el.border_color(pal.text));
        match &self.picture {
            Some((path, size)) => {
                let (w, h) = fits(*size, (room.0 - 2.0 * MARGIN, room.1 - 2.0 * MARGIN));
                stage
                    .child(
                        crate::pictures::show(path.clone())
                            .w(theme::r(w))
                            .h(theme::r(h))
                            .object_fit(ObjectFit::Cover)
                            .opacity(self.choices.solid),
                    )
                    .child(
                        div()
                            .absolute()
                            .right(theme::s12())
                            .bottom(theme::s12())
                            .child(
                                Button::new("ghost-other", "Choose another\u{2026}", pal)
                                    .keyboard()
                                    .on_click(doing(&self.on, GhostEvent::Choose)),
                            ),
                    )
                    .into_any_element()
            }
            None => stage
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(theme::s16())
                        .child(
                            div()
                                .text_token(theme::DISPLAY)
                                .text_color(pal.text)
                                .child("Drop a picture here"),
                        )
                        .children(self.trouble.as_ref().map(|t| {
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.muted)
                                .child(SharedString::from(t.clone()))
                        }))
                        .child(
                            Button::new("ghost-choose", "Choose\u{2026}", pal)
                                .keyboard()
                                .on_click(doing(&self.on, GhostEvent::Choose)),
                        ),
                )
                .into_any_element(),
        }
    }

    /// The pictures copied lately, to pick one with a click.
    fn strip(&self, across: f32, window: &Window) -> Option<AnyElement> {
        if self.copied.is_empty() || self.choices.kind == GhostKind::Script {
            return None;
        }
        let pal = self.palette;
        let now = self.picture.as_ref().map(|(p, _)| p);
        let many = ((across + 8.0) / (CLIP_PX + 8.0)) as usize;
        let tiles = self.copied.iter().take(many).map(|(whole, small)| {
            let open = now == Some(whole);
            let id = SharedString::from(format!("ghost-clip-{}", whole.display()));
            keyboard_target(div().id(id), pal, window)
                .size(theme::r(CLIP_PX))
                .rounded(theme::r_ctl())
                .overflow_hidden()
                .bg(pal.well)
                .border(theme::r(2.0))
                .border_color(match open {
                    true => pal.text,
                    false => pal.text.opacity(0.0),
                })
                .cursor_pointer()
                .on_click(doing(&self.on, GhostEvent::Pick(whole.clone())))
                .child(
                    crate::pictures::show(small.clone())
                        .size_full()
                        .rounded(theme::r(6.0))
                        .object_fit(ObjectFit::Cover),
                )
        });
        let strip = div()
            .pt(theme::s16())
            .child(
                div()
                    .pb(theme::s8())
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child("Copied lately"),
            )
            .child(div().flex().gap(theme::s8()).children(tiles));
        Some(strip.into_any_element())
    }
}

impl RenderOnce for GhostPage {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let beside = self.width_px >= SIDE_FROM_PX;
        let strip = !self.copied.is_empty() && self.choices.kind == GhostKind::Picture;
        // The page's top, the window's edges, and the strip under the stage.
        let around = 150.0 + if strip { 108.0 } else { 0.0 };
        let mut high = (theme::window_height(window) - around).clamp(240.0, 860.0);
        let across = match beside {
            true => self.width_px - SIDE_PX - 32.0,
            false => {
                high = high.min(340.0);
                self.width_px
            }
        };
        let left = div()
            .min_w_0()
            .map(|el| if beside { el.flex_1() } else { el.w_full() })
            .child(self.stage((across, high), window))
            .children(self.strip(across, window));
        let side = div()
            .map(|el| match beside {
                true => el.w(theme::r(SIDE_PX)).flex_shrink_0(),
                false => el.w_full(),
            })
            .child(self.side(window));
        div()
            .w_full()
            .flex()
            .map(|el| if beside { el } else { el.flex_col() })
            .gap(theme::s32())
            .child(left)
            .child(side)
    }
}

/// What floats over the other apps, in a window of its own size.
#[derive(IntoElement)]
pub struct GhostPane {
    pub palette: Palette,
    pub choices: GhostChoices,
    pub picture: Option<PathBuf>,
    pub script: SharedString,
    /// The mouse is on it: what you can do shows.
    pub pointed: bool,
    pub playing: bool,
    pub scroll: ScrollHandle,
    pub on: GhostHandler,
}

/// The keys at its top right while the mouse is on it.
fn pane_keys(p: &GhostPane, window: &mut Window, cx: &mut App) -> AnyElement {
    let pal = p.palette;
    // Only the first is named: a name over the others would lie on the script being read.
    let mut all: Vec<(&'static str, &'static str, Option<&'static str>, GhostEvent)> = Vec::new();
    if p.choices.kind == GhostKind::Script {
        all.push((
            "ghost-again",
            assets::RESET,
            Some("From the top"),
            GhostEvent::Again,
        ));
        all.push(match p.playing {
            true => ("ghost-play", assets::PAUSE, None, GhostEvent::Play),
            false => ("ghost-play", assets::PLAY, None, GhostEvent::Play),
        });
    }
    all.push(("ghost-away", assets::CLOSE, None, GhostEvent::Flip));
    let keys = all.into_iter().map(|(id, icon, says, e)| {
        icon_button(id, icon, pal, window, cx)
            .when_some(says, |el, says| {
                el.tooltip(move |_, cx| tooltip_view(says, None, pal, cx))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(doing(&p.on, e))
    });
    let keys: Vec<_> = keys.collect();
    div()
        .absolute()
        .top(theme::s8())
        .right(theme::s8())
        .p(theme::r(3.0))
        .rounded(theme::r_ctl())
        .bg(pal.float)
        .border(theme::hairline(window))
        .border_color(pal.line_strong)
        .flex()
        .children(keys)
        .into_any_element()
}

impl RenderOnce for GhostPane {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let (drag, wheel) = (self.on.clone(), self.on.clone());
        let c = &self.choices;
        let keys = self.pointed.then(|| pane_keys(&self, window, cx));
        let pane = div()
            .id("ghost-pane")
            .relative()
            .size_full()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                drag(&GhostEvent::Drag, w, cx)
            });
        let pane = match c.kind {
            GhostKind::Picture => pane
                .on_scroll_wheel(move |e: &ScrollWheelEvent, w, cx| {
                    let by = f32::from(e.delta.pixel_delta(w.line_height()).y)
                        / f32::from(w.line_height()).max(1.0);
                    wheel(&GhostEvent::Wheel(by), w, cx)
                })
                .children(self.picture.clone().map(|p| {
                    crate::pictures::show(p)
                        .size_full()
                        .object_fit(ObjectFit::Fill)
                        .opacity(c.solid)
                })),
            GhostKind::Script => pane
                .rounded(theme::r_panel())
                .bg(pal.shell.opacity(c.paper))
                .child(
                    div()
                        .id("ghost-script")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .px(theme::s24())
                        .child(
                            div()
                                .py(theme::r(c.line()))
                                .text_size(theme::r(c.text))
                                .line_height(theme::r(c.line()))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(pal.text)
                                .child(self.script.clone()),
                        ),
                )
                .when(self.pointed, |el| {
                    el.child(Scrollbar::vertical(&self.scroll))
                }),
        };
        pane.children(keys)
    }
}
