//! Opened item inline details:
//! details line (`meta`), optional `You said`, optional `why` / body, optional screenshot
//! (up to 360 × 168), and 500-weight text actions with 16 px gaps.

use std::path::PathBuf;

use gpui::{
    App, HighlightStyle, InteractiveElement, IntoElement, ObjectFit, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, StyledText, Window, div, img,
    prelude::FluentBuilder,
};

use crate::components::{ActionTone, text_action, tooltip_view};
use crate::theme::{self, Palette, TextStyled};

/// Which action bar to show in an opened item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewActions {
    /// Standard opened item: Edit, Move to…, Remove.
    Standard,
    /// Reviewing a live agent-added item: Keep (`accent`), Undo (`text-muted`).
    ReviewNew,
    /// Reviewing a proposed item: Keep (`accent`), Discard (`text-muted`).
    ReviewProposed,
}

#[derive(IntoElement)]
pub struct OpenedItem {
    id_prefix: SharedString,
    palette: Palette,
    details_line: SharedString,
    exact_time: Option<SharedString>,
    user_said: Option<String>,
    why: Option<String>,
    screenshot: Option<PathBuf>,
    actions: ReviewActions,
}

impl OpenedItem {
    pub fn new(
        id_prefix: impl Into<SharedString>,
        palette: Palette,
        details_line: impl Into<SharedString>,
    ) -> Self {
        Self {
            id_prefix: id_prefix.into(),
            palette,
            details_line: details_line.into(),
            exact_time: None,
            user_said: None,
            why: None,
            screenshot: None,
            actions: ReviewActions::Standard,
        }
    }

    pub fn exact_time(mut self, time: Option<String>) -> Self {
        self.exact_time = time
            .filter(|s| !s.trim().is_empty())
            .map(SharedString::from);
        self
    }

    pub fn user_said(mut self, said: Option<String>) -> Self {
        self.user_said = said.filter(|s| !s.trim().is_empty());
        self
    }

    pub fn why(mut self, why: Option<String>) -> Self {
        self.why = why.filter(|s| !s.trim().is_empty());
        self
    }

    pub fn screenshot(mut self, path: Option<PathBuf>) -> Self {
        self.screenshot = path;
        self
    }

    pub fn actions(mut self, actions: ReviewActions) -> Self {
        self.actions = actions;
        self
    }
}

impl RenderOnce for OpenedItem {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let id_prefix = self.id_prefix;

        let actions_row = match self.actions {
            ReviewActions::Standard => div()
                .mt(theme::s3())
                .flex()
                .items_center()
                .gap(theme::s4())
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-edit")),
                    "Edit",
                    ActionTone::Muted,
                    pal,
                    false,
                    None,
                ))
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-move")),
                    "Move to…",
                    ActionTone::Muted,
                    pal,
                    false,
                    None,
                ))
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-remove")),
                    "Remove",
                    ActionTone::Danger,
                    pal,
                    false,
                    None,
                )),

            ReviewActions::ReviewNew => div()
                .mt(theme::s3())
                .flex()
                .items_center()
                .gap(theme::s4())
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-keep")),
                    "Keep",
                    ActionTone::Accent,
                    pal,
                    false,
                    None,
                ))
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-undo")),
                    "Undo",
                    ActionTone::Muted,
                    pal,
                    false,
                    None,
                )),

            ReviewActions::ReviewProposed => div()
                .mt(theme::s3())
                .flex()
                .items_center()
                .gap(theme::s4())
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-keep")),
                    "Keep",
                    ActionTone::Accent,
                    pal,
                    false,
                    None,
                ))
                .child(text_action(
                    SharedString::from(format!("{id_prefix}-discard")),
                    "Discard",
                    ActionTone::Muted,
                    pal,
                    false,
                    None,
                )),
        };

        let exact_time = self.exact_time;
        let details_el = div()
            .id(SharedString::from(format!("{id_prefix}-meta")))
            .text_token(theme::META)
            .text_color(pal.text_faint)
            .when_some(exact_time, |el, ts| {
                el.tooltip(move |_window, cx| tooltip_view(ts.clone(), None, pal, cx))
            })
            .child(self.details_line);

        div()
            .pt(theme::s1())
            .pb(theme::s4())
            .flex()
            .flex_col()
            .child(details_el)
            .when_some(self.user_said, |el, said| {
                let prefix = "You said ";
                let full = format!("{prefix}“{said}”");
                let faint = HighlightStyle {
                    color: Some(pal.text_faint),
                    ..Default::default()
                };
                el.child(
                    div()
                        .mt(theme::s2())
                        .text_token(theme::READ)
                        .text_color(pal.text)
                        .child(
                            StyledText::new(full).with_highlights(vec![(0..prefix.len(), faint)]),
                        ),
                )
            })
            .when_some(self.why, |el, why| {
                el.child(
                    div()
                        .mt(theme::s1())
                        .text_token(theme::READ)
                        .text_color(pal.text_muted)
                        .child(why),
                )
            })
            .when_some(self.screenshot, |el, shot_path| {
                el.child(
                    div().mt(theme::s3()).flex().child(
                        div()
                            .max_w(theme::screenshot_max_width())
                            .max_h(theme::screenshot_max_height())
                            .border(line)
                            .border_color(pal.border_strong)
                            .rounded(theme::r_ctl())
                            .overflow_hidden()
                            .child(
                                img(shot_path)
                                    .max_w(theme::screenshot_max_width())
                                    .max_h(theme::screenshot_max_height())
                                    .object_fit(ObjectFit::Contain),
                            ),
                    ),
                )
            })
            .child(actions_row)
    }
}
