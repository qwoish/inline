//! Ctrl+F: a field over the page's top corner, how many it found, and the way through them.

use std::rc::Rc;

use gpui::{
    App, Entity, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};
use gpui_component::input::InputState;

use crate::assets;
use crate::components::{float_panel, icon_button, plain_input};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindAction {
    Next,
    Before,
    Close,
}

pub type FindHandler = Rc<dyn Fn(&FindAction, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct FindBar {
    pub palette: Palette,
    pub input: Entity<InputState>,
    /// `3 of 12`, `None`, or nothing while nothing's typed.
    pub count: SharedString,
    /// It goes from one to the next; otherwise the page shows only what was found.
    pub steps: bool,
    pub on: FindHandler,
}

impl RenderOnce for FindBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let on = self.on;
        let key = |id: &'static str, icon, does: FindAction, window: &mut Window, cx: &mut App| {
            let on = on.clone();
            icon_button(id, icon, pal, window, cx).on_click(move |_, w, cx| on(&does, w, cx))
        };
        let steps = self.steps.then(|| {
            [
                key(
                    "find-before",
                    assets::CHEVRON_LEFT,
                    FindAction::Before,
                    window,
                    cx,
                ),
                key(
                    "find-next",
                    assets::CHEVRON_RIGHT,
                    FindAction::Next,
                    window,
                    cx,
                ),
            ]
        });
        let close = key("find-close", assets::CLOSE, FindAction::Close, window, cx);
        div()
            .absolute()
            .top(theme::r(16.0))
            .right(theme::r(20.0))
            .child(
                float_panel(pal, window)
                    .id("find-bar")
                    .block_mouse_except_scroll()
                    .p(theme::r(6.0))
                    .pl(theme::s12())
                    .flex()
                    .items_center()
                    .gap(theme::s8())
                    .child(
                        svg()
                            .path(assets::SEARCH)
                            .size(theme::icon_small())
                            .flex_shrink_0()
                            .text_color(pal.muted),
                    )
                    .child(
                        div()
                            .w(theme::r(230.0))
                            .child(plain_input(&self.input, theme::SMALL)),
                    )
                    .child(
                        div()
                            .min_w(theme::r(58.0))
                            .flex()
                            .justify_end()
                            .whitespace_nowrap()
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child(self.count),
                    )
                    .when_some(steps, |el, s| el.children(s))
                    .child(close),
            )
    }
}

/// Every word typed is somewhere in what's searched, whatever the case.
pub fn matches(typed: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    typed
        .to_lowercase()
        .split_whitespace()
        .all(|w| text.contains(w))
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn every_word_counts_and_the_case_does_not() {
        assert!(matches("night CITY", "A city at Night"));
        assert!(!matches("night sea", "A city at Night"));
        assert!(matches("", "anything"));
    }
}
