//! Quick capture: your words as the title, set large; the why under it; a
//! clipboard screenshot framed in `line-strong`; a footer with `Snip`, `Save as`, `in` and
//! `Save`.

use std::path::PathBuf;

use gpui::{
    App, ClickEvent, ElementId, Entity, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div, img,
    prelude::FluentBuilder, svg,
};
use gpui_component::input::InputState;

use crate::assets;
use crate::components::{Button, ButtonKind, ClickHandler, motion};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureKind {
    Dislike,
    Like,
    Never,
    Always,
    Memory,
    Reference,
}

impl CaptureKind {
    pub const ALL: [CaptureKind; 6] = [
        CaptureKind::Dislike,
        CaptureKind::Like,
        CaptureKind::Never,
        CaptureKind::Always,
        CaptureKind::Memory,
        CaptureKind::Reference,
    ];

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|k| *k == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn label(self) -> &'static str {
        match self {
            CaptureKind::Dislike => "Dislike",
            CaptureKind::Like => "Like",
            CaptureKind::Never => "Never",
            CaptureKind::Always => "Always",
            CaptureKind::Memory => "Memory",
            CaptureKind::Reference => "Reference",
        }
    }
}

#[derive(IntoElement)]
pub struct CapturePanelView {
    palette: Palette,
    title_input: Entity<InputState>,
    why_input: Entity<InputState>,
    screenshot: Option<PathBuf>,
    kind: CaptureKind,
    profile_title: SharedString,
    error: Option<String>,
    on_cycle_kind: Option<ClickHandler>,
    on_cycle_profile: Option<ClickHandler>,
    on_clear_screenshot: Option<ClickHandler>,
    on_snip: Option<ClickHandler>,
    on_save: Option<ClickHandler>,
}

impl CapturePanelView {
    pub fn new(
        palette: Palette,
        title_input: Entity<InputState>,
        why_input: Entity<InputState>,
        kind: CaptureKind,
        profile_title: impl Into<SharedString>,
    ) -> Self {
        Self {
            palette,
            title_input,
            why_input,
            screenshot: None,
            kind,
            profile_title: profile_title.into(),
            error: None,
            on_cycle_kind: None,
            on_cycle_profile: None,
            on_clear_screenshot: None,
            on_snip: None,
            on_save: None,
        }
    }

    pub fn screenshot(mut self, path: Option<PathBuf>) -> Self {
        self.screenshot = path;
        self
    }

    pub fn error(mut self, err: Option<String>) -> Self {
        self.error = err.filter(|s| !s.trim().is_empty());
        self
    }

    pub fn on_cycle_kind(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_cycle_kind = Some(Box::new(f));
        self
    }

    pub fn on_cycle_profile(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_cycle_profile = Some(Box::new(f));
        self
    }

    pub fn on_clear_screenshot(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_clear_screenshot = Some(Box::new(f));
        self
    }

    pub fn on_snip(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_snip = Some(Box::new(f));
        self
    }

    pub fn on_save(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_save = Some(Box::new(f));
        self
    }
}

/// A footer choice: a `muted` word, the value in `text` 500, and a chevron. Clicking cycles.
fn choice(
    id: &'static str,
    word: &'static str,
    value: SharedString,
    pal: Palette,
    on_click: Option<ClickHandler>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let (h, on_hover) = motion::hover(ElementId::Name(id.into()), window, cx);
    div()
        .id(id)
        .h(theme::ctl_height())
        .px(theme::s8())
        .rounded(theme::r_ctl())
        .flex()
        .items_center()
        .gap(theme::s4())
        .cursor_pointer()
        .whitespace_nowrap()
        .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
        .on_hover(on_hover)
        .when_some(on_click, |el, f| {
            el.on_click(move |ev, window, cx| f(ev, window, cx))
        })
        .child(
            div()
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .child(word),
        )
        .child(
            div()
                .text_token(theme::SMALL_MEDIUM)
                .text_color(pal.text)
                .child(value),
        )
        .child(
            svg()
                .path(assets::CHEVRON_DOWN)
                .size(theme::ctl_icon())
                .text_color(pal.muted),
        )
}

impl RenderOnce for CapturePanelView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);

        let body = div()
            .flex_1()
            .min_h_0()
            .px(theme::s20())
            .pt(theme::s20())
            .pb(theme::s16())
            .flex()
            .items_start()
            .gap(theme::s16())
            .when_some(self.screenshot, |el, shot_path| {
                el.child(
                    div()
                        .id("capture-screenshot-thumb")
                        .flex_shrink_0()
                        .w(theme::capture_thumb_width())
                        .h(theme::capture_thumb_height())
                        .rounded(theme::r_ctl())
                        .border(line)
                        .border_color(pal.line_strong)
                        .overflow_hidden()
                        .cursor_pointer()
                        .when_some(self.on_clear_screenshot, |thumb, f| {
                            thumb.on_click(move |ev, window, cx| f(ev, window, cx))
                        })
                        .child(img(shot_path).size_full().object_fit(ObjectFit::Cover)),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme::s4())
                    .child(div().text_token(theme::SAID).text_color(pal.text).child(
                        crate::components::plain_input(&self.title_input, theme::SAID),
                    ))
                    .child(
                        div()
                            .text_token(theme::BODY)
                            .text_color(pal.muted)
                            .child(crate::components::plain_input(&self.why_input, theme::BODY)),
                    )
                    .when_some(self.error, |el, err| {
                        el.child(
                            div()
                                .mt(theme::s4())
                                .text_token(theme::SMALL)
                                .text_color(pal.danger)
                                .child(SharedString::from(err)),
                        )
                    }),
            );

        let footer = div()
            .w_full()
            .h(theme::capture_footer_height())
            // `Snip` starts the row: its label lands on the body's 20 px left edge.
            .pl(theme::s8())
            .pr(theme::s12())
            .border_t(line)
            .border_color(pal.line)
            .flex()
            .items_center()
            .gap(theme::s4())
            .whitespace_nowrap()
            .child(
                Button::new("capture-snip", "Snip", pal)
                    .kind(ButtonKind::Quiet)
                    .tooltip("Snip part of the screen and attach it", None)
                    .on_click_opt(self.on_snip),
            )
            .child(choice(
                "capture-save-as",
                "Save as",
                self.kind.label().into(),
                pal,
                self.on_cycle_kind,
                window,
                cx,
            ))
            .child(choice(
                "capture-in-profile",
                "in",
                self.profile_title,
                pal,
                self.on_cycle_profile,
                window,
                cx,
            ))
            .child(div().flex_1())
            .child(
                div()
                    .mr(theme::s12())
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child("Esc to close"),
            )
            .child(
                Button::new("capture-save", "Save", pal)
                    .kind(ButtonKind::Main)
                    .on_click_opt(self.on_save),
            );

        div()
            .size_full()
            .bg(pal.float)
            .border(line)
            .border_color(pal.line_strong)
            .rounded(theme::r_window())
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(body)
            .child(footer)
    }
}
