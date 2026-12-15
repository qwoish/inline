//! Design tokens for Inline ("Type", the design).
//!
//! Every colour, type style, spacing step, radius, control size, layout size and motion
//! duration lives here. Sizes are `Rems` (`rem = 16 px × UI scale`), so the UI scale setting
//! resizes everything proportionally.

use gpui::{
    BoxShadow, FontWeight, Hsla, Pixels, Rems, Rgba, Size, Styled, Window, point, px, rems, rgb,
    rgba, size,
};

// ---------------------------------------------------------------------------
// Scale helpers
// ---------------------------------------------------------------------------

pub const BASE_REM_PX: f32 = 16.0;

/// Converts logical px at 100% UI scale into `Rems`.
#[inline]
pub fn r(logical_px: f32) -> Rems {
    rems(logical_px / BASE_REM_PX)
}

/// `window.rem_size` for a UI scale (`0.90..=1.50`).
pub fn rem_size_for_scale(ui_scale: f32) -> Pixels {
    px(BASE_REM_PX * ui_scale.clamp(0.90, 1.50))
}

/// Applies the UI scale to `window.rem_size`.
pub fn apply_ui_scale(window: &mut Window, ui_scale: f32) {
    window.set_rem_size(rem_size_for_scale(ui_scale));
}

/// Hairline: 1 logical px snapped to whole device pixels (`max(1, floor(scale))`).
pub fn hairline(window: &Window) -> Pixels {
    let s = window.scale_factor().max(1.0);
    px(s.floor().max(1.0) / s)
}

/// The window's width in design px (logical px at UI scale 100%), for the layout
/// breakpoints in the design
pub fn layout_width(window: &Window) -> f32 {
    let rem = f32::from(window.rem_size()).max(1.0);
    f32::from(window.viewport_size().width) / rem * BASE_REM_PX
}

/// Converts design px into window `Pixels` at the current rem size.
pub fn to_pixels(window: &Window, logical_px: f32) -> Pixels {
    window.rem_size() * (logical_px / BASE_REM_PX)
}

pub fn default_window_size() -> Size<Pixels> {
    size(px(1280.0), px(800.0))
}

pub fn window_size(width: f32, height: f32) -> Size<Pixels> {
    size(px(width.max(600.0)), px(height.max(480.0)))
}

pub fn min_window_size() -> Size<Pixels> {
    size(px(600.0), px(480.0))
}

// ---------------------------------------------------------------------------
// Type: one typeface, four sizes
// ---------------------------------------------------------------------------

pub const SANS: &str = "IBM Plex Sans";
pub const MONO: &str = "IBM Plex Mono";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyleToken {
    pub font: &'static str,
    pub size_px: f32,
    pub line_px: f32,
    pub weight: FontWeight,
}

impl TextStyleToken {
    #[inline]
    pub fn size(self) -> Rems {
        r(self.size_px)
    }

    #[inline]
    pub fn line(self) -> Rems {
        r(self.line_px)
    }

    #[inline]
    pub const fn with_weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }
}

/// Applies a `TextStyleToken` to any `Styled` element.
pub trait TextStyled: Styled {
    fn text_token(self, style: TextStyleToken) -> Self {
        self.font_family(style.font)
            .text_size(style.size())
            .line_height(style.line())
            .font_weight(style.weight)
    }
}

impl<T: Styled> TextStyled for T {}

/// `small` 13 / 20: tabs, buttons, side headings, descriptions, hints.
pub const SMALL: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 13.0,
    line_px: 20.0,
    weight: FontWeight::NORMAL,
};
pub const SMALL_MEDIUM: TextStyleToken = SMALL.with_weight(FontWeight::MEDIUM);
pub const SMALL_STRONG: TextStyleToken = SMALL.with_weight(FontWeight::SEMIBOLD);

/// `body` 15 / 22: rules, the "when" line, sentences.
pub const BODY: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 15.0,
    line_px: 22.0,
    weight: FontWeight::NORMAL,
};
pub const BODY_MEDIUM: TextStyleToken = BODY.with_weight(FontWeight::MEDIUM);
pub const BODY_STRONG: TextStyleToken = BODY.with_weight(FontWeight::SEMIBOLD);

/// `large` 22 / 28: profile card names.
pub const LARGE: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 22.0,
    line_px: 28.0,
    weight: FontWeight::SEMIBOLD,
};

/// `large` 22 / 30 at 500: your own words on an opened rule and in Quick capture.
pub const SAID: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 22.0,
    line_px: 30.0,
    weight: FontWeight::MEDIUM,
};

/// `display` 34 / 40: page titles.
pub const DISPLAY: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 34.0,
    line_px: 40.0,
    weight: FontWeight::SEMIBOLD,
};

/// `code` Mono 13 / 22: Agent view only.
pub const CODE: TextStyleToken = TextStyleToken {
    font: MONO,
    size_px: 13.0,
    line_px: 22.0,
    weight: FontWeight::NORMAL,
};

// ---------------------------------------------------------------------------
// Spacing
// ---------------------------------------------------------------------------

pub fn s4() -> Rems {
    r(4.0)
}
pub fn s8() -> Rems {
    r(8.0)
}
pub fn s12() -> Rems {
    r(12.0)
}
pub fn s16() -> Rems {
    r(16.0)
}
pub fn s20() -> Rems {
    r(20.0)
}
pub fn s24() -> Rems {
    r(24.0)
}
pub fn s32() -> Rems {
    r(32.0)
}
pub fn s64() -> Rems {
    r(64.0)
}

// ---------------------------------------------------------------------------
// Radii
// ---------------------------------------------------------------------------

pub fn r_seg() -> Rems {
    r(6.0)
}
pub fn r_seg_track() -> Rems {
    r(9.0)
}
pub fn r_ctl() -> Rems {
    r(8.0)
}
pub fn r_row() -> Rems {
    r(10.0)
}
pub fn r_panel() -> Rems {
    r(12.0)
}
pub fn r_card() -> Rems {
    r(14.0)
}
/// Quick capture is its own window; its panel matches the Windows 11 window corner.
pub fn r_window() -> Rems {
    r(8.0)
}

// ---------------------------------------------------------------------------
// Motion
// ---------------------------------------------------------------------------

pub const T_HOVER_MS: u64 = 150;
pub const T_OPEN_MS: u64 = 240;
pub const T_PAGE_MS: u64 = 220;
pub const T_FLOAT_MS: u64 = 160;
pub const REMOVE_CONFIRM_MS: u64 = 3000;
pub const TOAST_MS: u64 = 4000;

/// Returns `Duration::ZERO` when Windows' Reduce motion is on.
pub fn motion_duration(ms: u64, reduce_motion: bool) -> std::time::Duration {
    if reduce_motion {
        std::time::Duration::ZERO
    } else {
        std::time::Duration::from_millis(ms)
    }
}

/// `cubic-bezier(0.2, 0, 0, 1)`.
pub fn ease(x: f32) -> f32 {
    if !x.is_finite() {
        return 1.0;
    }
    let x = x.clamp(0.0, 1.0);
    if x == 0.0 || x == 1.0 {
        return x;
    }
    // Solve B_x(t) = x for t by Newton's method (P1x = 0.2, P2x = 0.0).
    let mut t = x;
    for _ in 0..8 {
        let u = 1.0 - t;
        let bx = 3.0 * u * u * t * 0.2 + t * t * t;
        let dbx = 3.0 * u * u * 0.2 - 6.0 * u * t * 0.2 + 3.0 * t * t;
        if dbx.abs() < 1e-6 {
            break;
        }
        t = (t - (bx - x) / dbx).clamp(0.0, 1.0);
    }
    let u = 1.0 - t;
    3.0 * u * t * t + t * t * t
}

/// Page and mode change: rises 4 px while fading in.
pub fn page_rise(progress: f32) -> Rems {
    r(4.0 * (1.0 - progress.clamp(0.0, 1.0)))
}

/// Floating things drop 4 px while fading in.
pub fn float_drop(progress: f32) -> Rems {
    r(-4.0 * (1.0 - progress.clamp(0.0, 1.0)))
}

// ---------------------------------------------------------------------------
// Controls
// ---------------------------------------------------------------------------

pub fn ctl_height() -> Rems {
    r(30.0)
}
pub fn ctl_pad_x() -> Rems {
    r(12.0)
}
pub fn ctl_icon() -> Rems {
    r(12.0)
}
pub fn badge_offset() -> Rems {
    r(-2.0)
}
pub fn badge_ring() -> Rems {
    r(2.0)
}
pub fn step_badge_size() -> Rems {
    r(20.0)
}
pub fn seg_pad() -> Rems {
    r(3.0)
}
pub fn seg_gap() -> Rems {
    r(2.0)
}
pub fn seg_height() -> Rems {
    r(24.0)
}
pub fn input_pad_y() -> Rems {
    r(8.0)
}
pub fn focus_ring_width() -> Rems {
    r(2.0)
}
pub fn focus_ring_offset() -> Rems {
    r(2.0)
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

pub fn top_bar_height() -> Rems {
    r(48.0)
}
/// The hotkey recorder in Settings: wide enough for "Press a key or combination".
pub fn hotkey_field_width() -> Rems {
    r(220.0)
}
pub fn brand_pad_left() -> Rems {
    r(24.0)
}
pub fn brand_margin_right() -> Rems {
    r(24.0)
}
pub fn tab_pad_x() -> Rems {
    r(14.0)
}
pub fn tab_underline() -> Rems {
    r(2.0)
}
pub fn tab_max_width() -> Rems {
    r(160.0)
}
pub fn tab_chevron_box() -> Rems {
    r(20.0)
}
pub fn search_field_width() -> Rems {
    r(240.0)
}
pub fn caption_btn_width() -> Rems {
    r(46.0)
}
pub fn caption_icon_size() -> Rems {
    r(10.0)
}
/// Below this window width the name "Inline" hides, the search field becomes a button and
/// the page padding shrinks.
pub const NARROW_WIDTH: f32 = 760.0;
pub const TOP_BAR_SEARCH_BREAKPOINT: f32 = 900.0;

pub fn column_max_width() -> Rems {
    r(1000.0)
}
pub fn page_pad_top() -> Rems {
    r(36.0)
}
pub fn page_pad_x(narrow: bool) -> Rems {
    if narrow { r(24.0) } else { r(48.0) }
}
pub fn page_pad_bottom() -> Rems {
    s64()
}
pub fn block_gap() -> Rems {
    r(28.0)
}
pub fn heading_gap() -> Rems {
    r(12.0)
}

/// Waiting strip padding: 14 tall, 20 wide.
pub fn strip_pad_y() -> Rems {
    r(14.0)
}
pub fn strip_pad_x() -> Rems {
    r(20.0)
}

/// Command box: 14 tall, 16 wide.
pub fn cmd_box_pad_y() -> Rems {
    r(14.0)
}
pub fn cmd_box_pad_x() -> Rems {
    r(16.0)
}

/// Marked plan lines: 6 × 12 padding, a 2 px accent bar.
pub fn plan_line_pad_y() -> Rems {
    r(6.0)
}
pub fn plan_line_pad_x() -> Rems {
    r(12.0)
}
pub fn mark_bar() -> Rems {
    r(2.0)
}
/// How long `Show in plan` flashes the line.
pub const MARK_FLASH_MS: u64 = 1200;
/// The notes input on a request page grows from three lines to eight.
pub const NOTES_MIN_ROWS: usize = 3;
pub const NOTES_MAX_ROWS: usize = 8;
pub fn notes_pad_y() -> Rems {
    r(12.0)
}
pub fn notes_pad_x() -> Rems {
    r(14.0)
}

pub fn card_gap() -> Rems {
    r(16.0)
}
pub fn card_min_height() -> Rems {
    r(216.0)
}
pub fn card_photo_height() -> Rems {
    r(132.0)
}
pub fn card_photo_gap() -> Rems {
    r(2.0)
}
pub fn card_text_pad_top() -> Rems {
    r(18.0)
}
pub fn card_text_pad_x() -> Rems {
    r(22.0)
}
pub fn card_text_pad_bottom() -> Rems {
    r(20.0)
}
pub fn card_plain_pad() -> Rems {
    r(22.0)
}
pub fn card_text_gap() -> Rems {
    r(6.0)
}

/// Below this window width the gallery's photo side panel becomes an in-place view.
pub const PANEL_BREAKPOINT: f32 = 900.0;
pub const GALLERY_PANEL_WIDTH_PX: f32 = 440.0;
pub const GALLERY_GRID_GAP_PX: f32 = 16.0;

pub fn gallery_panel_width() -> Rems {
    r(GALLERY_PANEL_WIDTH_PX)
}
pub fn gallery_panel_pad_top() -> Rems {
    r(18.0)
}
pub fn gallery_panel_pad_x() -> Rems {
    r(28.0)
}
pub fn gallery_panel_pad_bottom() -> Rems {
    r(28.0)
}
pub fn gallery_panel_gap() -> Rems {
    r(18.0)
}
pub fn gallery_panel_image_max_h() -> Rems {
    r(300.0)
}
pub fn gallery_narrow_image_max_h() -> Rems {
    r(260.0)
}
pub fn gallery_grid_gap() -> Rems {
    r(GALLERY_GRID_GAP_PX)
}
pub fn gallery_ring_width() -> Rems {
    r(2.0)
}
pub fn add_photo_preview_w() -> Rems {
    r(200.0)
}
pub fn add_photo_preview_h() -> Rems {
    r(125.0)
}
pub fn rules_max_width() -> Rems {
    r(820.0)
}

/// Gallery columns for the available gallery column width in design px.
pub fn gallery_cols(avail_width: f32) -> usize {
    ((avail_width + GALLERY_GRID_GAP_PX) / (300.0 + GALLERY_GRID_GAP_PX))
        .floor()
        .clamp(1.0, 3.0) as usize
}

/// 16:10 tile height for the given available gallery column width and column count.
pub fn gallery_tile_height(avail_width: f32, cols: usize) -> Rems {
    let c = cols.max(1) as f32;
    let col_w =
        ((avail_width - GALLERY_GRID_GAP_PX * (cols.saturating_sub(1) as f32)) / c).max(160.0);
    r((col_w / 1.6).clamp(130.0, 260.0))
}

/// Available gallery column width in design px, accounting for the side panel when open.
pub fn gallery_avail_width(window_width: f32, panel_open: bool) -> f32 {
    let side = if panel_open && window_width >= PANEL_BREAKPOINT {
        GALLERY_PANEL_WIDTH_PX
    } else {
        0.0
    };
    let main_w = (window_width - side).max(0.0);
    let pad = if window_width < NARROW_WIDTH {
        24.0
    } else {
        48.0
    };
    (main_w - 2.0 * pad).clamp(0.0, 1000.0)
}

/// Profile cards per row on Home for a column width in design px.
pub fn cards_per_row(column_width: f32) -> usize {
    if column_width >= 820.0 {
        3
    } else if column_width >= 560.0 {
        2
    } else {
        1
    }
}

/// The column width in design px for a window width in design px.
pub fn column_width_for(window_width: f32) -> f32 {
    let pad = if window_width < NARROW_WIDTH {
        24.0
    } else {
        48.0
    };
    (window_width - 2.0 * pad).clamp(0.0, 1000.0)
}

pub fn plugin_row_pad_y() -> Rems {
    r(18.0)
}
pub fn plugin_row_pad_x() -> Rems {
    r(20.0)
}
pub fn plugin_name_width() -> Rems {
    r(120.0)
}

pub fn sheet_pad_y() -> Rems {
    r(8.0)
}
pub fn sheet_pad_x(narrow: bool) -> Rems {
    if narrow { r(20.0) } else { r(32.0) }
}
pub fn group_pad_y() -> Rems {
    r(24.0)
}
pub fn side_heading_width() -> Rems {
    r(168.0)
}
pub fn side_heading_nudge() -> Rems {
    r(10.0)
}
/// Below this sheet width, side headings stack above their rows.
pub const SHEET_STACK_WIDTH: f32 = 640.0;

pub fn row_pad_y() -> Rems {
    r(10.0)
}
pub fn row_pad_x() -> Rems {
    r(16.0)
}
pub fn opened_pad_top() -> Rems {
    r(14.0)
}
pub fn opened_gap() -> Rems {
    r(12.0)
}
pub fn screenshot_max_width() -> Rems {
    r(360.0)
}
pub fn screenshot_max_height() -> Rems {
    r(200.0)
}

/// Dated parts: the sheet's tall padding, each part's, and the text's
/// reading width.
pub fn parts_sheet_pad_y() -> Rems {
    r(6.0)
}
pub fn part_pad_y() -> Rems {
    r(18.0)
}
pub fn reading_width() -> Rems {
    r(760.0)
}
/// The note page's add box: 10 × 14 padding.
pub fn add_box_pad_y() -> Rems {
    r(10.0)
}
pub fn add_box_pad_x() -> Rems {
    r(14.0)
}
/// A pasted image waiting above the add box.
pub fn add_thumb_height() -> Rems {
    r(72.0)
}

pub fn menu_width() -> Rems {
    r(260.0)
}
pub fn menu_pad() -> Rems {
    r(6.0)
}
pub fn menu_row_height() -> Rems {
    r(34.0)
}
pub fn menu_child_indent() -> Rems {
    r(16.0)
}
pub const FLOAT_GAP_PX: f32 = 6.0;

pub fn search_width() -> Rems {
    r(560.0)
}
pub fn search_row_pad_y() -> Rems {
    r(8.0)
}
pub fn search_max_list_height() -> Rems {
    r(380.0)
}

pub fn toast_height() -> Rems {
    r(44.0)
}

pub fn capture_width_px() -> f32 {
    620.0
}
pub fn capture_thumb_width() -> Rems {
    r(160.0)
}
pub fn capture_thumb_height() -> Rems {
    r(104.0)
}
pub fn capture_footer_height() -> Rems {
    r(52.0)
}
pub fn capture_window_size(ui_scale: f32, has_image: bool) -> Size<Pixels> {
    let k = ui_scale.clamp(0.90, 1.50);
    let h = if has_image { 204.0 } else { 180.0 };
    size(px(capture_width_px() * k), px(h * k))
}
/// Quick capture while a menu of `rows` rows is open: tall enough for the menu to open
/// upward from the footer. `extra_px` covers a menu divider or search box.
pub fn capture_window_size_with_menu(
    ui_scale: f32,
    has_image: bool,
    rows: usize,
    extra_px: f32,
) -> Size<Pixels> {
    let base = capture_window_size(ui_scale, has_image);
    let k = ui_scale.clamp(0.90, 1.50);
    // Rows, the menu's padding and border, any divider/search header, the gap, the footer and a top margin.
    let menu = rows.max(1) as f32 * 34.0 + 2.0 * 6.0 + 2.0 + extra_px;
    let h = (52.0 + FLOAT_GAP_PX + menu + 12.0) * k;
    size(base.width, px(f32::from(base.height).max(h)))
}
pub const CAPTURE_MENU_DIVIDER_PX: f32 = 10.0;
pub const CAPTURE_MENU_SEARCH_PX: f32 = 42.0;
/// The widest a footer choice's value gets before it ends in `…`.
pub fn capture_choice_max_width() -> Rems {
    r(200.0)
}

// ---------------------------------------------------------------------------
// Palettes: Night and Day
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Day,
    Night,
}

impl ThemeMode {
    pub fn palette(self) -> Palette {
        match self {
            ThemeMode::Day => Palette::day(),
            ThemeMode::Night => Palette::night(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub mode: ThemeMode,
    pub shell: Hsla,
    pub surface: Hsla,
    pub surface_hi: Hsla,
    pub lift: Hsla,
    pub float: Hsla,
    pub control: Hsla,
    pub control_hi: Hsla,
    pub edge: Hsla,
    pub line: Hsla,
    pub line_strong: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub danger: Hsla,
    shadow_lift: Option<(Hsla, Hsla)>,
    shadow_float_color: Hsla,
}

impl Palette {
    pub fn night() -> Self {
        Self {
            mode: ThemeMode::Night,
            shell: rgb(0x0F1012).into(),
            surface: rgb(0x17191C).into(),
            surface_hi: rgb(0x1E2125).into(),
            lift: rgb(0x1E2125).into(),
            float: rgb(0x1A1C20).into(),
            control: rgb(0x262A2F).into(),
            control_hi: rgb(0x30343A).into(),
            edge: rgba(0xFFFFFF0A).into(),
            line: rgba(0xFFFFFF10).into(),
            line_strong: rgba(0xFFFFFF1F).into(),
            text: rgb(0xE8E9EC).into(),
            muted: rgb(0x9B9FA8).into(),
            accent: rgb(0xA3B0FF).into(),
            on_accent: rgb(0x0F1012).into(),
            danger: rgb(0xFF8A80).into(),
            shadow_lift: None,
            shadow_float_color: rgba(0x00000073).into(),
        }
    }

    pub fn day() -> Self {
        Self {
            mode: ThemeMode::Day,
            shell: rgb(0xECEEF1).into(),
            surface: rgb(0xFAFBFC).into(),
            surface_hi: rgb(0xF0F1F4).into(),
            lift: rgb(0xFFFFFF).into(),
            float: rgb(0xFFFFFF).into(),
            control: rgb(0xE4E6EA).into(),
            control_hi: rgb(0xD9DCE1).into(),
            edge: rgba(0x10141C14).into(),
            line: rgba(0x10141C14).into(),
            line_strong: rgba(0x10141C29).into(),
            text: rgb(0x15171B).into(),
            muted: rgb(0x5B606B).into(),
            accent: rgb(0x3B4FD8).into(),
            on_accent: rgb(0xFFFFFF).into(),
            danger: rgb(0xB3302A).into(),
            shadow_lift: Some((rgba(0x10141C14).into(), rgba(0x10141C0F).into())),
            shadow_float_color: rgba(0x10141C24).into(),
        }
    }

    /// The focus ring colour: `muted`, so the accent keeps its three jobs.
    pub fn focus(&self) -> Hsla {
        self.muted
    }

    /// The widened card's shadow (Day only), scaled by `t` (0 = none, 1 = full).
    pub fn shadow_lift(&self, window: &Window, t: f32) -> Vec<BoxShadow> {
        let Some((wide, tight)) = self.shadow_lift else {
            return Vec::new();
        };
        let t = t.clamp(0.0, 1.0);
        if t <= 0.001 {
            return Vec::new();
        }
        vec![
            BoxShadow {
                color: wide.opacity(t),
                offset: point(px(0.0), to_pixels(window, 4.0)),
                blur_radius: to_pixels(window, 16.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: tight.opacity(t),
                offset: point(px(0.0), to_pixels(window, 1.0)),
                blur_radius: to_pixels(window, 2.0),
                spread_radius: px(0.0),
            },
        ]
    }

    /// Floating things: `0 12 32`.
    pub fn shadow_float(&self, window: &Window) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.shadow_float_color,
            offset: point(px(0.0), to_pixels(window, 12.0)),
            blur_radius: to_pixels(window, 32.0),
            spread_radius: px(0.0),
        }]
    }
}

/// Mixes two colours in sRGB: `t = 0` gives `a`, `t = 1` gives `b`.
pub fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let ra = Rgba::from(a);
    let rb = Rgba::from(b);
    Rgba {
        r: ra.r + (rb.r - ra.r) * t,
        g: ra.g + (rb.g - ra.g) * t,
        b: ra.b + (rb.b - ra.b) * t,
        a: ra.a + (rb.a - ra.a) * t,
    }
    .into()
}

/// Linear interpolation for animated values.
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

// ---------------------------------------------------------------------------
// The inbox, and tests that keep the look to its own sizes
// ---------------------------------------------------------------------------

/// Available scrolling height for the inbox.
pub fn inbox_max_height() -> Rems {
    rems(30.0)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::*;

    #[test]
    fn no_raw_sizes_or_hex_colours_outside_theme_and_components() {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs_files(&src_dir, &mut files);

        let mut violations = Vec::new();
        for path in files {
            let rel = path
                .strip_prefix(&src_dir)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if rel == "theme.rs" || rel.starts_with("components/") {
                continue;
            }
            let content = fs::read_to_string(&path).expect("read source file");
            for (idx, line) in content.lines().enumerate() {
                let code = strip_line_comment(line);
                if has_call(code, "px(") {
                    violations.push(format!("{rel}:{}: raw `px(` call", idx + 1));
                }
                if has_call(code, "rems(") {
                    violations.push(format!("{rel}:{}: raw `rems(` call", idx + 1));
                }
                if has_call(code, "rgb(") || has_call(code, "rgba(") || has_call(code, "hsla(") {
                    violations.push(format!("{rel}:{}: raw colour constructor", idx + 1));
                }
                if has_hex_colour(code) {
                    violations.push(format!("{rel}:{}: raw hex colour", idx + 1));
                }
            }
        }
        assert!(
            violations.is_empty(),
            "Raw sizes or colours outside theme.rs and components:\n{}",
            violations.join("\n")
        );
    }

    #[test]
    fn four_sizes_three_weights_nothing_below_13px() {
        let styles = [
            SMALL,
            SMALL_MEDIUM,
            SMALL_STRONG,
            BODY,
            BODY_MEDIUM,
            BODY_STRONG,
            LARGE,
            SAID,
            DISPLAY,
            CODE,
        ];
        for s in styles {
            assert!(s.size_px >= 13.0, "text below 13px is banned");
            assert!(
                [13.0, 15.0, 22.0, 34.0].contains(&s.size_px),
                "only the four sizes of the design"
            );
            assert!(matches!(
                s.weight,
                FontWeight::NORMAL | FontWeight::MEDIUM | FontWeight::SEMIBOLD
            ));
        }
        assert_eq!(CODE.font, MONO);
    }

    #[test]
    fn ease_is_monotonic_and_pinned() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        let mut prev = 0.0;
        for i in 1..=100 {
            let v = ease(i as f32 / 100.0);
            assert!(v >= prev - 1e-4);
            prev = v;
        }
    }

    #[test]
    fn cards_per_row_follows_column_width() {
        assert_eq!(cards_per_row(column_width_for(1280.0)), 3);
        assert_eq!(cards_per_row(column_width_for(800.0)), 2);
        assert_eq!(cards_per_row(column_width_for(600.0)), 1);
        assert_eq!(cards_per_row(500.0), 1);
        assert_eq!(gallery_cols(gallery_avail_width(1280.0, false)), 3);
        assert_eq!(gallery_cols(gallery_avail_width(1280.0, true)), 2);
        assert_eq!(gallery_cols(gallery_avail_width(600.0, false)), 1);
    }

    #[test]
    fn mix_hits_both_ends() {
        let a: Hsla = rgb(0x000000).into();
        let b: Hsla = rgb(0xFFFFFF).into();
        assert_eq!(mix(a, b, 0.0), a);
        assert_eq!(mix(a, b, 1.0), b);
        let mid = Rgba::from(mix(a, b, 0.5));
        assert!((mid.r - 0.5).abs() < 0.01);
    }

    fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    fn strip_line_comment(line: &str) -> &str {
        match line.find("//") {
            Some(i) => &line[..i],
            None => line,
        }
    }

    fn has_call(code: &str, needle: &str) -> bool {
        let bytes = code.as_bytes();
        let nbytes = needle.as_bytes();
        let mut i = 0;
        while i + nbytes.len() <= bytes.len() {
            if &bytes[i..i + nbytes.len()] == nbytes {
                let prev_ok = i == 0
                    || !(bytes[i - 1].is_ascii_alphanumeric()
                        || bytes[i - 1] == b'_'
                        || bytes[i - 1] == b':');
                if prev_ok {
                    return true;
                }
            }
            i += 1;
        }
        false
    }

    fn has_hex_colour(code: &str) -> bool {
        let bytes = code.as_bytes();
        for i in 0..bytes.len() {
            if i + 8 <= bytes.len()
                && bytes[i] == b'0'
                && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X')
                && bytes[i + 2..i + 8].iter().all(|b| b.is_ascii_hexdigit())
            {
                return true;
            }
            if i + 7 <= bytes.len()
                && bytes[i] == b'#'
                && bytes[i + 1..i + 7].iter().all(|b| b.is_ascii_hexdigit())
            {
                return true;
            }
        }
        false
    }
}
