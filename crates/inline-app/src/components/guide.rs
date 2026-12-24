//! A profile as a guide made of your own words: its cover, how to work
//! as numbered steps, what you like beside what you don't, and the rules that always hold.
//! Projects use the cover too.

use std::path::PathBuf;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, StyledImage,
    Window, div, prelude::FluentBuilder, svg,
};

use crate::assets;
use crate::components::things::filled_picture;
use crate::components::{ClickHandler, focus_ring, keyboard_target, motion};
use crate::theme::{self, Palette, TextStyled};

/// The views of a place, as words along the foot of its cover: the one you're on is bright
/// with a bar under it. A place's parts read as parts of it, not as a switch beside it.
#[derive(IntoElement)]
pub struct PlaceTabs {
    id: SharedString,
    labels: Vec<SharedString>,
    selected: usize,
    palette: Palette,
    on_select: Option<TabHandler>,
}

type TabHandler = std::rc::Rc<dyn Fn(&usize, &mut Window, &mut App) + 'static>;

impl PlaceTabs {
    pub fn new(
        id: impl Into<SharedString>,
        labels: Vec<SharedString>,
        selected: usize,
        palette: Palette,
    ) -> Self {
        Self {
            id: id.into(),
            labels,
            selected,
            palette,
            on_select: None,
        }
    }

    pub fn on_select(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(std::rc::Rc::new(f));
        self
    }
}

impl RenderOnce for PlaceTabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let mut row = div().flex().items_end().gap(theme::s20()).flex_shrink_0();
        for (i, label) in self.labels.into_iter().enumerate() {
            let on = i == self.selected;
            let tab_id = ElementId::NamedInteger(self.id.clone(), i as u64);
            let (h, on_hover) = motion::hover(tab_id.clone(), window, cx);
            let cb = self.on_select.clone();
            row = row.child(
                keyboard_target(div().id(tab_id), pal, window)
                    .relative()
                    .pt(theme::s4())
                    .pb(theme::s12())
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .text_token(theme::BODY_MEDIUM)
                    .text_color(if on {
                        pal.text
                    } else {
                        theme::mix(pal.muted, pal.text, h)
                    })
                    .on_hover(on_hover)
                    .when_some(cb, |el, cb| {
                        el.on_click(move |_, window, cx| cb(&i, window, cx))
                    })
                    .child(label)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(theme::r(2.0))
                            .rounded_t(theme::r(1.0))
                            .bg(pal.text.opacity(if on { 1.0 } else { 0.0 })),
                    ),
            );
        }
        row
    }
}

/// The top of a profile or project: its name, when to use it, what you can do, and up to
/// three pictures you like at the right. Its band runs the page's width; what's in it keeps
/// to the guide's column, so the words start on the same edge as the page under them.
#[derive(IntoElement)]
pub struct Cover {
    palette: Palette,
    title: SharedString,
    prefix: Option<String>,
    line: SharedString,
    editor: Option<AnyElement>,
    on_edit: Option<ClickHandler>,
    actions: Vec<AnyElement>,
    /// Kept room after the actions for what another view of the place shows there, drawn
    /// as nothing: every view then wraps at the same width and keeps the same height.
    room: Vec<AnyElement>,
    /// At the far end of the name, on a low cover.
    beside: Option<AnyElement>,
    pictures: Vec<PathBuf>,
    low: bool,
    /// What kind of place it is, above its name: an icon and a word.
    kind: Option<(&'static str, &'static str)>,
    /// Its views, along the cover's foot.
    tabs: Option<AnyElement>,
}

impl Cover {
    pub fn new(
        palette: Palette,
        title: impl Into<SharedString>,
        line: impl Into<SharedString>,
    ) -> Self {
        Self {
            palette,
            title: title.into(),
            prefix: None,
            line: line.into(),
            editor: None,
            on_edit: None,
            actions: Vec::new(),
            room: Vec::new(),
            beside: None,
            pictures: Vec::new(),
            low: false,
            kind: None,
            tabs: None,
        }
    }

    /// Its views, along the foot of the cover, with the actions at the other end.
    pub fn tabs(mut self, tabs: impl IntoElement) -> Self {
        self.tabs = Some(tabs.into_any_element());
        self
    }

    /// Says what kind of place this is above its name, so a profile and a project never
    /// look alike: `Profile`, `Profile in UI`, `Project`.
    pub fn kind(mut self, icon: &'static str, word: &'static str) -> Self {
        self.kind = Some((icon, word));
        self
    }

    /// `UI / ` above a profile inside another.
    pub fn prefix(mut self, prefix: Option<String>) -> Self {
        self.prefix = prefix.filter(|p| !p.is_empty());
        self
    }

    pub fn editor(mut self, editor: Option<AnyElement>) -> Self {
        self.editor = editor;
        self
    }

    /// Clicking the line under the name edits it.
    pub fn on_edit(mut self, f: Option<ClickHandler>) -> Self {
        self.on_edit = f;
        self
    }

    pub fn action(mut self, el: impl IntoElement) -> Self {
        self.actions.push(el.into_any_element());
        self
    }

    /// Room for an action another view of this place shows: the element is laid out for its
    /// width and never drawn, clicked or reached with Tab.
    pub fn action_room(mut self, el: impl IntoElement) -> Self {
        self.room.push(el.into_any_element());
        self
    }

    pub fn pictures(mut self, pictures: Vec<PathBuf>) -> Self {
        self.pictures = pictures;
        self
    }

    /// Something about the place itself, at the far end of its name.
    pub fn beside(mut self, el: impl IntoElement) -> Self {
        self.beside = Some(el.into_any_element());
        self
    }

    /// A project's cover is one line high, so what's happening comes first.
    pub fn low(mut self) -> Self {
        self.low = true;
        self
    }
}

impl RenderOnce for Cover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let narrow = theme::layout_width(window) < theme::COVER_STRIP_FROM_PX;
        let (h, on_hover) = motion::hover("cover-line", window, cx);
        let editable = self.on_edit.is_some();
        let parent = self
            .prefix
            .map(|p| p.trim_end_matches([' ', '/']).to_string());
        let eyebrow = match (self.kind, parent) {
            (Some((icon, word)), parent) => Some(
                div()
                    .mb(theme::s4())
                    .flex()
                    .items_center()
                    .gap(theme::r(6.0))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_token(theme::SMALL_MEDIUM)
                    .text_color(pal.ink)
                    .child(
                        gpui::svg()
                            .flex_shrink_0()
                            .path(icon)
                            .size(theme::icon_small())
                            .text_color(pal.ink),
                    )
                    .child(SharedString::from(match parent {
                        Some(p) => format!("{word} in {p}"),
                        None => word.to_string(),
                    }))
                    .into_any_element(),
            ),
            (None, Some(p)) => Some(
                div()
                    .text_token(theme::BODY_MEDIUM)
                    .text_color(pal.ink)
                    .child(SharedString::from(p))
                    .into_any_element(),
            ),
            (None, None) => None,
        };
        let name = div().flex().flex_col().children(eyebrow).child(
            div()
                .text_token(if self.low || narrow {
                    theme::DISPLAY
                } else {
                    theme::COVER
                })
                .text_color(pal.text)
                .child(self.title),
        );
        let line = match self.editor {
            Some(editor) => Some(div().pt(theme::s8()).child(editor).into_any_element()),
            None if self.line.is_empty() => None,
            None => Some(
                div()
                    .id("cover-line")
                    .pt(theme::s8())
                    .text_token(theme::BODY)
                    .text_color(theme::mix(pal.ink, pal.text, h))
                    .when(editable, |el| el.cursor_text().on_hover(on_hover))
                    .when_some(self.on_edit, |el, f| {
                        el.on_click(move |ev: &ClickEvent, window, cx| f(ev, window, cx))
                    })
                    .child(self.line)
                    .into_any_element(),
            ),
        };
        // Beside the pictures the switches stay on one line, and the pictures give way.
        // A project's low cover moves its switches under its name as one group when there's
        // no room, so they never break apart either.
        let one_line = self.low || (!self.pictures.is_empty() && !narrow);
        let actions = (!self.actions.is_empty()).then(|| {
            div()
                .flex()
                .when(!one_line, |el| el.flex_wrap())
                .items_center()
                .gap(theme::s12())
                .children(self.actions)
                .children(self.room.into_iter().map(|r| div().invisible().child(r)))
        });
        // The band, and inside it the same column as the guide under it.
        let band = div()
            .w_full()
            .flex_shrink_0()
            .overflow_hidden()
            .rounded_tl(theme::r_page())
            .bg(pal.cover());
        let column = div()
            .w_full()
            .max_w(theme::r(theme::GUIDE_MAX_PX))
            .mx_auto()
            .px(theme::r(theme::COVER_PAD_PX))
            .flex();
        // With tabs, the actions move to the foot of the cover, at the far end from the tabs,
        // and the tabs sit on the cover's lower edge.
        let (actions, foot) = match self.tabs {
            Some(tabs) => (
                None,
                Some(
                    div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .items_end()
                        .justify_between()
                        .gap_x(theme::s16())
                        .child(tabs)
                        // One height for the actions on every view, whatever they hold: a
                        // switch's hairline border is taller than a button, and the tabs'
                        // underline and the body under the cover would move by it.
                        .children(actions.map(|a| a.h(theme::ctl_height()).mb(theme::s8()))),
                ),
            ),
            None => (actions, None),
        };
        let tabbed = foot.is_some();
        let pictures = self.pictures;
        if self.low {
            return band.child(
                column
                    .flex_col()
                    .pt(theme::s20())
                    .when(!tabbed, |el| el.pb(theme::s20()))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(theme::s16())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(theme::r(theme::COVER_WORDS_PX))
                                    .child(name)
                                    .children(line),
                            )
                            .children(self.beside)
                            .children(actions),
                    )
                    .when_some(foot, |el, f| el.child(div().pt(theme::s16()).child(f))),
            );
        }
        let strip = !pictures.is_empty() && !narrow;
        let top = div()
            .w_full()
            .flex()
            // Only pictures make the cover tall; words alone keep it as low as they are.
            .when(strip, |el| {
                el.min_h(theme::r(theme::COVER_PX - if tabbed { 48.0 } else { 0.0 }))
            })
            .child(
                div()
                    // The words and the switches keep their width; the pictures take what's left.
                    .when(strip, |el| el.flex_shrink_0())
                    .when(!strip, |el| el.flex_1())
                    .min_w_0()
                    .pt(theme::s32())
                    .when(!tabbed, |el| el.pb(theme::s24()))
                    .when(tabbed, |el| el.pb(theme::s12()))
                    .flex()
                    .flex_col()
                    .child(name)
                    .children(line)
                    .when(actions.is_some(), |el| {
                        el.child(
                            div()
                                .when(strip, |el| el.flex_1())
                                .min_h(theme::s20())
                                .flex_shrink_0(),
                        )
                    })
                    .children(actions),
            )
            .when(strip, |el| {
                el.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .pl(theme::s20())
                        .pt(theme::s20())
                        .when(!tabbed, |el| el.pb(theme::s20()))
                        .when(tabbed, |el| el.pb(theme::s12()))
                        .flex()
                        .justify_end()
                        .gap(theme::r(theme::WALL_GAP_PX))
                        .children(pictures.into_iter().take(3).map(|path| {
                            div()
                                .relative()
                                .flex_1()
                                .max_w(theme::r(theme::COVER_PICTURE_PX))
                                .overflow_hidden()
                                .rounded(theme::r_card())
                                .child(
                                    crate::pictures::small(path)
                                        .absolute()
                                        .inset_0()
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                        })),
                )
            });
        band.child(column.flex_col().child(top).children(foot))
    }
}

/// The column a guide sits in, under its cover.
pub fn guide_column(parts: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .max_w(theme::r(theme::GUIDE_MAX_PX))
        .mx_auto()
        .px(theme::r(theme::COVER_PAD_PX))
        .pt(theme::r(theme::COVER_PAD_PX))
        .flex()
        .flex_col()
        .gap(theme::r(theme::GUIDE_GAP_PX))
        .children(parts)
        .into_any_element()
}

/// A guide's words, in a column narrow enough to read: it starts on the same edge as the
/// cover's words and the page's other parts, and stops at a reading width.
pub fn reading_column(parts: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .max_w(theme::r(theme::GUIDE_MAX_PX))
        .mx_auto()
        .px(theme::r(theme::COVER_PAD_PX))
        .pt(theme::r(theme::GUIDE_READ_GAP_PX))
        .flex()
        .flex_col()
        .child(
            div()
                .w(theme::r(theme::GUIDE_READ_PX))
                .max_w_full()
                .flex()
                .flex_col()
                .gap(theme::r(theme::GUIDE_READ_GAP_PX))
                .children(parts),
        )
        .into_any_element()
}

/// The reading column's inside width in design px.
pub fn reading_width(window: &Window) -> f32 {
    guide_width(window).min(theme::GUIDE_READ_PX)
}

/// The guide column's inside width in design px, for laying cards out.
pub fn guide_width(window: &Window) -> f32 {
    theme::layout_width(window).min(theme::GUIDE_MAX_PX) - theme::COVER_PAD_PX * 2.0
}

/// A part of a guide: its name, then what's in it.
pub fn guide_part(
    label: impl Into<SharedString>,
    icon: Option<&'static str>,
    pal: Palette,
    body: impl IntoElement,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s12())
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme::s8())
                .text_token(theme::LEAD_STRONG)
                .text_color(pal.text)
                .when_some(icon, |el, path| {
                    el.child(
                        svg()
                            .path(path)
                            .size(theme::icon_small())
                            .flex_shrink_0()
                            .text_color(if path == assets::CLOSE {
                                pal.danger
                            } else {
                                pal.muted
                            }),
                    )
                })
                .child(label.into()),
        )
        .child(body)
        .into_any_element()
}

/// A part of a page you can add to: its name with the control for it at the right, a line on
/// what it's for, then what's in it.
pub fn kept_part(
    label: &'static str,
    says: &'static str,
    control: Option<AnyElement>,
    pal: Palette,
    body: AnyElement,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s12())
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::s16())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_token(theme::LEAD_STRONG)
                                .text_color(pal.text)
                                .child(label),
                        )
                        .child(
                            div()
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .child(says),
                        ),
                )
                .children(control.map(|c| div().flex_none().child(c))),
        )
        .child(body)
        .into_any_element()
}

/// Columns side by side, or under each other when they'd each be narrower than `min_px`.
pub fn side_by_side(columns: Vec<AnyElement>, min_px: f32, width_px: f32) -> AnyElement {
    let gap = theme::COVER_PAD_PX;
    let n = columns.len().max(1) as f32;
    let fits = (width_px - gap * (n - 1.0)) / n >= min_px;
    div()
        .w_full()
        .flex()
        .when(!fits, |el| el.flex_col())
        .gap(theme::r(gap))
        .children(columns.into_iter().map(|c| {
            div()
                .when(fits, |el| el.flex_1())
                .when(!fits, |el| el.w_full())
                .min_w_0()
                .child(c)
        }))
        .into_any_element()
}

/// Always, Never or Ask me first: its rules as lines, close together.
pub fn vow_lines(rows: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::r(2.0))
        .children(rows)
        .into_any_element()
}

/// Cards of what you said, one under another.
pub fn said_stack(cards: Vec<AnyElement>) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s12())
        .children(cards)
}

/// How a rule is drawn in a guide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleShape {
    /// A line in a list.
    Plain,
    /// A numbered step.
    Step(usize),
    /// Something you like, or don't: its picture and your words.
    Said { liked: bool },
    /// A rule that always holds, as a line with its mark: Always, Never or Ask me first. Its
    /// first line reads in full, the rest small and grey under it.
    Vow(Vow),
}

/// Which promise a rule is, and so its mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vow {
    Always,
    Never,
    Ask,
}

/// A rule's first line and the rest: the first line runs to the first colon or full stop
/// that has more after it. A rule of one sentence is all first line.
pub fn first_line(text: &str) -> (String, Option<String>) {
    let t = text.trim();
    for (i, c) in t.char_indices() {
        if c != ':' && c != '.' {
            continue;
        }
        let rest = &t[i + 1..];
        if !rest.starts_with(char::is_whitespace) || rest.trim().is_empty() {
            continue;
        }
        let first = if c == '.' { &t[..=i] } else { &t[..i] };
        let rest = rest.trim();
        let mut cs = rest.chars();
        let rest = match cs.next() {
            Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
            None => String::new(),
        };
        return (first.to_string(), Some(rest));
    }
    (t.to_string(), None)
}

/// One rule, drawn by its shape. Clicking it opens its details in place.
#[derive(IntoElement)]
pub struct GuideRule {
    pub id: SharedString,
    pub palette: Palette,
    pub shape: RuleShape,
    pub text: SharedString,
    pub said: Option<String>,
    pub picture: Option<PathBuf>,
    pub open: bool,
    pub focused: bool,
    /// The details, present while it's open or closing. A step's go under all the steps.
    pub opened: Option<AnyElement>,
    pub on_click: ClickHandler,
    /// Opens the picture itself, large, when there is one.
    pub on_picture: Option<ClickHandler>,
}

impl RenderOnce for GuideRule {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let id = ElementId::Name(self.id.clone());
        let (h, on_hover) = motion::hover(id.clone(), window, cx);
        let on = if self.open { 1.0 } else { h };
        let on_click = self.on_click;
        let on_picture = self.on_picture;
        let line = theme::hairline(window);
        let head = div()
            .id(id.clone())
            .w_full()
            .min_w_0()
            .cursor_pointer()
            .on_hover(on_hover)
            .on_click(move |ev: &ClickEvent, window, cx| on_click(ev, window, cx));
        let opened = self.opened.map(|body| {
            motion::reveal(
                ElementId::NamedChild(Box::new(id.clone()), "reveal".into()),
                self.open,
                body,
                window,
                cx,
            )
        });
        let focused = self.focused;
        match self.shape {
            // A numbered line, read top to bottom: its number in a narrow column, then the step.
            RuleShape::Step(n) => head
                .relative()
                .px(theme::s12())
                .py(theme::s8())
                .rounded(theme::r_row())
                .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, on))
                .flex()
                .items_start()
                .gap(theme::s16())
                .when(focused, |el| el.child(focus_ring(pal, theme::r_row())))
                .child(
                    div()
                        .flex_shrink_0()
                        .w(theme::r(22.0))
                        .text_token(theme::LEAD_STRONG)
                        .text_color(theme::mix(pal.muted, pal.text, on))
                        .child(SharedString::from(n.to_string())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_token(theme::LEAD.with_weight(FontWeight::NORMAL))
                        .text_color(pal.text)
                        .child(self.text),
                )
                .into_any_element(),
            RuleShape::Said { liked } => {
                let pictured = self.picture.is_some();
                let plain = !liked && !pictured;
                let (first, then) = match self.said {
                    Some(said) if !said.trim().eq_ignore_ascii_case(self.text.trim()) => (
                        SharedString::from(format!("\u{201c}{said}\u{201d}")),
                        Some(self.text),
                    ),
                    _ => (self.text, None),
                };
                div()
                    .relative()
                    .w_full()
                    .overflow_hidden()
                    .rounded(theme::r_card())
                    .border(line)
                    .border_color(theme::mix(
                        if plain { pal.line_strong } else { pal.line },
                        pal.muted,
                        on * 0.5,
                    ))
                    .when(!plain, |el| el.bg(pal.surface))
                    .when(focused, |el| el.child(focus_ring(pal, theme::r_card())))
                    .child(
                        head.pb(theme::s16())
                            .when_some(self.picture, |el, path| {
                                // The picture opens large; the words open the rule.
                                let pic_id =
                                    ElementId::NamedChild(Box::new(id.clone()), "picture".into());
                                el.child(
                                    div()
                                        .id(pic_id)
                                        .relative()
                                        .m(theme::s4())
                                        .h(theme::r(theme::SAID_PICTURE_PX))
                                        .cursor(gpui::CursorStyle::PointingHand)
                                        .when_some(on_picture, |el, f| {
                                            el.on_click(move |ev: &ClickEvent, window, cx| {
                                                cx.stop_propagation();
                                                f(ev, window, cx)
                                            })
                                        })
                                        .child(filled_picture(
                                            path,
                                            pal.surface,
                                            theme::CARD_PX - 4.0,
                                            !liked && h < 0.5,
                                        )),
                                )
                            })
                            .child(
                                div()
                                    .px(theme::s20())
                                    .pt(if pictured { theme::s12() } else { theme::s16() })
                                    .text_token(theme::QUOTE)
                                    .text_color(pal.text)
                                    .child(first),
                            )
                            .when_some(then, |el, t| {
                                el.child(
                                    div()
                                        .px(theme::s20())
                                        .pt(theme::s4())
                                        .text_token(theme::BODY)
                                        .text_color(pal.muted)
                                        .child(t),
                                )
                            }),
                    )
                    .when_some(opened, |el, o| el.child(div().px(theme::s20()).child(o)))
                    .into_any_element()
            }
            RuleShape::Vow(vow) => {
                let (first, rest) = first_line(&self.text);
                let (mark, tint) = match vow {
                    Vow::Always => (assets::CHECK, pal.ink),
                    Vow::Never => (assets::CLOSE, pal.danger),
                    Vow::Ask => (assets::INBOX, pal.muted),
                };
                div()
                    .relative()
                    .w_full()
                    .rounded(theme::r_row())
                    .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, on))
                    .when(focused, |el| el.child(focus_ring(pal, theme::r_row())))
                    .child(
                        head.px(theme::s12())
                            .py(theme::s8())
                            .flex()
                            .items_start()
                            .gap(theme::s12())
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .w(theme::r(16.0))
                                    .pt(theme::r(4.0))
                                    .child(
                                        svg().path(mark).size(theme::icon_small()).text_color(tint),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_token(theme::LEAD.with_weight(FontWeight::NORMAL))
                                            .text_color(pal.text)
                                            .child(SharedString::from(first)),
                                    )
                                    .when_some(rest, |el, t| {
                                        el.child(
                                            div()
                                                .pt(theme::r(2.0))
                                                .text_token(theme::SMALL)
                                                .text_color(pal.muted)
                                                .child(SharedString::from(t)),
                                        )
                                    }),
                            ),
                    )
                    .when_some(opened, |el, o| el.child(div().pl(theme::r(40.0)).child(o)))
                    .into_any_element()
            }
            RuleShape::Plain => div()
                .relative()
                .w_full()
                .border_t(line)
                .border_color(theme::mix(pal.line, pal.line_strong, on))
                .when(focused, |el| el.child(focus_ring(pal, theme::r_row())))
                .child(
                    head.py(theme::s12())
                        .text_token(theme::LEAD)
                        .text_color(theme::mix(pal.ink, pal.text, on))
                        .child(self.text),
                )
                .children(opened)
                .into_any_element(),
        }
    }
}

/// The numbered steps, one under another, with the open one's details under them.
#[derive(IntoElement)]
pub struct Steps {
    cards: Vec<AnyElement>,
    under: Vec<AnyElement>,
}

impl Steps {
    pub fn new(cards: Vec<AnyElement>) -> Self {
        Self {
            cards,
            under: Vec::new(),
        }
    }

    pub fn under(mut self, el: Vec<AnyElement>) -> Self {
        self.under = el;
        self
    }
}

impl RenderOnce for Steps {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::r(2.0))
            .children(self.cards)
            .children(self.under)
    }
}

#[cfg(test)]
mod first_lines {
    use super::first_line;

    #[test]
    fn a_rule_splits_at_its_first_colon_or_full_stop() {
        assert_eq!(
            first_line("Inflate plans: no extra phases."),
            ("Inflate plans".into(), Some("No extra phases.".into()))
        );
        assert_eq!(
            first_line("Give estimates in days. If size matters, say how many steps."),
            (
                "Give estimates in days.".into(),
                Some("If size matters, say how many steps.".into())
            )
        );
        assert_eq!(
            first_line("Commit secrets or .env files."),
            ("Commit secrets or .env files.".into(), None)
        );
        // A version number or a file name isn't a full stop.
        assert_eq!(first_line("Use v1.2 here"), ("Use v1.2 here".into(), None));
    }
}
