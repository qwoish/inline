use super::profile_menu::float_panel;
use crate::components::{Button, ButtonKind, empty_state};
use crate::theme::{self, Palette, TextStyled};
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

/// Whether a rule tells agents to do something or not to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stance {
    Do,
    Dont,
}

impl From<inline_core::Level> for Stance {
    fn from(level: inline_core::Level) -> Self {
        match level {
            inline_core::Level::Avoid | inline_core::Level::Never => Stance::Dont,
            inline_core::Level::Prefer | inline_core::Level::Always => Stance::Do,
        }
    }
}

/// What the list shows, from the top.
pub enum InboxLine {
    Row(InboxRow),
    /// Several things for one place, with a button for all of them.
    Group {
        title: String,
        what: String,
        button: (String, crate::components::ClickHandler),
    },
    /// Shows the rest of the group above.
    More(String, crate::components::ClickHandler),
}

pub struct InboxRow {
    pub stance: Option<Stance>,
    pub label: String,
    pub text: String,
    /// What the agent says the user said, under it: only the user can tell whether they did.
    pub said: Option<String>,
    pub buttons: Vec<(String, crate::components::ClickHandler)>,
    pub extra: Option<AnyElement>,
}

pub fn inbox_panel(pal: Palette, lines: Vec<InboxLine>, window: &Window, _: &App) -> AnyElement {
    let mut panel = float_panel(pal, window)
        .id("inbox-panel")
        .w(theme::inbox_width())
        .max_w_full()
        .max_h(theme::inbox_max_height())
        .overflow_y_scroll()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .px(theme::s16())
                .pt(theme::s12())
                .pb(theme::s8())
                .text_token(theme::BODY_STRONG)
                .text_color(pal.text)
                .child("Inbox"),
        );
    if lines.is_empty() {
        panel = panel.child(
            div()
                .px(theme::s16())
                .pb(theme::s16())
                .child(empty_state("Nothing waiting.", pal)),
        );
    }
    let mut main_given = false;
    for (i, line) in lines.into_iter().enumerate() {
        let row = match line {
            InboxLine::Row(row) => row,
            InboxLine::Group {
                title,
                what,
                button,
            } => {
                panel = panel.child(
                    div()
                        .px(theme::s16())
                        .pt(theme::s16())
                        .pb(theme::s8())
                        .border_t(theme::hairline(window))
                        .border_color(pal.line)
                        .flex()
                        .items_center()
                        .gap(theme::s8())
                        .child(
                            div()
                                .text_token(theme::BODY_STRONG)
                                .text_color(pal.text)
                                .child(SharedString::from(title)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .child(SharedString::from(what)),
                        )
                        .child(
                            Button::new(
                                SharedString::from(format!("inbox-all-{i}")),
                                SharedString::from(button.0),
                                pal,
                            )
                            .keyboard()
                            .on_click_opt(Some(button.1)),
                        ),
                );
                continue;
            }
            InboxLine::More(label, action) => {
                panel = panel.child(
                    div().px(theme::s16()).pb(theme::s12()).child(
                        Button::new(
                            SharedString::from(format!("inbox-more-{i}")),
                            SharedString::from(label),
                            pal,
                        )
                        .keyboard()
                        .kind(ButtonKind::Quiet)
                        .on_click_opt(Some(action)),
                    ),
                );
                continue;
            }
        };
        let leads = !std::mem::replace(&mut main_given, true);
        let mut buttons = div().flex().flex_wrap().gap(theme::s8());
        for (j, (label, action)) in row.buttons.into_iter().enumerate() {
            buttons = buttons.child(
                Button::new(
                    SharedString::from(format!("inbox-{i}-{j}")),
                    SharedString::from(label),
                    pal,
                )
                .keyboard()
                .kind(if leads && j == 0 {
                    ButtonKind::Main
                } else if j == 0 {
                    ButtonKind::Default
                } else {
                    ButtonKind::Quiet
                })
                .on_click_opt(Some(action)),
            );
        }
        panel = panel.child(
            div()
                .px(theme::s16())
                .py(theme::s12())
                .border_t(theme::hairline(window))
                .border_color(pal.line)
                .flex()
                .flex_col()
                .min_w_0()
                .gap(theme::s8())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .gap(theme::s8())
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .when_some(row.stance, |el, s| {
                            let (word, colour) = match s {
                                Stance::Do => ("Do", pal.text),
                                Stance::Dont => ("Don\u{2019}t", pal.danger),
                            };
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .text_token(theme::SMALL_STRONG)
                                    .text_color(colour)
                                    .child(word),
                            )
                        })
                        .child(div().min_w_0().child(SharedString::from(row.label))),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_token(theme::BODY)
                        .text_color(pal.text)
                        .child(SharedString::from(row.text)),
                )
                .when_some(row.said, |el, said| {
                    el.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child(SharedString::from(said)),
                    )
                })
                .child(buttons)
                .when_some(row.extra, |el, extra| el.child(extra)),
        );
    }
    panel.into_any_element()
}
