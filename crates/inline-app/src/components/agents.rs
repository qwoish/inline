//! The Knock page's pieces: a raised card for an agent working
//! now, with what it waits for from you and one button for each, and a flat, quieter row for
//! an agent that worked earlier.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::components::{Button, ButtonKind};
use crate::theme::{self, Palette, TextStyled};

type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Two letters for an agent: its name's first word, `ED` for EDITOR-9.
pub fn initials(name: &str) -> String {
    name.split(['-', ' ', '_'])
        .next()
        .unwrap_or(name)
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(2)
        .collect::<String>()
        .to_ascii_uppercase()
}

/// The square with an agent's initials. Filled for one working now, outlined for one that
/// worked earlier.
pub fn face(name: &str, big: bool, past: bool, pal: Palette, window: &Window) -> gpui::Div {
    let size = if big { theme::r(42.0) } else { theme::r(34.0) };
    div()
        .flex_none()
        .size(size)
        .rounded(if big { theme::r(11.0) } else { theme::r(9.0) })
        .flex()
        .items_center()
        .justify_center()
        .text_token(if big {
            theme::BODY_STRONG
        } else {
            theme::SMALL_STRONG
        })
        .map(|el| {
            if past {
                el.border(theme::hairline(window))
                    .border_color(pal.line_strong)
                    .text_color(pal.muted)
            } else {
                el.bg(pal.surface_hi).text_color(pal.ink)
            }
        })
        .child(initials(name))
}

/// Something an agent waits for, and the button that does it.
pub struct Ask {
    pub text: String,
    pub button: String,
    pub on: Click,
}

impl Ask {
    pub fn new(
        text: impl Into<String>,
        button: impl Into<String>,
        on: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            text: text.into(),
            button: button.into(),
            on: Rc::new(on),
        }
    }
}

/// An agent working now.
#[derive(IntoElement)]
pub struct AgentCard {
    id: SharedString,
    pal: Palette,
    name: String,
    /// The tool and the project.
    sub: String,
    doing: String,
    /// "asked 13:52" or "started 13:31".
    when: String,
    asks: Vec<Ask>,
    on_open: Option<Click>,
}

impl AgentCard {
    pub fn new(id: impl Into<SharedString>, pal: Palette, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            pal,
            name: name.into(),
            sub: String::new(),
            doing: String::new(),
            when: String::new(),
            asks: Vec::new(),
            on_open: None,
        }
    }
    pub fn sub(mut self, s: impl Into<String>) -> Self {
        self.sub = s.into();
        self
    }
    pub fn doing(mut self, s: impl Into<String>) -> Self {
        self.doing = s.into();
        self
    }
    pub fn when(mut self, s: impl Into<String>) -> Self {
        self.when = s.into();
        self
    }
    pub fn asks(mut self, asks: Vec<Ask>) -> Self {
        self.asks = asks;
        self
    }
    pub fn on_open(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for AgentCard {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.pal;
        let night = pal.mode == theme::ThemeMode::Night;
        let raised = if night { pal.surface } else { pal.control };
        let waiting = !self.asks.is_empty();
        let state = if waiting {
            div()
                .pl(theme::s8())
                .pr(theme::s8())
                .rounded(theme::r(6.0))
                .bg(pal.text)
                .text_token(theme::SMALL_MEDIUM)
                .text_color(pal.shell)
                .child("Waiting for you")
        } else {
            div()
                .flex()
                .items_center()
                .gap(theme::r(6.0))
                .text_token(theme::SMALL_MEDIUM)
                .text_color(pal.text)
                .child(div().size(theme::r(7.0)).rounded_full().bg(pal.text))
                .child("Working")
        };
        let mut asks = div().flex().flex_col().gap(theme::s8());
        for (i, a) in self.asks.into_iter().enumerate() {
            let on = a.on.clone();
            asks = asks.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(theme::s12())
                    .pl(theme::s12())
                    .pr(theme::s8())
                    .py(theme::s8())
                    .rounded(theme::r(9.0))
                    .bg(pal.well)
                    .border(theme::hairline(window))
                    .border_color(pal.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_token(theme::BODY)
                            .text_color(pal.text)
                            .child(SharedString::from(a.text)),
                    )
                    .child(
                        Button::new(
                            SharedString::from(format!("{}-ask-{i}", self.id)),
                            SharedString::from(a.button),
                            pal,
                        )
                        .kind(ButtonKind::Main)
                        .on_click(move |e, w, cx| {
                            cx.stop_propagation();
                            on(e, w, cx)
                        }),
                    ),
            );
        }
        let open = self.on_open.clone();
        div()
            .id(self.id.clone())
            .w_full()
            .flex()
            .items_start()
            .gap(theme::s12())
            .pl(theme::s16())
            .pr(theme::s16())
            .py(theme::s12())
            .rounded(theme::r(12.0))
            .bg(raised)
            .shadow(pal.shadow_key(window))
            .cursor_pointer()
            .when_some(open, |el, f| el.on_click(move |e, w, cx| f(e, w, cx)))
            .child(face(&self.name, false, false, pal, window))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme::r(2.0))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(theme::s8())
                            .child(
                                div()
                                    .text_token(theme::BODY_STRONG)
                                    .text_color(pal.text)
                                    .child(SharedString::from(self.name.clone())),
                            )
                            .when(!self.sub.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_token(theme::SMALL)
                                        .text_color(pal.muted)
                                        .child(SharedString::from(self.sub.clone())),
                                )
                            }),
                    )
                    .when(!self.doing.is_empty(), |el| {
                        el.child(
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.ink)
                                .child(SharedString::from(self.doing.clone())),
                        )
                    })
                    .when(waiting, |el| el.child(div().pt(theme::s8()).child(asks))),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(theme::r(2.0))
                    .child(state)
                    .when(!self.when.is_empty(), |el| {
                        el.child(
                            div()
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .child(SharedString::from(self.when)),
                        )
                    }),
            )
    }
}

/// An agent that worked earlier: flat and quieter, so it's plain it isn't working.
#[derive(IntoElement)]
pub struct PastAgentRow {
    id: SharedString,
    pal: Palette,
    name: String,
    what: String,
    when: String,
    first: bool,
    on_open: Option<Click>,
}

impl PastAgentRow {
    pub fn new(
        id: impl Into<SharedString>,
        pal: Palette,
        name: impl Into<String>,
        what: impl Into<String>,
        when: impl Into<String>,
        first: bool,
    ) -> Self {
        Self {
            id: id.into(),
            pal,
            name: name.into(),
            what: what.into(),
            when: when.into(),
            first,
            on_open: None,
        }
    }
    pub fn on_open(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for PastAgentRow {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.pal;
        let open = self.on_open.clone();
        div()
            .id(self.id.clone())
            .w_full()
            .flex()
            .items_start()
            .gap(theme::s12())
            .pl(theme::s16())
            .pr(theme::s16())
            .py(theme::s12())
            .when(!self.first, |el| {
                el.border_t(theme::hairline(window)).border_color(pal.line)
            })
            .cursor_pointer()
            .hover(|s| s.bg(pal.surface))
            .when_some(open, |el, f| el.on_click(move |e, w, cx| f(e, w, cx)))
            .child(face(&self.name, false, true, pal, window))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme::r(2.0))
                    .child(
                        div()
                            .text_token(theme::BODY_MEDIUM)
                            .text_color(pal.muted)
                            .child(SharedString::from(self.name)),
                    )
                    .when(!self.what.is_empty(), |el| {
                        el.child(
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.muted.opacity(0.8))
                                .truncate()
                                .child(SharedString::from(self.what)),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(SharedString::from(self.when)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_come_from_the_first_word() {
        assert_eq!(initials("EDITOR-9"), "ED");
        assert_eq!(initials("claude-code"), "CL");
        assert_eq!(initials("x"), "X");
    }
}
