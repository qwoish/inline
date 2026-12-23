//! Pictures and websites as a wall: each at its own shape, close together.
//! Pointed at, a dark comes up from a picture's foot, rising a little at the left and right
//! and fading off, and its words come in over it. Opening one shows it large over the page,
//! so nothing on the wall moves.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ObjectFit, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, prelude::FluentBuilder,
};

use crate::components::{ClickHandler, StrHandler, keyboard_target, motion};
use crate::drag_out::{DragsOut, Files};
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
        /// A video, shown by a still of it.
        plays: bool,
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

impl WallTile {
    /// The file dragged out of here, and what it's called: the picture itself, not its small
    /// copy. A website has none.
    pub fn file(&self) -> Option<(PathBuf, String)> {
        match &self.face {
            TileFace::Picture { marks, words, .. } => {
                let own = marks
                    .clone()
                    .or_else(|| self.id.strip_prefix("clip:").map(PathBuf::from))?;
                Some((own, words.lines().next().unwrap_or_default().into()))
            }
            TileFace::Site { .. } => None,
        }
    }
}

/// Which one was pressed, and whether Shift was down.
type PickFn = Rc<dyn Fn(&str, bool, &mut Window, &mut App)>;

/// Picking several: which are picked, and what a click does then.
#[derive(Clone)]
pub struct Picking {
    /// Clicks pick, instead of opening.
    pub on: bool,
    pub picked: Vec<String>,
    /// A click on a tile while picking, or with Ctrl or Shift held, which starts it. True
    /// with Shift: everything up to it.
    pub pick: PickFn,
}

/// The fade under a pointed-at picture's words, drawn once:
/// darkest along the foot, rising toward the bottom corners, then fading off. GPUI has no
/// round gradients, so it's a small picture stretched over the tile.
fn fade() -> Option<Arc<gpui::Image>> {
    static FADE: OnceLock<Option<Arc<gpui::Image>>> = OnceLock::new();
    FADE.get_or_init(|| {
        let (w, h) = (240u32, 172u32);
        let (wf, hf) = (w as f32, h as f32);
        // One soft ellipse from a point on the foot: its strength at the middle and the edge.
        let ellipse = |x: f32, y: f32, cx: f32, rx: f32, ry: f32, stops: &[(f32, f32)]| {
            let d = (((x - cx) / rx).powi(2) + ((hf - y) / ry).powi(2)).sqrt();
            let mut a = 0.0;
            for pair in stops.windows(2) {
                let ((d0, a0), (d1, a1)) = (pair[0], pair[1]);
                if d >= d0 && d <= d1 {
                    a = a0 + (a1 - a0) * (d - d0) / (d1 - d0);
                }
            }
            a
        };
        let corner = [(0.0, 0.7), (1.0, 0.0)];
        let foot = [(0.0, 0.85), (0.5, 0.5), (1.0, 0.0)];
        let mut pic = image::RgbaImage::new(w, h);
        for (x, y, px) in pic.enumerate_pixels_mut() {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let parts = [
                ellipse(x, y, 0.0, 0.6 * wf, 0.75 * hf, &corner),
                ellipse(x, y, wf, 0.6 * wf, 0.75 * hf, &corner),
                ellipse(x, y, wf / 2.0, 1.3 * wf, 0.55 * hf, &foot),
            ];
            let clear: f32 = parts.iter().map(|a| 1.0 - a).product();
            *px = image::Rgba([0, 0, 0, ((1.0 - clear) * 255.0).round() as u8]);
        }
        let mut bytes = Vec::new();
        pic.write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .ok()?;
        Some(Arc::new(gpui::Image::from_bytes(
            gpui::ImageFormat::Png,
            bytes,
        )))
    })
    .clone()
}

#[derive(IntoElement)]
pub struct Wall {
    palette: Palette,
    tiles: Vec<WallTile>,
    edge_px: f32,
    width_px: Option<f32>,
    on_select: Option<StrHandler>,
    on_menu: Option<TileMenuHandler>,
    picking: Option<Picking>,
}

/// A right-click on a tile: its id and where the mouse was.
pub type TileMenuHandler = Rc<dyn Fn(&str, &MouseDownEvent, &mut Window, &mut App) + 'static>;

impl Wall {
    pub fn new(palette: Palette, tiles: Vec<WallTile>) -> Self {
        Self {
            palette,
            tiles,
            // On the same edge as the page's title, never tight against the sidebar.
            edge_px: theme::PAGE_EDGE_PX,
            width_px: None,
            on_select: None,
            on_menu: None,
            picking: None,
        }
    }

    pub fn picking(mut self, p: Picking) -> Self {
        self.picking = Some(p);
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
        let pick = self.on_select.clone();
        let menu = self.on_menu.clone();
        let key = tile.id.clone();
        let menu_key = tile.id.clone();
        let selecting = self.picking.as_ref().is_some_and(|p| p.on);
        let picked = self
            .picking
            .as_ref()
            .is_some_and(|p| p.picked.contains(&tile.id));
        let to_pick = self.picking.as_ref().map(|p| p.pick.clone());
        // Dragged out, a picked one takes the others along.
        let files: Files = match &self.picking {
            Some(p) if picked => self
                .tiles
                .iter()
                .filter(|t| p.picked.contains(&t.id))
                .filter_map(WallTile::file)
                .collect(),
            _ => tile.file().into_iter().collect(),
        };
        let el = keyboard_target(div().id(id), pal, window)
            .relative()
            .w_full()
            .overflow_hidden()
            .rounded(theme::r(theme::WALL_CORNER_PX))
            .cursor_pointer()
            .on_hover(on_hover)
            .when_some(pick, |el, f| {
                el.on_click(move |ev, window, cx| {
                    let m = ev.modifiers();
                    // Shift or Ctrl starts picking without Select, as in Explorer.
                    match &to_pick {
                        Some(pick) if selecting || m.shift || m.control => {
                            pick(&key, m.shift, window, cx)
                        }
                        _ => f(&key, window, cx),
                    }
                })
            })
            .when(!files.is_empty(), |el| el.drags_out(move || files.clone()))
            .when_some(menu, |el, f| {
                el.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    cx.stop_propagation();
                    f(&menu_key, ev, window, cx)
                })
            });
        // Pointed at while picking, a tile says what a click does with its tick, not its words.
        let h = if selecting { 0.0 } else { h };
        let el = match &tile.face {
            TileFace::Picture {
                path,
                words,
                said,
                under,
                disliked,
                marks,
                plays,
                ..
            } => {
                let words = if *said {
                    format!("\u{201c}{words}\u{201d}")
                } else {
                    words.clone()
                };
                // Pointed at, the picture keeps its size; the fade comes up from its foot and
                // the words sit over it with room on every side. They're light on any theme,
                // since they're over the picture.
                let light = pal.words_on_picture();
                el.h(theme::r(height))
                    .bg(pal.surface)
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .overflow_hidden()
                            .rounded(theme::r(theme::WALL_CORNER_PX))
                            .child(crate::pictures::tile(path.clone(), *disliked && h < 0.5))
                            .children(marks.as_deref().and_then(|p| {
                                crate::components::markup_stage::marks_over(
                                    p,
                                    crate::components::markup_stage::Fit::Cover,
                                )
                            }))
                            .when(*plays && h < 1.0, |el| {
                                let (under, ink) = pal.over_picture();
                                el.child(
                                    div()
                                        .absolute()
                                        .left(theme::s12())
                                        .bottom(theme::s12())
                                        .size(theme::r(28.0))
                                        .rounded_full()
                                        .bg(under)
                                        .opacity(1.0 - h)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            gpui::svg()
                                                .path(inline_ui::assets::PLAY)
                                                .size(theme::icon_small())
                                                .text_color(ink),
                                        ),
                                )
                            })
                            .when(h > 0.0, |el| {
                                el.children(fade().map(|f| {
                                    div().absolute().inset_0().opacity(h).child(
                                        crate::pictures::pasted(f)
                                            .size_full()
                                            .object_fit(ObjectFit::Fill),
                                    )
                                }))
                            }),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(theme::s20())
                            .right(theme::s20())
                            .bottom(theme::r(18.0))
                            .opacity(h)
                            .flex()
                            .flex_col()
                            .gap(theme::r(2.0))
                            .child(
                                div()
                                    .w_full()
                                    .text_token(theme::BODY_MEDIUM)
                                    .text_color(light)
                                    .truncate()
                                    .child(SharedString::from(words)),
                            )
                            .when(!under.is_empty(), |el| {
                                el.child(
                                    div()
                                        .w_full()
                                        .text_token(theme::SMALL)
                                        .text_color(light.opacity(0.72))
                                        .truncate()
                                        .child(SharedString::from(under.clone())),
                                )
                            }),
                    )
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
                }),
        };
        if !selecting {
            return el.into_any_element();
        }
        // The ring is drawn over the tile's own edge: a wall's tiles stand close together.
        el.child(crate::components::pick_tick(picked, pal))
            .when(picked, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(theme::r(theme::WALL_CORNER_PX))
                        .border(theme::r(3.0))
                        .border_color(pal.accent),
                )
            })
            .into_any_element()
    }
}

/// One picture large over the page, with what it says beside it. A click beside it closes it.
#[derive(IntoElement)]
pub struct Viewer {
    palette: Palette,
    picture: Option<PathBuf>,
    clip: Option<gpui::AnyView>,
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
            clip: None,
            panel,
            on_close,
        }
    }

    /// A clip that plays above the picture of its frames.
    pub fn clip(mut self, clip: Option<gpui::AnyView>) -> Self {
        self.clip = clip;
        self
    }
}

impl RenderOnce for Viewer {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let close = Rc::new(self.on_close);
        let alone = self.picture.is_none();
        let clip = self.clip;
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
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .p(theme::s32())
                        .flex()
                        .flex_col()
                        .gap(theme::s16())
                        .when_some(clip, |el, clip| {
                            el.child(div().w_full().flex_1().min_h_0().child(clip))
                        })
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .flex_1()
                                .min_h_0()
                                .child(crate::pictures::whole(crate::pictures::sharp(path)))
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
