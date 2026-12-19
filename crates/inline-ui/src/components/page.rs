//! Page parts: the scrolling column with its page-change
//! motion, the header with modes and one main button, the sheet with side headings, and the
//! waiting sentence.

use gpui::{
    AnyElement, App, FontWeight, HighlightStyle, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, StyledText, Window,
    div, prelude::FluentBuilder,
};
use gpui_component::scroll::Scrollbar;

use crate::components::{ClickHandler, Link, LinkTone, motion};
use crate::theme::{self, Palette, TextStyled};

/// The line at the top of a page that runs edge to edge (Saved, Tools): its name, then what
/// you can do there, at the right.
#[derive(IntoElement)]
pub struct PageTop {
    palette: Palette,
    title: SharedString,
    before: Option<AnyElement>,
    beside: Vec<AnyElement>,
    children: Vec<AnyElement>,
}

impl PageTop {
    pub fn new(palette: Palette, title: impl Into<SharedString>) -> Self {
        Self {
            palette,
            title: title.into(),
            before: None,
            beside: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Ahead of the name: the way back to the page this one came from.
    pub fn before(mut self, el: impl IntoElement) -> Self {
        self.before = Some(el.into_any_element());
        self
    }

    /// Next to the name, such as which part of the page is showing.
    pub fn beside(mut self, el: impl IntoElement) -> Self {
        self.beside.push(el.into_any_element());
        self
    }

    pub fn child(mut self, el: impl IntoElement) -> Self {
        self.children.push(el.into_any_element());
        self
    }
}

impl RenderOnce for PageTop {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .w_full()
            .px(theme::r(theme::PAGE_EDGE_PX))
            .pt(theme::s20())
            .pb(theme::s16())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme::s12())
            .children(self.before)
            .child(
                div()
                    .mr(theme::s8())
                    .text_token(theme::TITLE)
                    .text_color(self.palette.text)
                    .child(self.title),
            )
            .children(self.beside)
            .child(div().flex_1())
            .children(self.children)
    }
}

/// The centred page column (max 1000) inside a scroll area. It never animates, so only what
/// you clicked changes.
#[derive(IntoElement)]
pub struct PageFrame {
    scroll_handle: ScrollHandle,
    wide: bool,
    gap: bool,
    children: Vec<AnyElement>,
}

impl PageFrame {
    pub fn new(scroll_handle: ScrollHandle) -> Self {
        Self {
            scroll_handle,
            wide: false,
            gap: true,
            children: Vec::new(),
        }
    }

    /// Edge to edge, with no column: covers, walls and shelves.
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = AnyElement>) -> Self {
        self.children.extend(children);
        self
    }
}

impl RenderOnce for PageFrame {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let narrow = theme::layout_width(window) < theme::NARROW_WIDTH;
        let wide = self.wide;
        let column = div()
            .relative()
            .w_full()
            .when(!wide, |el| {
                el.max_w(theme::column_max_width())
                    .mx_auto()
                    .pt(theme::page_pad_top())
            })
            .pb(theme::page_pad_bottom())
            .flex()
            .flex_col()
            .when(self.gap && !wide, |el| el.gap(theme::block_gap()))
            .children(self.children);

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .id("page-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .when(!wide, |el| el.px(theme::page_pad_x(narrow)))
                    .child(column),
            )
            .child(Scrollbar::vertical(&self.scroll_handle))
    }
}

/// Title (`display`), the "when" line under it, and on the right the page's modes and its
/// one main button.
#[derive(IntoElement)]
pub struct PageHeader {
    palette: Palette,
    parent_prefix: Option<String>,
    title: SharedString,
    when: Option<SharedString>,
    when_editor: Option<AnyElement>,
    on_edit_when: Option<ClickHandler>,
    title_editor: Option<AnyElement>,
    on_edit_title: Option<ClickHandler>,
    trailing: Vec<AnyElement>,
}

impl PageHeader {
    pub fn new(palette: Palette, title: impl Into<SharedString>) -> Self {
        Self {
            palette,
            parent_prefix: None,
            title: title.into(),
            when: None,
            when_editor: None,
            on_edit_when: None,
            title_editor: None,
            on_edit_title: None,
            trailing: Vec::new(),
        }
    }

    /// Muted `UI / ` prefix for a child profile title.
    pub fn parent_prefix(mut self, prefix: Option<String>) -> Self {
        self.parent_prefix = prefix;
        self
    }

    pub fn when(mut self, when: impl Into<SharedString>) -> Self {
        let w: SharedString = when.into();
        self.when = (!w.is_empty()).then_some(w);
        self
    }

    pub fn when_editor(mut self, editor: Option<AnyElement>) -> Self {
        self.when_editor = editor;
        self
    }

    pub fn on_edit_when(mut self, f: Option<ClickHandler>) -> Self {
        self.on_edit_when = f;
        self
    }

    /// The title as an input, while it's being edited (a note's title).
    pub fn title_editor(mut self, editor: Option<AnyElement>) -> Self {
        self.title_editor = editor;
        self
    }

    /// Clicking the title edits it.
    pub fn on_edit_title(mut self, f: Option<ClickHandler>) -> Self {
        self.on_edit_title = f;
        self
    }

    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing.push(el.into_any_element());
        self
    }
}

impl RenderOnce for PageHeader {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let editable = self.on_edit_when.is_some();
        let (h, on_hover) = motion::hover("page-when-line", window, cx);
        let title_editable = self.on_edit_title.is_some();
        let (th, on_title_hover) = motion::hover("page-title", window, cx);
        let title = match self.title_editor {
            Some(ed) => ed,
            None => {
                let title_content: AnyElement = match self.parent_prefix {
                    Some(prefix) if !prefix.is_empty() => {
                        let full = format!("{prefix}{}", self.title);
                        let len = prefix.len();
                        StyledText::new(full)
                            .with_highlights(vec![(
                                0..len,
                                HighlightStyle {
                                    color: Some(pal.muted),
                                    font_weight: Some(FontWeight::MEDIUM),
                                    ..Default::default()
                                },
                            )])
                            .into_any_element()
                    }
                    _ => self.title.into_any_element(),
                };
                div()
                    .id("page-title")
                    .text_token(theme::DISPLAY)
                    .text_color(if title_editable {
                        theme::mix(pal.text, pal.muted, th * 0.35)
                    } else {
                        pal.text
                    })
                    .when(title_editable, |d| d.cursor_text().on_hover(on_title_hover))
                    .when_some(self.on_edit_title, |d, f| {
                        d.on_click(move |ev, window, cx| f(ev, window, cx))
                    })
                    .child(title_content)
                    .into_any_element()
            }
        };
        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(theme::s4())
            .child(title)
            .when_some(self.when_editor, |el, ed| el.child(ed))
            .when_some(self.when, |el, when| {
                el.child(
                    div()
                        .id("page-when-line")
                        .text_token(theme::BODY)
                        .text_color(if editable {
                            theme::mix(pal.muted, pal.text, h)
                        } else {
                            pal.muted
                        })
                        .when(editable, |d| d.cursor_text().on_hover(on_hover))
                        .when_some(self.on_edit_when, |d, f| {
                            d.on_click(move |ev, window, cx| f(ev, window, cx))
                        })
                        .child(when),
                )
            });

        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap(theme::s16())
            .child(left)
            .when(!self.trailing.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(theme::s8())
                        .pb(theme::s4())
                        .children(self.trailing),
                )
            })
    }
}

/// One group in a sheet: a side heading and its rows.
pub struct SheetGroup {
    pub heading: Option<SharedString>,
    pub rows: Vec<AnyElement>,
}

impl SheetGroup {
    pub fn new(heading: impl Into<SharedString>, rows: Vec<AnyElement>) -> Self {
        Self {
            heading: Some(heading.into()),
            rows,
        }
    }
}

/// The `surface` sheet holding a page's groups, each with its side heading.
/// Below 640 wide, headings stack above their rows.
#[derive(IntoElement)]
pub struct Sheet {
    palette: Palette,
    groups: Vec<SheetGroup>,
    /// Inside a panel this wide (design px), which is its frame: no card of its own.
    inside: Option<f32>,
}

impl Sheet {
    pub fn new(palette: Palette) -> Self {
        Self {
            palette,
            groups: Vec::new(),
            inside: None,
        }
    }

    /// Drawn straight onto a panel of this width instead of on a card of its own.
    pub fn inside(mut self, width_px: f32) -> Self {
        self.inside = Some(width_px);
        self
    }

    pub fn group(mut self, group: SheetGroup) -> Self {
        if !group.rows.is_empty() {
            self.groups.push(group);
        }
        self
    }

    pub fn groups(mut self, groups: impl IntoIterator<Item = SheetGroup>) -> Self {
        for g in groups {
            self = self.group(g);
        }
        self
    }
}

impl RenderOnce for Sheet {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let width = theme::layout_width(window);
        let narrow = width < theme::NARROW_WIDTH;
        let sheet_inner = match self.inside {
            Some(w) => w,
            None => theme::column_width_for(width) - if narrow { 40.0 } else { 64.0 },
        };
        let stacked = sheet_inner < theme::SHEET_STACK_WIDTH;

        let mut sheet = div().w_full().flex().flex_col();
        if self.inside.is_none() {
            sheet = sheet
                .px(theme::sheet_pad_x(narrow))
                .py(theme::sheet_pad_y())
                .rounded(theme::r_card())
                .bg(pal.surface)
                .border(line)
                .border_color(pal.edge);
        }

        for (i, group) in self.groups.into_iter().enumerate() {
            let heading = group.heading.map(|h| {
                div()
                    .text_token(theme::SMALL_STRONG)
                    .text_color(pal.muted)
                    .when(!stacked, |el| {
                        el.w(theme::side_heading_width())
                            .flex_shrink_0()
                            .pt(theme::side_heading_nudge())
                    })
                    .when(stacked, |el| el.pb(theme::s4()))
                    .child(h)
            });
            let rows = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .children(group.rows);
            let body = div()
                .w_full()
                .py(theme::group_pad_y())
                .when(i > 0, |el| el.border_t(line).border_color(pal.line))
                .flex()
                .when(stacked, |el| el.flex_col())
                .when(!stacked, |el| el.flex_row().gap(theme::s32()))
                .when_some(heading, |el, h| el.child(h))
                .child(rows);
            sheet = sheet.child(body);
        }
        sheet
    }
}

/// The one sentence about what's waiting, with its one action. Home's strip
/// puts it on a `surface` (`NeedsYou`); on a profile page it sits on the page.
#[derive(IntoElement)]
pub struct WaitingLine {
    palette: Palette,
    sentence: SharedString,
    action: SharedString,
    accent: bool,
    on_action: Option<ClickHandler>,
}

impl WaitingLine {
    pub fn new(
        palette: Palette,
        sentence: impl Into<SharedString>,
        action: impl Into<SharedString>,
    ) -> Self {
        Self {
            palette,
            sentence: sentence.into(),
            action: action.into(),
            accent: true,
            on_action: None,
        }
    }

    /// `Done` in Review is quiet; `Review them` is the accent.
    pub fn accent(mut self, accent: bool) -> Self {
        self.accent = accent;
        self
    }

    pub fn on_action(
        mut self,
        f: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_action = Some(Box::new(f));
        self
    }
}

impl RenderOnce for WaitingLine {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(theme::s12())
            .child(
                div()
                    .text_token(theme::BODY_MEDIUM)
                    .text_color(pal.text)
                    .child(self.sentence),
            )
            .child(
                Link::new(
                    "waiting-action",
                    self.action,
                    if self.accent {
                        LinkTone::Accent
                    } else {
                        LinkTone::Muted
                    },
                    pal,
                )
                .style(theme::BODY_MEDIUM)
                .on_click_opt(self.on_action),
            )
    }
}

/// One section on a profile's Rules page: heading directly above its
/// rows on the same left edge, with subtle hairlines between rows and no heavy box around them.
#[derive(IntoElement)]
pub struct ProfileSection {
    palette: Palette,
    heading: SharedString,
    rows: Vec<AnyElement>,
}

impl ProfileSection {
    pub fn new(palette: Palette, heading: impl Into<SharedString>, rows: Vec<AnyElement>) -> Self {
        Self {
            palette,
            heading: heading.into(),
            rows,
        }
    }
}

impl RenderOnce for ProfileSection {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let mut list = div()
            .w_full()
            .min_w_0()
            .max_w(theme::rules_max_width())
            .flex()
            .flex_col();
        // A row's hover box takes the place of the lines on both sides of it, so no line
        // shows through it or sticks out beside it.
        let mut hovers = Vec::with_capacity(self.rows.len());
        for i in 0..self.rows.len() {
            hovers.push(motion::hover(
                gpui::ElementId::Name(format!("section-{}-{i}", self.heading).into()),
                window,
                cx,
            ));
        }
        let near: Vec<f32> = (0..hovers.len())
            .map(|i| {
                let above = if i > 0 { hovers[i - 1].0 } else { 0.0 };
                hovers[i].0.max(above)
            })
            .collect();
        for ((i, row), (_, on_hover)) in self.rows.into_iter().enumerate().zip(hovers) {
            list = list.child(
                div()
                    .id(gpui::ElementId::Name(
                        format!("section-{}-{i}", self.heading).into(),
                    ))
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .on_hover(on_hover)
                    .when(i > 0, |el| {
                        el.border_t(line)
                            .border_color(pal.line.opacity(pal.line.a * (1.0 - near[i])))
                    })
                    .child(row),
            );
        }
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .mb(theme::s8())
                    .text_token(theme::SMALL_STRONG)
                    .text_color(pal.muted)
                    .child(self.heading),
            )
            .child(list)
    }
}

/// One sentence where the content would be.
pub fn empty_state(sentence: impl Into<SharedString>, palette: Palette) -> AnyElement {
    let sentence = sentence.into();
    div()
        .text_token(theme::BODY)
        .text_color(palette.muted)
        .child(sentence)
        .into_any_element()
}
