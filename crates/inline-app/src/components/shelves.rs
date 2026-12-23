//! What a page of many things shares: the groups at the left, one line
//! for each thing, and the open one in a sheet beside them. Skills, PC Inspector and Colours
//! are made of these.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, Stateful, StatefulInteractiveElement, Styled, UniformListScrollHandle, Window,
    div,
};
use gpui_component::scroll::Scrollbar;

use crate::components::{IndexHandler, keyboard_target, motion, raised};
use crate::theme::{self, Palette, TextStyled};

/// The groups, the open one, and one line, in design px.
pub const GROUPS_PX: f32 = 222.0;
const OPEN_PX: f32 = 460.0;
const OPEN_LEAST_PX: f32 = 376.0;
/// The list keeps this much beside the open one, which gives way first.
const LIST_PX: f32 = 346.0;
pub const ROW_PX: f32 = 62.0;
pub const GAP_PX: f32 = 16.0;
const GROUP_PX: f32 = 34.0;
/// From these widths there's room for the open one beside the list, and for the groups.
const ALL_FROM_PX: f32 = 960.0;
const GROUPS_FROM_PX: f32 = 600.0;
/// A line about the open one, whether it holds a button or only words.
const FACT_PX: f32 = 42.0;
/// The names of what's said about it.
const LABEL_PX: f32 = 92.0;

/// Which of the three parts fit beside each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    pub groups: bool,
    pub beside: bool,
}

pub fn room_for(width_px: f32) -> Room {
    Room {
        groups: width_px >= GROUPS_FROM_PX,
        beside: width_px >= ALL_FROM_PX,
    }
}

/// How wide the open one is beside the list.
fn open_px(width_px: f32) -> f32 {
    (width_px - GROUPS_PX - 2.0 * GAP_PX - LIST_PX).clamp(OPEN_LEAST_PX, OPEN_PX)
}

/// The room for words on a line of the list, beside something `end` wide at its right.
/// `open`: the open one stands beside it.
pub fn words_px(width_px: f32, open: bool, end: f32) -> f32 {
    let room = room_for(width_px);
    let groups = if room.groups { GROUPS_PX + GAP_PX } else { 0.0 };
    let open = match open && room.beside {
        true => open_px(width_px) + GAP_PX,
        false => 0.0,
    };
    // Both sides of the line, the bar's room, and what's between the words and the end.
    (width_px - groups - open - 32.0 - 12.0 - 12.0 - end).max(80.0)
}

/// A group in the column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub count: usize,
    /// It stands a little apart from the one above it.
    pub apart: bool,
}

/// The groups under one another, the one that's showing raised.
pub fn groups(
    id: &'static str,
    all: &[Group],
    now: usize,
    pal: Palette,
    on: &IndexHandler,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut column = div()
        .id(id)
        .w(theme::r(GROUPS_PX))
        .h_full()
        .flex_shrink_0()
        .overflow_y_scroll()
        .pb(theme::s24())
        .flex()
        .flex_col()
        .gap(theme::r(1.0));
    for (i, g) in all.iter().enumerate() {
        let id = ElementId::Name(format!("{id}-{}", g.title).into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let on = on.clone();
        let row = keyboard_target(div().id(id), pal, window)
            .relative()
            .w_full()
            .h(theme::r(GROUP_PX))
            .flex_shrink_0()
            .px(theme::s12())
            .rounded(theme::r_ctl())
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s8())
            .cursor_pointer()
            .on_hover(on_hover)
            .on_click(move |_, w, cx| on(&i, w, cx));
        let row = match i == now {
            true => raised(row, pal, window),
            false => row.bg(theme::mix(pal.surface.opacity(0.0), pal.surface, h)),
        };
        if g.apart {
            column = column.child(div().h(theme::s12()).flex_shrink_0());
        }
        column = column.child(
            row.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_token(theme::BODY_MEDIUM)
                    .text_color(if i == now { pal.text } else { pal.ink })
                    .child(SharedString::from(g.title.clone())),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(SharedString::from(g.count.to_string())),
            ),
        );
    }
    column.into_any_element()
}

/// One line of the list, raised while it's the open one. The caller puts what it says inside.
pub fn line(
    id: impl Into<ElementId>,
    open: bool,
    pal: Palette,
    on: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let id = id.into();
    let (h, on_hover) = motion::hover(id.clone(), window, cx);
    let row = keyboard_target(div().id(id), pal, window)
        .relative()
        .size_full()
        .px(theme::s16())
        .rounded(theme::r_row())
        .cursor_pointer()
        .on_hover(on_hover)
        .on_click(on);
    match open {
        true => raised(row, pal, window),
        false => row.bg(theme::mix(pal.surface.opacity(0.0), pal.surface, h)),
    }
}

/// The room a [`line`] has in the list: the bar at the right has its own.
pub fn line_room() -> Div {
    div()
        .w_full()
        .h(theme::r(ROW_PX))
        .pr(theme::s12())
        .pb(theme::r(2.0))
}

/// Something said about the open one: what it is, then the thing itself.
pub fn fact(label: &'static str, value: impl IntoElement, pal: Palette) -> Div {
    div()
        .w_full()
        .min_h(theme::r(FACT_PX))
        .py(theme::r(3.0))
        .flex()
        .items_center()
        .child(
            div()
                .w(theme::r(LABEL_PX))
                .flex_shrink_0()
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(value))
}

/// The plain words of a [`fact`], or of anything else on the sheet.
pub fn words(text: impl Into<SharedString>, pal: Palette) -> Div {
    div()
        .w_full()
        .text_token(theme::BODY)
        .text_color(pal.text)
        .child(text.into())
}

/// The sheet the open one is on. It scrolls by itself.
pub fn sheet(
    id: &'static str,
    inside: impl IntoElement,
    scroll: &ScrollHandle,
    pal: Palette,
    window: &Window,
) -> AnyElement {
    div()
        .relative()
        .size_full()
        .pb(theme::s24())
        .child(
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .rounded(theme::r_card())
                .bg(pal.surface)
                .border(theme::hairline(window))
                .border_color(pal.line)
                .child(
                    div()
                        .id(id)
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .px(theme::s20())
                        .pt(theme::r(18.0))
                        .pb(theme::s24())
                        .child(inside),
                )
                .child(Scrollbar::vertical(scroll)),
        )
        .into_any_element()
}

/// The list, with what stands over it: the choice of group on a narrow page, a button.
pub fn list(top: Vec<AnyElement>, body: AnyElement, bar: &UniformListScrollHandle) -> AnyElement {
    let top = (!top.is_empty()).then(|| {
        div()
            .flex_shrink_0()
            .pb(theme::s8())
            .flex()
            .gap(theme::s8())
            .children(top)
    });
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .children(top)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(body)
                .child(Scrollbar::vertical(bar)),
        )
        .into_any_element()
}

/// What a list says when it has nothing.
pub fn nothing(sentence: impl Into<SharedString>, pal: Palette) -> AnyElement {
    div()
        .p(theme::s12())
        .text_token(theme::BODY)
        .text_color(pal.muted)
        .child(sentence.into())
        .into_any_element()
}

/// The three beside each other. Too narrow for both, the open one stands where the list was.
pub fn three(
    width_px: f32,
    groups: Option<AnyElement>,
    list: Option<AnyElement>,
    open: Option<AnyElement>,
) -> Div {
    let beside = room_for(width_px).beside;
    let open = open.map(|el| {
        let part = div().h_full().min_w_0();
        match beside {
            true => part.w(theme::r(open_px(width_px))).flex_shrink_0(),
            false => part.flex_1(),
        }
        .child(el)
    });
    div()
        .size_full()
        .min_h_0()
        .px(theme::r(theme::PAGE_EDGE_PX))
        .flex()
        .gap(theme::r(GAP_PX))
        .children(groups)
        .children(list)
        .children(open)
}

/// What a page does with its events.
pub type Told<E> = Rc<dyn Fn(&E, &mut Window, &mut App)>;

/// A handler for a place in a list, from one that takes an event.
pub fn by_index<E: 'static>(
    on: &Told<E>,
    make: impl Fn(usize) -> Option<E> + 'static,
) -> IndexHandler {
    let on = on.clone();
    Rc::new(move |i, w, cx| {
        if let Some(e) = make(*i) {
            on(&e, w, cx)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_page_shows_fewer_parts() {
        let r = |w| (room_for(w).groups, room_for(w).beside);
        assert_eq!(r(1044.0), (true, true));
        assert_eq!(r(800.0), (true, false));
        assert_eq!(r(500.0), (false, false));
        // The list keeps room for names, and the open one is whole again soon after.
        assert_eq!((open_px(960.0), open_px(1100.0)), (376.0, OPEN_PX));
        assert!(words_px(960.0, true, 34.0) > 220.0);
    }
}
