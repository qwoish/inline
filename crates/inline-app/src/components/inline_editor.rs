//! Editing in place: the text becomes an input of the same size, with
//! `Save` (main) and `Cancel` (quiet), and an error line in `danger` if the save is refused.

use gpui::{
    App, ClickEvent, Entity, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    div, prelude::FluentBuilder,
};
use gpui_component::input::InputState;

use crate::components::{Button, ButtonKind, ClickHandler};
use crate::theme::{self, Palette, TextStyleToken, TextStyled};

#[derive(IntoElement)]
pub struct InlineEditor {
    id: SharedString,
    palette: Palette,
    input: Entity<InputState>,
    style: TextStyleToken,
    multi_line: bool,
    hint: SharedString,
    error: Option<String>,
    on_save: Option<ClickHandler>,
    on_review: Option<ClickHandler>,
    disk_text: Option<String>,
    conflicted: bool,
    on_cancel: Option<ClickHandler>,
}

impl InlineEditor {
    pub fn new(id: impl Into<SharedString>, palette: Palette, input: Entity<InputState>) -> Self {
        Self {
            id: id.into(),
            palette,
            input,
            style: theme::BODY,
            multi_line: false,
            hint: "Ctrl+Enter to save · Esc".into(),
            error: None,
            on_save: None,
            on_review: None,
            disk_text: None,
            conflicted: false,
            on_cancel: None,
        }
    }

    /// The type style of the text being edited (a title edits at `display`).
    pub fn style(mut self, style: TextStyleToken) -> Self {
        self.style = style;
        self
    }

    /// Text that runs over several lines (a note's part), so the box grows with it.
    pub fn multi_line(mut self, multi_line: bool) -> Self {
        self.multi_line = multi_line;
        self
    }

    /// The keys line after the buttons.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = hint.into();
        self
    }

    pub fn error(mut self, error: Option<String>) -> Self {
        self.error = error.filter(|s| !s.trim().is_empty());
        self
    }

    pub fn detached(mut self) -> Self {
        self.conflicted = true;
        self.hint = "Select the text you want to edit to use this draft.".into();
        self
    }

    pub fn conflict(mut self, current: String) -> Self {
        self.conflicted = true;
        self.hint = "Review the current text before retrying.".into();
        self.disk_text = Some(current);
        self
    }

    pub fn on_review(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_review = Some(Box::new(f));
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
        let hint = if self.conflicted && self.disk_text.is_some() {
            "Review the current text before retrying.".into()
        } else {
            self.hint
        };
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
                    .when(!self.multi_line, |el| {
                        el.child(crate::components::plain_input(&self.input, self.style))
                    })
                    .when(self.multi_line, |el| {
                        el.child(
                            gpui_component::input::Input::new(&self.input)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .p_0()
                                .text_token(self.style),
                        )
                    }),
            )
            .when_some(self.error, |el, msg| {
                el.child(
                    div()
                        .text_token(theme::SMALL)
                        .text_color(pal.danger)
                        .child(SharedString::from(msg)),
                )
            })
            .when_some(self.disk_text, |el, current| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(theme::s4())
                        .child(
                            div()
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .child("Current on disk"),
                        )
                        .child(div().text_token(theme::BODY).text_color(pal.text).child(
                            SharedString::from(if current.is_empty() {
                                "(empty)".into()
                            } else {
                                current
                            }),
                        )),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(theme::s8())
                    .when(!self.conflicted, |el| {
                        el.child(
                            Button::new(SharedString::from(format!("{id}-save")), "Save", pal)
                                .kind(ButtonKind::Main)
                                .on_click_opt(self.on_save),
                        )
                    })
                    .when_some(self.on_review, |el, review| {
                        el.child(
                            Button::new(
                                SharedString::from(format!("{id}-review")),
                                "Use current as base",
                                pal,
                            )
                            .kind(ButtonKind::Main)
                            .on_click_opt(Some(review)),
                        )
                    })
                    .child(
                        Button::new(
                            SharedString::from(format!("{id}-cancel")),
                            if self.conflicted {
                                "Discard draft"
                            } else {
                                "Cancel"
                            },
                            pal,
                        )
                        .kind(ButtonKind::Quiet)
                        .on_click_opt(self.on_cancel),
                    )
                    .child(
                        div()
                            .ml(theme::s8())
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child(hint),
                    ),
            )
    }
}
