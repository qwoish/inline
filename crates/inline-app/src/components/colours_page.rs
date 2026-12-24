//! The Colours page: every colour you picked, by the project it's for, and the open one big
//! with the ways to write it.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Entity, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder, uniform_list,
};
use gpui_component::input::InputState;
use inline_core::Colour;

use crate::assets;
use crate::components::notes::Anchor;
use crate::components::shelves::{self, room_for};
use crate::components::{
    Button, ButtonKind, anchored, icon_button, keyboard_target, motion, plain_input, tooltip_view,
};
use crate::theme::{self, Palette, TextStyled};

const SWATCH_PX: f32 = 38.0;
/// The Copy it key at the end of a line.
const COPY_PX: f32 = 32.0;
const BIG_PX: f32 = 168.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColourEvent {
    /// One of the groups, by its place.
    Show(usize),
    ShelfMenu,
    Open(String),
    Close,
    /// Puts these words on the clipboard.
    Copy(String),
    ProjectMenu,
    Remove(String),
}

pub type ColourHandler = Rc<dyn Fn(&ColourEvent, &mut Window, &mut App)>;

/// A colour's own fill.
pub fn fill(c: &Colour) -> Hsla {
    let [r, g, b] = c.parts().map(|v| f32::from(v) / 255.0);
    gpui::Rgba { r, g, b, a: 1.0 }.into()
}

#[derive(IntoElement)]
pub struct ColoursPage {
    pub palette: Palette,
    pub groups: Vec<shelves::Group>,
    pub now: usize,
    pub rows: Rc<Vec<Colour>>,
    /// Projects by their folder's name, with their titles.
    pub projects: Rc<Vec<(String, String)>>,
    pub open: Option<(Colour, Entity<InputState>)>,
    pub list: UniformListScrollHandle,
    pub sheet: ScrollHandle,
    pub shelf_at: Anchor,
    pub project_at: Anchor,
    pub width_px: f32,
    pub on: ColourHandler,
}

/// A project's title, or its folder's name when it's gone.
pub fn title(projects: &[(String, String)], name: &str) -> String {
    let found = projects.iter().find(|(n, _)| n == name);
    found.map_or_else(|| name.to_string(), |(_, t)| t.clone())
}

/// A piece of the colour itself, with a rim so a dark one is seen on a dark page.
fn swatch(c: &Colour, pal: Palette, window: &Window) -> gpui::Div {
    div()
        .flex_none()
        .bg(fill(c))
        .border(theme::hairline(window))
        .border_color(pal.line_strong)
}

impl ColoursPage {
    fn does(&self, e: ColourEvent) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        let on = self.on.clone();
        move |_, w, cx| on(&e, w, cx)
    }

    fn list(&self, narrow: bool) -> AnyElement {
        let pal = self.palette;
        let body = if self.rows.is_empty() {
            shelves::nothing("None here yet.", pal)
        } else {
            let (rows, on, projects) = (self.rows.clone(), self.on.clone(), self.projects.clone());
            let open = self.open.as_ref().map(|(c, _)| c.id.clone());
            // The colour itself is on the left of the words, and Copy it on the right.
            let beside = SWATCH_PX + 12.0 + COPY_PX;
            let words = shelves::words_px(self.width_px, open.is_some(), beside);
            uniform_list("colour-list", rows.len(), move |range, window, cx| {
                range
                    .map(|i| {
                        let c = &rows[i];
                        let is_open = open.as_deref() == Some(c.id.as_str());
                        colour_row(c, (is_open, words), &projects, pal, &on, window, cx)
                    })
                    .collect()
            })
            .size_full()
            .track_scroll(self.list.clone())
            .into_any_element()
        };
        let shelf = narrow.then(|| {
            let now = self.groups.get(self.now);
            anchored(
                self.shelf_at.clone(),
                Button::new(
                    "colours-shelf",
                    now.map_or_else(String::new, |g| g.title.clone()),
                    pal,
                )
                .icon(assets::CHEVRON_DOWN)
                .keyboard()
                .on_click(self.does(ColourEvent::ShelfMenu)),
            )
        });
        shelves::list(shelf.into_iter().collect(), body, &self.list)
    }

    /// One way to write it: a click copies it.
    fn way(&self, words: String, window: &mut Window, cx: &mut App) -> AnyElement {
        let pal = self.palette;
        let id = SharedString::from(format!("colour-way-{words}"));
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        keyboard_target(div().id(id), pal, window)
            .w_full()
            .h(theme::r(40.0))
            .px(theme::s12())
            .rounded(theme::r_ctl())
            .bg(theme::mix(pal.well, pal.control, h))
            .border_color(pal.line)
            .flex()
            .items_center()
            .justify_between()
            .gap(theme::s12())
            .cursor_pointer()
            .on_hover(on_hover)
            .on_click(self.does(ColourEvent::Copy(words.clone())))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_token(theme::BODY)
                    .text_color(pal.text)
                    .child(SharedString::from(words)),
            )
            .child(
                div()
                    .flex_none()
                    .text_token(theme::SMALL)
                    .text_color(theme::mix(pal.muted, pal.text, h))
                    .child("Copy"),
            )
            .into_any_element()
    }

    fn opened(
        &self,
        c: &Colour,
        name: &Entity<InputState>,
        alone: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let pal = self.palette;
        let ways =
            [c.hex.clone(), c.rgb_words(), c.roblox_words()].map(|w| self.way(w, window, cx));
        let project = match &c.project {
            Some(p) => title(&self.projects, p),
            None => "None".into(),
        };
        let field = div()
            .w_full()
            .px(theme::s12())
            .py(theme::r(7.0))
            .rounded(theme::r_ctl())
            .bg(pal.well)
            .border(theme::hairline(window))
            .border_color(pal.line)
            .text_color(pal.text)
            .child(plain_input(name, theme::BODY));
        let inside = div()
            .when(alone, |el| {
                el.child(
                    div().pb(theme::s8()).flex().child(
                        Button::new("colour-back", "Back to the list", pal)
                            .kind(ButtonKind::Quiet)
                            .icon(assets::CHEVRON_LEFT)
                            .flush(true)
                            .keyboard()
                            .on_click(self.does(ColourEvent::Close)),
                    ),
                )
            })
            .child(
                swatch(c, pal, window)
                    .w_full()
                    .h(theme::r(BIG_PX))
                    .rounded(theme::r_panel()),
            )
            .child(
                div()
                    .pt(theme::s12())
                    .pb(theme::s12())
                    .flex()
                    .flex_col()
                    .gap(theme::r(6.0))
                    .children(ways),
            )
            .child(shelves::fact("Name", field, pal))
            .child(shelves::fact(
                "Project",
                div().flex().child(anchored(
                    self.project_at.clone(),
                    Button::new("colour-project", project, pal)
                        .icon(assets::CHEVRON_DOWN)
                        .keyboard()
                        .on_click(self.does(ColourEvent::ProjectMenu)),
                )),
                pal,
            ))
            .when(c.project.is_some(), |el| {
                el.child(
                    div()
                        .pt(theme::s4())
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child("Agents that start in this project are told about it."),
                )
            })
            .child(
                div().pt(theme::s16()).flex().child(
                    Button::new("colour-remove", "Remove", pal)
                        .keyboard()
                        .on_click(self.does(ColourEvent::Remove(c.id.clone()))),
                ),
            );
        shelves::sheet("colour-open", inside, &self.sheet, pal, window)
    }
}

impl RenderOnce for ColoursPage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let room = room_for(self.width_px);
        let only_open = !room.beside && self.open.is_some();
        let groups = room.groups.then(|| {
            let on = shelves::by_index(&self.on, |i| Some(ColourEvent::Show(i)));
            let (all, now, pal) = (&self.groups, self.now, self.palette);
            shelves::groups("colour-groups", all, now, pal, &on, window, cx)
        });
        let list = (!only_open).then(|| self.list(!room.groups));
        let open =
            (self.open.as_ref()).map(|(c, name)| self.opened(c, name, only_open, window, cx));
        shelves::three(self.width_px, groups, list, open)
    }
}

/// `words`: how wide its name may be, in design px.
fn colour_row(
    c: &Colour,
    (open, words): (bool, f32),
    projects: &[(String, String)],
    pal: Palette,
    on: &ColourHandler,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (go, copy) = (on.clone(), on.clone());
    let (e, hex) = (ColourEvent::Open(c.id.clone()), c.hex.clone());
    let id = SharedString::from(format!("colour-{}", c.id));
    // Its name, or the colour itself until it has one.
    let (name, mut under) = match c.name.is_empty() {
        true => (c.hex.clone(), Vec::new()),
        false => (c.name.clone(), vec![c.hex.clone()]),
    };
    under.extend(c.project.as_ref().map(|p| title(projects, p)));
    let cut = |t: &str, style| SharedString::from(theme::cut_to(t, style, words, window));
    let name = cut(&name, theme::BODY_STRONG);
    let under = cut(&under.join(" \u{00B7} "), theme::SMALL);
    let key = icon_button(
        SharedString::from(format!("colour-copy-{}", c.id)),
        assets::COPY,
        pal,
        window,
        cx,
    );
    let row = shelves::line(id, open, pal, move |_, w, cx| go(&e, w, cx), window, cx)
        .flex()
        .items_center()
        .gap(theme::s12());
    shelves::line_room()
        .child(
            row.child(
                swatch(c, pal, window)
                    .size(theme::r(SWATCH_PX))
                    .rounded(theme::r_ctl()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_token(theme::BODY_STRONG)
                            .text_color(pal.text)
                            .child(name),
                    )
                    .when(!under.is_empty(), |el| {
                        el.child(
                            div()
                                .truncate()
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .child(under),
                        )
                    }),
            )
            .child(
                key.tooltip(move |_, cx| tooltip_view("Copy it", None, pal, cx))
                    // The row under it isn't pressed too.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        copy(&ColourEvent::Copy(hex.clone()), w, cx)
                    }),
            ),
        )
        .into_any_element()
}
