//! UI components for Inline.
//!
//! Views compose only these components and never style raw elements.

pub mod agent_view;
pub mod capture_panel;
pub mod card_strip;
pub mod gallery;
pub mod home_page;
pub mod inline_editor;
pub mod motion;
pub mod needs_you;
pub mod notes;
pub mod opened_rule;
pub mod page;
pub mod plugin_page;
pub mod profile_menu;
pub mod project_page;
pub mod request_page;
pub mod rule_row;
pub mod search_panel;
pub mod settings_page;
pub mod toast;
pub mod top_bar;

pub(crate) mod inbox;
pub(crate) mod saved;

use std::rc::Rc;

use gpui::{
    AnyElement, AnyView, App, AppContext, ClickEvent, Context, ElementId, Hsla, InteractiveElement,
    IntoElement, ParentElement, Rems, Render, RenderOnce, SharedString, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder,
};

use crate::theme::{self, Palette, TextStyleToken, TextStyled, ThemeMode};

pub use agent_view::{AgentLine, AgentSheet};
pub use capture_panel::{CaptureKind, CaptureMenu, CapturePanelView, MenuRow};
pub use card_strip::{CardEntry, CardStrip};
pub use gallery::{AddPhotoCard, GalleryGrid, PhotoPanel};
pub use home_page::HomePage;
pub use inline_editor::InlineEditor;
pub use motion::MotionPrefs;
pub use needs_you::{FixBox, ProjectList};
pub use notes::{
    ActionMenu, AddBox, Anchor, DatedParts, KeyHandler, PartLook, PasteHandler, TitleList,
    TitleListRow, anchored, back_link,
};
pub use opened_rule::{OpenedRule, ReviewActions};
pub use page::{
    PageFrame, PageHeader, ProfileSection, Sheet, SheetGroup, WaitingLine, empty_state,
};
pub use plugin_page::PluginPage;
pub use profile_menu::{FloatAlign, ProfileMenu, SwitcherEntry, dismiss_layer, float_at};
pub use project_page::ProjectOverview;
pub use request_page::{LineAnchors, NOTES_PLACEHOLDER, RequestPage};
pub use rule_row::{RuleLead, RuleRow};
pub use search_panel::{SearchPanel, SearchRow};
pub use settings_page::{HotkeyNote, SettingsPage, SettingsViewData};
pub use toast::{ToastItem, ToastStack};
pub use top_bar::{TopBar, TopBarAnchors, TopBarTab};

pub type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
pub type IndexHandler = Rc<dyn Fn(&usize, &mut Window, &mut App) + 'static>;
pub type StrHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

/// Syncs gpui-component's theme (inputs, scrollbars, and the rem size its `Root` applies)
/// with our palette and UI scale.
pub fn sync_component_theme(palette: Palette, ui_scale: f32, cx: &mut App) {
    let mode = match palette.mode {
        ThemeMode::Day => gpui_component::ThemeMode::Light,
        ThemeMode::Night => gpui_component::ThemeMode::Dark,
    };
    gpui_component::Theme::change(mode, None, cx);
    let t = gpui_component::Theme::global_mut(cx);
    t.font_size = theme::rem_size_for_scale(ui_scale);
    t.font_family = theme::SANS.into();
    t.mono_font_family = theme::MONO.into();
    t.scrollbar = gpui::transparent_black();
    t.scrollbar_thumb = palette.muted.opacity(0.35);
    t.scrollbar_thumb_hover = palette.muted.opacity(0.6);
    t.scrollbar_show = gpui_component::scroll::ScrollbarShow::Scrolling;
    t.background = palette.shell;
    t.foreground = palette.text;
    t.muted_foreground = palette.muted;
    t.accent = palette.surface_hi;
    t.border = palette.line_strong;
    t.ring = palette.focus();
    t.caret = palette.text;
    t.selection = palette.accent.opacity(0.32);
}

/// The keyboard-only focus ring: 2 px `muted`, 2 px outside, following `radius`.
pub fn focus_ring(palette: Palette, radius: Rems) -> AnyElement {
    let out = -(theme::focus_ring_offset() + theme::focus_ring_width());
    div()
        .absolute()
        .top(out)
        .bottom(out)
        .left(out)
        .right(out)
        .rounded(radius + theme::focus_ring_offset() + theme::focus_ring_width())
        .border(theme::focus_ring_width())
        .border_color(palette.focus())
        .into_any_element()
}

/// Button looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// `control` fill, `text`.
    Default,
    /// `accent` fill, `on-accent`: the page's one main button.
    Main,
    /// No fill, `muted`; hover shows `surface-hi` and `text`.
    Quiet,
    /// Quiet, in `danger`: only for "Click again to remove".
    Danger,
}

/// A 30 px button with an animated hover.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    kind: ButtonKind,
    palette: Palette,
    selected: bool,
    occlude: bool,
    flush: bool,
    keyboard: bool,
    tooltip: Option<(SharedString, Option<&'static str>)>,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, palette: Palette) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: ButtonKind::Default,
            palette,
            selected: false,
            occlude: false,
            flush: false,
            keyboard: false,
            tooltip: None,
            on_click: None,
        }
    }

    pub fn keyboard(mut self) -> Self {
        self.keyboard = true;
        self
    }

    pub fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }

    /// A quiet button that stands for the page you're on (Settings while it's open).
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// A quiet button that starts a row: pulled left by its padding so its label sits on
    /// the text's left edge.
    pub fn flush(mut self, flush: bool) -> Self {
        self.flush = flush;
        self
    }

    /// Blocks the top bar's drag area underneath.
    pub fn occlude(mut self) -> Self {
        self.occlude = true;
        self
    }

    pub fn tooltip(mut self, label: impl Into<SharedString>, keys: Option<&'static str>) -> Self {
        self.tooltip = Some((label.into(), keys));
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    pub fn on_click_opt(mut self, f: Option<ClickHandler>) -> Self {
        self.on_click = f;
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let (h, on_hover) = motion::hover(self.id.clone(), window, cx);
        let (bg, fg) = match self.kind {
            ButtonKind::Default => (theme::mix(pal.control, pal.control_hi, h), pal.text),
            ButtonKind::Main => (
                theme::mix(pal.accent, pal.accent.opacity(0.88), h),
                pal.on_accent,
            ),
            ButtonKind::Danger => (
                theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h),
                pal.danger,
            ),
            ButtonKind::Quiet => {
                let t = if self.selected { 1.0 } else { h };
                (
                    theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, t),
                    theme::mix(pal.muted, pal.text, t),
                )
            }
        };
        let tooltip = self.tooltip;
        div()
            .id(self.id)
            .relative()
            .flex_shrink_0()
            .h(theme::ctl_height())
            .px(theme::ctl_pad_x())
            .when(self.flush, |el| el.ml(-theme::ctl_pad_x()))
            .rounded(theme::r_ctl())
            .flex()
            .items_center()
            .justify_center()
            .whitespace_nowrap()
            .cursor_pointer()
            .bg(bg)
            .text_token(theme::SMALL_MEDIUM)
            .text_color(fg)
            .when(self.keyboard && self.on_click.is_some(), |el| {
                keyboard_target(el, pal, window)
            })
            .when(self.occlude, |el| el.occlude())
            .on_hover(on_hover)
            .when_some(tooltip, |el, (label, keys)| {
                el.tooltip(move |_, cx| tooltip_view(label.clone(), keys, pal, cx))
            })
            .when_some(self.on_click, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .child(self.label)
    }
}

/// Link colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTone {
    /// Only for the one thing waiting for you.
    Accent,
    /// Everything else: `muted`, `text` on hover.
    Muted,
    /// `text`, for the one action in a toast.
    Strong,
}

/// A text action that reads as part of a sentence.
#[derive(IntoElement)]
pub struct Link {
    id: ElementId,
    label: SharedString,
    tone: LinkTone,
    style: TextStyleToken,
    palette: Palette,
    focused: bool,
    on_click: Option<ClickHandler>,
}

impl Link {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        tone: LinkTone,
        palette: Palette,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            tone,
            style: theme::SMALL_MEDIUM,
            palette,
            focused: false,
            on_click: None,
        }
    }

    pub fn style(mut self, style: TextStyleToken) -> Self {
        self.style = style;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    pub fn on_click_opt(mut self, f: Option<ClickHandler>) -> Self {
        self.on_click = f;
        self
    }
}

impl RenderOnce for Link {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let (h, on_hover) = motion::hover(self.id.clone(), window, cx);
        let (base, hover): (Hsla, Hsla) = match self.tone {
            LinkTone::Accent => (pal.accent, pal.accent),
            LinkTone::Muted => (pal.muted, pal.text),
            LinkTone::Strong => (pal.text, pal.text),
        };
        let underline = matches!(self.tone, LinkTone::Accent | LinkTone::Strong) && h > 0.5;
        div()
            .id(self.id)
            .relative()
            .flex_shrink_0()
            .cursor_pointer()
            .whitespace_nowrap()
            .text_token(self.style)
            .text_color(theme::mix(base, hover, h))
            .when(underline, |el| el.underline())
            .on_hover(on_hover)
            .when_some(self.on_click, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .when(self.focused, |el| el.child(focus_ring(pal, theme::r_seg())))
            .child(self.label)
    }
}

/// Segmented control: a `surface` track with one `control` segment on.
#[derive(IntoElement)]
pub struct Segmented {
    id: SharedString,
    options: Vec<SharedString>,
    selected: usize,
    keyboard: bool,
    palette: Palette,
    on_select: Option<IndexHandler>,
}

impl Segmented {
    pub fn new(
        id: impl Into<SharedString>,
        options: Vec<SharedString>,
        selected: usize,
        palette: Palette,
    ) -> Self {
        Self {
            id: id.into(),
            options,
            selected,
            keyboard: false,
            palette,
            on_select: None,
        }
    }

    pub fn keyboard(mut self) -> Self {
        self.keyboard = true;
        self
    }

    pub fn on_select(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let mut track = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(theme::seg_gap())
            .p(theme::seg_pad())
            .rounded(theme::r_seg_track())
            .bg(pal.surface)
            .border(theme::hairline(window))
            .border_color(pal.edge);
        for (i, label) in self.options.into_iter().enumerate() {
            let on = i == self.selected;
            let seg_id = ElementId::NamedInteger(self.id.clone(), i as u64);
            let (h, on_hover) = motion::hover(seg_id.clone(), window, cx);
            let cb = self.on_select.clone();
            track = track.child(
                div()
                    .id(seg_id)
                    .h(theme::seg_height())
                    .px(theme::ctl_pad_x())
                    .rounded(theme::r_seg())
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .text_token(theme::SMALL_MEDIUM)
                    .when(on, |el| el.bg(pal.control).text_color(pal.text))
                    .when(!on, |el| el.text_color(theme::mix(pal.muted, pal.text, h)))
                    .when(self.keyboard && cb.is_some(), |el| {
                        keyboard_target(el, pal, window)
                    })
                    .on_hover(on_hover)
                    .when_some(cb, |el, cb| {
                        el.on_click(move |_, window, cx| cb(&i, window, cx))
                    })
                    .child(label),
            );
        }
        track
    }
}

/// Reserve the same border space in both states so focusing a control does not move it.
pub(crate) fn keyboard_target<E>(element: E, pal: Palette, window: &Window) -> E
where
    E: gpui::StatefulInteractiveElement + Styled,
{
    element
        .tab_index(0)
        .border(theme::hairline(window))
        .border_color(pal.muted.opacity(0.0))
        .focus(|style| style.border_color(pal.muted))
}

/// Quiet tooltip: a small `float` label with its keys.
struct InlineTooltip {
    label: SharedString,
    keys: Option<SharedString>,
    palette: Palette,
}

impl Render for InlineTooltip {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let pal = self.palette;
        div()
            .px(theme::s8())
            .py(theme::s4())
            .bg(pal.float)
            .border(theme::hairline(window))
            .border_color(pal.line_strong)
            .rounded(theme::r_ctl())
            .shadow(pal.shadow_float(window))
            .flex()
            .items_center()
            .gap(theme::s8())
            .text_token(theme::SMALL)
            .child(div().text_color(pal.text).child(self.label.clone()))
            .when_some(self.keys.clone(), |el, k| {
                el.child(div().text_color(pal.muted).child(k))
            })
    }
}

pub fn tooltip_view(
    label: impl Into<SharedString>,
    keys: Option<&'static str>,
    palette: Palette,
    cx: &mut App,
) -> AnyView {
    let label = label.into();
    let keys = keys.map(SharedString::from);
    cx.new(|_| InlineTooltip {
        label,
        keys,
        palette,
    })
    .into()
}

/// A number as a word in a sentence, up to nine.
pub fn count_word(n: usize) -> String {
    const WORDS: [&str; 10] = [
        "no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
    ];
    WORDS
        .get(n)
        .map(|w| w.to_string())
        .unwrap_or_else(|| n.to_string())
}

/// Capitalises the first letter of a sentence.
pub fn sentence_case(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// A borderless text input whose text keeps the given type style (gpui-component inputs
/// otherwise pick their own size).
pub fn plain_input(
    state: &gpui::Entity<gpui_component::input::InputState>,
    style: TextStyleToken,
) -> gpui_component::input::Input {
    gpui_component::input::Input::new(state)
        .appearance(false)
        .bordered(false)
        .focus_bordered(false)
        .p_0()
        .text_token(style)
        .h(style.line())
}
