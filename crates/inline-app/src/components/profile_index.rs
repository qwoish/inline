//! Every profile on one page. One with others inside it is a wide piece
//! with those in it, the others with pictures are cards, and what has none is a line in a
//! list. Each says how many references and boards it has, and a click on that goes there.

use std::path::PathBuf;

use gpui::{
    AnyElement, App, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};

use crate::components::sidebar::goes_to;
use crate::components::things::{corners, filled_picture, grid};
use crate::components::{
    Button, ButtonKind, GoHandler, GoMenuHandler, How, keyboard_target, motion, raised,
};
use crate::pictures;
use crate::tabs::{Address, ProfileView};
use crate::theme::{self, Palette, TextStyled};

const GAP_PX: f32 = 14.0;
const PAD_PX: f32 = 24.0;
const CORNER_PX: f32 = 12.0;
/// How tall the pictures of the wide piece and of a card are.
const WIDE_PX: f32 = 196.0;
const CARD_PX: f32 = 126.0;
/// The narrowest card, and the narrowest piece for one inside another.
const CARD_MIN_PX: f32 = 250.0;
const INSIDE_MIN_PX: f32 = 210.0;
/// A line's name, when what it's for stands beside it.
const NAME_PX: f32 = 150.0;
/// Narrower than this, what a line is for stands under its name.
const BESIDE_PX: f32 = 720.0;
/// Between the pictures of one piece.
const SEAM_PX: f32 = 2.0;

/// A profile as it's drawn here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfileFace {
    pub name: String,
    pub title: String,
    pub when: String,
    /// Up to three, the one that shows large first. An inner one has only its own.
    pub pictures: Vec<PathBuf>,
    pub references: usize,
    pub rules: usize,
    pub boards: usize,
    pub inside: Vec<ProfileFace>,
}

impl ProfileFace {
    fn at(&self, view: ProfileView) -> Address {
        Address::Profile(self.name.clone(), view)
    }
}

/// How a profile is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Wide,
    Card,
    Line,
}

fn shape(p: &ProfileFace) -> Shape {
    match (p.pictures.is_empty(), p.inside.is_empty()) {
        (true, _) => Shape::Line,
        (false, false) => Shape::Wide,
        (false, true) => Shape::Card,
    }
}

/// How many cards stand beside each other on each row, so that none is left over on the last:
/// the first rows have fewer, larger ones.
fn in_rows(cards: usize, room: f32) -> Vec<usize> {
    let most = (((room + GAP_PX) / (CARD_MIN_PX + GAP_PX)).floor() as usize).clamp(1, 3);
    let (full, over) = (cards / most, cards % most);
    match (over, full) {
        (0, _) => vec![most; full],
        (1, 1..) if most == 3 => [vec![2; 2], vec![most; full - 1]].concat(),
        _ => [vec![over], vec![most; full]].concat(),
    }
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

#[derive(IntoElement)]
pub struct ProfileIndex {
    pub palette: Palette,
    pub all: Vec<ProfileFace>,
    pub room_px: f32,
    pub on_go: GoHandler,
    pub on_menu: GoMenuHandler,
}

impl RenderOnce for ProfileIndex {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let of = |s: Shape| self.all.iter().filter(move |p| shape(p) == s);
        let wide: Vec<AnyElement> = of(Shape::Wide).map(|p| self.wide(p, window, cx)).collect();
        let cards: Vec<&ProfileFace> = of(Shape::Card).collect();
        let mut left = cards.into_iter();
        let mut rows = Vec::new();
        for n in in_rows(left.len(), self.room_px) {
            let each = (self.room_px - GAP_PX * (n - 1) as f32) / n as f32;
            let els: Vec<AnyElement> = left
                .by_ref()
                .take(n)
                .map(|p| self.card(p, each, window, cx))
                .collect();
            rows.push(grid(els, each - 1.0, self.room_px, GAP_PX, true));
        }
        let lines: Vec<&ProfileFace> = of(Shape::Line).collect();
        let list = (!lines.is_empty()).then(|| self.lines(&lines, window, cx));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::r(GAP_PX))
            .children(wide)
            .children(rows)
            .children(list)
    }
}

impl ProfileIndex {
    fn goes<E>(&self, el: E, to: Address) -> E
    where
        E: StatefulInteractiveElement + FluentBuilder,
    {
        goes_to(el, to, Some(self.on_go.clone()), Some(self.on_menu.clone()))
    }

    /// The way to one part of a profile, on a piece that opens the profile itself.
    fn way(&self, p: &ProfileFace, view: ProfileView, says: String, kind: ButtonKind) -> Button {
        let go = self.on_go.clone();
        let to = p.at(view);
        let id = SharedString::from(format!("all-{to}"));
        Button::new(id, says, self.palette)
            .kind(kind)
            .on_click(move |ev, window, cx| {
                cx.stop_propagation();
                let how = if ev.modifiers().control {
                    How::NewTab
                } else {
                    How::Here
                };
                go(&to, how, window, cx)
            })
    }

    /// Its references and its boards. Without any, Boards still goes to where you make one.
    fn ways(&self, p: &ProfileFace, kind: ButtonKind) -> Vec<Button> {
        let mut out = Vec::new();
        if p.references > 0 {
            let says = count(p.references, "reference");
            out.push(self.way(p, ProfileView::References, says, kind));
        }
        let boards = if p.boards > 0 {
            count(p.boards, "board")
        } else {
            "Boards".into()
        };
        out.push(self.way(p, ProfileView::Boards, boards, kind));
        out
    }

    /// Its pictures side by side: one large, the others in a column beside it.
    fn pictures(&self, p: &ProfileFace, room: f32, tall: f32) -> Div {
        let picture = |path: &PathBuf, w: f32, h: f32| {
            div()
                .relative()
                .flex_shrink_0()
                .w(theme::r(w))
                .h(theme::r(h))
                .overflow_hidden()
                .child(pictures::tile(path.clone(), false))
        };
        let row = div()
            .w_full()
            .h(theme::r(tall))
            .flex()
            .gap(theme::r(SEAM_PX))
            .overflow_hidden();
        let beside = &p.pictures[1..p.pictures.len().min(3)];
        if beside.is_empty() {
            return row.children(p.pictures.first().map(|x| picture(x, room, tall)));
        }
        let large = ((room - SEAM_PX) * 2.0 / 3.0).round();
        let small = room - SEAM_PX - large;
        let n = beside.len() as f32;
        let each = (tall - SEAM_PX * (n - 1.0)) / n;
        row.child(picture(&p.pictures[0], large, tall)).child(
            div()
                .flex()
                .flex_col()
                .gap(theme::r(SEAM_PX))
                .children(beside.iter().map(|x| picture(x, small, each))),
        )
    }

    /// The raised piece a profile with pictures stands on. Its corners are cut here, over
    /// the pictures.
    fn piece(
        &self,
        p: &ProfileFace,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::Stateful<Div>, AnyElement) {
        let pal = self.palette;
        let id = ElementId::Name(format!("all-{}", p.name).into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let el = self
            .goes(
                keyboard_target(div().id(id), pal, window),
                p.at(ProfileView::Guide),
            )
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .rounded(theme::r(CORNER_PX))
            .bg(theme::mix(pal.surface, pal.surface_hi, h * 0.5))
            .cursor_pointer()
            .on_hover(on_hover);
        let edge = div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .child(corners(pal.shell, CORNER_PX))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(theme::r(CORNER_PX))
                    .border(theme::hairline(window))
                    .border_color(theme::mix(pal.line, pal.line_strong, h)),
            )
            .into_any_element();
        (el, edge)
    }

    fn words(&self, p: &ProfileFace, lines: usize) -> Div {
        let pal = self.palette;
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(theme::r(3.0))
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_token(theme::LARGE)
                    .text_color(pal.text)
                    .child(SharedString::from(p.title.clone())),
            )
            .when(!p.when.is_empty(), |el| {
                el.child(
                    div()
                        .w_full()
                        .line_clamp(lines)
                        .text_ellipsis()
                        .text_token(theme::BODY)
                        .text_color(pal.muted)
                        .child(SharedString::from(p.when.clone())),
                )
            })
    }

    /// One with others inside it.
    fn wide(&self, p: &ProfileFace, window: &mut Window, cx: &mut App) -> AnyElement {
        let (el, edge) = self.piece(p, window, cx);
        let room = self.room_px - PAD_PX * 2.0;
        let inside = p
            .inside
            .iter()
            .map(|i| self.inside(i, window, cx))
            .collect();
        el.child(self.pictures(p, self.room_px, WIDE_PX))
            .child(
                div()
                    .w_full()
                    .px(theme::r(PAD_PX))
                    .pt(theme::r(18.0))
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .justify_between()
                    .gap(theme::s12())
                    .child(self.words(p, 2))
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .gap(theme::s8())
                            .children(self.ways(p, ButtonKind::Default)),
                    ),
            )
            .child(
                div()
                    .px(theme::r(PAD_PX))
                    .pt(theme::s16())
                    .pb(theme::r(PAD_PX))
                    .child(grid(inside, INSIDE_MIN_PX, room, 10.0, true)),
            )
            .child(edge)
            .into_any_element()
    }

    /// One inside another: a key with its picture, its name and what's in it.
    fn inside(&self, p: &ProfileFace, window: &mut Window, cx: &mut App) -> AnyElement {
        let pal = self.palette;
        let id = ElementId::Name(format!("all-{}", p.name).into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let (says, to) = if p.references > 0 {
            (count(p.references, "reference"), ProfileView::References)
        } else if p.boards > 0 {
            (count(p.boards, "board"), ProfileView::Boards)
        } else if p.rules > 0 {
            (count(p.rules, "rule"), ProfileView::Guide)
        } else {
            ("Nothing saved yet".into(), ProfileView::Guide)
        };
        let el = raised(
            keyboard_target(div().id(id), pal, window)
                .relative()
                .w_full()
                .h(theme::r(66.0))
                .rounded(theme::r_card())
                .flex()
                .items_center()
                .gap(theme::s12())
                .cursor_pointer(),
            pal,
            window,
        )
        .bg(theme::mix(pal.surface_hi, pal.control_hi, h));
        self.goes(el, p.at(ProfileView::Guide))
            // It stands on a piece that opens something else.
            .block_mouse_except_scroll()
            .on_hover(on_hover)
            .map(|el| match p.pictures.first() {
                Some(path) => el.pl(theme::r(10.0)).child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .w(theme::r(68.0))
                        .h(theme::r(46.0))
                        .child(filled_picture(
                            path.clone(),
                            theme::mix(pal.surface_hi, pal.control_hi, h),
                            6.0,
                            false,
                        )),
                ),
                None => el.pl(theme::s16()),
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pr(theme::s8())
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_token(theme::BODY_STRONG)
                            .text_color(pal.text)
                            .child(SharedString::from(p.title.clone())),
                    )
                    .child(self.word(p, to, says, window, cx)),
            )
            .into_any_element()
    }

    /// What's in an inner one, as words that go there.
    fn word(
        &self,
        p: &ProfileFace,
        to: ProfileView,
        says: String,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let pal = self.palette;
        let id = ElementId::Name(format!("all-word-{}", p.name).into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let (go, to) = (self.on_go.clone(), p.at(to));
        div()
            .flex()
            .child(
                div()
                    .id(id)
                    .text_token(theme::SMALL)
                    .text_color(theme::mix(pal.muted, pal.text, h))
                    .on_hover(on_hover)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        go(&to, How::Here, window, cx)
                    })
                    .child(SharedString::from(says)),
            )
            .into_any_element()
    }

    /// One with pictures and nothing inside it.
    fn card(&self, p: &ProfileFace, room: f32, window: &mut Window, cx: &mut App) -> AnyElement {
        let (el, edge) = self.piece(p, window, cx);
        el.child(self.pictures(p, room, CARD_PX))
            .child(
                div()
                    .w_full()
                    .px(theme::r(20.0))
                    .pt(theme::s16())
                    .child(self.words(p, 1)),
            )
            .child(
                // Level with the words above: a quiet button has room of its own around it.
                div()
                    .px(theme::r(20.0))
                    .pt(theme::s8())
                    .pb(theme::s12())
                    .ml(-theme::ctl_pad_x())
                    .flex()
                    .children(self.ways(p, ButtonKind::Quiet)),
            )
            .child(edge)
            .into_any_element()
    }

    /// The ones without pictures, one under another.
    fn lines(&self, all: &[&ProfileFace], window: &mut Window, cx: &mut App) -> AnyElement {
        let pal = self.palette;
        let beside = self.room_px >= BESIDE_PX;
        let mut list = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .rounded(theme::r(CORNER_PX))
            .bg(pal.surface);
        for (i, p) in all.iter().enumerate() {
            let id = ElementId::Name(format!("all-{}", p.name).into());
            let (h, on_hover) = motion::hover(id.clone(), window, cx);
            let inside = p
                .inside
                .iter()
                .map(|i| self.way(i, ProfileView::Guide, i.title.clone(), ButtonKind::Default));
            let ways = self.ways(p, ButtonKind::Quiet);
            // Nothing to count: Boards comes up only where the mouse is.
            let bare = p.references == 0 && p.boards == 0;
            let words = div()
                .flex_1()
                .min_w_0()
                .flex()
                .when(!beside, |el| el.flex_col())
                .when(beside, |el| el.items_center().gap(theme::s16()))
                .child(
                    div()
                        .when(beside, |el| el.w(theme::r(NAME_PX)).flex_shrink_0())
                        .truncate()
                        .text_token(theme::BODY_STRONG)
                        .text_color(pal.text)
                        .child(SharedString::from(p.title.clone())),
                )
                .child(
                    div()
                        .min_w_0()
                        .when(beside, |el| el.flex_1())
                        .text_token(theme::BODY.with_weight(FontWeight::NORMAL))
                        .text_color(pal.muted)
                        // Not `truncate`: that keeps the width it was first measured at, and
                        // the keys beside it take some of that away.
                        .line_clamp(1)
                        .text_ellipsis()
                        .child(SharedString::from(p.when.clone())),
                );
            let line = self
                .goes(
                    keyboard_target(div().id(id), pal, window),
                    p.at(ProfileView::Guide),
                )
                .w_full()
                .min_h(theme::r(56.0))
                .pl(theme::r(PAD_PX))
                .pr(theme::s16())
                .py(theme::s8())
                .flex()
                .items_center()
                .gap(theme::s8())
                .cursor_pointer()
                .on_hover(on_hover)
                .bg(theme::mix(
                    pal.surface.opacity(0.0),
                    pal.surface_hi,
                    h * 0.7,
                ))
                .when(i == 0, |el| el.rounded_t(theme::r(CORNER_PX)))
                .when(i + 1 == all.len(), |el| el.rounded_b(theme::r(CORNER_PX)))
                .child(words)
                .children(inside)
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .when(bare, |el| el.opacity(h))
                        .children(ways),
                );
            list = list.child(
                div()
                    .w_full()
                    .when(i > 0, |el| {
                        el.border_t(theme::hairline(window)).border_color(pal.line)
                    })
                    .child(line),
            );
        }
        list.child(
            div()
                .absolute()
                .inset_0()
                .rounded(theme::r(CORNER_PX))
                .border(theme::hairline(window))
                .border_color(pal.line),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_is_shown_by_what_it_has() {
        let p = |pictures: usize, inside: usize| ProfileFace {
            pictures: vec![PathBuf::from("a.png"); pictures],
            inside: vec![ProfileFace::default(); inside],
            ..Default::default()
        };
        assert_eq!(shape(&p(3, 2)), Shape::Wide);
        assert_eq!(shape(&p(1, 0)), Shape::Card);
        assert_eq!(shape(&p(0, 3)), Shape::Line);
        assert_eq!(shape(&p(0, 0)), Shape::Line);
        let rows = |n| in_rows(n, 1100.0);
        assert_eq!(rows(3), [3]);
        assert_eq!(rows(4), [2, 2]);
        assert_eq!(rows(5), [2, 3]);
        assert_eq!(rows(7), [2, 2, 3]);
        assert_eq!(rows(1), [1]);
        assert_eq!(in_rows(3, 600.0), [1, 2]);
        assert!(rows(0).is_empty() && in_rows(2, 200.0) == [1, 1]);
        assert_eq!(count(1, "board"), "1 board");
        assert_eq!(count(8, "reference"), "8 references");
    }
}
