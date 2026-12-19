//! Needs you on Home and the command box.

use gpui::{
    AnimationExt, AnyElement, App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, div, prelude::FluentBuilder,
};

use crate::components::{ClickHandler, Link, LinkTone, motion};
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
                    .bg(pal.well)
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
