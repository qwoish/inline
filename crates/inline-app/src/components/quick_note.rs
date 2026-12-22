//! The Quick note's box: its name to drag it by, what you're writing, and Copy all
//!.

use std::rc::Rc;

use gpui::{
    App, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use gpui_component::input::InputState;

use crate::assets;
use crate::components::{
    Button, ButtonKind, ClickHandler, icon_button, plain_input, sunk, tooltip_view,
};
use crate::theme::{self, Palette, TextStyled};

/// Design px. The box is its window, with nothing round it.
pub const NOTE_W_PX: f32 = 392.0;
pub const NOTE_H_PX: f32 = 280.0;

type PressHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct QuickNotePanel {
    palette: Palette,
    input: Entity<InputState>,
    /// What stands at the foot: that it's saved, or why it isn't.
    said: Option<(SharedString, bool)>,
    copied: bool,
    empty: bool,
    edge: bool,
    on_drag: Option<PressHandler>,
    on_close: Option<ClickHandler>,
    on_copy: Option<ClickHandler>,
    on_new: Option<ClickHandler>,
}

impl QuickNotePanel {
    pub fn new(palette: Palette, input: Entity<InputState>) -> Self {
        Self {
            palette,
            input,
            said: None,
            copied: false,
            empty: true,
            edge: false,
            on_drag: None,
            on_close: None,
            on_copy: None,
            on_new: None,
        }
    }

    /// Draws the box's own edge, where Windows doesn't.
    pub fn edge(mut self, edge: bool) -> Self {
        self.edge = edge;
        self
    }

    /// What the foot says, and whether it's a problem.
    pub fn said(mut self, said: Option<(String, bool)>) -> Self {
        self.said = said.map(|(s, bad)| (s.into(), bad));
        self
    }

    /// Nothing written yet, so there's nothing to copy or put away.
    pub fn empty(mut self, empty: bool) -> Self {
        self.empty = empty;
        self
    }

    pub fn copied(mut self, copied: bool) -> Self {
        self.copied = copied;
        self
    }

    /// The mouse pressed on its name, to move the box.
    pub fn on_drag(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_drag = Some(Rc::new(f));
        self
    }

    pub fn on_close(mut self, f: ClickHandler) -> Self {
        self.on_close = Some(f);
        self
    }

    pub fn on_copy(mut self, f: ClickHandler) -> Self {
        self.on_copy = Some(f);
        self
    }

    pub fn on_new(mut self, f: ClickHandler) -> Self {
        self.on_new = Some(f);
        self
    }
}

impl RenderOnce for QuickNotePanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let (said, wrong) = match self.said {
            Some((s, true)) => (None, Some(s)),
            other => (other.map(|(s, _)| s), None),
        };
        let close = icon_button("quick-close", assets::CLOSE, pal, window, cx)
            .tooltip(move |_, cx| tooltip_view("Put away", Some("Esc"), pal, cx))
            .when_some(self.on_close, |el, f| {
                el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |ev, window, cx| f(ev, window, cx))
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .bg(pal.bar)
            .when(self.edge, |el| el.border(line).border_color(pal.bar_edge()))
            .child(
                div()
                    .id("quick-name")
                    .flex_shrink_0()
                    .h(theme::r(42.0))
                    .pl(theme::s16())
                    .pr(theme::s8())
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_token(theme::SMALL_MEDIUM)
                    .text_color(pal.text)
                    .when_some(self.on_drag, |el, f| {
                        el.on_mouse_down(MouseButton::Left, move |_, window, cx| f(window, cx))
                    })
                    .child("Quick note")
                    .child(close),
            )
            .child(
                sunk(div().id("quick-words"), pal, window)
                    .flex_1()
                    .min_h_0()
                    .mx(theme::s8())
                    .py(theme::s8())
                    .pl(theme::s8())
                    .pr(theme::s4())
                    .cursor_text()
                    .child(
                        plain_input(&self.input, theme::BODY)
                            .h_full()
                            .text_color(pal.text),
                    ),
            )
            .children(wrong.map(|why| {
                div()
                    .flex_shrink_0()
                    .px(theme::s16())
                    .pt(theme::s8())
                    .text_token(theme::SMALL)
                    .text_color(pal.danger)
                    .child(why)
            }))
            .child(
                div()
                    .flex_shrink_0()
                    .p(theme::s8())
                    .pl(theme::s16())
                    .flex()
                    .items_center()
                    .gap(theme::s8())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .children(said),
                    )
                    .when(!self.empty, |el| {
                        el.child(
                            Button::new("quick-new", "Start a new one", pal)
                                .kind(ButtonKind::Quiet)
                                .on_click_opt(self.on_new),
                        )
                        .child(
                            Button::new(
                                "quick-copy",
                                if self.copied { "Copied" } else { "Copy all" },
                                pal,
                            )
                            .on_click_opt(self.on_copy),
                        )
                    }),
            )
            // Last, so it lies over what's drawn: the light along the top edge.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(line)
                    .bg(pal.top_light()),
            )
    }
}
