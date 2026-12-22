//! A note as it reads: its Markdown shown formatted, the sheet it's
//! written on, and the writing bar above it.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, FontStyle, FontWeight, HighlightStyle, InteractiveElement,
    InteractiveText, IntoElement, MouseButton, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, StyledText, UnderlineStyle, Window, div,
    prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::{
    ClickHandler, Link, LinkTone, Segmented, StrHandler, motion, tooltip_view,
};
use crate::markdown::{Block, BlockKind, Pen, Span, parse};
use crate::theme::{self, Palette, TextStyled};

/// Where in a note to write: the part, and the line in it when one was clicked.
pub type SpotHandler = Rc<dyn Fn(&(usize, Option<usize>), &mut Window, &mut App) + 'static>;
pub type PenHandler = Rc<dyn Fn(&Pen, &mut Window, &mut App) + 'static>;

/// One part of a note's text, formatted. Links open, a prompt copies, and anywhere else
/// starts writing there.
#[derive(IntoElement)]
pub struct Written {
    id: SharedString,
    palette: Palette,
    text: String,
    size: f32,
    part: usize,
    on_write: Option<SpotHandler>,
    on_link: Option<StrHandler>,
    on_copy: Option<StrHandler>,
}

impl Written {
    pub fn new(
        id: impl Into<SharedString>,
        palette: Palette,
        text: impl Into<String>,
        size: f32,
    ) -> Self {
        Self {
            id: id.into(),
            palette,
            text: text.into(),
            size,
            part: 0,
            on_write: None,
            on_link: None,
            on_copy: None,
        }
    }

    pub fn on_write(mut self, part: usize, f: Option<SpotHandler>) -> Self {
        self.part = part;
        self.on_write = f;
        self
    }

    pub fn on_link(mut self, f: Option<StrHandler>) -> Self {
        self.on_link = f;
        self
    }

    pub fn on_copy(mut self, f: Option<StrHandler>) -> Self {
        self.on_copy = f;
        self
    }

    /// A run of text with its looks. The links in it open.
    fn line(&self, at: usize, spans: &[Span]) -> AnyElement {
        let pal = self.palette;
        let mut text = String::new();
        let mut looks: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        let mut places = Vec::new();
        let mut urls = Vec::new();
        for s in spans {
            let from = text.len();
            text.push_str(&s.text);
            let range = from..text.len();
            if let Some(url) = &s.link {
                places.push(range.clone());
                urls.push(url.clone());
            }
            let look = HighlightStyle {
                color: (s.bold || s.code).then_some(pal.text),
                font_weight: s.bold.then_some(FontWeight::SEMIBOLD),
                font_style: s.italic.then_some(FontStyle::Italic),
                background_color: s.code.then_some(pal.well),
                underline: s.link.is_some().then(|| UnderlineStyle {
                    thickness: theme::rule_px(),
                    color: Some(pal.muted),
                    wavy: false,
                }),
                ..Default::default()
            };
            if look != HighlightStyle::default() {
                looks.push((range, look));
            }
        }
        let styled = StyledText::new(text).with_highlights(looks);
        match (&self.on_link, urls.is_empty()) {
            (Some(open), false) => {
                let open = open.clone();
                InteractiveText::new(
                    ElementId::NamedInteger(format!("{}-line", self.id).into(), at as u64),
                    styled,
                )
                .on_click(places, move |i, window, cx| {
                    if let Some(url) = urls.get(i) {
                        // Opening a link isn't asking to write on its line.
                        cx.stop_propagation();
                        open(url, window, cx);
                    }
                })
                .into_any_element()
            }
            _ => styled.into_any_element(),
        }
    }

    fn block(&self, at: usize, b: &Block, window: &mut Window, cx: &mut App) -> AnyElement {
        let pal = self.palette;
        let body = || self.line(at, &b.spans);
        let room = |factor: f32| theme::r(self.size * factor);
        match &b.kind {
            BlockKind::Heading(n) => {
                let (style, above) = if *n == 1 {
                    (theme::read_title(self.size), 1.0)
                } else {
                    (theme::read_heading(self.size), 0.8)
                };
                div()
                    .when(at > 0, |el| el.mt(room(above)))
                    .text_token(style)
                    .text_color(pal.text)
                    .child(body())
                    .into_any_element()
            }
            BlockKind::Text => div().child(body()).into_any_element(),
            BlockKind::Item(number, depth) => div()
                .flex()
                .pl(room(1.4 * (*depth).min(6) as f32))
                .child(
                    div()
                        .flex_shrink_0()
                        .min_w(room(1.4))
                        .pr(room(0.4))
                        .text_color(pal.muted)
                        .child(match number {
                            Some(n) => SharedString::from(format!("{n}.")),
                            None => SharedString::from("\u{2022}"),
                        }),
                )
                .child(div().flex_1().min_w_0().child(body()))
                .into_any_element(),
            BlockKind::Quote => div()
                .my(room(0.3))
                .pl(room(1.0))
                .border_l(theme::quote_bar())
                .border_color(pal.line_strong)
                .text_token(theme::read_quote(self.size))
                .text_color(pal.text)
                .child(body())
                .into_any_element(),
            BlockKind::Prompt => {
                let words = b.text();
                let copy = self.on_copy.clone();
                let id = ElementId::NamedInteger(format!("{}-copy", self.id).into(), at as u64);
                let (h, on_hover) = motion::hover(id.clone(), window, cx);
                div()
                    .my(room(0.3))
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(theme::s12())
                    .pl(theme::s20())
                    .pr(theme::s8())
                    .py(theme::s8())
                    .rounded(theme::r_row())
                    .bg(pal.well)
                    .border(theme::hairline(window))
                    .border_color(pal.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .py(theme::s8())
                            .text_token(theme::read_prompt(self.size))
                            .text_color(pal.text)
                            .child(SharedString::from(words.clone())),
                    )
                    .when_some(copy, |el, copy| {
                        el.child(
                            div()
                                .id(id)
                                .flex_shrink_0()
                                .px(theme::s12())
                                .py(theme::s4())
                                .rounded(theme::r_ctl())
                                .bg(theme::mix(pal.control, pal.control_hi, h))
                                .text_token(theme::SMALL_MEDIUM)
                                .text_color(pal.text)
                                .cursor_pointer()
                                .on_hover(on_hover)
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    copy(&words, window, cx);
                                })
                                .child("Copy"),
                        )
                    })
                    .into_any_element()
            }
            BlockKind::Rule => div()
                .my(room(0.6))
                .w_full()
                .h(theme::hairline(window))
                .bg(pal.line_strong)
                .into_any_element(),
        }
    }
}

impl RenderOnce for Written {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let blocks = parse(&self.text);
        let mut column = div()
            .w_full()
            .flex()
            .flex_col()
            .text_token(theme::read_text(self.size))
            .text_color(self.palette.ink);
        for (i, b) in blocks.iter().enumerate() {
            let el = self.block(i, b, window, cx);
            // Items of one list sit close; everything else has a line's breath between.
            let tight = i > 0
                && matches!(b.kind, BlockKind::Item(..))
                && matches!(blocks[i - 1].kind, BlockKind::Item(..));
            let write = self.on_write.clone();
            let spot = (self.part, Some(b.line));
            column = column.child(
                div()
                    .id(ElementId::NamedInteger(self.id.clone(), i as u64))
                    .w_full()
                    .when(i > 0, |el| {
                        el.pt(theme::r(self.size * if tight { 0.2 } else { 0.75 }))
                    })
                    .when_some(write, |el, write| {
                        el.cursor_text()
                            .on_click(move |_, window, cx| write(&spot, window, cx))
                    })
                    .child(el),
            );
        }
        column
    }
}

/// The sheet a note is written on, with one big round corner.
#[derive(IntoElement)]
pub struct NotePaper {
    palette: Palette,
    children: Vec<AnyElement>,
}

impl NotePaper {
    pub fn new(palette: Palette) -> Self {
        Self {
            palette,
            children: Vec::new(),
        }
    }

    pub fn child(mut self, el: impl IntoElement) -> Self {
        self.children.push(el.into_any_element());
        self
    }
}

impl RenderOnce for NotePaper {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let narrow = theme::layout_width(window) < theme::NARROW_WIDTH;
        note_width(
            div()
                .w_full()
                .min_h(theme::r(theme::PAPER_MIN_PX))
                .px(theme::paper_pad_x(narrow))
                .pt(theme::paper_pad_y(narrow))
                .pb(theme::paper_pad_y(narrow))
                .rounded(theme::r_paper())
                .rounded_tr(theme::r_paper_turned())
                .bg(pal.paper)
                .border(theme::hairline(window))
                .border_color(pal.line)
                .shadow(pal.shadow_paper(window))
                .flex()
                .flex_col()
                .children(self.children),
            narrow,
        )
    }
}

/// A note's name and the line under it. Clicking the name edits it.
#[derive(IntoElement)]
pub struct NoteTitle {
    palette: Palette,
    title: SharedString,
    line: SharedString,
    editor: Option<AnyElement>,
    on_edit: Option<ClickHandler>,
    place: Option<(String, ClickHandler)>,
}

impl NoteTitle {
    pub fn new(
        palette: Palette,
        title: impl Into<SharedString>,
        line: impl Into<SharedString>,
    ) -> Self {
        Self {
            palette,
            title: title.into(),
            line: line.into(),
            editor: None,
            on_edit: None,
            place: None,
        }
    }

    pub fn editor(mut self, editor: Option<AnyElement>) -> Self {
        self.editor = editor;
        self
    }

    pub fn on_edit(mut self, f: Option<ClickHandler>) -> Self {
        self.on_edit = f;
        self
    }

    /// What the note is about, and how to go there.
    pub fn place(mut self, place: Option<(String, ClickHandler)>) -> Self {
        self.place = place;
        self
    }
}

impl RenderOnce for NoteTitle {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let (title, on_edit) = (self.title, self.on_edit);
        let title = self.editor.unwrap_or_else(|| {
            div()
                .id("note-title")
                .w_full()
                .text_token(theme::DISPLAY)
                .text_color(pal.text)
                .when_some(on_edit, |el, f| {
                    el.cursor_text()
                        .on_click(move |ev, window, cx| f(ev, window, cx))
                })
                .child(title)
                .into_any_element()
        });
        div()
            .w_full()
            .pb(theme::s24())
            .flex()
            .flex_col()
            .gap(theme::s8())
            .child(title)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(theme::s16())
                    .text_token(theme::BODY)
                    .text_color(pal.muted)
                    .when_some(self.place, |el, (name, go)| {
                        el.child(
                            Link::new("note-place", format!("About {name}"), LinkTone::Strong, pal)
                                .style(theme::BODY)
                                .on_click(move |ev, window, cx| go(ev, window, cx)),
                        )
                    })
                    .child(self.line),
            )
    }
}

/// Centres something at the width of a note.
pub fn note_width(child: impl IntoElement, narrow: bool) -> impl IntoElement {
    div()
        .w_full()
        .px(theme::page_pad_x(narrow))
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(theme::r(theme::PAPER_MAX_PX))
                .child(child),
        )
}

/// What to do when you pick a new reading size.
type SizeHandler = Rc<dyn Fn(&f32, &mut Window, &mut App)>;
type MarksHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// The writing bar: Title, Heading or Text, then the marks, then how big it reads. What
/// you can do with the whole note sits at the right.
#[derive(IntoElement)]
pub struct PenBar {
    palette: Palette,
    style: Pen,
    on_pen: Option<PenHandler>,
    on_size: Option<SizeHandler>,
    marks: Option<(bool, MarksHandler)>,
    trailing: Vec<AnyElement>,
}

impl PenBar {
    pub fn new(palette: Palette, style: Pen) -> Self {
        Self {
            palette,
            style,
            on_pen: None,
            on_size: None,
            marks: None,
            trailing: Vec::new(),
        }
    }

    pub fn on_pen(mut self, f: PenHandler) -> Self {
        self.on_pen = Some(f);
        self
    }

    /// Smaller or bigger text, by this many steps.
    pub fn on_size(mut self, f: impl Fn(&f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_size = Some(Rc::new(f));
        self
    }

    /// Whether Markdown's marks show, and what to do when that's switched.
    pub fn on_marks(
        mut self,
        shown: bool,
        f: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.marks = Some((shown, Rc::new(f)));
        self
    }

    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing.push(el.into_any_element());
        self
    }
}

/// A key on the writing bar, quiet until pointed at.
fn pen_key(
    id: &'static str,
    face: AnyElement,
    tip: &'static str,
    keys: Option<&'static str>,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    let (h, on_hover) = motion::hover(id, window, cx);
    div()
        .id(id)
        .flex_shrink_0()
        .h(theme::ctl_height())
        .min_w(theme::ctl_height())
        .px(theme::s8())
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::r_ctl())
        .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
        .text_token(theme::SMALL_MEDIUM)
        .text_color(theme::mix(pal.muted, pal.text, h))
        .cursor_pointer()
        .on_hover(on_hover)
        .tooltip(move |_, cx| tooltip_view(tip, keys, pal, cx))
        .child(face)
}

impl RenderOnce for PenBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let narrow = theme::layout_width(window) < theme::NARROW_WIDTH;
        let word = |s: &'static str| SharedString::from(s).into_any_element();
        let icon = |path: &'static str| {
            svg()
                .path(path)
                .size(theme::icon_small())
                .text_color(pal.muted)
                .into_any_element()
        };
        let mut bar = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme::s4())
            .py(theme::s12())
            // The cursor stays in the text you're writing.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());
        if let Some(on_pen) = self.on_pen {
            let styles = [Pen::Title, Pen::Heading, Pen::Text];
            let press = on_pen.clone();
            bar = bar.child(
                div().mr(theme::s8()).child(
                    Segmented::new(
                        "pen-style",
                        vec!["Title".into(), "Heading".into(), "Text".into()],
                        styles.iter().position(|s| *s == self.style).unwrap_or(2),
                        pal,
                    )
                    .on_select(move |i: &usize, window, cx| {
                        if let Some(p) = styles.get(*i) {
                            press(p, window, cx);
                        }
                    }),
                ),
            );
            let marks = [
                (
                    "pen-bold",
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("B")
                        .into_any_element(),
                    "Bold",
                    Some("Ctrl+B"),
                    Pen::Bold,
                ),
                (
                    "pen-italic",
                    div().italic().child("I").into_any_element(),
                    "Italic",
                    Some("Ctrl+I"),
                    Pen::Italic,
                ),
                (
                    "pen-bullets",
                    icon(assets::BULLETS),
                    "List",
                    None,
                    Pen::Bullets,
                ),
                (
                    "pen-numbers",
                    icon(assets::NUMBERS),
                    "Numbered list",
                    None,
                    Pen::Numbers,
                ),
                ("pen-quote", word("Quote"), "Quote", None, Pen::Quote),
                (
                    "pen-prompt",
                    word("Prompt"),
                    "Text kept exactly as it is, with a Copy button",
                    None,
                    Pen::Prompt,
                ),
            ];
            for (id, face, tip, keys, pen) in marks {
                let press = on_pen.clone();
                bar = bar.child(
                    pen_key(id, face, tip, keys, pal, window, cx)
                        .on_click(move |_, window, cx| press(&pen, window, cx)),
                );
            }
        }
        if let Some(on_size) = self.on_size {
            for (id, face, tip, by) in [
                ("pen-smaller", "A\u{2212}", "Smaller text", -1.0),
                ("pen-bigger", "A+", "Bigger text", 1.0),
            ] {
                let on_size = on_size.clone();
                bar = bar.child(
                    pen_key(id, word(face), tip, None, pal, window, cx)
                        .on_click(move |_, window, cx| on_size(&by, window, cx)),
                );
            }
        }
        if let Some((shown, on_marks)) = self.marks {
            let (path, tip) = if shown {
                (assets::HIDE, "Hide the formatting marks")
            } else {
                (assets::EYE, "Show the formatting marks, such as # and **")
            };
            bar = bar.child(
                pen_key("pen-marks", icon(path), tip, None, pal, window, cx)
                    .on_click(move |_, window, cx| on_marks(&!shown, window, cx)),
            );
        }
        note_width(
            bar.child(div().flex_1()).child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme::s8())
                    .children(self.trailing),
            ),
            narrow,
        )
    }
}
