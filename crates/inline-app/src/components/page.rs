//! Single-column reading page and section heading components.

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, RenderOnce, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use gpui_component::scroll::Scrollbar;

use crate::components::ClickHandler;
use crate::theme::{self, Palette, TextStyled};

/// Centred single-column scrollable page container (max 688 px content width, 24 px side padding,
/// 40 px top padding, 96 px bottom padding) with a 6 px overlay scrollbar.
#[derive(IntoElement)]
pub struct PageFrame {
    scroll_handle: ScrollHandle,
    children: Vec<AnyElement>,
}

impl PageFrame {
    pub fn new(scroll_handle: ScrollHandle) -> Self {
        Self {
            scroll_handle,
            children: Vec::new(),
        }
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = AnyElement>) -> Self {
        self.children.extend(children);
        self
    }
}

impl RenderOnce for PageFrame {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let column = div()
            .w_full()
            .max_w(theme::column_max_width())
            .mx_auto()
            .pt(theme::column_pad_top())
            .pb(theme::column_pad_bottom())
            .flex()
            .flex_col()
            .children(self.children);

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .id("page-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .px(theme::column_pad_x())
                    .child(column),
            )
            .child(Scrollbar::vertical(&self.scroll_handle))
    }
}

/// Page title (`title` 22/30 600) + optional "when" line (`read` 15/24 `text_muted`)
/// or an inline editor when editing the "when" line.
pub fn page_header(
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    when_editor: Option<AnyElement>,
    on_edit_when: Option<ClickHandler>,
    palette: Palette,
) -> AnyElement {
    let title = title.into();
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .text_token(theme::TITLE)
                .text_color(palette.text)
                .child(title),
        )
        .when_some(when_editor, |el, ed| {
            el.child(div().mt(theme::s1()).child(ed))
        })
        .when(subtitle.as_ref().is_some_and(|s| !s.is_empty()), |el| {
            let sub = subtitle.unwrap_or_default();
            el.child(
                div()
                    .id("page-when-line")
                    .mt(theme::s1())
                    .text_token(theme::READ)
                    .text_color(palette.text_muted)
                    .when(on_edit_when.is_some(), |d| d.cursor_pointer())
                    .when_some(on_edit_when, |d, f| {
                        d.on_click(move |ev, window, cx| f(ev, window, cx))
                    })
                    .child(sub),
            )
        })
        .into_any_element()
}

/// A section on the profile page: 36 px above, heading in `ui` 500 `text-muted`
/// with 4 px below, followed by its item rows.
#[derive(IntoElement)]
pub struct SectionBlock {
    label: SharedString,
    palette: Palette,
    rows: Vec<AnyElement>,
}

impl SectionBlock {
    pub fn new(label: impl Into<SharedString>, palette: Palette, rows: Vec<AnyElement>) -> Self {
        Self {
            label: label.into(),
            palette,
            rows,
        }
    }
}

impl RenderOnce for SectionBlock {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div()
            .mt(theme::s6())
            .flex()
            .flex_col()
            .child(
                div()
                    .mb(theme::s1())
                    .text_token(theme::UI_MEDIUM)
                    .text_color(self.palette.text_muted)
                    .child(self.label),
            )
            .children(self.rows)
    }
}

/// Empty state sentence.
pub fn empty_state(sentence: impl Into<SharedString>, palette: Palette) -> AnyElement {
    let sentence = sentence.into();
    div()
        .mt(theme::s6())
        .text_token(theme::READ)
        .text_color(palette.text_muted)
        .child(sentence)
        .into_any_element()
}
