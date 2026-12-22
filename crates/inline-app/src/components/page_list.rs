//! The list beside the page in Notes and Boards: the notes or boards in
//! groups, so going from one to the next is one click.

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::assets;
use crate::components::{
    ClickHandler, GoHandler, GoMenuHandler, goes_to, icon_button, motion, raised, tooltip_view,
};
use crate::tabs::Address;
use crate::theme::{self, Palette, TextStyled};

/// One note or board in the list.
#[derive(Debug, Clone)]
pub struct ListRow {
    pub address: Address,
    pub title: String,
}

#[derive(Debug, Clone)]
pub struct ListGroup {
    pub heading: String,
    pub rows: Vec<ListRow>,
}

#[derive(IntoElement)]
pub struct PageList {
    palette: Palette,
    /// What the list holds, as its heading: "Notes" or "Boards".
    title: &'static str,
    /// What the list says while it's empty.
    empty: &'static str,
    groups: Vec<ListGroup>,
    here: Address,
    on_add: Option<(ClickHandler, &'static str)>,
    on_go: Option<GoHandler>,
    on_menu: Option<GoMenuHandler>,
}

/// Room the row's words get, after the list's and the row's padding.
const PAD_L: f32 = 8.0;
const PAD_R: f32 = 8.0;
const ROW_PAD: f32 = 10.0;
/// How far the list's ground goes from the page's towards the sidebar's.
const LIST_SHADE: f32 = 0.6;

impl PageList {
    pub fn new(
        palette: Palette,
        title: &'static str,
        empty: &'static str,
        groups: Vec<ListGroup>,
        here: Address,
    ) -> Self {
        Self {
            palette,
            title,
            empty,
            groups,
            here,
            on_add: None,
            on_go: None,
            on_menu: None,
        }
    }

    /// The + by the heading, with its tooltip.
    pub fn on_add(mut self, f: ClickHandler, tip: &'static str) -> Self {
        self.on_add = Some((f, tip));
        self
    }

    pub fn on_go(mut self, f: GoHandler) -> Self {
        self.on_go = Some(f);
        self
    }

    pub fn on_menu(mut self, f: GoMenuHandler) -> Self {
        self.on_menu = Some(f);
        self
    }

    fn row(&self, group: usize, row: ListRow, window: &mut Window, cx: &mut App) -> AnyElement {
        let pal = self.palette;
        let on = row.address.same_place(&self.here);
        let id = ElementId::Name(format!("page-list-{group}-{}", row.address).into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        // A no-wrap line keeps its first measure, so it's cut to the room it has here.
        let room = theme::LIST_PX - PAD_L - PAD_R - ROW_PAD * 2.0 - 2.0;
        let title = theme::cut_to(&row.title, theme::SMALL_MEDIUM, room, window);
        let el = div()
            .id(id)
            .w_full()
            .flex_shrink_0()
            .h(theme::r(32.0))
            .px(theme::r(ROW_PAD))
            .flex()
            .items_center()
            .rounded(theme::r_ctl())
            // The edge's room, so opening one moves nothing.
            .border(theme::hairline(window))
            .border_color(pal.edge.opacity(0.0))
            .when(!on, |el| {
                el.bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
            })
            .cursor_pointer()
            .on_hover(on_hover)
            .text_token(theme::SMALL_MEDIUM)
            .text_color(if on {
                pal.text
            } else {
                theme::mix(pal.ink, pal.text, h)
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(SharedString::from(title)),
            );
        let el = if on { raised(el, pal, window) } else { el };
        goes_to(el, row.address, self.on_go.clone(), self.on_menu.clone()).into_any_element()
    }
}

impl RenderOnce for PageList {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let header = div()
            .flex_shrink_0()
            .h(theme::r(30.0))
            .pl(theme::r(ROW_PAD))
            .mb(theme::s4())
            .flex()
            .items_center()
            .text_token(theme::BODY_STRONG)
            .text_color(pal.text)
            .child(div().flex_1().child(self.title))
            .when_some(self.on_add.take(), |el, (f, tip)| {
                el.child(
                    icon_button("page-list-add", assets::PLUS, pal, window, cx)
                        .tooltip(move |_, cx| tooltip_view(tip, None, pal, cx))
                        .on_click(move |ev, window, cx| f(ev, window, cx)),
                )
            });

        let mut rows = div()
            .id("page-list-rows")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(theme::r(2.0))
            .overflow_y_scroll();
        let groups = std::mem::take(&mut self.groups);
        if groups.iter().all(|g| g.rows.is_empty()) {
            rows = rows.child(
                div()
                    .px(theme::r(ROW_PAD))
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(self.empty),
            );
        }
        let mut first = true;
        for (g, group) in groups.into_iter().enumerate() {
            if group.rows.is_empty() {
                continue;
            }
            rows = rows.child(
                div()
                    .flex_shrink_0()
                    .px(theme::r(ROW_PAD))
                    .pt(if first { theme::s4() } else { theme::s16() })
                    .pb(theme::s4())
                    .text_token(theme::SMALL_MEDIUM)
                    .text_color(pal.muted)
                    .child(SharedString::from(group.heading)),
            );
            first = false;
            for row in group.rows {
                rows = rows.child(self.row(g, row, window, cx));
            }
        }

        // It sits inside the page's panel on a shade between the page and the sidebar: a
        // shelf the panel holds, set apart by its tone rather than a drawn line.
        div()
            .flex_shrink_0()
            .w(theme::r(theme::LIST_PX))
            .h_full()
            .bg(theme::mix(pal.shell, pal.bar, LIST_SHADE))
            .pt(theme::s12())
            .pb(theme::s8())
            .pl(theme::r(PAD_L))
            .pr(theme::r(PAD_R))
            .flex()
            .flex_col()
            .child(header)
            .child(rows)
    }
}
