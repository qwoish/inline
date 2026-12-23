//! The Spellbook: words as a wall of pictures, each at its own shape with the
//! word and what it does under it, or as a dictionary with one word on a line. And the parts
//! of a word's own page.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, Entity, ExternalPaths, FontWeight,
    InteractiveElement, IntoElement, MouseButton, ObjectFit, ParentElement, Pixels, Point,
    RenderOnce, SharedString, Stateful, StatefulInteractiveElement, Styled, StyledImage, Window,
    div, prelude::FluentBuilder, svg,
};
use gpui_component::input::InputState;

use crate::assets;
use crate::components::things::filled_picture;
use crate::components::{
    Button, How, icon_button, keyboard_target, motion, plain_input, raised, tooltip_view,
};
use crate::drag_out::DragsOut;
use crate::pictures;
use crate::theme::{self, Palette, TextStyled};

/// Between the wall's columns, and between a word and the picture under it.
const ACROSS_PX: f32 = 18.0;
const DOWN_PX: f32 = 30.0;
/// The wall's narrowest column.
const COLUMN_PX: f32 = 280.0;
/// How much wider the first of three columns is: the wall doesn't look like a table.
const FIRST: f32 = 1.25;
const CORNER_PX: f32 = 10.0;
/// The least and the most a picture's height may be of its width.
const SHAPES: (f32, f32) = (0.45, 1.1);
/// On the wall, one word without a picture comes after this many with one.
const BETWEEN: usize = 3;
/// What a letter of `BODY` takes across, on average: only to guess how tall a tile is.
const LETTER_PX: f32 = 7.7;
/// A picture in the dictionary.
const BESIDE_PX: (f32, f32) = (148.0, 94.0);
/// The most of a word's page its big picture takes, going down.
const LARGE_PX: f32 = 620.0;

/// A word as it's drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct SpellFace {
    pub id: String,
    pub word: String,
    pub means: String,
    pub tags: Vec<String>,
    /// Its pictures, and each one's height for a width of 1.
    pub pictures: Vec<(PathBuf, f32)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SpellEvent {
    Open(String, How),
    Copy(String),
    Menu(String, Point<Pixels>),
}

pub type SpellHandler = Rc<dyn Fn(&SpellEvent, &mut Window, &mut App)>;

/// A tag as it's read: `light` is Light, `3d` is 3D.
pub fn tag_label(tag: &str) -> String {
    if tag.chars().count() < 3 {
        tag.to_uppercase()
    } else {
        crate::components::sentence_case(tag)
    }
}

/// The field at the top that finds a word.
pub fn spell_find(input: &Entity<InputState>, pal: Palette, window: &Window) -> AnyElement {
    div()
        .w_full()
        .h(theme::go_input_height())
        .px(theme::s16())
        .flex()
        .items_center()
        .gap(theme::s12())
        .rounded(theme::r_card())
        .bg(pal.well)
        .border(theme::hairline(window))
        .border_color(pal.line_strong)
        .child(
            svg()
                .path(assets::SEARCH)
                .size(theme::icon_size())
                .text_color(pal.muted),
        )
        .child(
            div()
                .flex_1()
                .text_token(theme::LEAD)
                .text_color(pal.text)
                .child(plain_input(input, theme::LEAD)),
        )
        .into_any_element()
}

/// The parts of the page's top, closer together than the parts of a guide.
pub fn spell_head(parts: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s20())
        .children(parts)
        .into_any_element()
}

/// The tags at the left, how the words are shown at the right.
pub fn spell_bar(tags: Vec<Button>, look: impl IntoElement) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_start()
        .justify_between()
        .gap(theme::s16())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_wrap()
                .gap(theme::s4())
                .children(tags),
        )
        .child(look)
        .into_any_element()
}

/// How wide each column is.
fn widths(room: f32) -> Vec<f32> {
    let cols = (((room + ACROSS_PX) / (COLUMN_PX + ACROSS_PX)).floor() as usize).clamp(1, 3);
    let left = room - ACROSS_PX * (cols - 1) as f32;
    if cols == 3 {
        let rest = left / (FIRST + 2.0);
        vec![rest * FIRST, rest, rest]
    } else {
        vec![left / cols as f32; cols]
    }
}

/// The order on the wall: words with a picture lead, and the ones without stand among them.
pub fn wall_order(faces: Vec<SpellFace>) -> Vec<SpellFace> {
    let (seen, plain): (Vec<_>, Vec<_>) = faces.into_iter().partition(|f| !f.pictures.is_empty());
    let mut plain = plain.into_iter();
    let mut out = Vec::new();
    for (i, face) in seen.into_iter().enumerate() {
        if i > 0 && i % BETWEEN == 0 {
            out.extend(plain.next());
        }
        out.push(face);
    }
    out.extend(plain);
    out
}

/// About how tall a word is in a column this wide.
fn tall(face: &SpellFace, width: f32) -> f32 {
    let lines = |room: f32| (face.means.chars().count() as f32 * LETTER_PX / room).ceil();
    match face.pictures.first() {
        Some((_, shape)) => {
            width * shape.clamp(SHAPES.0, SHAPES.1) + 40.0 + lines(width - 6.0) * 23.0
        }
        None => 68.0 + lines(width - 40.0) * 23.0,
    }
}

/// Which column each word goes in: the one that ends highest so far.
fn placed(faces: &[SpellFace], widths: &[f32]) -> Vec<Vec<usize>> {
    let mut out = vec![Vec::new(); widths.len()];
    let mut ends = vec![0.0_f32; widths.len()];
    for (i, face) in faces.iter().enumerate() {
        let mut to = 0;
        for c in 1..ends.len() {
            if ends[c] < ends[to] - 0.5 {
                to = c;
            }
        }
        out[to].push(i);
        ends[to] += tall(face, widths[to]) + DOWN_PX;
    }
    out
}

/// What a click on a word does, wherever it stands.
fn opens<E>(el: E, id: &str, on: &SpellHandler) -> E
where
    E: StatefulInteractiveElement + Styled,
{
    let (open, wheel, menu) = (on.clone(), on.clone(), on.clone());
    let (a, b, c) = (id.to_string(), id.to_string(), id.to_string());
    el.cursor_pointer()
        .on_click(move |ev: &ClickEvent, w, cx| {
            let how = if ev.modifiers().control {
                How::NewTab
            } else {
                How::Here
            };
            open(&SpellEvent::Open(a.clone(), how), w, cx)
        })
        .on_mouse_down(MouseButton::Middle, move |_, w, cx| {
            wheel(&SpellEvent::Open(b.clone(), How::Behind), w, cx)
        })
        .on_mouse_down(MouseButton::Right, move |ev, w, cx| {
            cx.stop_propagation();
            menu(&SpellEvent::Menu(c.clone(), ev.position), w, cx)
        })
}

/// Copy and the rest, for the word under the mouse.
fn hands(id: &str, on: &SpellHandler, pal: Palette, window: &mut Window, cx: &mut App) -> Div {
    let (copy, menu) = (on.clone(), on.clone());
    let (a, b) = (id.to_string(), id.to_string());
    let more = ElementId::Name(format!("spell-more-{id}").into());
    let (h, on_hover) = motion::hover(more.clone(), window, cx);
    div()
        .flex()
        .flex_shrink_0()
        .gap(theme::s8())
        .child(
            Button::new(SharedString::from(format!("spell-copy-{id}")), "Copy", pal)
                .icon(assets::COPY)
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    copy(&SpellEvent::Copy(a.clone()), w, cx)
                }),
        )
        .child(
            raised(
                div()
                    .id(more)
                    .relative()
                    .size(theme::ctl_height())
                    .rounded(theme::r_ctl())
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer(),
                pal,
                window,
            )
            .bg(theme::mix(pal.control, pal.control_hi, h))
            .on_hover(on_hover)
            .on_click(move |ev, w, cx| {
                cx.stop_propagation();
                menu(&SpellEvent::Menu(b.clone(), ev.position()), w, cx)
            })
            .child(
                svg()
                    .path(assets::MORE)
                    .size(theme::icon_size())
                    .text_color(pal.text),
            ),
        )
}

/// The words as pictures.
#[derive(IntoElement)]
pub struct SpellWall {
    pub palette: Palette,
    pub faces: Vec<SpellFace>,
    pub room_px: f32,
    pub on: SpellHandler,
}

impl RenderOnce for SpellWall {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let widths = widths(self.room_px);
        let mut wall = div().w_full().flex().items_start().gap(theme::r(ACROSS_PX));
        for (column, width) in placed(&self.faces, &widths).into_iter().zip(widths) {
            let mut stack = div()
                .w(theme::r(width))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(theme::r(DOWN_PX));
            for i in column {
                stack = stack.child(self.tile(&self.faces[i], width, window, cx));
            }
            wall = wall.child(stack);
        }
        wall
    }
}

impl SpellWall {
    fn tile(&self, face: &SpellFace, width: f32, window: &mut Window, cx: &mut App) -> AnyElement {
        let pal = self.palette;
        let id = ElementId::Name(format!("spell-{}", face.id).into());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let hands = (h > 0.0).then(|| {
            div()
                .absolute()
                .top(theme::r(10.0))
                .right(theme::r(10.0))
                .opacity(h)
                .child(hands(&face.id, &self.on, pal, window, cx))
        });
        let word = div()
            .w_full()
            .text_token(theme::SPELL_NAME)
            .text_color(pal.text)
            .child(SharedString::from(face.word.clone()));
        let means = (!face.means.is_empty()).then(|| {
            div()
                .w_full()
                .text_token(theme::BODY)
                .text_color(pal.muted)
                .child(SharedString::from(face.means.clone()))
        });
        let el = opens(
            keyboard_target(div().id(id), pal, window)
                .relative()
                .w_full()
                .rounded(theme::r(CORNER_PX))
                .on_hover(on_hover),
            &face.id,
            &self.on,
        );
        match face.pictures.first() {
            // Dragged, its picture goes out to a chat or a folder.
            Some((path, shape)) => el
                .drags_out(one(path, &face.word))
                .flex()
                .flex_col()
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(theme::r(width * shape.clamp(SHAPES.0, SHAPES.1)))
                        .rounded(theme::r(CORNER_PX))
                        .bg(pal.surface)
                        .child(filled_picture(path.clone(), pal.shell, CORNER_PX, false))
                        .child(edge(pal, h, window))
                        .children(hands),
                )
                .child(
                    div()
                        .px(theme::r(3.0))
                        .pt(theme::r(11.0))
                        .flex()
                        .flex_col()
                        .gap(theme::r(3.0))
                        .child(word)
                        .children(means),
                )
                .into_any_element(),
            // Without a picture it's a card of its own, so its words don't seem to belong to
            // the picture above them.
            None => el
                .px(theme::s20())
                .pt(theme::r(18.0))
                .pb(theme::s20())
                .flex()
                .flex_col()
                .gap(theme::r(3.0))
                .bg(theme::mix(pal.surface, pal.surface_hi, h))
                .border(theme::hairline(window))
                .border_color(pal.line)
                .child(word)
                .children(means)
                .children(hands)
                .into_any_element(),
        }
    }
}

/// One picture to drag out, called after its word.
fn one(path: &Path, word: &str) -> impl Fn() -> Vec<(PathBuf, String)> + 'static {
    let file = (path.to_path_buf(), word.to_string());
    move || vec![file.clone()]
}

/// The thin line around a picture, a little stronger under the mouse.
fn edge(pal: Palette, h: f32, window: &Window) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(theme::r(CORNER_PX))
        .border(theme::hairline(window))
        .border_color(theme::mix(pal.line, pal.line_strong, h))
}

/// The words one under another, read like a dictionary.
#[derive(IntoElement)]
pub struct SpellList {
    pub palette: Palette,
    pub faces: Vec<SpellFace>,
    pub room_px: f32,
    pub on: SpellHandler,
}

impl RenderOnce for SpellList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let beside = if self.room_px > 760.0 {
            2
        } else if self.room_px > 460.0 {
            1
        } else {
            0
        };
        let mut list = div().w_full().flex().flex_col();
        for face in &self.faces {
            let id = ElementId::Name(format!("spell-{}", face.id).into());
            let (h, on_hover) = motion::hover(id.clone(), window, cx);
            let tags: Vec<String> = face.tags.iter().take(2).map(|t| tag_label(t)).collect();
            let shown: Vec<Div> = face
                .pictures
                .iter()
                .take(beside)
                .map(|(path, _)| {
                    div()
                        .drags_out(one(path, &face.word))
                        .relative()
                        .flex_shrink_0()
                        .w(theme::r(BESIDE_PX.0))
                        .h(theme::r(BESIDE_PX.1))
                        .rounded(theme::r(CORNER_PX))
                        .bg(pal.surface)
                        .child(filled_picture(path.clone(), pal.shell, CORNER_PX, false))
                        .child(edge(pal, h, window))
                })
                .collect();
            let row = opens(
                keyboard_target(div().id(id), pal, window)
                    .relative()
                    .w_full()
                    .min_h(theme::r(126.0))
                    .py(theme::s16())
                    .flex()
                    .items_center()
                    .gap(theme::s12())
                    .on_hover(on_hover),
                &face.id,
                &self.on,
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme::s4())
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(theme::s12())
                            .child(
                                div()
                                    .min_w_0()
                                    .text_token(theme::DISPLAY)
                                    .text_color(pal.text)
                                    .child(SharedString::from(face.word.clone())),
                            )
                            .when(!tags.is_empty(), |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .pt(theme::s8())
                                        .text_token(theme::SMALL)
                                        .text_color(pal.muted)
                                        .child(SharedString::from(tags.join(", "))),
                                )
                            })
                            // Its room is kept, so the word doesn't wrap when you point at it.
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .min_w(theme::r(124.0))
                                    .pt(theme::s4())
                                    .when(h > 0.0, |el| {
                                        el.opacity(h)
                                            .child(hands(&face.id, &self.on, pal, window, cx))
                                    }),
                            ),
                    )
                    .when(!face.means.is_empty(), |el| {
                        el.child(
                            div()
                                .w_full()
                                .text_token(theme::LEAD.with_weight(FontWeight::NORMAL))
                                .text_color(pal.muted)
                                .child(SharedString::from(face.means.clone())),
                        )
                    }),
            )
            .children(shown);
            list = list.child(
                div()
                    .w_full()
                    .border_t(theme::hairline(window))
                    .border_color(pal.line)
                    .child(row),
            );
        }
        list
    }
}

/// What an empty Spellbook says, with a way to fill it.
pub fn spells_empty(
    title: impl Into<SharedString>,
    says: &'static str,
    buttons: Vec<Button>,
    pal: Palette,
) -> AnyElement {
    div()
        .w_full()
        .py(theme::s24())
        .flex()
        .flex_col()
        .items_start()
        .gap(theme::s8())
        .child(
            div()
                .text_token(theme::LARGE)
                .text_color(pal.text)
                .child(title.into()),
        )
        .child(
            div()
                .max_w(theme::r(560.0))
                .text_token(theme::BODY)
                .text_color(pal.muted)
                .child(says),
        )
        .when(!buttons.is_empty(), |el| {
            el.child(
                div()
                    .pt(theme::s12())
                    .flex()
                    .flex_wrap()
                    .gap(theme::s8())
                    .children(buttons),
            )
        })
        .into_any_element()
}

// ---- A word's own page -------------------------------------------------------------------

/// The way back, and what else you can do with the word at the other end.
pub fn spell_top(back: Button, hands: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .child(back)
        .child(div().flex().gap(theme::s4()).children(hands))
        .into_any_element()
}

/// The word, large, and what it does under it. A click changes them.
pub fn spell_words(
    word: &str,
    means: &str,
    pal: Palette,
    on_word: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_means: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_start()
        .gap(theme::s8())
        .child(
            div()
                .id("spell-word")
                .cursor_text()
                .text_token(theme::SPELL_WORD)
                .text_color(pal.text)
                .child(SharedString::from(word.to_string()))
                .on_click(on_word),
        )
        .child(
            div()
                .id("spell-means")
                .max_w(theme::r(760.0))
                .cursor_text()
                .text_token(theme::QUOTE.with_weight(FontWeight::NORMAL))
                .text_color(if means.is_empty() {
                    pal.muted
                } else {
                    pal.text.opacity(0.86)
                })
                .child(SharedString::from(if means.is_empty() {
                    "Say what it does".to_string()
                } else {
                    means.to_string()
                }))
                .on_click(on_means),
        )
        .into_any_element()
}

/// The same two while you write them, at the same size and in the same place.
pub fn spell_writing(
    word: &Entity<InputState>,
    means: &Entity<InputState>,
    pal: Palette,
    window: &Window,
) -> AnyElement {
    let line = theme::hairline(window);
    div()
        .w_full()
        .pb(theme::s16())
        .border_b(line)
        .border_color(pal.line_strong)
        .flex()
        .flex_col()
        .gap(theme::s8())
        .child(
            div()
                .w_full()
                .text_color(pal.text)
                .child(plain_input(word, theme::SPELL_WORD)),
        )
        .child(
            div()
                .w_full()
                .max_w(theme::r(760.0))
                .text_color(pal.text)
                .child(plain_input(
                    means,
                    theme::QUOTE.with_weight(FontWeight::NORMAL),
                )),
        )
        .into_any_element()
}

/// Copy, the tags, and the way to add one.
pub fn spell_tools(parts: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(theme::s8())
        .children(parts)
        .into_any_element()
}

/// A tag on a word's page. A click shows every word with it; its cross takes it off.
pub fn spell_tag(
    tag: &str,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_off: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = ElementId::Name(format!("spell-tag-{tag}").into());
    let (h, on_hover) = motion::hover(id.clone(), window, cx);
    let label = tag_label(tag);
    let tip = SharedString::from(format!("Every word tagged {label}"));
    raised(
        div()
            .id(id)
            .relative()
            .h(theme::ctl_height())
            .pl(theme::ctl_pad_x())
            .pr(theme::r(8.0))
            .rounded(theme::r_ctl())
            .flex()
            .items_center()
            .gap(theme::s4())
            .cursor_pointer()
            .text_token(theme::SMALL_MEDIUM)
            .text_color(pal.text),
        pal,
        window,
    )
    .bg(theme::mix(pal.control, pal.control_hi, h))
    .on_hover(on_hover)
    .on_click(on_click)
    .tooltip(move |_, cx| tooltip_view(tip.clone(), None, pal, cx))
    .child(SharedString::from(label))
    .child(
        div()
            .id(SharedString::from(format!("spell-tag-off-{tag}")))
            .size(theme::r(18.0))
            .rounded(theme::r_seg())
            .flex()
            .items_center()
            .justify_center()
            .hover(move |el| el.bg(pal.surface_hi))
            .on_click(move |ev, w, cx| {
                cx.stop_propagation();
                on_off(ev, w, cx)
            })
            .child(
                svg()
                    .path(assets::CLOSE)
                    .size(theme::r(10.0))
                    .text_color(theme::mix(pal.muted.opacity(0.55), pal.text, h)),
            ),
    )
    .into_any_element()
}

/// The field a new tag is typed in.
pub fn spell_tag_field(input: &Entity<InputState>, pal: Palette, window: &Window) -> AnyElement {
    div()
        .w(theme::r(150.0))
        .h(theme::ctl_height())
        .px(theme::ctl_pad_x())
        .rounded(theme::r_ctl())
        .flex()
        .items_center()
        .bg(pal.well)
        .border(theme::hairline(window))
        .border_color(pal.line_strong)
        .text_color(pal.text)
        .child(plain_input(input, theme::SMALL_MEDIUM))
        .into_any_element()
}

/// A picture on a word's page: a file, or one that waits for the word to be saved.
#[derive(Clone)]
pub enum SpellPicture {
    File(PathBuf, f32),
    Waiting(Arc<gpui::Image>),
}

pub type PictureMenu = Rc<dyn Fn(&usize, Point<Pixels>, &mut Window, &mut App)>;
pub type PicturePick = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

type AddHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// The word's pictures: the one you're on large, the others small under it, then where a new
/// one goes.
#[derive(IntoElement)]
pub struct SpellPictures {
    pub palette: Palette,
    pub pictures: Vec<SpellPicture>,
    pub at: usize,
    pub room_px: f32,
    pub on_pick: PicturePick,
    pub on_menu: PictureMenu,
    pub on_add: AddHandler,
}

impl RenderOnce for SpellPictures {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let room = self.room_px;
        let at = self.at.min(self.pictures.len().saturating_sub(1));
        let cols = ((room + 12.0) / 212.0).floor().clamp(2.0, 5.0);
        let small = ((room - 12.0 * (cols - 1.0)) / cols).min(230.0);
        let fill = |p: &SpellPicture, sharp: bool| match p {
            SpellPicture::File(path, _) if sharp => pictures::sharp(path.clone()),
            SpellPicture::File(path, _) => pictures::small(path.clone()),
            SpellPicture::Waiting(image) => pictures::pasted(image.clone()),
        };
        let menu = |el: Stateful<Div>, i: usize| {
            let on = self.on_menu.clone();
            el.on_mouse_down(MouseButton::Right, move |ev, w, cx| {
                cx.stop_propagation();
                on(&i, ev.position, w, cx)
            })
        };
        let large = self.pictures.get(at).map(|p| {
            let shape = match p {
                SpellPicture::File(_, shape) => *shape,
                SpellPicture::Waiting(_) => 0.6,
            };
            // As wide as the page and no taller than you can see; a tall one shows whole.
            let height = (room * shape).min(LARGE_PX);
            let whole = shape * room > LARGE_PX * 1.12 || matches!(p, SpellPicture::Waiting(_));
            menu(div().id("spell-large"), at)
                .map(|el| match p {
                    SpellPicture::File(path, _) => el.drags_out(one(path, "Picture")),
                    SpellPicture::Waiting(_) => el,
                })
                .relative()
                .w_full()
                .h(theme::r(height))
                .rounded(theme::r_card())
                .overflow_hidden()
                .bg(pal.surface)
                .child(
                    fill(p, true)
                        .size_full()
                        .rounded(theme::r_card())
                        .object_fit(if whole {
                            ObjectFit::Contain
                        } else {
                            ObjectFit::Cover
                        }),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(theme::r_card())
                        .border(theme::hairline(window))
                        .border_color(pal.line),
                )
        });
        let mut others = div().w_full().flex().flex_wrap().gap(theme::s12());
        for (i, p) in self.pictures.iter().enumerate().filter(|(i, _)| *i != at) {
            let pick = self.on_pick.clone();
            let el = menu(
                div().id(ElementId::NamedInteger("spell-small".into(), i as u64)),
                i,
            )
            .relative()
            .w(theme::r(small))
            .h(theme::r(small * 0.56))
            .rounded(theme::r(CORNER_PX))
            .overflow_hidden()
            .bg(pal.surface)
            .cursor_pointer()
            .on_click(move |_, w, cx| pick(&i, w, cx));
            others = others.child(match p {
                SpellPicture::File(path, _) => el
                    .drags_out(one(path, "Picture"))
                    .child(filled_picture(path.clone(), pal.shell, CORNER_PX, false))
                    .child(edge(pal, 0.0, window)),
                SpellPicture::Waiting(_) => el.child(
                    fill(p, false)
                        .size_full()
                        .rounded(theme::r(CORNER_PX))
                        .object_fit(ObjectFit::Cover),
                ),
            });
        }
        let add = self.on_add.clone();
        let none = self.pictures.is_empty();
        let well = div()
            .id("spell-well")
            .when(none, |el| {
                el.w_full()
                    .h(theme::r((room * 0.4).clamp(160.0, 300.0)))
                    .rounded(theme::r_card())
            })
            .when(!none, |el| {
                el.w(theme::r(small))
                    .h(theme::r(small * 0.56))
                    .rounded(theme::r(CORNER_PX))
            })
            .border(theme::hairline(window))
            .border_dashed()
            .border_color(pal.line_strong)
            .cursor_pointer()
            .hover(move |el| el.bg(pal.surface))
            .drag_over::<ExternalPaths>(move |el, _, _, _| {
                el.bg(pal.surface).border_color(pal.text)
            })
            .on_click(move |_, w, cx| add(w, cx))
            .flex()
            .items_center()
            .justify_center()
            .gap(theme::s8())
            .text_token(theme::SMALL_MEDIUM)
            .text_color(pal.muted)
            .child(
                svg()
                    .path(assets::PLUS)
                    .size(theme::icon_small())
                    .text_color(pal.muted),
            )
            .child(if none {
                "Drop or paste a picture, or click to pick one"
            } else {
                "Drop or paste"
            });
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s12())
            .children(large)
            .child(others.child(well))
    }
}

/// A quiet icon at the end of a word's top line.
pub fn spell_icon(
    id: &'static str,
    icon: &'static str,
    says: &'static str,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
    on: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    icon_button(SharedString::from(id), icon, pal, window, cx)
        .tooltip(move |_, cx| tooltip_view(says, None, pal, cx))
        .on_click(on)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(id: &str, shape: Option<f32>, means: &str) -> SpellFace {
        SpellFace {
            id: id.into(),
            word: id.into(),
            means: means.into(),
            tags: vec![],
            pictures: shape.map(|s| (PathBuf::from(id), s)).into_iter().collect(),
        }
    }

    #[test]
    fn the_wall_fills_its_room_and_ends_about_level() {
        for room in [240.0, 500.0, 600.0, 836.0, 945.0, 1108.0] {
            let w = widths(room);
            let all: f32 = w.iter().sum::<f32>() + ACROSS_PX * (w.len() - 1) as f32;
            assert!((all - room).abs() < 0.1, "{room}: {w:?}");
            assert!(w.iter().all(|c| *c > 200.0), "{room}: {w:?}");
        }
        let faces: Vec<SpellFace> = (0..30)
            .map(|i| {
                let shape = (i % 3 != 0).then_some(0.5 + (i % 5) as f32 * 0.2);
                face(&i.to_string(), shape, "Light you can see in the air.")
            })
            .collect();
        let w = widths(945.0);
        let columns = placed(&faces, &w);
        assert_eq!(columns[0][0], 0);
        let order: Vec<bool> = wall_order(faces.clone())
            .iter()
            .map(|f| f.pictures.is_empty())
            .collect();
        assert_eq!(&order[..5], [false, false, false, true, false]);
        let ends: Vec<f32> = columns
            .iter()
            .zip(&w)
            .map(|(c, w)| c.iter().map(|i| tall(&faces[*i], *w) + DOWN_PX).sum())
            .collect();
        let spread = ends.iter().cloned().fold(f32::MIN, f32::max)
            - ends.iter().cloned().fold(f32::MAX, f32::min);
        assert!(spread < 500.0, "{ends:?}");
    }

    #[test]
    fn a_tag_reads_like_a_name() {
        assert_eq!(tag_label("light"), "Light");
        assert_eq!(tag_label("3d"), "3D");
        assert_eq!(tag_label("ui"), "UI");
    }
}
