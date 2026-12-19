//! Pictures and websites as a wall: each at its own shape, close together,
//! with your words on top when you point at one. Opening one shows it large over the page,
//! so nothing on the wall moves.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ObjectFit, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, img, prelude::FluentBuilder,
};

use crate::components::{ClickHandler, StrHandler, keyboard_target, motion};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone, PartialEq)]
pub enum TileFace {
    Picture {
        path: PathBuf,
        /// Its height for a width of 1.
        shape: f32,
        /// What you said about it, or its name.
        words: String,
        said: bool,
        under: String,
        /// Something you don't like: grey until you point at it.
        disliked: bool,
        /// The original, whose marks are drawn over the tile.
        marks: Option<PathBuf>,
    },
    Site {
        site: String,
        title: String,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct WallTile {
    pub id: String,
    pub face: TileFace,
}

#[derive(IntoElement)]
pub struct Wall {
    palette: Palette,
    tiles: Vec<WallTile>,
    edge_px: f32,
    width_px: Option<f32>,
    on_select: Option<StrHandler>,
    on_menu: Option<TileMenuHandler>,
}

/// A right-click on a tile: its id and where the mouse was.
pub type TileMenuHandler = Rc<dyn Fn(&str, &MouseDownEvent, &mut Window, &mut App) + 'static>;

impl Wall {
    pub fn new(palette: Palette, tiles: Vec<WallTile>) -> Self {
        Self {
            palette,
            tiles,
            edge_px: theme::WALL_GAP_PX,
            width_px: None,
            on_select: None,
            on_menu: None,
        }
    }

    /// Lines up with the page's text instead of running edge to edge.
    pub fn inset(mut self) -> Self {
        self.edge_px = theme::COVER_PAD_PX;
        self
    }

    /// Inside a column this wide, with no room of its own at the sides.
    pub fn within(mut self, width_px: f32) -> Self {
        self.edge_px = 0.0;
        self.width_px = Some(width_px);
        self
    }

    pub fn on_select(mut self, f: StrHandler) -> Self {
        self.on_select = Some(f);
        self
    }

    pub fn on_menu(mut self, f: TileMenuHandler) -> Self {
        self.on_menu = Some(f);
        self
    }
}

/// Which column each tile goes in: always the shortest so far, so the wall ends level and
/// reads from the top left.
fn columns(heights: &[f32], cols: usize, gap: f32) -> Vec<Vec<usize>> {
    let mut out = vec![Vec::new(); cols.max(1)];
    let mut tall = vec![0.0_f32; cols.max(1)];
    for (i, h) in heights.iter().enumerate() {
        let mut to = 0;
        for c in 1..tall.len() {
            if tall[c] < tall[to] - 0.5 {
                to = c;
            }
        }
        out[to].push(i);
        tall[to] += h + gap;
    }
    out
}

impl RenderOnce for Wall {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let gap = theme::WALL_GAP_PX;
        let page = self.width_px.unwrap_or_else(|| theme::layout_width(window));
        let room = (page - self.edge_px * 2.0).max(1.0);
        let cols = (((room + gap) / (theme::WALL_TILE_PX + gap)).floor() as usize).max(1);
        // A few pictures stay picture-sized instead of filling the page.
        let width = ((room - gap * (cols as f32 - 1.0)) / cols as f32).min(theme::WALL_MAX_PX);
        let heights: Vec<f32> = self
            .tiles
            .iter()
            .map(|t| match &t.face {
                TileFace::Picture { shape, .. } => width * shape.clamp(0.3, 2.4),
                TileFace::Site { .. } => theme::SITE_TILE_PX,
            })
            .collect();
        let mut wall = div()
            .w_full()
            .px(theme::r(self.edge_px))
            .flex()
            .items_start()
            .gap(theme::r(gap));
        for column in columns(&heights, cols, gap) {
            let mut stack = div()
                .w(theme::r(width))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(theme::r(gap));
            for i in column {
                let el = self.tile(&self.tiles[i], heights[i], pal, window, cx);
                stack = stack.child(el);
            }
            wall = wall.child(stack);
        }
        wall
    }
}

impl Wall {
    fn tile(
        &self,
        tile: &WallTile,
        height: f32,
        pal: Palette,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let id = ElementId::Name(format!("wall-{}", tile.id).into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let line = theme::hairline(window);
        let pick = self.on_select.clone();
        let menu = self.on_menu.clone();
        let key = tile.id.clone();
        let menu_key = tile.id.clone();
        let el = keyboard_target(div().id(id), pal, window)
            .relative()
            .w_full()
            .overflow_hidden()
            .rounded(theme::r(theme::WALL_CORNER_PX))
            .cursor_pointer()
            .on_hover(on_hover)
            .when_some(pick, |el, f| {
                el.on_click(move |_, window, cx| f(&key, window, cx))
            })
            .when_some(menu, |el, f| {
                el.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    cx.stop_propagation();
                    f(&menu_key, ev, window, cx)
                })
            });
        match &tile.face {
            TileFace::Picture {
                path,
                words,
                said,
                under,
                disliked,
                marks,
                ..
            } => {
                let words = if *said {
                    format!("\u{201c}{words}\u{201d}")
                } else {
                    words.clone()
                };
                el.h(theme::r(height))
                    .bg(pal.surface)
                    .child(
                        img(path.clone())
                            .size_full()
                            .rounded(theme::r(theme::WALL_CORNER_PX))
                            .object_fit(ObjectFit::Cover)
                            .grayscale(*disliked && h < 0.5),
                    )
                    .children(marks.as_deref().and_then(|p| {
                        crate::components::markup_stage::marks_over(
                            p,
                            crate::components::markup_stage::Fit::Cover,
                        )
                    }))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .opacity(h)
                            .px(theme::s16())
                            .py(theme::s16())
                            .flex()
                            .flex_col()
                            .justify_end()
                            .rounded(theme::r(theme::WALL_CORNER_PX))
                            .bg(theme::under_words())
                            .child(
                                div()
                                    .w_full()
                                    .text_token(theme::LEAD)
                                    .text_color(theme::on_picture())
                                    .line_clamp(5)
                                    .text_ellipsis()
                                    .child(SharedString::from(words)),
                            )
                            .when(!under.is_empty(), |el| {
                                el.child(
                                    div()
                                        .w_full()
                                        .pt(theme::s4())
                                        .text_token(theme::SMALL)
                                        .text_color(theme::on_picture().opacity(0.76))
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .child(SharedString::from(under.clone())),
                                )
                            }),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(theme::r(theme::WALL_CORNER_PX))
                            .border(line)
                            .border_color(pal.line),
                    )
                    .into_any_element()
            }
            TileFace::Site { site, title, text } => el
                .min_h(theme::r(height))
                .p(theme::s20())
                .flex()
                .flex_col()
                .bg(theme::mix(pal.surface, pal.surface_hi, h))
                .child(
                    div()
                        .w_full()
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .truncate()
                        .child(SharedString::from(site.clone())),
                )
                .child(div().flex_1().min_h(theme::s24()))
                .child(
                    div()
                        .w_full()
                        .text_token(theme::LARGE)
                        .text_color(pal.text)
                        .line_clamp(3)
                        .text_ellipsis()
                        .child(SharedString::from(title.clone())),
                )
                .when(!text.is_empty(), |el| {
                    el.child(
                        div()
                            .w_full()
                            .pt(theme::s4())
                            .text_token(theme::BODY)
                            .text_color(pal.muted)
                            .line_clamp(3)
                            .text_ellipsis()
                            .child(SharedString::from(text.clone())),
                    )
                })
                .into_any_element(),
        }
    }
}

/// One picture large over the page, with what it says beside it. A click beside it closes it.
#[derive(IntoElement)]
pub struct Viewer {
    palette: Palette,
    picture: Option<PathBuf>,
    panel: AnyElement,
    on_close: ClickHandler,
}

impl Viewer {
    pub fn new(
        palette: Palette,
        picture: Option<PathBuf>,
        panel: AnyElement,
        on_close: ClickHandler,
    ) -> Self {
        Self {
            palette,
            picture,
            panel,
            on_close,
        }
    }
}

impl RenderOnce for Viewer {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let close = Rc::new(self.on_close);
        let alone = self.picture.is_none();
        div()
            .id("viewer")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .when(alone, |el| el.justify_center())
            .bg(pal.shell.opacity(0.96))
            .on_click(move |ev, window, cx| close(ev, window, cx))
            .when_some(self.picture, |el, path| {
                let over = crate::components::markup_stage::marks_over(
                    &path,
                    crate::components::markup_stage::Fit::Contain,
                );
                el.child(
                    div().flex_1().min_w_0().h_full().p(theme::s32()).child(
                        div()
                            .relative()
                            .size_full()
                            .child(img(path).size_full().object_fit(ObjectFit::Contain))
                            .children(over),
                    ),
                )
            })
            .child(
                div()
                    .id("viewer-words")
                    .w(theme::r(theme::VIEWER_PANEL_PX))
                    .flex_shrink_0()
                    .my(theme::s16())
                    .mr(theme::s16())
                    .when(alone, |el| el.ml(theme::s16()).max_h_full())
                    .when(!alone, |el| el.h_full())
                    .py(theme::s16())
                    .child(
                        div()
                            .id("viewer-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .rounded(theme::r_card())
                            .bg(pal.surface)
                            .border(theme::hairline(window))
                            .border_color(pal.line)
                            // A click on the words isn't a click beside them.
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(self.panel),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_go_to_the_shortest_column_and_start_at_the_left() {
        assert_eq!(
            columns(&[100.0, 50.0, 80.0, 30.0], 3, 8.0),
            [vec![0], vec![1, 3], vec![2]]
        );
        assert_eq!(columns(&[10.0, 10.0], 4, 8.0)[..2], [vec![0], vec![1]]);
        assert_eq!(columns(&[], 0, 8.0), [Vec::<usize>::new()]);
    }
}
