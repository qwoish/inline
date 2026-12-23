//! Quick capture: your words as the title, set large; the why under it; a
//! clipboard screenshot framed in `line-strong`; a footer with `Snip`, `Save as`, the second
//! choice (`in`, `about`, `to agents in` or `to`) and `Save`. Each choice opens a `float`
//! menu upward from it.

use std::sync::Arc;

use gpui::{
    App, ClickEvent, ElementId, Entity, Image, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, StyledImage,
    Window, div, prelude::FluentBuilder, svg,
};
use gpui_component::input::InputState;

use crate::assets;
use crate::components::profile_menu::float_panel;
use crate::components::{Anchor, Button, ButtonKind, ClickHandler, IndexHandler, motion};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureKind {
    Dislike,
    Like,
    Never,
    Always,
    Memory,
    Reference,
    /// A note about a project or profile, or a loose one.
    Note,
    /// A letter to agents in a project or profile.
    Letter,
    /// A dated entry at the end of a note.
    AddToNote,
    Website,
    SavedPicture,
}

impl CaptureKind {
    pub const ALL: [CaptureKind; 11] = [
        CaptureKind::Dislike,
        CaptureKind::Like,
        CaptureKind::Never,
        CaptureKind::Always,
        CaptureKind::Memory,
        CaptureKind::Reference,
        CaptureKind::Note,
        CaptureKind::Letter,
        CaptureKind::AddToNote,
        CaptureKind::Website,
        CaptureKind::SavedPicture,
    ];

    /// Goes into a profile (`in`): the first six.
    pub fn is_profile_item(self) -> bool {
        !matches!(
            self,
            CaptureKind::Note
                | CaptureKind::Letter
                | CaptureKind::AddToNote
                | CaptureKind::Website
                | CaptureKind::SavedPicture
        )
    }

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
            CaptureKind::Note => "Note",
            CaptureKind::Letter => "Letter",
            CaptureKind::AddToNote => "Add to a note",
            CaptureKind::Website => "Website",
            CaptureKind::SavedPicture => "Thing I like",
        }
    }
}

/// One row of a capture menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuRow {
    pub label: String,
    /// Children indent, as in the profile menu.
    pub depth: usize,
    /// The current choice, with a check.
    pub current: bool,
    /// Draws a subtle hairline above this row (e.g. between rule kinds and Note/Letter/Add).
    pub divider_before: bool,
}

/// An open menu: its rows, the highlighted row and which choice it hangs from.
#[derive(Debug, Clone)]
pub struct CaptureMenu {
    pub rows: Vec<MenuRow>,
    pub highlighted: usize,
    /// False for `Save as`, true for the second choice.
    pub second: bool,
    /// Optional search input at the top of the menu (used by Add to a note).
    pub search_input: Option<Entity<InputState>>,
}

#[derive(IntoElement)]
pub struct CapturePanelView {
    palette: Palette,
    title_input: Entity<InputState>,
    why_input: Entity<InputState>,
    screenshot: Option<Arc<Image>>,
    kind: CaptureKind,
    /// The second choice: its word (empty for `Loose`) and its value.
    second: (SharedString, SharedString),
    menu: Option<CaptureMenu>,
    anchors: (Anchor, Anchor),
    error: Option<String>,
    on_cycle_kind: Option<ClickHandler>,
    on_cycle_profile: Option<ClickHandler>,
    on_pick: Option<IndexHandler>,
    on_dismiss: Option<ClickHandler>,
    on_clear_screenshot: Option<ClickHandler>,
    on_snip: Option<ClickHandler>,
    on_mark_up: Option<ClickHandler>,
    on_save: Option<ClickHandler>,
}

impl CapturePanelView {
    pub fn new(
        palette: Palette,
        title_input: Entity<InputState>,
        why_input: Entity<InputState>,
        kind: CaptureKind,
        second: (SharedString, SharedString),
    ) -> Self {
        Self {
            palette,
            title_input,
            why_input,
            screenshot: None,
            kind,
            second,
            menu: None,
            anchors: (Anchor::default(), Anchor::default()),
            error: None,
            on_cycle_kind: None,
            on_cycle_profile: None,
            on_pick: None,
            on_dismiss: None,
            on_clear_screenshot: None,
            on_snip: None,
            on_mark_up: None,
            on_save: None,
        }
    }

    pub fn screenshot(mut self, image: Option<Arc<Image>>) -> Self {
        self.screenshot = image;
        self
    }

    /// The open menu, and where each choice was drawn so it can hang from it.
    pub fn menu(mut self, menu: Option<CaptureMenu>, anchors: (Anchor, Anchor)) -> Self {
        self.menu = menu;
        self.anchors = anchors;
        self
    }

    /// A row of the open menu was picked.
    pub fn on_pick(mut self, f: IndexHandler) -> Self {
        self.on_pick = Some(f);
        self
    }

    /// A click outside the open menu.
    pub fn on_dismiss(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Box::new(f));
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

    /// Mark up the attached picture in Snip & mark up (shown while one is attached, and
    /// only where `on` says the editor is there to open).
    pub fn on_mark_up_if(
        mut self,
        on: bool,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        if on {
            self.on_mark_up = Some(Box::new(f));
        }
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

/// A footer choice: a `muted` word, the value in `text` 500, and a chevron. Clicking opens
/// its menu.
#[allow(clippy::too_many_arguments)]
fn choice(
    id: &'static str,
    word: SharedString,
    value: SharedString,
    open: bool,
    anchor: Anchor,
    pal: Palette,
    on_click: Option<ClickHandler>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let (h, on_hover) = motion::hover(ElementId::Name(id.into()), window, cx);
    let h = if open { 1.0 } else { h };
    div()
        .id(id)
        .relative()
        .min_w_0()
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
        .when(!word.is_empty(), |el| {
            el.child(
                div()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .child(word),
            )
        })
        .child(
            div()
                .min_w_0()
                .max_w(theme::capture_choice_max_width())
                // One wrapping line, clamped, rather than `truncate()`: GPUI 0.2.2 keeps the
                // first measurement of a no-wrap line, taken before this shrinking row knows
                // its width, so the ellipsis never applied and a long title was cut mid-letter.
                // Wrapping text is measured again at the final width.
                .whitespace_normal()
                .line_clamp(1)
                .text_ellipsis()
                .text_token(theme::SMALL_MEDIUM)
                .text_color(pal.text)
                .child(value),
        )
        .child(
            svg()
                .path(assets::CHEVRON_DOWN)
                .flex_shrink_0()
                .size(theme::ctl_icon())
                .text_color(pal.muted),
        )
        .child(crate::components::notes::anchor_recorder(anchor))
}

/// A capture menu, opening upward from its choice.
fn menu_view(
    menu: CaptureMenu,
    anchor: Option<gpui::Bounds<gpui::Pixels>>,
    pal: Palette,
    on_pick: Option<IndexHandler>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    let viewport = window.viewport_size();
    let gap = theme::to_pixels(window, theme::FLOAT_GAP_PX);
    let line = theme::hairline(window);
    let mut list = float_panel(pal, window)
        .id("capture-menu")
        .w(theme::menu_width())
        .p(theme::menu_pad())
        .flex()
        .flex_col()
        .on_click(|_, _, cx| cx.stop_propagation());
    if let Some(search) = menu.search_input {
        list = list
            .child(
                div()
                    .w_full()
                    .px(theme::s12())
                    .py(theme::s8())
                    .text_token(theme::SMALL)
                    .text_color(pal.text)
                    .child(crate::components::plain_input(&search, theme::SMALL)),
            )
            .child(div().w_full().h(line).mb(theme::s4()).bg(pal.line));
    }
    if menu.rows.is_empty() {
        list = list.child(
            div()
                .h(theme::menu_row_height())
                .px(theme::s12())
                .flex()
                .items_center()
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .child("No notes match."),
        );
    }
    for (i, row) in menu.rows.into_iter().enumerate() {
        if row.divider_before {
            list = list.child(div().my(theme::s4()).mx(theme::s8()).h(line).bg(pal.line));
        }
        let rid = ElementId::NamedInteger("capture-menu-row".into(), i as u64);
        let (h, on_hover) = motion::hover(rid.clone(), window, cx);
        let h = if menu.highlighted == i { 1.0 } else { h };
        let cb = on_pick.clone();
        list = list.child(
            div()
                .id(rid)
                .h(theme::menu_row_height())
                .flex_shrink_0()
                .px(theme::s12())
                .pl(theme::s12() + theme::menu_child_indent() * row.depth as f32)
                .rounded(theme::r_ctl())
                .flex()
                .items_center()
                .gap(theme::s8())
                .cursor_pointer()
                .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                .text_token(if row.current {
                    theme::SMALL_MEDIUM
                } else {
                    theme::SMALL
                })
                .text_color(if row.current {
                    pal.text
                } else {
                    theme::mix(pal.muted, pal.text, h)
                })
                .on_hover(on_hover)
                .when_some(cb, |el, cb| {
                    el.on_click(move |_, window, cx| cb(&i, window, cx))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(row.label)),
                )
                .when(row.current, |el| {
                    el.child(
                        svg()
                            .path(assets::CHECK)
                            .size(theme::ctl_icon())
                            .flex_shrink_0()
                            .text_color(pal.text),
                    )
                }),
        );
    }
    let bottom = anchor
        .map(|b| viewport.height - b.top() + gap)
        .unwrap_or_else(|| theme::to_pixels(window, 60.0));
    let left = anchor
        .map(|b| b.left())
        .unwrap_or_else(|| theme::to_pixels(window, 8.0));
    div()
        .absolute()
        .bottom(bottom)
        .left(left)
        .child(list)
        .into_any_element()
}

impl RenderOnce for CapturePanelView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let line = theme::hairline(window);

        let shot_attached = self.screenshot.is_some();
        let body = div()
            .flex_1()
            .min_h_0()
            .px(theme::s20())
            .pt(theme::s20())
            .pb(theme::s16())
            .flex()
            .items_start()
            .gap(theme::s16())
            .when_some(self.screenshot, |el, shot| {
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
                        .child(
                            crate::pictures::pasted(shot)
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        ),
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

        let has_shot = shot_attached;
        let kind_open = self.menu.as_ref().is_some_and(|m| !m.second);
        let second_open = self.menu.as_ref().is_some_and(|m| m.second);
        let menu = self.menu.map(|m| {
            let anchor = if m.second {
                self.anchors.1.get()
            } else {
                self.anchors.0.get()
            };
            menu_view(m, anchor, pal, self.on_pick.clone(), window, cx)
        });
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
            .when(has_shot && self.on_mark_up.is_some(), |el| {
                el.child(
                    Button::new("capture-mark-up", "Mark up", pal)
                        .kind(ButtonKind::Quiet)
                        .tooltip("Draw on the snip; the original stays as it is", None)
                        .on_click_opt(self.on_mark_up),
                )
            })
            // The kind keeps its whole label; only the note or place beside it shortens.
            .child(div().flex_none().child(choice(
                "capture-save-as",
                "Save as".into(),
                self.kind.label().into(),
                kind_open,
                self.anchors.0.clone(),
                pal,
                self.on_cycle_kind,
                window,
                cx,
            )))
            .child(choice(
                "capture-in-profile",
                self.second.0,
                self.second.1,
                second_open,
                self.anchors.1.clone(),
                pal,
                self.on_cycle_profile,
                window,
                cx,
            ))
            .child(div().flex_1())
            .child(
                div()
                    .flex_none()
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
            .relative()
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
            .when_some(menu, |el, m| {
                let on_dismiss = self.on_dismiss;
                el.child(crate::components::profile_menu::dismiss_layer(
                    "capture-menu-dismiss",
                    m,
                    move |ev, window, cx| {
                        if let Some(ref f) = on_dismiss {
                            f(ev, window, cx);
                        }
                    },
                ))
            })
    }
}
