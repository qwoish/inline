//! Editing in place: the text becomes an input of the same size, with
//! `Save` (main) and `Cancel` (quiet), and an error line in `danger` if the save is refused.

use gpui::{
    App, ClickEvent, Entity, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    div, prelude::FluentBuilder,
};
use gpui_component::input::{Input, InputState};

use crate::components::{Button, ButtonKind, ClickHandler};
use crate::theme::{self, Palette, TextStyleToken, TextStyled};

#[derive(IntoElement)]
pub struct InlineEditor {
    id: SharedString,
    palette: Palette,
    input: Entity<InputState>,
    style: TextStyleToken,
    error: Option<String>,
    on_save: Option<ClickHandler>,
    on_cancel: Option<ClickHandler>,
}

impl InlineEditor {
    pub fn new(id: impl Into<SharedString>, palette: Palette, input: Entity<InputState>) -> Self {
        Self {
            id: id.into(),
            palette,
            input,
            style: theme::BODY,
            error: None,
            on_save: None,
            on_cancel: None,
        }
    }

    pub fn error(mut self, error: Option<String>) -> Self {
        self.error = error.filter(|s| !s.trim().is_empty());
        self
    }

    pub fn on_save(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_save = Some(Box::new(f));
        self
    }

    pub fn on_cancel(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Box::new(f));
        self
    }
}

impl RenderOnce for InlineEditor {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let id = self.id;
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s8())
            .child(
                div()
                    .w_full()
                    .px(theme::ctl_pad_x())
                    .py(theme::input_pad_y())
                    .rounded(theme::r_ctl())
                    .bg(pal.surface)
                    .border(theme::hairline(window))
                    .border_color(if self.error.is_some() {
                        pal.danger
                    } else {
                        pal.line_strong
                    })
                    .text_token(self.style)
                    .text_color(pal.text)
                    .child(
                        Input::new(&self.input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .p_0(),
                    ),
            )
            .when_some(self.error, |el, msg| {
                el.child(
                    div()
                        .text_token(theme::SMALL)
                        .text_color(pal.danger)
                        .child(SharedString::from(msg)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme::s8())
                    .child(
                        Button::new(SharedString::from(format!("{id}-save")), "Save", pal)
                            .kind(ButtonKind::Main)
                            .on_click_opt(self.on_save),
                    )
                    .child(
                        Button::new(SharedString::from(format!("{id}-cancel")), "Cancel", pal)
                            .kind(ButtonKind::Quiet)
                            .on_click_opt(self.on_cancel),
                    )
                    .child(
                        div()
                            .ml(theme::s8())
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child("Ctrl+Enter to save · Esc"),
                    ),
            )
    }
}
