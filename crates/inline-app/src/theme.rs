//! Design tokens for Inline ("Page").
//!
//! Every colour, type style, spacing step, radius, proportion-table control size,
//! and fixed layout dimension from the design lives here.
//! All visual sizes are expressed in `Rems` (`window.rem_size = 16 px * ui_scale`)
//! so changing UI scale resizes everything proportionally.

// Complete the design token set.
#![allow(dead_code)]

use gpui::{
    BoxShadow, FontFeatures, FontWeight, Hsla, Pixels, Rems, Size, Styled, Window, point, px, rems,
    rgb, rgba, size,
};

// ---------------------------------------------------------------------------
// Base scale helpers
// ---------------------------------------------------------------------------

pub const BASE_REM_PX: f32 = 16.0;

/// Converts logical px at 100% UI scale into `Rems`.
#[inline]
pub fn r(logical_px: f32) -> Rems {
    rems(logical_px / BASE_REM_PX)
}

/// Computes `window.rem_size` (`16 px * ui_scale`) for a UI scale (`0.90..=1.50`).
pub fn rem_size_for_scale(ui_scale: f32) -> Pixels {
    let clamped = ui_scale.clamp(0.90, 1.50);
    px(BASE_REM_PX * clamped)
}

/// Applies the current UI scale (`0.90..=1.50`) to `window.rem_size`.
pub fn apply_ui_scale(window: &mut Window, ui_scale: f32) {
    window.set_rem_size(rem_size_for_scale(ui_scale));
}

/// Hairline thickness: 1 logical px snapped to whole device pixels (`max(1, floor(scale))`).
pub fn hairline(window: &Window) -> Pixels {
    let s = window.scale_factor().max(1.0);
    px(s.floor().max(1.0) / s)
}

/// Default initial window size (1280 × 800, the design).
pub fn default_window_size() -> Size<Pixels> {
    size(px(1280.0), px(800.0))
}

/// Custom window size clamped to at least the minimum window size.
pub fn window_size(width: f32, height: f32) -> Size<Pixels> {
    size(px(width.max(600.0)), px(height.max(480.0)))
}

/// Minimum window size (600 × 480, the design).
pub fn min_window_size() -> Size<Pixels> {
    size(px(600.0), px(480.0))
}

/// Tabular numerals OpenType feature (`tnum`, the design).
pub fn tabular_nums() -> FontFeatures {
    FontFeatures(std::sync::Arc::new(vec![("tnum".to_string(), 1)]))
}

// ---------------------------------------------------------------------------
// Typefaces & type styles (the design — the only six)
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

/// Extension to apply a `TextStyleToken` to any GPUI `Styled` element.
pub trait TextStyled: Styled {
    fn text_token(self, style: TextStyleToken) -> Self {
        self.font_family(style.font)
            .text_size(style.size())
            .line_height(style.line())
            .font_weight(style.weight)
    }
}

impl<T: Styled> TextStyled for T {}

pub const TITLE: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 22.0,
    line_px: 30.0,
    weight: FontWeight::SEMIBOLD,
};

pub const HEADING: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 16.0,
    line_px: 24.0,
    weight: FontWeight::SEMIBOLD,
};

pub const READ: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 15.0,
    line_px: 24.0,
    weight: FontWeight::NORMAL,
};

pub const READ_LEAD: TextStyleToken = READ.with_weight(FontWeight::MEDIUM);

pub const UI: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 13.0,
    line_px: 20.0,
    weight: FontWeight::NORMAL,
};

pub const UI_MEDIUM: TextStyleToken = UI.with_weight(FontWeight::MEDIUM);

pub const META: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 12.0,
    line_px: 16.0,
    weight: FontWeight::NORMAL,
};

pub const CODE: TextStyleToken = TextStyleToken {
    font: MONO,
    size_px: 13.0,
    line_px: 20.0,
    weight: FontWeight::NORMAL,
};

pub const CODE_HEADING: TextStyleToken = CODE.with_weight(FontWeight::MEDIUM);

// ---------------------------------------------------------------------------
// Spacing (4 px grid, the design)
// ---------------------------------------------------------------------------

pub fn s1() -> Rems {
    r(4.0)
}
pub fn s2() -> Rems {
    r(8.0)
}
pub fn s3() -> Rems {
    r(12.0)
}
pub fn s4() -> Rems {
    r(16.0)
}
pub fn s5() -> Rems {
    r(24.0)
}
pub fn s6() -> Rems {
    r(36.0)
}
pub fn s7() -> Rems {
    r(40.0)
}

// ---------------------------------------------------------------------------
// Radii
// ---------------------------------------------------------------------------

pub fn r_thumb() -> Rems {
    r(2.0)
}
pub fn r_ctl() -> Rems {
    r(4.0)
}
pub fn r_float() -> Rems {
    r(8.0)
}
pub fn r_dot() -> Rems {
    r(3.0)
}

// ---------------------------------------------------------------------------
// Motion
// ---------------------------------------------------------------------------

pub const T_FAST_MS: u64 = 90;
pub const T_BASE_MS: u64 = 160;

/// Returns `Duration::ZERO` when Windows Reduce Motion is active.
pub fn motion_duration(ms: u64, reduce_motion: bool) -> std::time::Duration {
    if reduce_motion {
        std::time::Duration::ZERO
    } else {
        std::time::Duration::from_millis(ms)
    }
}

/// Evaluates `cubic-bezier(0.2, 0.0, 0.0, 1.0)` (the design `ease`).
pub fn ease_standard(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x == 0.0 || x == 1.0 {
        return x;
    }
    // Solve B_x(t) = x for t via Newton-Raphson (P1x = 0.2, P2x = 0.0).
    let mut t = x;
    for _ in 0..6 {
        let u = 1.0 - t;
        let bx = 3.0 * u * u * t * 0.2 + t * t * t;
        let dbx = 3.0 * u * u * 0.2 - 6.0 * u * t * 0.2 + 3.0 * t * t;
        if dbx.abs() < 1e-6 {
            break;
        }
        t = (t - (bx - x) / dbx).clamp(0.0, 1.0);
    }
    // Evaluate B_y(t) with P1y = 0.0, P2y = 1.0.
    let u = 1.0 - t;
    3.0 * u * t * t + t * t * t
}

// ---------------------------------------------------------------------------
// Proportion table
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlSpec {
    pub height_px: f32,
    pub text: TextStyleToken,
    pub icon_px: f32,
    pub pad_x_px: f32,
    pub pad_x_bordered_px: f32,
    pub gap_px: f32,
    pub radius_px: f32,
}

impl ControlSpec {
    #[inline]
    pub fn height(self) -> Rems {
        r(self.height_px)
    }
    #[inline]
    pub fn icon(self) -> Rems {
        r(self.icon_px)
    }
    #[inline]
    pub fn pad_x(self) -> Rems {
        r(self.pad_x_px)
    }
    #[inline]
    pub fn pad_x_bordered(self) -> Rems {
        r(self.pad_x_bordered_px)
    }
    #[inline]
    pub fn gap(self) -> Rems {
        r(self.gap_px)
    }
    #[inline]
    pub fn radius(self) -> Rems {
        r(self.radius_px)
    }
}

pub const CTL_SM: ControlSpec = ControlSpec {
    height_px: 24.0,
    text: UI,
    icon_px: 12.0,
    pad_x_px: 6.0,
    pad_x_bordered_px: 6.0,
    gap_px: 4.0,
    radius_px: 4.0,
};

pub const CTL_MD: ControlSpec = ControlSpec {
    height_px: 28.0,
    text: UI,
    icon_px: 12.0,
    pad_x_px: 8.0,
    pad_x_bordered_px: 12.0,
    gap_px: 6.0,
    radius_px: 4.0,
};

pub const CTL_LG: ControlSpec = ControlSpec {
    height_px: 36.0,
    text: READ,
    icon_px: 16.0,
    pad_x_px: 16.0,
    pad_x_bordered_px: 16.0,
    gap_px: 8.0,
    radius_px: 4.0,
};

// ---------------------------------------------------------------------------
// Fixed layout sizes
// ---------------------------------------------------------------------------

pub fn top_bar_height() -> Rems {
    r(44.0)
}
pub fn caption_btn_width() -> Rems {
    r(46.0)
}
pub fn caption_btn_height() -> Rems {
    r(44.0)
}
pub fn caption_icon_size() -> Rems {
    r(10.0)
}

pub fn column_max_width() -> Rems {
    r(688.0)
}
pub fn column_pad_x() -> Rems {
    r(24.0)
}
pub fn column_pad_top() -> Rems {
    r(40.0)
}
pub fn column_pad_bottom() -> Rems {
    r(96.0)
}

pub fn item_pad_y() -> Rems {
    r(5.0)
}
pub fn item_extend_x() -> Rems {
    r(10.0)
}

pub fn menu_width() -> Rems {
    r(248.0)
}
pub fn menu_pad() -> Rems {
    r(4.0)
}
pub fn menu_top() -> Rems {
    r(40.0)
}
pub fn menu_item_height() -> Rems {
    r(32.0)
}
pub fn menu_child_indent() -> Rems {
    r(24.0)
}

pub fn search_width() -> Rems {
    r(560.0)
}
pub fn search_row_height() -> Rems {
    r(32.0)
}
pub fn capture_width() -> Rems {
    r(600.0)
}
pub fn capture_max_height() -> Rems {
    r(420.0)
}
pub fn capture_thumb_width() -> Rems {
    r(160.0)
}
pub fn capture_thumb_height() -> Rems {
    r(104.0)
}
pub fn capture_footer_height() -> Rems {
    r(44.0)
}
pub fn capture_window_size(ui_scale: f32, has_image: bool) -> Size<Pixels> {
    let k = ui_scale.clamp(0.90, 1.50);
    let h = if has_image { 184.0 } else { 156.0 };
    size(px(600.0 * k), px(h * k))
}
pub fn search_max_list_height() -> Rems {
    // Exactly 8 rows (8 * 32 = 256) + top/bottom menu_pad (8) = 264 so rows never half-clip.
    r(264.0)
}
pub fn opened_anim_max_height() -> Rems {
    r(320.0)
}
pub fn float_anim_offset_y(progress: f32) -> Rems {
    r(-4.0 * (1.0 - progress.clamp(0.0, 1.0)))
}
pub fn toast_height() -> Rems {
    r(44.0)
}

pub fn thumb_width() -> Rems {
    r(24.0)
}
pub fn thumb_height() -> Rems {
    r(16.0)
}
pub fn thumb_top_offset() -> Rems {
    // Centres a 16 px thumbnail against the 24 px first text line: (24 - 16) / 2 = 4.
    r(4.0)
}

pub fn screenshot_max_width() -> Rems {
    r(360.0)
}
pub fn screenshot_max_height() -> Rems {
    r(168.0)
}

pub fn dot_size() -> Rems {
    r(6.0)
}
pub fn dot_offset_left() -> Rems {
    r(20.0)
}
pub fn dot_offset_top() -> Rems {
    // 5 px row top padding + (24 px first line - 6 px dot) / 2 = 14 px.
    r(14.0)
}

pub fn scrollbar_width() -> Rems {
    r(6.0)
}

pub fn focus_ring_width() -> Rems {
    r(2.0)
}
pub fn focus_ring_offset() -> Rems {
    r(2.0)
}

pub fn agent_underline_height() -> Rems {
    r(2.0)
}

pub fn home_row_pad_y() -> Rems {
    r(12.0)
}
pub fn home_row_pad_x() -> Rems {
    r(16.0)
}
pub fn home_card_height() -> Rems {
    r(160.0)
}
pub fn home_card_expanded_left_width() -> Rems {
    r(216.0)
}
pub fn home_card_tucked_width(total_cards: usize) -> Rems {
    // When 2 cards are shown, give the tucked card enough room to stay legible;
    // when 3-5 cards are shown, tuck siblings neatly like stacked folder tabs.
    if total_cards <= 2 {
        r(148.0)
    } else if total_cards == 3 {
        r(88.0)
    } else {
        r(64.0)
    }
}
pub fn home_tab_divider_height() -> Rems {
    r(16.0)
}

// ---------------------------------------------------------------------------
// Palettes: Day and Night
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Day,
    Night,
}

impl ThemeMode {
    pub fn toggle(self) -> Self {
        match self {
            ThemeMode::Day => ThemeMode::Night,
            ThemeMode::Night => ThemeMode::Day,
        }
    }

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
    pub bg: Hsla,
    pub raised: Hsla,
    pub hover: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub text_faint: Hsla,
    pub accent: Hsla,
    pub danger: Hsla,
    pub selection_bg: Hsla,
    pub selection_fg: Hsla,
    pub shadow_color: Hsla,
}

impl Palette {
    // Character pass lever 2: faint cool slate tint on bg/raised/borders
    // and richer cobalt accent (#234DF0 Day 5.4:1, #82A0FF Night 7.7:1). Still passes WCAG AA.
    pub fn day() -> Self {
        let bg: Hsla = rgb(0xF4F6FA).into();
        let accent: Hsla = rgb(0x234DF0).into();
        Self {
            mode: ThemeMode::Day,
            bg,
            raised: rgb(0xFDFEFF).into(),
            // text (#111318) at 4.5% alpha
            hover: rgba(0x1113180C).into(),
            border: rgb(0xDFE4EC).into(),
            border_strong: rgb(0xC7D0DD).into(),
            text: rgb(0x111318).into(),
            text_muted: rgb(0x474F61).into(),
            text_faint: rgb(0x60687A).into(),
            accent,
            danger: rgb(0xC8281C).into(),
            selection_bg: accent,
            selection_fg: bg,
            // rgba(15, 25, 50, 0.12)
            shadow_color: rgba(0x0F19321F).into(),
        }
    }

    pub fn night() -> Self {
        let bg: Hsla = rgb(0x0F1218).into();
        let accent: Hsla = rgb(0x82A0FF).into();
        Self {
            mode: ThemeMode::Night,
            bg,
            raised: rgb(0x181C24).into(),
            // text (#E6E9F0) at 5% alpha
            hover: rgba(0xE6E9F00D).into(),
            border: rgb(0x212733).into(),
            border_strong: rgb(0x313949).into(),
            text: rgb(0xE6E9F0).into(),
            text_muted: rgb(0x9FA7B8).into(),
            text_faint: rgb(0x838C9E).into(),
            accent,
            danger: rgb(0xFF7B72).into(),
            selection_bg: accent,
            selection_fg: bg,
            // rgba(0, 0, 0, 0.45)
            shadow_color: rgba(0x00000073).into(),
        }
    }

    /// Floating surface shadow: `0 8 24` scaled by current `rem_size`.
    pub fn shadow_float(&self, window: &Window) -> Vec<BoxShadow> {
        let rem = window.rem_size();
        vec![BoxShadow {
            color: self.shadow_color,
            offset: point(px(0.0), rem * (8.0 / BASE_REM_PX)),
            blur_radius: rem * (24.0 / BASE_REM_PX),
            spread_radius: px(0.0),
        }]
    }
}

// ---------------------------------------------------------------------------
// The inbox, and tests that keep the look to its own sizes test
// ---------------------------------------------------------------------------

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

            // Allowed locations: theme.rs and the components module.
            if rel == "theme.rs" || rel == "components.rs" || rel.starts_with("components/") {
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
    fn type_styles_never_below_12px_and_weights_valid() {
        let styles = [
            TITLE,
            HEADING,
            READ,
            READ_LEAD,
            UI,
            UI_MEDIUM,
            META,
            CODE,
            CODE_HEADING,
        ];
        for s in styles {
            assert!(s.size_px >= 12.0, "text below 12px is banned");
            assert!(
                matches!(
                    s.weight,
                    FontWeight::NORMAL | FontWeight::MEDIUM | FontWeight::SEMIBOLD
                ),
                "only weights 400, 500, 600 are allowed"
            );
        }
    }

    #[test]
    fn proportion_table_matches_design_spec() {
        assert_eq!(CTL_SM.height_px, 24.0);
        assert_eq!(CTL_MD.height_px, 28.0);
        assert_eq!(CTL_LG.height_px, 36.0);
        assert_eq!(CTL_MD.pad_x_px, 8.0);
        assert_eq!(CTL_MD.pad_x_bordered_px, 12.0);
        assert_eq!(CTL_MD.icon_px, 12.0);
        assert_eq!(CTL_LG.icon_px, 16.0);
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
            // `0xRRGGBB` or `0xRRGGBBAA`
            if i + 8 <= bytes.len()
                && bytes[i] == b'0'
                && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X')
                && bytes[i + 2..i + 8].iter().all(|b| b.is_ascii_hexdigit())
            {
                return true;
            }
            // `#RRGGBB` inside a string literal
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
