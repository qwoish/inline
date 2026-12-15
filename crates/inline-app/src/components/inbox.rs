use super::profile_menu::float_panel;
use crate::components::{Button, ButtonKind, empty_state};
use crate::theme::{self, Palette, TextStyled};
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

pub struct InboxRow {
    pub label: String,
    pub text: String,
    pub buttons: Vec<(String, crate::components::ClickHandler)>,
    pub extra: Option<AnyElement>,
}

pub fn inbox_panel(pal: Palette, rows: Vec<InboxRow>, window: &Window, _: &App) -> AnyElement {
    let mut panel = float_panel(pal, window)
        .id("inbox-panel")
        .w(theme::gallery_panel_width())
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
    if rows.is_empty() {
        panel = panel.child(
            div()
                .px(theme::s16())
                .pb(theme::s16())
                .child(empty_state("Nothing waiting.", pal)),
        );
    }
    for (i, row) in rows.into_iter().enumerate() {
        let mut buttons = div().flex().flex_wrap().gap(theme::s8());
        for (j, (label, action)) in row.buttons.into_iter().enumerate() {
            buttons = buttons.child(
                Button::new(
                    SharedString::from(format!("inbox-{i}-{j}")),
                    SharedString::from(label),
                    pal,
                )
                .keyboard()
                .kind(if i == 0 && j == 0 {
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
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child(SharedString::from(row.label)),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_token(theme::BODY)
                        .text_color(pal.text)
                        .child(SharedString::from(row.text)),
                )
                .child(buttons)
                .when_some(row.extra, |el, extra| el.child(extra)),
        );
    }
    panel.into_any_element()
}
