//! Home profile cards: big, calm `surface` cards in rows of three.
//! A profile with photos shows a collage of up to three photos across the top of its card;
//! a profile without photos shows its name at the top and its "when" sentence at the bottom.

use std::path::PathBuf;

use gpui::{
    AnyElement, App, ElementId, HighlightStyle, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, StyledImage,
    StyledText, Window, div, img, prelude::FluentBuilder,
};

use crate::components::{StrHandler, focus_ring, motion};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone)]
pub struct CardEntry {
    pub name: String,
    pub title: String,
    /// `UI / ` for a child profile.
    pub parent_prefix: Option<String>,
    pub when: String,
    /// Up to three thumbnail paths for the top photo collage (empty when the profile has no photos).
    pub photos: Vec<PathBuf>,
}

/// One row of big profile cards. Partial last rows keep empty spacers so every card matches
/// the width of the rows above it.
#[derive(IntoElement)]
pub struct CardStrip {
    id: SharedString,
    palette: Palette,
    cards: Vec<CardEntry>,
    slots: usize,
    focused: Option<usize>,
    on_open: Option<StrHandler>,
}

impl CardStrip {
    pub fn new(
        id: impl Into<SharedString>,
        palette: Palette,
        cards: Vec<CardEntry>,
        slots: usize,
    ) -> Self {
        Self {
            id: id.into(),
            palette,
            cards,
            slots: slots.max(1),
            focused: None,
            on_open: None,
        }
    }

    pub fn focused(mut self, focused: Option<usize>) -> Self {
        self.focused = focused;
        self
    }

    pub fn on_open(mut self, f: Option<StrHandler>) -> Self {
        self.on_open = f;
        self
    }
}

/// Photo collage across the top of a profile card (132 px tall):
/// 1 photo fills width, 2 split evenly, 3 use 2fr left + two stacked 1fr right.
fn photo_collage(photos: &[PathBuf], pal: Palette) -> AnyElement {
    let gap = theme::card_photo_gap();
    let rad = theme::r_card();
    let tile = |path: PathBuf, round_tl: bool, round_tr: bool| {
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(pal.surface_hi)
            .when(round_tl, |d| d.rounded_tl(rad))
            .when(round_tr, |d| d.rounded_tr(rad))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .when(round_tl, |d| d.rounded_tl(rad))
                    .when(round_tr, |d| d.rounded_tr(rad))
                    .child(
                        img(path)
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .when(round_tl, |i| i.rounded_tl(rad))
                            .when(round_tr, |i| i.rounded_tr(rad)),
                    ),
            )
    };
    let inner: AnyElement =
        match photos {
            [p0] => tile(p0.clone(), true, true).into_any_element(),
            [p0, p1] => {
                div()
                    .size_full()
                    .flex()
                    .flex_row()
                    .gap(gap)
                    .child(div().flex_1().w_0().h_full().min_w_0().child(tile(
                        p0.clone(),
                        true,
                        false,
                    )))
                    .child(div().flex_1().w_0().h_full().min_w_0().child(tile(
                        p1.clone(),
                        false,
                        true,
                    )))
                    .into_any_element()
            }
            [p0, p1, p2, ..] => {
                let mut left = div()
                    .h_full()
                    .w_0()
                    .min_w_0()
                    .flex_basis(gpui::relative(0.0))
                    .child(tile(p0.clone(), true, false));
                left.style().flex_grow = Some(2.0);
                let mut right =
                    div()
                        .h_full()
                        .w_0()
                        .min_w_0()
                        .flex_basis(gpui::relative(0.0))
                        .flex()
                        .flex_col()
                        .gap(gap)
                        .child(div().flex_1().w_full().min_h_0().child(tile(
                            p1.clone(),
                            false,
                            true,
                        )))
                        .child(div().flex_1().w_full().min_h_0().child(tile(
                            p2.clone(),
                            false,
                            false,
                        )));
                right.style().flex_grow = Some(1.0);
                div()
                    .size_full()
                    .flex()
                    .flex_row()
                    .gap(gap)
                    .child(left)
                    .child(right)
                    .into_any_element()
            }
            [] => div().into_any_element(),
        };
    div()
        .w_full()
        .h(theme::card_photo_height())
        .flex_shrink_0()
        .rounded_t(rad)
        .overflow_hidden()
        .bg(pal.surface_hi)
        .child(inner)
        .into_any_element()
}

impl RenderOnce for CardStrip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let mut row = div().w_full().flex().flex_row().gap(theme::card_gap());

        for slot in 0..self.slots {
            let Some(card) = self.cards.get(slot) else {
                row = row.child(div().flex_1().min_w_0());
                continue;
            };
            let card_id = ElementId::NamedInteger(
                SharedString::from(format!("{}-card", self.id)),
                slot as u64,
            );
            let (h, on_hover) = motion::hover(card_id.clone(), window, cx);
            let is_focused = self.focused == Some(slot);
            let target = card.name.clone();
            let on_open = self.on_open.clone();

            let full_name = match &card.parent_prefix {
                Some(p) => format!("{p}{}", card.title),
                None => card.title.clone(),
            };
            let prefix_len = card.parent_prefix.as_ref().map_or(0, |p| p.len());
            let name = div()
                .w_full()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_token(theme::LARGE)
                .text_color(pal.text)
                .child(
                    StyledText::new(full_name).with_highlights((prefix_len > 0).then(|| {
                        (
                            0..prefix_len,
                            HighlightStyle {
                                color: Some(pal.muted),
                                font_weight: Some(gpui::FontWeight::MEDIUM),
                                ..Default::default()
                            },
                        )
                    })),
                );
            let when = div()
                .w_full()
                .text_token(theme::BODY)
                .text_color(pal.muted)
                .child(SharedString::from(card.when.clone()));

            let has_photos = !card.photos.is_empty();
            let text_box = if has_photos {
                div()
                    .flex_1()
                    .w_full()
                    .pt(theme::card_text_pad_top())
                    .px(theme::card_text_pad_x())
                    .pb(theme::card_text_pad_bottom())
                    .flex()
                    .flex_col()
                    .gap(theme::card_text_gap())
                    .child(name)
                    .child(when)
            } else {
                div()
                    .flex_1()
                    .w_full()
                    .p(theme::card_plain_pad())
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap(theme::s16())
                    .child(name)
                    .child(when)
            };

            let card_el = div()
                .id(card_id)
                .w_full()
                .h_full()
                .min_h(theme::card_min_height())
                .rounded(theme::r_card())
                .bg(theme::mix(pal.surface, pal.lift, h))
                .border(line)
                .border_color(theme::mix(pal.edge, pal.line_strong, h))
                .shadow(pal.shadow_lift(window, h))
                .overflow_hidden()
                .flex()
                .flex_col()
                .cursor_pointer()
                .on_hover(on_hover)
                .when_some(on_open, |el, cb| {
                    el.on_click(move |_, window, cx| cb(&target, window, cx))
                })
                .when(has_photos, |el| el.child(photo_collage(&card.photos, pal)))
                .child(text_box);

            let wrapped = div()
                .relative()
                .flex_1()
                .min_w_0()
                .child(card_el)
                .when(is_focused, |el| el.child(focus_ring(pal, theme::r_card())));
            row = row.child(wrapped);
        }

        row
    }
}
