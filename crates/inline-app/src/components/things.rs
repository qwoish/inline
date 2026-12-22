//! Each kind of thing in its own shape: a note is a sheet of paper, a profile
//! or project shows its own pictures over its name, a saved thing is its picture, and a tool
//! is what it does. Home, the shelf and the pages that point at things all draw them from here.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, Hsla, InteractiveElement, IntoElement, MouseButton, ObjectFit,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, StyledImage,
    Window, div, img, prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::{GoHandler, GoMenuHandler, goes_to, keyboard_target, motion};
use crate::tabs::Address;
use crate::theme::{self, Palette, TextStyled, ThemeMode};

/// What a tool's tile shows, so you pick it by what it does rather than by its name.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolFace {
    /// What goes in, large, and what comes out under it: `5 ft`, `152.4 cm`.
    Example(String, String),
    Colour(Hsla, String),
    /// A picture, small and large.
    Sizes(Option<PathBuf>),
    /// A strip of film.
    Film,
    /// Copies on top of each other.
    Stack,
    Picture(PathBuf),
    /// What it does, in words.
    Words(String),
}

/// One thing on a board's tile, as fractions of the tile.
#[derive(Debug, Clone, PartialEq)]
pub struct Mini {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// A small copy of its picture, when there is one.
    pub picture: Option<PathBuf>,
    pub frame: bool,
    pub round: bool,
}

#[derive(Debug, Clone)]
pub enum Thing {
    /// A board, drawn small, with its name in the corner.
    Board {
        title: String,
        minis: Vec<Mini>,
        /// The board's shape, wide over tall.
        aspect: f32,
    },
    Note {
        title: String,
        text: String,
    },
    Place {
        title: String,
        when: String,
        /// Up to three small copies of pictures kept about it.
        pictures: Vec<PathBuf>,
    },
    /// A profile inside the one you're on: its picture, going dark towards its name.
    Inside {
        title: String,
        when: String,
        picture: Option<PathBuf>,
    },
    Saved {
        title: String,
        text: String,
        picture: Option<PathBuf>,
        site: Option<String>,
    },
    Tool {
        name: String,
        face: ToolFace,
        pinned: bool,
    },
}

type StarHandler = Rc<dyn Fn(&Address, &mut Window, &mut App) + 'static>;

/// One thing, opened with a click.
#[derive(IntoElement)]
pub struct ThingCard {
    palette: Palette,
    address: Address,
    thing: Thing,
    /// Opens something other than the address, such as one saved picture.
    open: Option<GoHandler>,
    menu: Option<GoMenuHandler>,
    star: Option<StarHandler>,
    tall: bool,
    /// A board drawn big, this wide in design px, as on the Boards page.
    board_px: Option<f32>,
    key: SharedString,
}

impl ThingCard {
    pub fn new(
        palette: Palette,
        key: impl Into<SharedString>,
        address: Address,
        thing: Thing,
    ) -> Self {
        Self {
            palette,
            address,
            thing,
            open: None,
            menu: None,
            star: None,
            tall: false,
            board_px: None,
            key: key.into(),
        }
    }

    pub fn on_go(mut self, f: GoHandler) -> Self {
        self.open = Some(f);
        self
    }

    pub fn on_menu(mut self, f: GoMenuHandler) -> Self {
        self.menu = Some(f);
        self
    }

    /// Pins a tool to the front of the shelf, or lets it go.
    pub fn on_star(mut self, f: StarHandler) -> Self {
        self.star = Some(f);
        self
    }

    pub fn tall(mut self) -> Self {
        self.tall = true;
        self
    }

    /// Draws a board big, for a tile this wide in design px.
    pub fn board_px(mut self, width: f32) -> Self {
        self.board_px = Some(width);
        self
    }
}

impl RenderOnce for ThingCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let id = ElementId::Name(format!("thing-{}", self.key).into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let edge = theme::mix(pal.line, pal.line_strong, h);
        let shell = keyboard_target(div().id(id), pal, window)
            .w_full()
            .min_w_0()
            .cursor_pointer()
            .on_hover(on_hover);
        let height = if self.tall {
            theme::thing_height_tall()
        } else {
            theme::thing_height()
        };
        let el = match self.thing {
            Thing::Board {
                title,
                minis,
                aspect,
            } => {
                // The map keeps the board's shape: at most this tall, and narrow enough
                // for the narrowest tile.
                let aspect = aspect.clamp(0.2, 8.0);
                // Big, it fills the tile above its name, with a margin all round.
                let (tile_h, map_h, map_top) = match self.board_px {
                    Some(w) => {
                        let tile_h = (w * 0.62).max(theme::PLACE_PX);
                        let map_h = (tile_h - 76.0).min((w - 48.0) / aspect);
                        (theme::r(tile_h), map_h, 22.0)
                    }
                    None => (
                        theme::place_height(),
                        (theme::PLACE_PX * 0.6).min(theme::PLACE_MIN_W_PX * 0.86 / aspect),
                        theme::PLACE_PX * 0.08,
                    ),
                };
                let map = div()
                    .relative()
                    .flex_shrink_0()
                    .h(theme::r(map_h))
                    .w(theme::r(map_h * aspect))
                    .children(minis.into_iter().map(|m| {
                        let at = div()
                            .absolute()
                            .left(gpui::relative(m.x))
                            .top(gpui::relative(m.y))
                            .w(gpui::relative(m.w))
                            .h(gpui::relative(m.h))
                            .when(m.round, |el| el.rounded_full())
                            .when(!m.round, |el| el.rounded(theme::r(3.0)))
                            .overflow_hidden();
                        match m.picture {
                            _ if m.frame => at.bg(pal.line),
                            Some(p) => at.child(img(p).size_full().object_fit(ObjectFit::Cover)),
                            None => at.bg(pal.surface_hi),
                        }
                    }));
                shell
                    .relative()
                    .flex_shrink_0()
                    .h(tile_h)
                    .overflow_hidden()
                    .rounded(theme::r_card())
                    .border(line)
                    .border_color(edge)
                    .bg(pal.shell)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(theme::r(map_top))
                            .flex()
                            .justify_center()
                            .child(map),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(theme::s12())
                            .bottom(theme::s12())
                            .px(theme::r(11.0))
                            .py(theme::r(5.0))
                            .rounded(theme::r_ctl())
                            .bg(pal.bar)
                            .border(line)
                            .border_color(pal.line)
                            .text_token(theme::BODY_MEDIUM)
                            .text_color(pal.text)
                            .whitespace_nowrap()
                            .child(SharedString::from(title)),
                    )
            }
            Thing::Note { title, text } => shell
                .h(height)
                .px(theme::s20())
                .py(theme::s20())
                .flex()
                .flex_col()
                .gap(theme::s8())
                .overflow_hidden()
                .bg(pal.paper)
                .border(line)
                .border_color(edge)
                .rounded(theme::dab_radius())
                .rounded_tr(theme::paper_corner())
                .shadow(pal.shadow_paper(window))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_token(theme::LEAD_STRONG)
                        .text_color(pal.text)
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(SharedString::from(title)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .text_token(theme::BODY)
                        .text_color(pal.muted)
                        .child(SharedString::from(text)),
                ),
            // Its own pictures over its name, on the same grey as everything else: places are
            // told apart by what's in them, not by a colour each. One line each for the name
            // and when to use it, cut with `…`, so a long one never sizes the tile.
            Thing::Place {
                title,
                when,
                pictures,
            } => {
                let strip = (!pictures.is_empty()).then(|| {
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .gap(theme::r(2.0))
                        .children(pictures.into_iter().take(3).map(|p| {
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .overflow_hidden()
                                .child(
                                    img(p)
                                        .absolute()
                                        .inset_0()
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                        }))
                });
                let bare = strip.is_none();
                shell
                    .flex_shrink_0()
                    .h(theme::place_height())
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(theme::r_card())
                    .border(line)
                    .border_color(edge)
                    .bg(theme::mix(pal.surface, pal.surface_hi, h))
                    .children(strip)
                    .when(bare, |el| el.child(div().flex_1()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .w_full()
                            .min_w_0()
                            .px(theme::s16())
                            .pt(theme::s12())
                            .pb(theme::s12())
                            .flex()
                            .flex_col()
                            .gap(theme::r(2.0))
                            .child(
                                div()
                                    .w_full()
                                    .overflow_hidden()
                                    .line_clamp(1)
                                    .text_ellipsis()
                                    .text_token(if bare {
                                        theme::TITLE
                                    } else {
                                        theme::LEAD_STRONG
                                    })
                                    .text_color(pal.text)
                                    .child(SharedString::from(title)),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .overflow_hidden()
                                    .line_clamp(1)
                                    .text_ellipsis()
                                    .text_token(theme::SMALL)
                                    .text_color(pal.muted)
                                    .child(SharedString::from(when)),
                            ),
                    )
            }
            Thing::Inside {
                title,
                when,
                picture,
            } => {
                // By day a card without a picture stays light, and its words dark.
                let faded = picture.is_some() || pal.mode == ThemeMode::Night;
                let words = if faded { theme::on_picture() } else { pal.text };
                let letter = picture.is_none().then(|| {
                    let first: String = title.chars().take(1).collect();
                    div()
                        .absolute()
                        .inset_0()
                        .pb(theme::r(theme::INSIDE_PX * 0.45))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_size(theme::r(theme::INSIDE_LETTER_PX))
                        .text_color(pal.muted.opacity(0.45))
                        .child(SharedString::from(first.to_uppercase()))
                });
                shell
                    .relative()
                    .h(theme::r(theme::INSIDE_PX))
                    .overflow_hidden()
                    .rounded(theme::r_card())
                    .bg(pal.surface_hi)
                    .children(letter)
                    .when_some(picture, |el, path| {
                        el.child(
                            img(path)
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        )
                    })
                    .when(faded, |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .bg(theme::under_words())
                                .opacity(1.0 - h * 0.18),
                        )
                    })
                    .child(corners(pal.shell, theme::CARD_PX))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(theme::r_card())
                            .border(line)
                            .border_color(theme::mix(words.opacity(0.1), words.opacity(0.28), h)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(theme::s16())
                            .right(theme::s16())
                            .bottom(theme::s12())
                            .flex()
                            .flex_col()
                            .gap(theme::r(2.0))
                            .child(
                                div()
                                    .w_full()
                                    .overflow_hidden()
                                    .line_clamp(1)
                                    .text_ellipsis()
                                    .text_token(theme::LEAD_STRONG)
                                    .text_color(words)
                                    .child(SharedString::from(title)),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .overflow_hidden()
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .text_token(theme::SMALL)
                                    .text_color(words.opacity(0.82))
                                    .child(SharedString::from(when)),
                            ),
                    )
            }
            Thing::Saved {
                title,
                text,
                picture,
                site,
            } => {
                let pictured = picture.is_some();
                let name = div()
                    .max_w_full()
                    .text_color(pal.text)
                    .truncate()
                    .child(SharedString::from(title));
                let words = if pictured {
                    div()
                        .absolute()
                        .left(theme::s12())
                        .right(theme::s12())
                        .bottom(theme::s12())
                        .flex()
                        .child(
                            name.px(theme::row_pad_y())
                                .py(theme::s4())
                                .rounded(theme::r_ctl())
                                .bg(pal.bar)
                                .border(line)
                                .border_color(pal.line)
                                .text_token(theme::SMALL_MEDIUM),
                        )
                } else {
                    div().flex_shrink_0().child(name.text_token(theme::TITLE))
                };
                shell
                    .h(height)
                    .relative()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(theme::r_card())
                    .border(line)
                    .border_color(edge)
                    .bg(pal.surface)
                    .when_some(picture, |el, path| {
                        el.child(filled_picture(path, pal.shell, theme::CARD_PX, false))
                    })
                    .when(!pictured, |el| {
                        el.justify_end().px(theme::s20()).py(theme::s16())
                    })
                    .child(words)
                    .when(!pictured && !text.is_empty(), |el| {
                        el.child(
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.ink)
                                .line_clamp(3)
                                .text_ellipsis()
                                .child(SharedString::from(text)),
                        )
                    })
                    .when_some(site.filter(|_| !pictured), |el, site| {
                        el.child(
                            div()
                                .pt(theme::s4())
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .truncate()
                                .child(SharedString::from(site)),
                        )
                    })
            }
            Thing::Tool { name, face, pinned } => {
                let star_id = ElementId::Name(format!("star-{}", self.key).into());
                let (sh, on_star_hover) = motion::hover(star_id.clone(), window, cx);
                let at = self.address.clone();
                let star = self.star.map(|f| {
                    div()
                        .id(star_id)
                        .size(theme::tab_close_box())
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(if pinned { 1.0 } else { h.max(sh) })
                        .on_hover(on_star_hover)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            f(&at, window, cx)
                        })
                        .child(
                            svg()
                                .path(if pinned {
                                    assets::BOOKMARK_FULL
                                } else {
                                    assets::BOOKMARK
                                })
                                .size(theme::icon_small())
                                .text_color(theme::mix(pal.muted, pal.text, sh)),
                        )
                });
                shell
                    .flex()
                    .flex_col()
                    .child(tool_face(face, self.tall, edge, pal, window))
                    .child(
                        div()
                            .px(theme::s4())
                            .pt(theme::s8())
                            .flex()
                            .items_center()
                            .text_token(theme::BODY_MEDIUM)
                            .text_color(pal.text)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(SharedString::from(name)),
                            )
                            .children(star),
                    )
            }
        };
        goes_to(el, self.address, self.open, self.menu)
    }
}

fn tool_face(
    face: ToolFace,
    tall: bool,
    edge: Hsla,
    pal: Palette,
    window: &Window,
) -> impl IntoElement {
    let line = theme::hairline(window);
    let height = if tall {
        theme::face_height()
    } else {
        theme::face_height_small()
    };
    let tile = div()
        .relative()
        .w_full()
        .h(height)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(theme::r_card())
        .border(line)
        .border_color(edge)
        .bg(pal.well);
    // A sheet with a hairline, for the faces drawn from plain shapes.
    let sheet = |on: bool| {
        div()
            .absolute()
            .rounded(theme::r_seg())
            .border(line)
            .border_color(pal.line_strong)
            .bg(if on { pal.control } else { pal.surface })
    };
    let at = |share: f32| gpui::relative(share);
    match face {
        ToolFace::Example(from, to) => tile
            .px(theme::s16())
            .child(
                div()
                    .max_w_full()
                    .text_token(theme::DISPLAY)
                    .text_color(pal.text)
                    .truncate()
                    .child(SharedString::from(from)),
            )
            .child(
                div()
                    .max_w_full()
                    .text_token(theme::BODY)
                    .text_color(pal.muted)
                    .truncate()
                    .child(SharedString::from(to)),
            ),
        ToolFace::Colour(colour, name) => tile.bg(colour).child(
            div()
                .text_token(theme::TITLE)
                .text_color(pal.ink_on(colour))
                .child(SharedString::from(name)),
        ),
        ToolFace::Sizes(Some(path)) => tile
            .child(
                div()
                    .absolute()
                    .left(at(0.16))
                    .bottom(at(0.16))
                    .w(at(0.66))
                    .h(at(0.68))
                    .opacity(0.45)
                    .child(filled_picture(path.clone(), pal.well, theme::SEG_PX, false)),
            )
            .child(
                div()
                    .absolute()
                    .left(at(0.16))
                    .bottom(at(0.16))
                    .w(at(0.3))
                    .h(at(0.31))
                    .rounded(theme::r_seg())
                    .border(theme::seg_gap())
                    .border_color(pal.text)
                    .overflow_hidden()
                    .child(img(path).size_full().object_fit(ObjectFit::Cover)),
            ),
        ToolFace::Sizes(None) => tile
            .child(
                sheet(false)
                    .left(at(0.16))
                    .bottom(at(0.16))
                    .w(at(0.66))
                    .h(at(0.68)),
            )
            .child(
                sheet(true)
                    .left(at(0.16))
                    .bottom(at(0.16))
                    .w(at(0.3))
                    .h(at(0.31)),
            ),
        ToolFace::Film => tile.child(
            div()
                .w_full()
                .flex()
                .gap(theme::s4())
                .justify_center()
                .children((0..5).map(|i| {
                    div()
                        .w(theme::film_frame().0)
                        .h(theme::film_frame().1)
                        .flex_shrink_0()
                        .rounded(theme::dab_radius())
                        .border(line)
                        .border_color(pal.line_strong)
                        .bg(theme::mix(pal.surface, pal.control_hi, i as f32 / 4.0))
                })),
        ),
        ToolFace::Stack => tile.children([(0.14, 0.16), (0.23, 0.27), (0.32, 0.38)].map(
            |(left, top)| {
                sheet(left > 0.3)
                    .left(at(left))
                    .top(at(top))
                    .w(at(0.54))
                    .h(at(0.46))
            },
        )),
        ToolFace::Picture(path) => {
            tile.child(filled_picture(path, pal.shell, theme::CARD_PX, false))
        }
        ToolFace::Words(words) => tile.px(theme::s20()).child(
            div()
                .text_token(theme::BODY)
                .text_color(pal.muted)
                .text_center()
                .line_clamp(4)
                .text_ellipsis()
                .child(SharedString::from(words)),
        ),
    }
}

/// A picture that fills its box, with rounded corners. GPUI rounds the whole picture, not the
/// part that shows, so the corners are drawn over it in the colour behind it.
pub fn filled_picture(path: PathBuf, behind: Hsla, radius_px: f32, grey: bool) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .child(
            img(path)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .grayscale(grey),
        )
        .child(corners(behind, radius_px))
}

/// Rounds what's under it, in the colour behind it.
fn corners(behind: Hsla, radius_px: f32) -> impl IntoElement {
    let ring = theme::CORNER_RING_PX;
    div()
        .absolute()
        .inset(theme::r(-ring))
        .border(theme::r(ring))
        .border_color(behind)
        .rounded(theme::r(radius_px + ring))
}

/// The parts of an edge-to-edge page, one under another.
pub fn page_stack(parts: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s8())
        .children(parts)
        .into_any_element()
}

/// The room at the sides of a page that runs edge to edge.
pub fn at_the_edges(child: impl IntoElement) -> impl IntoElement {
    div()
        .w_full()
        .px(theme::r(theme::PAGE_EDGE_PX))
        .child(child)
}

/// Things side by side, as many as fit at `min` design px each. With `fill`, one short row
/// stretches across.
pub fn grid(
    cells: Vec<AnyElement>,
    min_px: f32,
    width_px: f32,
    gap_px: f32,
    fill: bool,
) -> AnyElement {
    let mut cols = (((width_px + gap_px) / (min_px + gap_px)).floor() as usize).max(1);
    if fill {
        cols = cols.min(cells.len().max(1));
    }
    // Every tile's width is said outright. Shared out by flex, a long line or a picture in a
    // tile widened its row, so rows ended past the page's edge and tiles lay over each other.
    let cell_px = cell_width(width_px, gap_px, cols);
    // Nothing here gives way to the height: the tiles keep their own, and the page scrolls.
    let mut rows = div()
        .w(theme::r(width_px))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(theme::r(gap_px));
    let mut cells = cells.into_iter().peekable();
    while cells.peek().is_some() {
        let mut row = div().w_full().flex_shrink_0().flex().gap(theme::r(gap_px));
        for _ in 0..cols {
            let cell = cells.next();
            row = row.child(div().flex_none().w(theme::r(cell_px)).children(cell));
        }
        rows = rows.child(row);
    }
    rows.into_any_element()
}

/// How wide each of `cols` tiles is, so that they and their gaps fill `width_px` exactly.
fn cell_width(width_px: f32, gap_px: f32, cols: usize) -> f32 {
    let cols = cols.max(1) as f32;
    ((width_px - gap_px * (cols - 1.0)) / cols).max(0.0)
}

#[cfg(test)]
mod grid_tests {
    use super::cell_width;

    #[test]
    fn tiles_and_their_gaps_fill_the_page_and_no_more() {
        for width in [240.0_f32, 519.5, 700.0, 946.0, 1100.0] {
            for cols in 1..=5 {
                let all = cell_width(width, 16.0, cols) * cols as f32 + 16.0 * (cols - 1) as f32;
                assert!((all - width).abs() < 0.01, "{cols} tiles in {width}: {all}");
            }
        }
        assert_eq!(cell_width(10.0, 16.0, 3), 0.0);
    }
}
