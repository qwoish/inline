//! Profile page item row: full-width button extending 10 px past the
//! column on each side while text aligns with section headings, optional lead, optional 24 × 16
//! evidence thumbnail, optional 6 × 6 new-item dot in the left margin, and keyboard focus ring.

use std::path::PathBuf;

use gpui::{
    AnyElement, App, ClickEvent, FontWeight, HighlightStyle, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, RenderOnce, StatefulInteractiveElement, Styled, StyledImage,
    StyledText, TextRun, Window, div, font, img, prelude::FluentBuilder,
};

use crate::components::focus_ring_overlay;
use crate::theme::{self, Palette, TextStyled};

/// Optional styled lead before the row's main text.
#[derive(Debug, Clone)]
pub enum ItemLead {
    None,
    /// Skill name rendered inline in `code` (IBM Plex Mono) before the rest of the sentence.
    Skill(String),
    /// Reference title rendered inline in 500 weight before `: summary`.
    Reference(String),
    /// Profile link title rendered in 500 `accent` on its own line above its "when" line.
    ProfileLink(String),
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct ItemRow {
    id: gpui::ElementId,
    palette: Palette,
    lead: ItemLead,
    text: String,
    thumbnail: Option<PathBuf>,
    show_dot: bool,
    focused: bool,
    on_click: Option<ClickHandler>,
    opened_body: Option<AnyElement>,
}

impl ItemRow {
    pub fn new(
        id: impl Into<gpui::ElementId>,
        palette: Palette,
        lead: ItemLead,
        text: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            palette,
            lead,
            text: text.into(),
            thumbnail: None,
            show_dot: false,
            focused: false,
            on_click: None,
            opened_body: None,
        }
    }

    pub fn thumbnail(mut self, path: Option<PathBuf>) -> Self {
        self.thumbnail = path;
        self
    }

    pub fn show_dot(mut self, show: bool) -> Self {
        self.show_dot = show;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    pub fn opened_body(mut self, body: Option<AnyElement>) -> Self {
        self.opened_body = body;
        self
    }
}

impl RenderOnce for ItemRow {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);

        let content: AnyElement = match self.lead {
            ItemLead::None => div()
                .flex_1()
                .min_w_0()
                .text_token(theme::READ)
                .text_color(pal.text)
                .child(self.text)
                .into_any_element(),

            ItemLead::Skill(skill) => {
                // Single paragraph with inline Mono lead + Sans rest so multi-line text wraps naturally.
                let full = if self.text.is_empty() {
                    skill.clone()
                } else {
                    format!("{skill} {}", self.text)
                };
                let mut runs = vec![TextRun {
                    len: skill.len(),
                    font: font(theme::MONO),
                    color: pal.text,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }];
                let rest_len = full.len().saturating_sub(skill.len());
                if rest_len > 0 {
                    runs.push(TextRun {
                        len: rest_len,
                        font: font(theme::SANS),
                        color: pal.text,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    });
                }
                div()
                    .flex_1()
                    .min_w_0()
                    .text_token(theme::READ)
                    .text_color(pal.text)
                    .child(StyledText::new(full).with_runs(runs))
                    .into_any_element()
            }

            ItemLead::Reference(title) => {
                let full = if self.text.is_empty() {
                    title.clone()
                } else {
                    format!("{title}: {}", self.text)
                };
                let lead_style = HighlightStyle {
                    font_weight: Some(FontWeight::MEDIUM),
                    ..Default::default()
                };
                div()
                    .flex_1()
                    .min_w_0()
                    .text_token(theme::READ)
                    .text_color(pal.text)
                    .child(
                        StyledText::new(full).with_highlights(vec![(0..title.len(), lead_style)]),
                    )
                    .into_any_element()
            }

            ItemLead::ProfileLink(title) => div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_token(theme::READ_LEAD)
                        .text_color(pal.accent)
                        .child(title),
                )
                .when(!self.text.is_empty(), |el| {
                    el.child(
                        div()
                            .text_token(theme::READ)
                            .text_color(pal.text)
                            .child(self.text),
                    )
                })
                .into_any_element(),
        };

        let row_button = div()
            .id(self.id)
            .relative()
            .ml(-theme::item_extend_x())
            .mr(-theme::item_extend_x())
            .px(theme::item_extend_x())
            .py(theme::item_pad_y())
            .rounded(theme::r_ctl())
            .flex()
            .items_start()
            .gap(theme::s3())
            .cursor_pointer()
            .hover(move |s| s.bg(pal.hover))
            .when_some(self.on_click, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .when(self.focused, |el| el.child(focus_ring_overlay(pal)))
            .child(content)
            .when_some(self.thumbnail, |el, thumb_path| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .w(theme::thumb_width())
                        .h(theme::thumb_height())
                        .mt(theme::thumb_top_offset())
                        .border(line)
                        .border_color(pal.border_strong)
                        .rounded(theme::r_thumb())
                        .overflow_hidden()
                        .child(img(thumb_path).size_full().object_fit(ObjectFit::Cover)),
                )
            });

        div()
            .relative()
            .flex()
            .flex_col()
            .when(self.show_dot, |el| {
                el.child(
                    div()
                        .absolute()
                        .left(-theme::dot_offset_left())
                        .top(theme::dot_offset_top())
                        .w(theme::dot_size())
                        .h(theme::dot_size())
                        .rounded(theme::r_dot())
                        .bg(pal.accent),
                )
            })
            .child(row_button)
            .when_some(self.opened_body, |el, body| el.child(body))
    }
}
