//! Inline's components: the parts every screen is built from.
//! Views and plugins compose these and never style raw elements.

pub mod float;
pub mod motion;
pub mod page;
pub mod slider;
pub mod toast;

use std::rc::Rc;

use gpui::{
    AnyElement, AnyView, App, AppContext, ClickEvent, Context, ElementId, Hsla, InteractiveElement,
    IntoElement, ParentElement, Rems, Render, RenderOnce, SharedString, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder,
};

use crate::theme::{self, Palette, TextStyleToken, TextStyled, ThemeMode};

pub use float::{FloatAlign, dismiss_layer, float_at, float_panel, menu_at};
pub use motion::MotionPrefs;
pub use page::{
    PageFrame, PageHeader, PageTop, ProfileSection, Sheet, SheetGroup, WaitingLine, empty_state,
};
pub use slider::Slider;
pub use toast::{ToastItem, ToastStack};

pub type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
pub type IndexHandler = Rc<dyn Fn(&usize, &mut Window, &mut App) + 'static>;
pub type StrHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

/// Syncs gpui-component's theme (inputs, scrollbars, and the rem size its `Root` applies)
/// with our palette and UI scale.
pub fn sync_component_theme(palette: Palette, ui_scale: f32, cx: &mut App) {
    cx.set_global(theme::ActivePalette(palette));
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
    /// A raised key: `control` fill, `text`.
    Default,
    /// Near-white at night, near-black by day: the page's one main button.
    Main,
    /// No fill, `muted`; hover shows `surface-hi` and `text`.
    Quiet,
    /// Quiet, in `danger`: only for "Click again to remove".
    Danger,
    /// Filled `danger`: the one button that takes something away for good (Uninstall).
    Destructive,
}

/// A 32 px button with an animated hover.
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
    icon: Option<&'static str>,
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
            icon: None,
        }
    }

    /// An icon before the words.
    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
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
            ButtonKind::Destructive => (
                theme::mix(pal.danger, pal.danger.opacity(0.88), h),
                gpui::white(),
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
            // A raised key has an edge; the others are flat.
            .border(theme::hairline(window))
            .border_color(if self.kind == ButtonKind::Default {
                pal.edge
            } else {
                pal.edge.opacity(0.0)
            })
            .text_token(theme::SMALL_MEDIUM)
            .text_color(fg)
            .when(self.keyboard && self.on_click.is_some(), |el| {
                keyboard_target(el, pal, window)
            })
            .when(self.occlude, |el| el.block_mouse_except_scroll())
            .on_hover(on_hover)
            .when_some(tooltip, |el, (label, keys)| {
                el.tooltip(move |_, cx| tooltip_view(label.clone(), keys, pal, cx))
            })
            .when_some(self.on_click, |el, f| {
                el.on_click(move |ev, window, cx| f(ev, window, cx))
            })
            .when_some(self.icon, |el, icon| {
                el.gap(theme::r(7.0)).child(
                    gpui::svg()
                        .path(icon)
                        .size(theme::icon_small())
                        .text_color(fg),
                )
            })
            .child(self.label)
    }
}

/// A 32 px square with an icon: quiet until pointed at. Add its tooltip and click.
pub fn icon_button(
    id: impl Into<ElementId>,
    icon: &'static str,
    pal: Palette,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    let id = id.into();
    let (h, on_hover) = motion::hover(id.clone(), window, cx);
    div()
        .id(id)
        // A button on a page never stops the wheel from turning that page.
        .block_mouse_except_scroll()
        .flex_shrink_0()
        .size(theme::ctl_height())
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::r_ctl())
        .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
        .cursor_pointer()
        .on_hover(on_hover)
        .child(
            gpui::svg()
                .path(icon)
                .size(theme::icon_small())
                .text_color(theme::mix(pal.muted, pal.text, h)),
        )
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
    wraps: bool,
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
            wraps: false,
            on_click: None,
        }
    }

    /// A long one, such as a path, goes over several lines.
    pub fn wraps(mut self) -> Self {
        self.wraps = true;
        self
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
            .cursor_pointer()
            .when(!self.wraps, |el| el.flex_shrink_0().whitespace_nowrap())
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

/// Segmented control: a pressed-in track with one raised key on.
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
            .bg(pal.well)
            .border(theme::hairline(window))
            .border_color(pal.line);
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
                    // Every key keeps the edge's room, so choosing one moves nothing.
                    .border(theme::hairline(window))
                    .border_color(pal.edge.opacity(0.0))
                    .when(on, |el| raised(el, pal, window).text_color(pal.text))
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

/// A small switch that slides, for one thing that's on or off inside something else. The line
/// around it takes the click.
#[derive(IntoElement)]
pub struct Toggle {
    id: SharedString,
    on: bool,
    palette: Palette,
}

impl Toggle {
    pub fn new(id: impl Into<SharedString>, on: bool, palette: Palette) -> Self {
        Self {
            id: id.into(),
            on,
            palette,
        }
    }
}

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let t = motion::follow(self.id, self.on, theme::T_HOVER_MS, window, cx);
        const WIDE: f32 = 32.0;
        const KNOB: f32 = 14.0;
        const IN: f32 = 2.0;
        div()
            .flex_none()
            .relative()
            .w(theme::r(WIDE))
            .h(theme::r(KNOB + 2.0 * IN))
            .rounded(theme::r(KNOB))
            .bg(theme::mix(pal.control, pal.accent, t))
            .child(
                div()
                    .absolute()
                    .top(theme::r(IN))
                    .left(theme::r(theme::lerp(IN, WIDE - KNOB - IN, t)))
                    .size(theme::r(KNOB))
                    .rounded(theme::r(KNOB))
                    .bg(theme::mix(pal.muted, pal.on_accent, t)),
            )
    }
}

/// A raised key: `control` fill, a hairline edge, a light along the top and
/// a small shadow. The open place in the sidebar, the open tab, the open row in the list and
/// the chosen part of a switch all look like this.
///
/// The edge and the light are inside it, so a list or a bar that ends where the key does
/// can't cut them off. Its own border must be a hairline (see [`keyboard_target`]) in both
/// states, or being chosen moves it.
pub fn raised<E>(element: E, pal: Palette, window: &Window) -> E
where
    E: Styled + ParentElement,
{
    let line = theme::hairline(window);
    let mut element = element
        .bg(pal.control)
        .border(line)
        .border_color(pal.edge)
        .shadow(pal.shadow_under_key(window));
    let corners = element.style().corner_radii.clone();
    let mut light = div()
        .absolute()
        .top(-line)
        .left(-line)
        .right(-line)
        .bottom(-line)
        .border_t(line)
        .border_color(pal.top_light());
    light.style().corner_radii = corners;
    element.child(light)
}

/// Pressed into the piece it's in: `well` with a shade along its top and a light under it.
/// What you write on in a small window of its own.
pub fn sunk<E>(element: E, pal: Palette, window: &Window) -> E
where
    E: Styled + ParentElement,
{
    let (shade, light) = pal.sunk();
    let line = theme::hairline(window);
    element
        .relative()
        .rounded(theme::r_row())
        .bg(pal.well)
        .shadow(vec![gpui::BoxShadow {
            color: light,
            offset: gpui::point(gpui::px(0.0), line),
            blur_radius: theme::crisp(),
            spread_radius: gpui::px(0.0),
        }])
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(theme::s8())
                .rounded_t(theme::r_row())
                .bg(gpui::linear_gradient(
                    180.0,
                    gpui::linear_color_stop(shade, 0.0),
                    gpui::linear_color_stop(shade.opacity(0.0), 1.0),
                )),
        )
}

/// Reserve the same border space in both states so focusing a control does not move it.
pub fn keyboard_target<E>(element: E, pal: Palette, window: &Window) -> E
where
    E: gpui::StatefulInteractiveElement + Styled,
{
    let el = element
        .tab_index(0)
        .border(theme::hairline(window))
        .border_color(pal.muted.opacity(0.0));
    // A press focuses it too; only the keyboard draws the ring.
    if keyboard_focus() {
        el.focus(|style| style.border_color(pal.muted))
    } else {
        el
    }
}

static KEYBOARD_FOCUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the keyboard moved focus last, so focus rings show. Any mouse press clears it.
pub fn keyboard_focus() -> bool {
    KEYBOARD_FOCUS.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_keyboard_focus(on: bool) {
    KEYBOARD_FOCUS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Quiet tooltip: a small `float` label with its keys.
struct InlineTooltip {
    label: SharedString,
    /// Reads the label at every frame, for one that changes while it shows (a count).
    live: Option<Rc<dyn Fn() -> SharedString>>,
    keys: Option<SharedString>,
    palette: Palette,
}

impl Render for InlineTooltip {
    /// A small solid chip in the opposite colours to the window, as Windows' own tooltips
    /// are: no border, one line, its keys as small keys of their own. It fades in.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui::AnimationExt;
        let pal = self.palette;
        let bg = pal.text;
        let fg = pal.shell;
        let keys: Vec<SharedString> = self
            .keys
            .as_ref()
            .map(|k| {
                k.split('+')
                    .filter(|p| !p.is_empty())
                    .map(|p| SharedString::from(p.trim().to_string()))
                    .collect()
            })
            .unwrap_or_default();
        div()
            .pl(theme::s8())
            .pr(if keys.is_empty() {
                theme::s8()
            } else {
                theme::r(5.0)
            })
            .py(theme::r(4.0))
            .bg(bg)
            .rounded(theme::r(6.0))
            .shadow(pal.shadow_key(window))
            .flex()
            .items_center()
            .gap(theme::s8())
            .whitespace_nowrap()
            .text_token(theme::SMALL)
            .text_color(fg)
            .child(
                self.live
                    .as_ref()
                    .map_or_else(|| self.label.clone(), |f| f()),
            )
            .when(!keys.is_empty(), |el| {
                el.child(div().flex().items_center().gap(theme::r(3.0)).children(
                    keys.into_iter().map(|k| {
                        div()
                            .px(theme::r(5.0))
                            .rounded(theme::r(4.0))
                            .bg(fg.opacity(0.12))
                            .text_color(fg.opacity(0.75))
                            .child(k)
                    }),
                ))
            })
            .with_animation(
                "tooltip-in",
                motion::animation(theme::T_HOVER_MS, cx),
                |el, t| el.opacity(t),
            )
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
        live: None,
        keys,
        palette,
    })
    .into()
}

/// A tooltip whose words are read again at every frame, so one left open while its
/// number changes (the inbox's count) never shows an older number than the badge.
pub fn live_tooltip_view(
    label: impl Fn() -> SharedString + 'static,
    palette: Palette,
    cx: &mut App,
) -> AnyView {
    cx.new(|_| InlineTooltip {
        label: SharedString::default(),
        live: Some(Rc::new(label)),
        keys: None,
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
