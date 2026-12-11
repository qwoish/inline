//! UI components for Inline ("Page", the design).
//!
//! Views compose only these components and never style raw elements directly.

pub mod agent_view;
pub mod capture_panel;
pub mod home_page;
pub mod inline_editor;
pub mod item_row;
pub mod notice;
pub mod opened_item;
pub mod page;
pub mod search_panel;
pub mod settings_page;
pub mod switcher_menu;
pub mod toast;
pub mod top_bar;

use gpui::{
    AnyElement, AnyView, App, AppContext, ClickEvent, Context, Hsla, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    div, prelude::FluentBuilder,
};

use crate::theme::{self, Palette, TextStyled, ThemeMode};

pub use agent_view::AgentView;
pub use capture_panel::{CaptureKind, CapturePanelView};
pub use home_page::{HomeNoticeData, HomePage, HomeProfileEntry, PluginTabPage};
pub use inline_editor::InlineEditor;
pub use item_row::{ItemLead, ItemRow};
pub use notice::NoticeLine;
pub use opened_item::{OpenedItem, ReviewActions};
pub use page::{PageFrame, SectionBlock};
pub use search_panel::{SearchPanel, SearchRow};
pub use settings_page::{SettingsPage, SettingsViewData};
pub use switcher_menu::{SwitcherEntry, SwitcherMenu};
pub use toast::{ToastItem, ToastStack};
pub use top_bar::{TopBar, TopBarTab};

/// Syncs `gpui_component::Theme` scrollbar, font family, base colors, and `font_size`
/// (which `gpui_component::Root::render` applies to `window.set_rem_size`) with our palette & UI scale.
pub fn sync_component_theme(palette: Palette, ui_scale: f32, cx: &mut App) {
    let mode = match palette.mode {
        ThemeMode::Day => gpui_component::ThemeMode::Light,
        ThemeMode::Night => gpui_component::ThemeMode::Dark,
    };
    gpui_component::Theme::change(mode, None, cx);
    let theme = gpui_component::Theme::global_mut(cx);
    theme.font_size = theme::rem_size_for_scale(ui_scale);
    theme.font_family = theme::SANS.into();
    theme.mono_font_family = theme::MONO.into();
    theme.scrollbar = gpui::transparent_black();
    theme.scrollbar_thumb = palette.text_faint.opacity(0.38);
    theme.scrollbar_thumb_hover = palette.text_muted.opacity(0.58);
    theme.scrollbar_show = gpui_component::scroll::ScrollbarShow::Scrolling;
    theme.background = palette.bg;
    theme.foreground = palette.text;
    theme.accent = palette.accent;
    theme.border = palette.border_strong;
    theme.ring = palette.accent;
}

/// Renders the keyboard-only focus ring: 2 px `accent`, 2 px offset, `r-ctl`.
pub fn focus_ring_overlay(palette: Palette) -> AnyElement {
    // 2 px offset + 2 px border width = 4 px outward from the element edge.
    let outset = -(theme::focus_ring_offset() + theme::focus_ring_width());
    div()
        .absolute()
        .top(outset)
        .bottom(outset)
        .left(outset)
        .right(outset)
        .rounded(theme::r_ctl())
        .border(theme::focus_ring_width())
        .border_color(palette.accent)
        .into_any_element()
}

/// Tone for an inline text action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionTone {
    Accent,
    Muted,
    Danger,
}

impl ActionTone {
    pub fn color(self, palette: Palette) -> Hsla {
        match self {
            ActionTone::Accent => palette.accent,
            ActionTone::Muted => palette.text_muted,
            ActionTone::Danger => palette.danger,
        }
    }
}

pub type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Text action button: no background, weight 500.
pub fn text_action(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    tone: ActionTone,
    palette: Palette,
    focused: bool,
    on_click: Option<ClickHandler>,
) -> AnyElement {
    let label = label.into();
    let base_color = tone.color(palette);
    let hover_color = match tone {
        ActionTone::Muted => palette.text,
        other => other.color(palette),
    };
    div()
        .id(id)
        .relative()
        .cursor_pointer()
        .text_token(theme::UI_MEDIUM)
        .text_color(base_color)
        .hover(move |s| s.text_color(hover_color))
        .when_some(on_click, |el, handler| {
            el.on_click(move |ev, window, cx| handler(ev, window, cx))
        })
        .when(focused, |el| el.child(focus_ring_overlay(palette)))
        .child(label)
        .into_any_element()
}

/// Secondary button: `md`, hairline `border-strong`, `text`.
pub fn secondary_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    palette: Palette,
    window: &Window,
    focused: bool,
    on_click: Option<ClickHandler>,
) -> AnyElement {
    let label = label.into();
    let spec = theme::CTL_MD;
    div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .h(spec.height())
        .px(spec.pad_x_bordered())
        .rounded(spec.radius())
        .border(theme::hairline(window))
        .border_color(palette.border_strong)
        .text_token(spec.text)
        .text_color(palette.text)
        .cursor_pointer()
        .hover(move |s| s.bg(palette.hover))
        .when_some(on_click, |el, handler| {
            el.on_click(move |ev, window, cx| handler(ev, window, cx))
        })
        .when(focused, |el| el.child(focus_ring_overlay(palette)))
        .child(label)
        .into_any_element()
}

/// Quiet tooltip using our tokens.
struct InlineTooltip {
    label: SharedString,
    shortcut: Option<SharedString>,
    palette: Palette,
}

impl Render for InlineTooltip {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let pal = self.palette;
        div()
            .px(theme::s2())
            .py(theme::s1())
            .bg(pal.raised)
            .border(theme::hairline(window))
            .border_color(pal.border_strong)
            .rounded(theme::r_ctl())
            .shadow(pal.shadow_float(window))
            .flex()
            .items_center()
            .gap(theme::s2())
            .child(
                div()
                    .text_token(theme::META)
                    .text_color(pal.text)
                    .child(self.label.clone()),
            )
            .when_some(self.shortcut.clone(), |el, key| {
                el.child(
                    div()
                        .text_token(theme::META)
                        .text_color(pal.text_faint)
                        .child(key),
                )
            })
    }
}

pub fn tooltip_view(
    label: impl Into<SharedString>,
    shortcut: Option<&'static str>,
    palette: Palette,
    cx: &mut App,
) -> AnyView {
    let label = label.into();
    let shortcut = shortcut.map(SharedString::from);
    cx.new(|_| InlineTooltip {
        label,
        shortcut,
        palette,
    })
    .into()
}
