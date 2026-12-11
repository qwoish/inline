//! Notice line component: at most one per page, with a 6 px accent dot,
//! one sentence, and one accent `Review` / `Done` text action.

use gpui::{
    App, ClickEvent, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
};

use crate::components::{ActionTone, text_action};
use crate::theme::{self, Palette, TextStyled};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct NoticeLine {
    palette: Palette,
    sentence: SharedString,
    action_label: SharedString,
    on_action: Option<ClickHandler>,
}

impl NoticeLine {
    pub fn new(
        palette: Palette,
        sentence: impl Into<SharedString>,
        action_label: impl Into<SharedString>,
    ) -> Self {
        Self {
            palette,
            sentence: sentence.into(),
            action_label: action_label.into(),
            on_action: None,
        }
    }

    pub fn on_action(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_action = Some(Box::new(f));
        self
    }
}

impl RenderOnce for NoticeLine {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        div()
            .mt(theme::s5())
            .flex()
            .items_center()
            .flex_wrap()
            .gap(theme::s2())
            .child(
                div()
                    .w(theme::dot_size())
                    .h(theme::dot_size())
                    .rounded(theme::r_dot())
                    .bg(pal.accent)
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .text_token(theme::UI)
                    .text_color(pal.text_muted)
                    .child(self.sentence),
            )
            .child(text_action(
                "page-notice-action",
                self.action_label,
                ActionTone::Accent,
                pal,
                false,
                self.on_action,
            ))
    }
}
