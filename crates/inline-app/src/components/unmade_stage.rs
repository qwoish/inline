//! Unmade with AI's page: the picture big in a sunken stage you drop more
//! onto, and under it what the label said and what to do with the clean copy.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, ExternalPaths, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, StyledImage,
    Window, div, prelude::FluentBuilder,
};

use crate::components::{Button, ButtonKind, tooltip_view};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnmadeEvent {
    Choose,
    /// Puts the picture on the clipboard.
    Copy,
    CopyAll,
    ShowInFolder,
    /// Everything the labels held, shown or put away.
    Details,
    /// Another of the pictures dropped in.
    Pick(usize),
}

pub type UnmadeHandler = Rc<dyn Fn(&UnmadeEvent, &mut Window, &mut App)>;

/// A picture to show: a file Inline can draw, and its size.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub path: PathBuf,
    pub size: (u32, u32),
}

/// One picture dropped in: its name, and how to draw it if that's possible here.
#[derive(Debug, Clone, PartialEq)]
pub struct InStrip {
    pub name: String,
    pub shown: Option<Shown>,
}

/// What there is to say about the picture on the stage.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UnmadeWords {
    pub title: String,
    pub says: String,
    /// Something went wrong with it.
    pub wrong: bool,
    /// Each label's name with what it held.
    pub labels: Vec<(String, String)>,
    pub details: bool,
    pub can_copy: bool,
    pub can_show: bool,
}

#[derive(IntoElement)]
pub struct UnmadeStage {
    palette: Palette,
    /// The pictures dropped in, small, with the one on the stage.
    strip: Vec<InStrip>,
    current: usize,
    words: Option<UnmadeWords>,
    /// Being cleaned now.
    working: bool,
    on: Option<UnmadeHandler>,
}

impl UnmadeStage {
    pub fn new(palette: Palette) -> Self {
        Self {
            palette,
            strip: Vec::new(),
            current: 0,
            words: None,
            working: false,
            on: None,
        }
    }
    pub fn pictures(mut self, strip: Vec<InStrip>, current: usize) -> Self {
        self.strip = strip;
        self.current = current;
        self
    }
    pub fn words(mut self, words: Option<UnmadeWords>) -> Self {
        self.words = words;
        self
    }
    pub fn working(mut self, working: bool) -> Self {
        self.working = working;
        self
    }
    pub fn on_event(mut self, f: UnmadeHandler) -> Self {
        self.on = Some(f);
        self
    }
}

/// Room for the line over the page, the words under the stage and the window's edges.
const AROUND: f32 = 262.0;
/// Between the stage's edge and the picture.
const MARGIN: f32 = 32.0;

/// The picture's size on a stage this big: as large as fits, never larger than it is.
pub fn fits(picture: (u32, u32), room: (f32, f32)) -> (f32, f32) {
    let (w, h) = (picture.0.max(1) as f32, picture.1.max(1) as f32);
    let by = (room.0 / w).min(room.1 / h).min(1.0);
    (w * by, h * by)
}

impl RenderOnce for UnmadeStage {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let on = self.on;
        let does = |e: UnmadeEvent| {
            let on = on.clone();
            move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| {
                if let Some(on) = &on {
                    on(&e, w, cx);
                }
            }
        };
        let many = self.strip.len() > 1;
        let across = theme::layout_width(window) - 2.0 * theme::PAGE_EDGE_PX;
        let high = (theme::window_height(window) - AROUND - if many { 80.0 } else { 0.0 }
            // The buttons stand under the words there.
            - if across < 860.0 { 44.0 } else { 0.0 })
        .clamp(240.0, 860.0);
        let current = self.strip.get(self.current).cloned();
        let can_copy = self.words.as_ref().is_some_and(|w| w.can_copy);

        let inside: AnyElement = match current {
            Some(InStrip { shown: None, name }) => div()
                .flex()
                .flex_col()
                .items_center()
                .gap(theme::s8())
                .child(
                    div()
                        .text_token(theme::TITLE)
                        .text_color(pal.text)
                        .child(SharedString::from(name)),
                )
                .when(can_copy, |el| {
                    el.child(
                        div()
                            .text_token(theme::BODY)
                            .text_color(pal.muted)
                            .child("It's done. Windows can't show this kind of picture here."),
                    )
                })
                .into_any_element(),
            Some(InStrip { shown: Some(p), .. }) => {
                let (w, h) = fits(p.size, (across - 2.0 * MARGIN, high - 2.0 * MARGIN));
                let picture = crate::pictures::show(p.path.clone());
                crate::pictures::moving(picture, "unmade-picture", &p.path)
                    .w(theme::r(w))
                    .h(theme::r(h))
                    .rounded(theme::r_ctl())
                    .object_fit(ObjectFit::Cover)
                    .when(can_copy, |el| {
                        el.cursor_pointer()
                            .tooltip(move |_, cx| tooltip_view("Click to copy", None, pal, cx))
                            .on_click(does(UnmadeEvent::Copy))
                    })
                    .into_any_element()
            }
            None => div()
                .flex()
                .flex_col()
                .items_center()
                .gap(theme::s16())
                .child(div().text_token(theme::DISPLAY).text_color(pal.text).child(
                    if self.working {
                        "Taking the label out"
                    } else {
                        "Drop pictures here"
                    },
                ))
                .when(!self.working, |el| {
                    el.child(
                        Button::new("unmade-choose", "Choose\u{2026}", pal)
                            .keyboard()
                            .on_click(does(UnmadeEvent::Choose)),
                    )
                })
                .into_any_element(),
        };
        let stage = div()
            .id("unmade-stage")
            .w_full()
            .h(theme::r(high))
            .rounded(theme::r(16.0))
            .bg(pal.well)
            .border(theme::hairline(window))
            .border_color(pal.line)
            .flex()
            .items_center()
            .justify_center()
            .drag_over::<ExternalPaths>(move |el, _, _, _| el.border_color(pal.text))
            .child(inside);

        let mut page = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s16())
            .child(stage);

        if many {
            page = page.child(div().w_full().flex().flex_wrap().gap(theme::s8()).children(
                self.strip.into_iter().enumerate().map(|(i, p)| {
                    let current = i == self.current;
                    div()
                        .id(ElementId::NamedInteger("unmade-pick".into(), i as u64))
                        .w(theme::r(76.0))
                        .h(theme::r(54.0))
                        .rounded(theme::r_ctl())
                        .overflow_hidden()
                        .bg(pal.well)
                        .border(theme::r(2.0))
                        .border_color(if current {
                            pal.text
                        } else {
                            pal.text.opacity(0.0)
                        })
                        .cursor_pointer()
                        .on_click(does(UnmadeEvent::Pick(i)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(match p.shown {
                            Some(p) => crate::pictures::show(p.path)
                                .size_full()
                                .rounded(theme::r(6.0))
                                .object_fit(ObjectFit::Cover)
                                .into_any_element(),
                            None => div()
                                .text_token(theme::SMALL_MEDIUM)
                                .text_color(pal.muted)
                                .child(SharedString::from(
                                    p.name
                                        .rsplit_once('.')
                                        .map_or(String::new(), |(_, e)| e.to_uppercase()),
                                ))
                                .into_any_element(),
                        })
                }),
            ));
        }

        let Some(words) = self.words else {
            return page;
        };
        page = page.child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(theme::s12())
                .child(
                    div()
                        .flex_1()
                        .min_w(theme::r(280.0))
                        .flex()
                        .flex_col()
                        .gap(theme::s4())
                        .child(
                            div()
                                .text_token(theme::LEAD_STRONG)
                                .text_color(if words.wrong { pal.danger } else { pal.text })
                                .child(SharedString::from(words.title)),
                        )
                        .child(
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.muted)
                                .child(SharedString::from(words.says)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(theme::s8())
                        .when(!words.labels.is_empty(), |el| {
                            el.child(
                                Button::new(
                                    "unmade-details",
                                    if words.details {
                                        "Hide what was in it"
                                    } else {
                                        "See all that was in it"
                                    },
                                    pal,
                                )
                                .kind(ButtonKind::Quiet)
                                .on_click(does(UnmadeEvent::Details)),
                            )
                        })
                        .child(
                            Button::new("unmade-more", "Choose another\u{2026}", pal)
                                .kind(ButtonKind::Quiet)
                                .on_click(does(UnmadeEvent::Choose)),
                        )
                        .when(words.can_show, |el| {
                            el.child(
                                Button::new("unmade-show", "Show in folder", pal)
                                    .on_click(does(UnmadeEvent::ShowInFolder)),
                            )
                        })
                        .when(many, |el| {
                            el.child(
                                Button::new("unmade-copy-all", "Copy all", pal)
                                    .on_click(does(UnmadeEvent::CopyAll)),
                            )
                        })
                        .when(words.can_copy, |el| {
                            el.child(
                                Button::new("unmade-copy", "Copy picture", pal)
                                    .kind(ButtonKind::Main)
                                    .on_click(does(UnmadeEvent::Copy)),
                            )
                        }),
                ),
        );
        if words.details {
            page = page.child(
                div()
                    .w_full()
                    .max_w(theme::r(860.0))
                    .flex()
                    .flex_col()
                    .gap(theme::s16())
                    .children(words.labels.into_iter().map(|(kind, held)| {
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme::s4())
                            .child(
                                div()
                                    .text_token(theme::BODY_MEDIUM)
                                    .text_color(pal.text)
                                    .child(SharedString::from(kind)),
                            )
                            .children(held.lines().map(|l| {
                                div()
                                    .text_token(theme::SMALL)
                                    .text_color(pal.muted)
                                    .child(SharedString::from(l.to_string()))
                            }))
                    }))
                    .child(div().text_token(theme::SMALL).text_color(pal.muted).child(
                        "Some generators also hide a mark in the picture itself, like Google's SynthID. That can't be taken out this way.",
                    )),
            );
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_whole_and_never_grows() {
        assert_eq!(fits((4000, 2000), (1000.0, 800.0)), (1000.0, 500.0));
        assert_eq!(fits((1000, 4000), (1000.0, 800.0)), (200.0, 800.0));
        assert_eq!(fits((64, 32), (1000.0, 800.0)), (64.0, 32.0));
    }
}
