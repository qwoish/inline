//! Needs you on Home, the command box and the Projects title list.

use gpui::{
    AnimationExt, AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};

use crate::components::{Button, ButtonKind, ClickHandler, Link, LinkTone, StrHandler, motion};
use crate::needs::ProjectRow;
use crate::theme::{self, Palette, TextStyled};

/// A block heading (`Profiles`, `Projects`, `Disliked`, `Liked`, …) above its content.
pub fn block_heading(label: impl Into<SharedString>, pal: Palette) -> AnyElement {
    div()
        .mb(theme::heading_gap())
        .text_token(theme::SMALL_STRONG)
        .text_color(pal.muted)
        .child(label.into())
        .into_any_element()
}

pub const FIX_NOTE: &str = "Inline never changes git or gh itself.";
pub const FIX_PASS: &str = " Run these, and the next agent's check will pass.";

/// The commands that fix something, for you to run.
#[derive(IntoElement)]
pub struct FixBox {
    id: ElementId,
    palette: Palette,
    commands: Vec<String>,
    note: SharedString,
    on_copy: Option<ClickHandler>,
}

impl FixBox {
    pub fn new(id: impl Into<ElementId>, palette: Palette, commands: Vec<String>) -> Self {
        Self {
            id: id.into(),
            palette,
            commands,
            note: format!("{FIX_NOTE}{FIX_PASS}").into(),
            on_copy: None,
        }
    }

    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = note.into();
        self
    }

    /// Puts `Copy commands` at the end of the note (where there's no button row for it).
    pub fn on_copy(mut self, f: ClickHandler) -> Self {
        self.on_copy = Some(f);
        self
    }
}

impl RenderOnce for FixBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        // A long command wraps; the gap keeps each command apart from the next.
        let mut lines = div().flex().flex_col().gap(theme::s4());
        for c in self.commands {
            lines = lines.child(
                div()
                    .text_token(theme::CODE)
                    .text_color(pal.text)
                    .child(SharedString::from(c)),
            );
        }
        let copy = self.on_copy.map(|f| {
            Link::new("fix-copy", "Copy commands", LinkTone::Muted, pal)
                .style(theme::SMALL_MEDIUM)
                .on_click(f)
        });
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s8())
            .child(
                div()
                    .w_full()
                    .py(theme::cmd_box_pad_y())
                    .px(theme::cmd_box_pad_x())
                    .rounded(theme::r_panel())
                    .bg(pal.shell)
                    .border(theme::hairline(window))
                    .border_color(pal.line)
                    .child(lines),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .gap_x(theme::s12())
                    .child(
                        div()
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child(self.note),
                    )
                    .when_some(copy, |el, c| el.child(c)),
            )
            // Opens in place over `t-open`.
            .with_animation(self.id, motion::animation(theme::T_OPEN_MS, cx), |el, t| {
                el.opacity(t)
            })
    }
}

/// Needs you on Home: always one slim waiting strip at rest so Profiles
/// lead Home; when several items wait, `Show all <count>` expands every row in place.
#[derive(IntoElement)]
pub struct ProjectList {
    palette: Palette,
    rows: Vec<ProjectRow>,
    problems: Vec<String>,
    on_open: Option<StrHandler>,
    on_add: Option<ClickHandler>,
}

impl ProjectList {
    pub fn new(palette: Palette, rows: Vec<ProjectRow>) -> Self {
        Self {
            palette,
            rows,
            problems: Vec::new(),
            on_open: None,
            on_add: None,
        }
    }

    /// Project files that couldn't be read, one muted line each under the list.
    pub fn problems(mut self, problems: Vec<String>) -> Self {
        self.problems = problems;
        self
    }

    pub fn on_add(mut self, f: ClickHandler) -> Self {
        self.on_add = Some(f);
        self
    }

    pub fn on_open(mut self, f: StrHandler) -> Self {
        self.on_open = Some(f);
        self
    }
}

pub const NO_PROJECTS: &str = "No projects yet. Add a folder to start one.";

impl RenderOnce for ProjectList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let narrow = theme::layout_width(window) < theme::NARROW_WIDTH;
        let mut list = div().flex().flex_col();
        if self.rows.is_empty() && self.problems.is_empty() {
            list = list.child(
                div()
                    .py(theme::row_pad_y())
                    .text_token(theme::BODY)
                    .text_color(pal.muted)
                    .child(NO_PROJECTS),
            );
        }
        for (i, row) in self.rows.into_iter().enumerate() {
            let id = ElementId::NamedInteger("home-project".into(), i as u64);
            let (h, on_hover) = motion::hover(id.clone(), window, cx);
            let cb = self.on_open.clone();
            let name = row.name.clone();
            list = list.child(
                div()
                    .id(id)
                    .mx(-theme::row_pad_x())
                    .px(theme::row_pad_x())
                    .py(theme::row_pad_y())
                    .rounded(theme::r_row())
                    .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                    .cursor_pointer()
                    .on_hover(on_hover)
                    .when(cb.is_some(), |el| super::keyboard_target(el, pal, window))
                    .when_some(cb, |el, cb| {
                        el.on_click(move |_, window, cx| cb(&name, window, cx))
                    })
                    .child(
                        div()
                            .w_full()
                            .text_token(theme::BODY)
                            .text_color(pal.text)
                            .truncate()
                            .child(SharedString::from(row.title)),
                    ),
            );
        }
        for p in self.problems {
            list = list.child(
                div()
                    .py(theme::row_pad_y())
                    .text_token(theme::BODY)
                    .text_color(pal.muted)
                    .child(SharedString::from(p)),
            );
        }
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(block_heading("Projects", pal))
                    .when_some(self.on_add, |el, add| {
                        el.child(
                            Button::new("add-project", "Add project", pal)
                                .keyboard()
                                .kind(ButtonKind::Quiet)
                                .on_click_opt(Some(add)),
                        )
                    }),
            )
            .child(
                div()
                    .w_full()
                    .px(theme::sheet_pad_x(narrow))
                    .py(theme::s12())
                    .rounded(theme::r_card())
                    .bg(pal.surface)
                    .border(theme::hairline(window))
                    .border_color(pal.edge)
                    .child(list),
            )
    }
}
