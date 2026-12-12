//! Needs you on Home, the command box and the Projects title list.

use gpui::{
    AnimationExt, AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};

use crate::components::{
    Button, ButtonKind, ClickHandler, Link, LinkTone, StrHandler, WaitingLine, count_word, motion,
    sentence_case,
};
use crate::needs::{NEEDS_SHOWN, NeedItem, NeedTarget, ProjectRow};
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
pub struct NeedsYou {
    palette: Palette,
    items: Vec<NeedItem>,
    expanded: bool,
    open_fix: Option<String>,
    on_toggle_expand: Option<ClickHandler>,
    on_action: Option<StrHandler>,
    on_copy: Option<StrHandler>,
    on_open: Option<StrHandler>,
}

impl NeedsYou {
    pub fn new(
        palette: Palette,
        items: Vec<NeedItem>,
        expanded: bool,
        open_fix: Option<String>,
    ) -> Self {
        Self {
            palette,
            items,
            expanded,
            open_fix,
            on_toggle_expand: None,
            on_action: None,
            on_copy: None,
            on_open: None,
        }
    }

    pub fn on_toggle_expand(mut self, f: ClickHandler) -> Self {
        self.on_toggle_expand = Some(f);
        self
    }

    /// The item's first action, by key: open the request or profile, or show the fix.
    pub fn on_action(mut self, f: StrHandler) -> Self {
        self.on_action = Some(f);
        self
    }

    pub fn on_copy(mut self, f: StrHandler) -> Self {
        self.on_copy = Some(f);
        self
    }

    /// `Open Current` or reminder `Done`, by key.
    pub fn on_open(mut self, f: StrHandler) -> Self {
        self.on_open = Some(f);
        self
    }
}

fn key_handler(cb: &Option<StrHandler>, key: &str) -> Option<ClickHandler> {
    let cb = cb.clone()?;
    let key = key.to_string();
    Some(Box::new(move |_, window, cx| cb(&key, window, cx)))
}

impl RenderOnce for NeedsYou {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let narrow = theme::layout_width(window) < theme::NARROW_WIDTH;
        let n = self.items.len();
        let Some(first) = self.items.first() else {
            return div().into_any_element();
        };

        // Slim waiting strip at the top (always one calm line at rest).
        let first_open = self.open_fix.as_deref() == Some(first.key.as_str());
        let first_action = if first_open && !self.expanded {
            "Hide the fix"
        } else {
            first.action.as_str()
        };
        let mut strip_line =
            WaitingLine::new(pal, first.strip_sentence.clone(), first_action.to_string());
        if let Some(f) = key_handler(&self.on_action, &first.key) {
            strip_line = strip_line.on_action(f);
        }
        if n == 1 {
            if matches!(first.target, NeedTarget::Note(_))
                && let (Some(label), Some(f)) = (
                    first.open_label.clone(),
                    key_handler(&self.on_open, &first.key),
                )
            {
                strip_line = strip_line.second(label, f);
            }
        } else if let Some(toggle) = self.on_toggle_expand {
            let label = if self.expanded {
                "Hide".to_string()
            } else {
                format!("Show all {}", count_word(n))
            };
            strip_line = strip_line.second(label, toggle);
        }

        let strip_fix = (!self.expanded && first_open && !first.commands.is_empty()).then(|| {
            let mut b = FixBox::new("need-fix-0", pal, first.commands.clone());
            if let Some(f) = key_handler(&self.on_copy, &first.key) {
                b = b.on_copy(f);
            }
            b
        });

        let strip = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s12())
            .py(theme::strip_pad_y())
            .px(theme::strip_pad_x())
            .rounded(theme::r_panel())
            .bg(pal.surface)
            .border(line)
            .border_color(pal.edge)
            .child(strip_line)
            .when_some(strip_fix, |el, f| el.child(f));

        if n <= 1 || !self.expanded {
            return strip.into_any_element();
        }

        // Expanded rows: headings sit above each item on the same left edge (never a side column).
        let mut sheet = div()
            .w_full()
            .px(theme::sheet_pad_x(narrow))
            .py(theme::sheet_pad_y())
            .rounded(theme::r_card())
            .bg(pal.surface)
            .border(line)
            .border_color(pal.edge)
            .flex()
            .flex_col();

        for (i, item) in self.items.iter().take(NEEDS_SHOWN).enumerate() {
            let open = self.open_fix.as_deref() == Some(item.key.as_str());
            let is_account = matches!(item.target, NeedTarget::Account(_));
            let label = if open {
                "Hide the fix"
            } else {
                item.action.as_str()
            };
            let mut acts = div().flex().flex_wrap().gap(theme::s8()).mt(theme::s12());
            acts = acts.child(
                Button::new(
                    ElementId::NamedInteger("need-act".into(), i as u64),
                    label.to_string(),
                    pal,
                )
                .kind(if i == 0 {
                    ButtonKind::Main
                } else {
                    ButtonKind::Default
                })
                .on_click_opt(key_handler(&self.on_action, &item.key)),
            );
            if open && is_account {
                acts = acts.child(
                    Button::new(
                        ElementId::NamedInteger("need-copy".into(), i as u64),
                        "Copy commands",
                        pal,
                    )
                    .kind(ButtonKind::Quiet)
                    .on_click_opt(key_handler(&self.on_copy, &item.key)),
                );
            }
            if let Some(open_label) = &item.open_label {
                acts = acts.child(
                    Button::new(
                        ElementId::NamedInteger("need-open".into(), i as u64),
                        open_label.clone(),
                        pal,
                    )
                    .kind(ButtonKind::Quiet)
                    .on_click_opt(key_handler(&self.on_open, &item.key)),
                );
            }
            let fix = (open && !item.commands.is_empty()).then(|| {
                div().mt(theme::s12()).child(FixBox::new(
                    ElementId::NamedInteger("need-fix".into(), i as u64),
                    pal,
                    item.commands.clone(),
                ))
            });
            sheet = sheet.child(
                div()
                    .w_full()
                    .py(theme::part_pad_y())
                    .when(i > 0, |el| el.border_t(line).border_color(pal.line))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .mb(theme::s4())
                            .text_token(theme::SMALL_STRONG)
                            .text_color(pal.muted)
                            .child(SharedString::from(item.heading.clone())),
                    )
                    .child(
                        div()
                            .text_token(theme::BODY_MEDIUM)
                            .text_color(pal.text)
                            .child(SharedString::from(item.sentence.clone())),
                    )
                    .when_some(item.detail.clone(), |el, d| {
                        el.child(
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.muted)
                                .child(SharedString::from(d)),
                        )
                    })
                    .when_some(fix, |el, f| el.child(f))
                    .child(acts),
            );
        }

        let more = n.saturating_sub(NEEDS_SHOWN);
        div()
            .flex()
            .flex_col()
            .gap(theme::s12())
            .child(strip)
            .child(sheet)
            .when(more > 0, |el| {
                el.child(
                    div()
                        .text_token(theme::SMALL)
                        .text_color(pal.muted)
                        .child(sentence_case(&format!(
                            "{} more waiting.",
                            count_word(more)
                        ))),
                )
            })
            .into_any_element()
    }
}

/// Home's Projects: a quiet title list.
#[derive(IntoElement)]
pub struct ProjectList {
    palette: Palette,
    rows: Vec<ProjectRow>,
    problems: Vec<String>,
    on_open: Option<StrHandler>,
}

impl ProjectList {
    pub fn new(palette: Palette, rows: Vec<ProjectRow>) -> Self {
        Self {
            palette,
            rows,
            problems: Vec::new(),
            on_open: None,
        }
    }

    /// Project files that couldn't be read, one muted line each under the list.
    pub fn problems(mut self, problems: Vec<String>) -> Self {
        self.problems = problems;
        self
    }

    pub fn on_open(mut self, f: StrHandler) -> Self {
        self.on_open = Some(f);
        self
    }
}

pub const NO_PROJECTS: &str =
    "No projects yet. Run inl project draft in a repo's folder, then check what it wrote.";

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
            .child(block_heading("Projects", pal))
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
