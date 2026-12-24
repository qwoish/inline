//! The page a project is made and changed on: a few parts on one sheet, each
//! with its name and what it's for at the left and its fields at the right, a thin line
//! between them. On a narrow page the fields go under the name.

use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
    prelude::FluentBuilder, svg,
};

use crate::components::{Button, guide_width};
use crate::theme::{self, Palette, TextStyled};

/// Design px. The names' column, and how wide the page must be to have it.
const NAMES_PX: f32 = 270.0;
const SIDE_BY_SIDE_FROM_PX: f32 = 760.0;

pub struct FormPart {
    pub name: &'static str,
    pub says: &'static str,
    pub fields: Vec<AnyElement>,
}

#[derive(IntoElement)]
pub struct ProjectForm {
    pal: Palette,
    parts: Vec<FormPart>,
    error: Option<SharedString>,
    /// What takes it away, kept apart from the rest at the left.
    away: Option<AnyElement>,
    /// Cancel and Save.
    done: Vec<AnyElement>,
}

impl ProjectForm {
    pub fn new(pal: Palette, parts: Vec<FormPart>) -> Self {
        Self {
            pal,
            parts,
            error: None,
            away: None,
            done: Vec::new(),
        }
    }

    pub fn error(mut self, error: Option<String>) -> Self {
        self.error = error.map(Into::into);
        self
    }

    pub fn away(mut self, away: Option<AnyElement>) -> Self {
        self.away = away;
        self
    }

    pub fn done(mut self, done: Vec<AnyElement>) -> Self {
        self.done = done;
        self
    }
}

impl RenderOnce for ProjectForm {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.pal;
        let hair = theme::hairline(window);
        let wide = guide_width(window) >= SIDE_BY_SIDE_FROM_PX;
        let row = || {
            div()
                .w_full()
                .px(theme::s24())
                .py(theme::s24())
                .flex()
                .when(!wide, |el| el.flex_col().gap(theme::s16()))
                .when(wide, |el| el.gap(theme::s32()))
        };
        div()
            .w_full()
            .rounded(theme::r_card())
            .bg(pal.surface)
            .border(hair)
            .border_color(pal.edge)
            .flex()
            .flex_col()
            .children(self.parts.into_iter().enumerate().map(|(i, part)| {
                row()
                    .when(i > 0, |el| el.border_t(hair).border_color(pal.line))
                    .child(
                        div()
                            .when(wide, |el| el.w(theme::r(NAMES_PX)).flex_shrink_0())
                            .flex()
                            .flex_col()
                            .gap(theme::s4())
                            .child(
                                div()
                                    .text_token(theme::LEAD_STRONG)
                                    .text_color(pal.text)
                                    .child(part.name),
                            )
                            .child(
                                div()
                                    .text_token(theme::SMALL)
                                    .text_color(pal.muted)
                                    .child(part.says),
                            ),
                    )
                    .child(
                        div()
                            .when(wide, |el| el.flex_1())
                            .when(!wide, |el| el.w_full())
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(theme::s16())
                            .children(part.fields),
                    )
            }))
            .child(
                div()
                    .w_full()
                    .px(theme::s24())
                    .py(theme::s16())
                    .border_t(hair)
                    .border_color(pal.line)
                    .flex()
                    .flex_col()
                    .gap(theme::s12())
                    .children(self.error.map(|e| {
                        div()
                            .text_token(theme::BODY)
                            .text_color(pal.danger)
                            .child(e)
                    }))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(theme::s8())
                            .children(self.away)
                            .child(div().flex_1())
                            .children(self.done),
                    ),
            )
    }
}

/// Fields next to each other, sharing the width; under each other when that gets tight.
pub fn form_fields(fields: Vec<AnyElement>, window: &Window) -> AnyElement {
    let beside = guide_width(window) >= SIDE_BY_SIDE_FROM_PX;
    div()
        .w_full()
        .flex()
        .when(!beside, |el| el.flex_col())
        .gap(theme::s12())
        .children(fields.into_iter().map(|f| {
            div()
                .when(beside, |el| el.flex_1())
                .when(!beside, |el| el.w_full())
                .min_w_0()
                .child(f)
        }))
        .into_any_element()
}

/// Things that were picked, one to a line with its Remove, then the button that adds more.
pub fn form_list(
    icon: &'static str,
    rows: Vec<(String, Button)>,
    none: &'static str,
    add: Button,
    pal: Palette,
    window: &Window,
) -> AnyElement {
    let hair = theme::hairline(window);
    let empty = rows.is_empty();
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_start()
        .gap(theme::s12())
        .when(empty, |el| {
            el.child(
                div()
                    .text_token(theme::BODY)
                    .text_color(pal.muted)
                    .child(none),
            )
        })
        .when(!empty, |el| {
            el.child(
                div()
                    .w_full()
                    .rounded(theme::r_ctl())
                    .bg(pal.well)
                    .border(hair)
                    .border_color(pal.line_strong)
                    .flex()
                    .flex_col()
                    .children(rows.into_iter().enumerate().map(|(i, (name, remove))| {
                        div()
                            .w_full()
                            .pl(theme::ctl_pad_x())
                            .pr(theme::s4())
                            .py(theme::s4())
                            .flex()
                            .items_center()
                            .gap(theme::s12())
                            .when(i > 0, |el| el.border_t(hair).border_color(pal.line))
                            .child(
                                svg()
                                    .path(icon)
                                    .size(theme::icon_small())
                                    .flex_shrink_0()
                                    .text_color(pal.muted),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_token(theme::BODY)
                                    .text_color(pal.text)
                                    .child(SharedString::from(name)),
                            )
                            .child(remove)
                    })),
            )
        })
        .child(add)
        .into_any_element()
}
