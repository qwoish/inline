//! Snip & mark up's toolbar and versions strip: the tools as one
//! segmented control, four colour dots, Undo, then Copy and Save as at the right end.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, Entity, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, StyledImage,
    Window, div, prelude::FluentBuilder, px,
};

use crate::components::tool_page::read_colour;
use crate::components::{Button, ButtonKind, Segmented, float_panel, plain_input};
use crate::theme::{self, Palette, TextStyled};
use gpui_component::input::InputState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveChoice {
    Note,
    Liked,
    Dislike,
    Version,
}

type IndexHandler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;
type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type SaveHandler = Rc<dyn Fn(&SaveChoice, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct MarkupToolbar {
    palette: Palette,
    tools: Vec<SharedString>,
    tool: usize,
    colours: Vec<String>,
    colour: usize,
    can_undo: bool,
    menu_open: bool,
    busy: bool,
    on_tool: Option<IndexHandler>,
    on_colour: Option<IndexHandler>,
    on_undo: Option<Click>,
    on_copy: Option<Click>,
    on_menu: Option<Click>,
    on_save: Option<SaveHandler>,
}

impl MarkupToolbar {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        palette: Palette,
        tools: Vec<SharedString>,
        tool: usize,
        colours: Vec<String>,
        colour: usize,
        can_undo: bool,
        menu_open: bool,
        busy: bool,
    ) -> Self {
        Self {
            palette,
            tools,
            tool,
            colours,
            colour,
            can_undo,
            menu_open,
            busy,
            on_tool: None,
            on_colour: None,
            on_undo: None,
            on_copy: None,
            on_menu: None,
            on_save: None,
        }
    }
    pub fn on_tool(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_tool = Some(Rc::new(f));
        self
    }
    pub fn on_colour(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_colour = Some(Rc::new(f));
        self
    }
    pub fn on_undo(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_undo = Some(Rc::new(f));
        self
    }
    pub fn on_copy(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_copy = Some(Rc::new(f));
        self
    }
    pub fn on_menu(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_menu = Some(Rc::new(f));
        self
    }
    pub fn on_save(mut self, f: impl Fn(&SaveChoice, &mut Window, &mut App) + 'static) -> Self {
        self.on_save = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for MarkupToolbar {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let mut tools = Segmented::new("markup-tools", self.tools, self.tool, pal);
        if let Some(f) = self.on_tool {
            tools = tools.on_select(move |i, w, cx| f(i, w, cx));
        }
        let mut dots = div().flex().items_center().gap(theme::s4());
        for (i, c) in self.colours.iter().enumerate() {
            let fill = read_colour(c).unwrap_or(pal.text);
            let on = i == self.colour;
            let f = self.on_colour.clone();
            dots = dots.child(
                div()
                    .id(ElementId::NamedInteger("markup-colour".into(), i as u64))
                    .size(theme::r(28.0))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .border_2()
                    .border_color(if on { pal.text } else { pal.text.opacity(0.0) })
                    .child(
                        div()
                            .size(theme::r(18.0))
                            .rounded_full()
                            .bg(fill)
                            .border(theme::hairline(window))
                            .border_color(pal.line_strong),
                    )
                    .when_some(f, |el, f| el.on_click(move |_, w, cx| f(&i, w, cx))),
            );
        }
        let mut undo = Button::new("markup-undo", "Undo", pal).kind(ButtonKind::Quiet);
        if let (Some(f), true) = (self.on_undo, self.can_undo) {
            undo = undo.on_click(move |e, w, cx| f(e, w, cx));
        }
        let mut copy = Button::new("markup-copy", "Copy", pal);
        if let Some(f) = self.on_copy {
            copy = copy.on_click(move |e, w, cx| f(e, w, cx));
        }
        let mut save = Button::new(
            "markup-save",
            if self.busy {
                "Saving…"
            } else {
                "Save as ▾"
            },
            pal,
        )
        .kind(ButtonKind::Main);
        if let (Some(f), false) = (self.on_menu, self.busy) {
            save = save.on_click(move |e, w, cx| f(e, w, cx));
        }
        let mut end = div()
            .relative()
            .ml_auto()
            .flex()
            .items_center()
            .gap(theme::s8())
            .child(copy)
            .child(save);
        if self.menu_open {
            let mut menu = float_panel(pal, window)
                .id("markup-save-menu")
                .absolute()
                .top(theme::r(40.0))
                .right_0()
                .w(theme::menu_width())
                .p(theme::menu_pad())
                .flex()
                .flex_col();
            let items = [
                (SaveChoice::Note, "Add to a note…"),
                (SaveChoice::Liked, "Thing I like"),
                (SaveChoice::Dislike, "Dislike in a profile…"),
                (SaveChoice::Version, "Just keep this version"),
            ];
            for (k, (choice, label)) in items.into_iter().enumerate() {
                let f = self.on_save.clone();
                if choice == SaveChoice::Version {
                    menu = menu.child(
                        div()
                            .my(theme::s4())
                            .h(theme::hairline(window))
                            .bg(pal.line),
                    );
                }
                menu = menu.child(
                    div()
                        .id(ElementId::NamedInteger("markup-save-item".into(), k as u64))
                        .h(theme::menu_row_height())
                        .px(theme::s12())
                        .rounded(theme::r_ctl())
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_token(theme::SMALL)
                        .text_color(pal.text)
                        .hover(|s| s.bg(pal.surface_hi))
                        .child(label)
                        .when_some(f, |el, f| el.on_click(move |_, w, cx| f(&choice, w, cx))),
                );
            }
            end = end.child(menu);
        }
        div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(theme::s12())
            .child(tools)
            .child(dots)
            .child(undo)
            .child(end)
    }
}

pub struct VersionThumb {
    pub label: String,
    pub path: PathBuf,
    pub current: bool,
}

/// The original and every saved version, small, newest last. Picking one opens its marks.
#[derive(IntoElement)]
pub struct Versions {
    palette: Palette,
    thumbs: Vec<VersionThumb>,
    on_pick: Option<IndexHandler>,
}

impl Versions {
    pub fn new(palette: Palette, thumbs: Vec<VersionThumb>) -> Self {
        Self {
            palette,
            thumbs,
            on_pick: None,
        }
    }
    pub fn on_pick(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Versions {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let mut row = div().flex().flex_row().flex_wrap().gap(theme::s12());
        for (i, t) in self.thumbs.into_iter().enumerate() {
            let f = self.on_pick.clone();
            row = row.child(
                div()
                    .id(ElementId::NamedInteger("markup-version".into(), i as u64))
                    .flex()
                    .flex_col()
                    .gap(theme::s4())
                    .cursor_pointer()
                    .child(
                        div()
                            .w(px(160.))
                            .h(px(100.))
                            .rounded(theme::r_ctl())
                            .overflow_hidden()
                            .border(if t.current {
                                px(2.)
                            } else {
                                theme::hairline(window)
                            })
                            .border_color(if t.current {
                                pal.accent
                            } else {
                                pal.line_strong
                            })
                            .child(
                                crate::pictures::small(t.path)
                                    .size_full()
                                    .object_fit(ObjectFit::Cover),
                            ),
                    )
                    .child(
                        div()
                            .text_token(if t.current {
                                theme::SMALL_MEDIUM
                            } else {
                                theme::SMALL
                            })
                            .text_color(if t.current { pal.text } else { pal.muted })
                            .child(SharedString::from(t.label)),
                    )
                    .when_some(f, |el, f| el.on_click(move |_, w, cx| f(&i, w, cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(theme::s8())
            .child(
                div()
                    .text_token(theme::SMALL_MEDIUM)
                    .text_color(pal.muted)
                    .child("Versions"),
            )
            .child(row)
    }
}

/// The small field a text mark is typed into, on the picture where it will go.
pub fn mark_text_field(input: &Entity<InputState>, pal: Palette) -> AnyElement {
    div()
        .min_w(theme::r(160.0))
        .px(theme::s8())
        .py(theme::s4())
        .rounded(theme::r_ctl())
        .bg(pal.well)
        .border_1()
        .border_color(pal.accent)
        .child(plain_input(input, theme::BODY))
        .into_any_element()
}

/// A one-line field that takes the rest of a row.
pub fn row_field(input: &Entity<InputState>, pal: Palette) -> AnyElement {
    div()
        .flex_1()
        .min_w(theme::r(240.0))
        .px(theme::ctl_pad_x())
        .py(theme::input_pad_y())
        .rounded(theme::r_ctl())
        .bg(pal.well)
        .border_1()
        .border_color(pal.line_strong)
        .child(plain_input(input, theme::BODY))
        .into_any_element()
}
