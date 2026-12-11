//! In-place editor: turns an item or the "when" line into an input in place,
//! same font and size (`read`), hairline `border-strong` frame, `Save` (`accent`) and `Cancel`
//! (`text-muted`) text actions, plus inline secret/validation error in `danger`.

use gpui::{
    App, ClickEvent, Entity, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    div, prelude::FluentBuilder,
};
use gpui_component::input::{Input, InputState};

use crate::components::{ActionTone, ClickHandler, text_action};
use crate::theme::{self, Palette, TextStyled};

#[derive(IntoElement)]
pub struct InlineEditor {
    id_prefix: SharedString,
    palette: Palette,
    input: Entity<InputState>,
    error: Option<String>,
    on_save: Option<ClickHandler>,
    on_cancel: Option<ClickHandler>,
}

impl InlineEditor {
    pub fn new(
        id_prefix: impl Into<SharedString>,
        palette: Palette,
        input: Entity<InputState>,
    ) -> Self {
        Self {
            id_prefix: id_prefix.into(),
            palette,
            input,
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
        let line = theme::hairline(window);
        let id_prefix = self.id_prefix;

        div()
            .my(theme::s1())
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .px(theme::s2())
                    .py(theme::s1())
                    .bg(pal.raised)
                    .border(line)
                    .border_color(if self.error.is_some() {
                        pal.danger
                    } else {
                        pal.border_strong
                    })
                    .rounded(theme::r_ctl())
                    .text_token(theme::READ)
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
                        .mt(theme::s1())
                        .text_token(theme::UI)
                        .text_color(pal.danger)
                        .child(SharedString::from(msg)),
                )
            })
            .child(
                div()
                    .mt(theme::s2())
                    .pb(theme::s2())
                    .flex()
                    .items_center()
                    .gap(theme::s4())
                    .child(text_action(
                        SharedString::from(format!("{id_prefix}-save")),
                        "Save",
                        ActionTone::Accent,
                        pal,
                        false,
                        self.on_save,
                    ))
                    .child(text_action(
                        SharedString::from(format!("{id_prefix}-cancel")),
                        "Cancel",
                        ActionTone::Muted,
                        pal,
                        false,
                        self.on_cancel,
                    ))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_token(theme::META)
                            .text_color(pal.text_faint)
                            .child("Ctrl+Enter to save · Esc"),
                    ),
            )
    }
}
