//! Quick Capture floating panel:
//! 600 wide, `raised`, `r-float`, `border-strong`, clipboard screenshot outlined in `accent`,
//! `heading` 16/24 title input, `read` 15/24 muted why input, 44 px footer with `Save as` and `in`.

use std::path::PathBuf;

use gpui::{
    App, ClickEvent, Entity, InteractiveElement, IntoElement, ObjectFit, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div, img,
    prelude::FluentBuilder, svg,
};
use gpui_component::input::{Input, InputState};

use crate::assets;
use crate::components::ClickHandler;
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
}

impl RenderOnce for CapturePanelView {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);
        let ctl = theme::CTL_MD;

        let body = div()
            .flex_1()
            .min_h_0()
            .p(theme::s4())
            .flex()
            .items_start()
            .gap(theme::s4())
            .when_some(self.screenshot, |el, shot_path| {
                el.child(
                    div()
                        .id("capture-screenshot-thumb")
                        .relative()
                        .flex_shrink_0()
                        .w(theme::capture_thumb_width())
                        .h(theme::capture_thumb_height())
                        .rounded(theme::r_ctl())
                        .border(theme::focus_ring_width())
                        .border_color(pal.accent)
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
                    .child(
                        div().text_token(theme::HEADING).text_color(pal.text).child(
                            Input::new(&self.title_input)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .p_0(),
                        ),
                    )
                    .child(
                        div()
                            .mt(theme::s1())
                            .text_token(theme::READ)
                            .text_color(pal.text_muted)
                            .child(
                                Input::new(&self.why_input)
                                    .appearance(false)
                                    .bordered(false)
                                    .focus_bordered(false)
                                    .p_0(),
                            ),
                    )
                    .when_some(self.error, |el, err| {
                        el.child(
                            div()
                                .mt(theme::s2())
                                .text_token(theme::UI)
                                .text_color(pal.danger)
                                .child(SharedString::from(err)),
                        )
                    }),
            );

        let save_as_btn = div()
            .id("capture-save-as")
            .h(ctl.height())
            .px(ctl.pad_x())
            .rounded(ctl.radius())
            .flex()
            .items_center()
            .gap(theme::s1())
            .cursor_pointer()
            .whitespace_nowrap()
            .hover(move |s| s.bg(pal.hover))
            .when_some(self.on_cycle_kind, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(
                div()
                    .text_token(ctl.text)
                    .text_color(pal.text_faint)
                    .child("Save as"),
            )
            .child(
                div()
                    .text_token(theme::UI_MEDIUM)
                    .text_color(pal.text)
                    .child(self.kind.label()),
            )
            .child(
                svg()
                    .path(assets::CHEVRON_DOWN)
                    .size(ctl.icon())
                    .text_color(pal.text_faint),
            );

        let profile_btn = div()
            .id("capture-in-profile")
            .h(ctl.height())
            .px(ctl.pad_x())
            .rounded(ctl.radius())
            .flex()
            .items_center()
            .gap(theme::s1())
            .cursor_pointer()
            .whitespace_nowrap()
            .hover(move |s| s.bg(pal.hover))
            .when_some(self.on_cycle_profile, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(
                div()
                    .text_token(ctl.text)
                    .text_color(pal.text_faint)
                    .child("in"),
            )
            .child(
                div()
                    .text_token(theme::UI_MEDIUM)
                    .text_color(pal.text)
                    .child(self.profile_title),
            )
            .child(
                svg()
                    .path(assets::CHEVRON_DOWN)
                    .size(ctl.icon())
                    .text_color(pal.text_faint),
            );

        let footer = div()
            .w_full()
            .h(theme::capture_footer_height())
            .px(theme::s2())
            .border_t(line)
            .border_color(pal.border)
            .flex()
            .items_center()
            .gap(theme::s1())
            .whitespace_nowrap()
            .child(save_as_btn)
            .child(profile_btn)
            .child(div().flex_1())
            .child(
                div()
                    .pr(theme::s2())
                    .flex()
                    .items_center()
                    .gap(theme::s1())
                    .text_token(theme::UI)
                    .text_color(pal.text_faint)
                    .child(div().text_color(pal.text_muted).child("Enter"))
                    .child("to save ·")
                    .child(div().text_color(pal.text_muted).child("Esc"))
                    .child("to close"),
            );

        div()
            .size_full()
            .bg(pal.raised)
            .border(line)
            .border_color(pal.border_strong)
            .rounded(theme::r_float())
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(body)
            .child(footer)
    }
}
