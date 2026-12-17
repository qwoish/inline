//! Voice memos' live slot and memo rows: "● Recording 0:12 · Stop" right of the tabs while
//! a memo records, and a played-in-place row for each memo in a note.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
    prelude::FluentBuilder,
};

use crate::components::{Button, ButtonKind};
use crate::theme::{self, Palette, TextStyled};

type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct RecordingPill {
    palette: Palette,
    time: String,
    on_stop: Option<Click>,
}

impl RecordingPill {
    pub fn new(palette: Palette, time: String) -> Self {
        Self {
            palette,
            time,
            on_stop: None,
        }
    }
    pub fn on_stop(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_stop = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for RecordingPill {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let f = self.on_stop;
        div()
            .flex()
            .items_center()
            .gap(theme::s8())
            .text_token(theme::SMALL_MEDIUM)
            .text_color(pal.text)
            .child(div().size(theme::r(8.0)).rounded_full().bg(pal.danger))
            .child(SharedString::from(format!("Recording {}", self.time)))
            .child(
                Button::new("voice-stop", "Stop", pal)
                    .kind(ButtonKind::Quiet)
                    .when_some(f, |b, f| b.on_click(move |e, w, cx| f(e, w, cx))),
            )
    }
}
