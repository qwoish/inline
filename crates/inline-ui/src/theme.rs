//! Design tokens for Inline.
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

/// A board's own sizes, in board units at 100%: they grow and shrink with its zoom, so they
/// aren't rems.
pub mod board {
    pub const TEXT: f32 = 17.0;
    pub const TEXT_BIG: f32 = 34.0;
    pub const CARD_TITLE: f32 = 16.0;
    pub const CARD_TEXT: f32 = 15.0;
    pub const PICTURE_CORNER: f32 = 8.0;
    pub const CARD_CORNER: f32 = 12.0;
    pub const FRAME_CORNER: f32 = 18.0;
    pub const SHAPE_CORNER: f32 = 10.0;
    pub const LINE: f32 = 2.0;
    /// A mark drawn on a picture on a board: a little bolder than a shape, so it reads as red ink.
    pub const MARK_LINE: f32 = 3.0;
    /// A frame is picked up by its name: this much at its top.
    pub const FRAME_GRIP: f32 = 48.0;
    /// How dark the shadow under a picture is, and the round mark on a video.
    pub const PICTURE_SHADOW: f32 = 0.2;
    pub const PLAY_BADGE: f32 = 0.6;
    /// How strong the highlighter is.
    pub const HIGHLIGHT: f32 = 0.38;
    /// The board's own fonts, as Excalidraw's: hand-drawn, plain and code.
    pub const HAND: &str = "Excalifont";
    pub const NORMAL: &str = "Nunito";
    pub const CODE: &str = "Comic Shanns";
    /// Words on a board sit at this line height, as in Excalidraw.
    pub const LINE_HEIGHT: f32 = 1.25;
    /// The colours offered for strokes and fills, as JSON Canvas colours: none is the
    /// board's ink, then red, green, blue, orange and purple; fills offer yellow for purple.
    pub const STROKES: [Option<&str>; 6] =
        [None, Some("1"), Some("4"), Some("5"), Some("2"), Some("6")];
    pub const FILLS: [Option<&str>; 5] = [None, Some("1"), Some("4"), Some("5"), Some("3")];
}

/// A board stroke's or words' colour, from a JSON Canvas colour ("1" to "6" or `#rrggbb`):
/// Excalidraw's open colours, lighter at night so they read on the dark ground. None is the
/// board's ink.
pub fn board_ink(pal: &Palette, token: Option<&str>) -> Hsla {
    let day = pal.mode == ThemeMode::Day;
    let hex = match token {
        None => return pal.text,
        Some("1") => {
            if day {
                0xE03131
            } else {
                0xFF6B6B
            }
        }
        Some("2") => {
            if day {
                0xF08C00
            } else {
                0xFFA94D
            }
        }
        Some("3") => {
            if day {
                0xE8A800
            } else {
                0xFCC419
            }
        }
        Some("4") => {
            if day {
                0x2F9E44
            } else {
                0x51CF66
            }
        }
        Some("5") => {
            if day {
                0x1971C2
            } else {
                0x4DABF7
            }
        }
        Some("6") => {
            if day {
                0x9C36B5
            } else {
                0xCC5DE8
            }
        }
        Some(other) => match parse_hex(other) {
            Some(h) => h,
            None => return pal.text,
        },
    };
    rgb(hex).into()
}

/// A board fill's colour, the same way: Excalidraw's light washes by day, deep ones at night.
pub fn board_wash(pal: &Palette, token: &str) -> Hsla {
    let day = pal.mode == ThemeMode::Day;
    let hex = match token {
        "1" => {
            if day {
                0xFFC9C9
            } else {
                0x4D2426
            }
        }
        "2" => {
            if day {
                0xFFD8A8
            } else {
                0x4A3218
            }
        }
        "3" => {
            if day {
                0xFFEC99
            } else {
                0x45401A
            }
        }
        "4" => {
            if day {
                0xB2F2BB
            } else {
                0x1F3D25
            }
        }
        "5" => {
            if day {
                0xA5D8FF
            } else {
                0x1B3550
            }
        }
        "6" => {
            if day {
                0xEEBEFA
            } else {
                0x3E2547
            }
        }
        other => match parse_hex(other) {
            Some(h) => h,
            None => return pal.surface_hi,
        },
    };
    rgb(hex).into()
}

/// A fill's pencil lines: the wash by day, as Excalidraw draws them; at night the deep washes
/// would vanish into the ground, so they're the stroke's colour, dimmed.
pub fn board_hatch(pal: &Palette, token: &str) -> Hsla {
    if pal.mode == ThemeMode::Day || parse_hex(token).is_some() {
        board_wash(pal, token)
    } else {
        mix(board_ink(pal, Some(token)), pal.shell, 0.45)
    }
}

fn parse_hex(s: &str) -> Option<u32> {
    let h = s.strip_prefix('#')?;
    (h.len() == 6)
        .then(|| u32::from_str_radix(h, 16).ok())
        .flatten()
}

/// Converts logical px at 100% UI scale into `Rems`.
#[inline]
pub fn r(logical_px: f32) -> Rems {
    rems(logical_px / BASE_REM_PX)
}

/// How big 100% draws, against the sizes written in this file: everything a little smaller than the old 90%, with small
/// text kept at `MIN_TEXT_PX`.
pub const LOOK: f32 = 0.86;

/// No text draws smaller than this, in window px, at any UI scale.
pub const MIN_TEXT_PX: f32 = 12.0;

static DRAWN_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// What one design px draws as, in window px, at this UI scale.
pub fn drawn_scale(ui_scale: f32) -> f32 {
    LOOK * ui_scale.clamp(0.90, 1.50)
}

/// Design px that draw as at least `drawn_px` window px at the current scale.
pub fn at_least(design_px: f32, drawn_px: f32) -> f32 {
    design_px.max(drawn_px / current_drawn_scale())
}

fn current_drawn_scale() -> f32 {
    let bits = DRAWN_SCALE.load(std::sync::atomic::Ordering::Relaxed);
    if bits == 0 {
        LOOK
    } else {
        f32::from_bits(bits)
    }
}

/// `window.rem_size` for a UI scale (`0.90..=1.50`).
pub fn rem_size_for_scale(ui_scale: f32) -> Pixels {
    px(BASE_REM_PX * drawn_scale(ui_scale))
}

/// Applies the UI scale to `window.rem_size`.
pub fn apply_ui_scale(window: &mut Window, ui_scale: f32) {
    DRAWN_SCALE.store(
        drawn_scale(ui_scale).to_bits(),
        std::sync::atomic::Ordering::Relaxed,
    );
    window.set_rem_size(rem_size_for_scale(ui_scale));
}

/// Hairline: 1 logical px snapped to whole device pixels (`max(1, floor(scale))`).
pub fn hairline(window: &Window) -> Pixels {
    let s = window.scale_factor().max(1.0);
    px(s.floor().max(1.0) / s)
}

/// The window's width in design px (logical px at UI scale 100%).
pub fn window_width(window: &Window) -> f32 {
    let rem = f32::from(window.rem_size()).max(1.0);
    f32::from(window.viewport_size().width) / rem * BASE_REM_PX
}

/// The window's height in design px.
pub fn window_height(window: &Window) -> f32 {
    let rem = f32::from(window.rem_size()).max(1.0);
    f32::from(window.viewport_size().height) / rem * BASE_REM_PX
}

thread_local! {
    static BESIDE_THE_PAGE: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

/// Says how many design px the sidebar and the list take from the window being drawn, so
/// `layout_width` gives the page's own. Each window sets it as it starts to draw; windows
/// draw one at a time, on one thread.
pub fn set_beside_the_page(design_px: f32) {
    BESIDE_THE_PAGE.with(|w| w.set(design_px));
}

/// The page's width in design px, for the layout's breakpoints.
pub fn layout_width(window: &Window) -> f32 {
    (window_width(window) - BESIDE_THE_PAGE.with(|w| w.get())).max(0.0)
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

/// Setup's window, drawn at 100% like the app: the small one is an update
/// Inline started.
pub fn setup_window_size(small: bool) -> Size<Pixels> {
    let s = drawn_scale(1.0);
    size(px(560.0 * s), px(if small { 204.0 } else { 360.0 } * s))
}

// ---------------------------------------------------------------------------
// Type: one typeface
// ---------------------------------------------------------------------------

pub const SANS: &str = "Geist";
pub const MONO: &str = "Geist Mono";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyleToken {
    pub font: &'static str,
    pub size_px: f32,
    pub line_px: f32,
    pub weight: FontWeight,
}

impl TextStyleToken {
    /// The size in design px, raised so it never draws under `MIN_TEXT_PX`. Only a style that
    /// is smaller by itself ([`KEY_NAME`]) may, down to its own size.
    pub fn size_design(self) -> f32 {
        let least = self.size_px.min(MIN_TEXT_PX);
        self.size_px.max(least / current_drawn_scale())
    }

    #[inline]
    pub fn size(self) -> Rems {
        r(self.size_design())
    }

    /// The line height, raised with the size.
    #[inline]
    pub fn line(self) -> Rems {
        r(self.line_px * self.size_design() / self.size_px)
    }

    #[inline]
    pub const fn with_weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }
}

/// How wide a line of text draws in this style, in unscaled px. Text in a box that shrinks to
/// fit needs it, since GPUI only adds its own `…` in a box it already knows the width of.
pub fn text_width(text: &str, style: TextStyleToken, window: &Window) -> f32 {
    let text: gpui::SharedString = text.replace(['\n', '\r'], " ").into();
    let size = style.size().to_pixels(window.rem_size());
    let mut font = gpui::font(style.font);
    font.weight = style.weight;
    let run = gpui::TextRun {
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(text, size, &[run], None);
    f32::from(line.width) / f32::from(size) * style.size_design()
}

/// The text, cut with `…` if it's wider than `max_px` in this style.
pub fn cut_to(text: &str, style: TextStyleToken, max_px: f32, window: &Window) -> String {
    if text_width(text, style, window) <= max_px {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |n: usize| {
        let kept: String = chars[..n].iter().collect();
        format!("{}…", kept.trim_end())
    };
    // The longest start that fits.
    let (mut fits, mut too_long) = (0, chars.len());
    while too_long - fits > 1 {
        let n = (fits + too_long) / 2;
        if text_width(&cut(n), style, window) <= max_px {
            fits = n;
        } else {
            too_long = n;
        }
    }
    cut(fits)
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

/// 12 / 16: only the words under the sidebar's icons and the inbox number.
pub const TINY: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 12.0,
    line_px: 16.0,
    weight: FontWeight::MEDIUM,
};

/// The name under an icon in the sidebar's library: the one text under 12, as the user asked.
pub const KEY_NAME: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 11.0,
    line_px: 15.0,
    weight: FontWeight::MEDIUM,
};

/// `small` 13 / 20: tabs, buttons, side headings, descriptions, hints.
pub const SMALL: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 13.0,
    line_px: 20.0,
    weight: FontWeight::NORMAL,
};
/// Under a name, quieter than it: a count.
pub const SMALL_NOTE: TextStyleToken = TINY.with_weight(FontWeight::NORMAL);
pub const SMALL_MEDIUM: TextStyleToken = SMALL.with_weight(FontWeight::MEDIUM);
pub const SMALL_STRONG: TextStyleToken = SMALL.with_weight(FontWeight::SEMIBOLD);

/// `body` 15.7 / 23 (13.5 drawn at 100%): rules, the "when" line, sentences.
pub const BODY: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 15.7,
    line_px: 23.0,
    weight: FontWeight::NORMAL,
};
pub const BODY_MEDIUM: TextStyleToken = BODY.with_weight(FontWeight::MEDIUM);
pub const BODY_STRONG: TextStyleToken = BODY.with_weight(FontWeight::SEMIBOLD);

/// 17 / 24: a section's heading, a card's name, and lines you read rather than scan.
pub const LEAD: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 17.0,
    line_px: 24.0,
    weight: FontWeight::MEDIUM,
};
pub const LEAD_STRONG: TextStyleToken = LEAD.with_weight(FontWeight::SEMIBOLD);

/// 20 / 27: your words, or the rule itself when there are none, on a guide.
pub const QUOTE: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 20.0,
    line_px: 27.0,
    weight: FontWeight::MEDIUM,
};

/// 24 / 32: the title of a page whose content comes first (Saved, Tools, a project).
pub const TITLE: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 24.0,
    line_px: 32.0,
    weight: FontWeight::SEMIBOLD,
};

/// 19 / 26: a word under its picture in the Spellbook.
pub const SPELL_NAME: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 19.0,
    line_px: 26.0,
    weight: FontWeight::SEMIBOLD,
};

/// 42 / 48: a word on its own page.
pub const SPELL_WORD: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 42.0,
    line_px: 48.0,
    weight: FontWeight::SEMIBOLD,
};

/// 48 / 52: a profile's name on its cover, and nothing else.
pub const COVER: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 48.0,
    line_px: 52.0,
    weight: FontWeight::SEMIBOLD,
};

/// `large` 24 / 30: profile card names.
pub const LARGE: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 24.0,
    line_px: 30.0,
    weight: FontWeight::SEMIBOLD,
};

/// 24 / 32 at 500: your own words on an opened rule and in Quick capture.
pub const SAID: TextStyleToken = TextStyleToken {
    font: SANS,
    size_px: 24.0,
    line_px: 32.0,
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

pub const SEG_PX: f32 = 7.0;
pub fn r_seg() -> Rems {
    r(SEG_PX)
}
pub fn r_seg_track() -> Rems {
    r(10.0)
}
/// A control's corner, in design px.
pub const CTL_R_PX: f32 = 8.0;
pub fn r_ctl() -> Rems {
    r(CTL_R_PX)
}
pub fn r_row() -> Rems {
    r(10.0)
}
pub fn r_panel() -> Rems {
    r(13.0)
}
pub const CARD_PX: f32 = 14.0;
/// Wide enough to cover a card's square corner outside its round one.
pub const CORNER_RING_PX: f32 = 8.0;
pub fn r_card() -> Rems {
    r(CARD_PX)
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
    r(32.0)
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
    r(27.0)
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

pub const TITLE_BAR_PX: f32 = 46.0;
pub const SIDEBAR_PX: f32 = 76.0;
pub const LIST_PX: f32 = 232.0;
/// How narrow and how wide you can drag the list.
pub const LIST_MIN_PX: f32 = 180.0;
pub const LIST_MAX_PX: f32 = 420.0;
/// Below this window width the list floats over the page instead of sitting beside it.
pub const LIST_FLOATS_PX: f32 = 900.0;

pub fn title_bar_height() -> Rems {
    r(TITLE_BAR_PX)
}
pub fn sidebar_width() -> Rems {
    r(SIDEBAR_PX)
}
/// Above a sidebar icon.
pub fn sidebar_pad_top() -> Rems {
    r(7.0)
}
pub fn list_width() -> Rems {
    r(LIST_PX)
}
pub fn list_row_height() -> Rems {
    r(34.0)
}
/// A list row's left padding: child profiles step in.
pub fn list_indent(depth: usize) -> Rems {
    r(10.0 + 16.0 * depth as f32)
}
/// The sidebar's icons, and the small ones in tabs and buttons.
/// 18 drawn at 100%.
pub fn icon_size() -> Rems {
    r(21.0)
}
/// 14.5 drawn at 100%.
pub fn icon_small() -> Rems {
    r(17.0)
}
/// The square that marks a place in a list.
pub fn dab_size() -> Rems {
    r(10.0)
}
pub fn dab_radius() -> Rems {
    r(4.0)
}
/// Go to anything: its box and its rows.
pub fn go_input_height() -> Rems {
    r(58.0)
}
pub fn go_row_height() -> Rems {
    r(42.0)
}
/// The widest Home gets, and the space at the sides of pages that run edge to edge.
pub const HOME_MAX_PX: f32 = 1100.0;
pub const PAGE_EDGE_PX: f32 = 32.0;
/// A thing's card: a sheet of paper, a saved picture, a place.
pub fn thing_height() -> Rems {
    r(170.0)
}
pub fn thing_height_tall() -> Rems {
    r(230.0)
}
pub fn place_height() -> Rems {
    r(PLACE_PX)
}
pub const PLACE_PX: f32 = 130.0;
/// A profile inside the one you're on: its card's height, how narrow it gets, the room
/// between two, and the letter that stands in for a picture.
pub const INSIDE_PX: f32 = 168.0;
pub const INSIDE_MIN_W_PX: f32 = 230.0;
pub const INSIDE_GAP_PX: f32 = 14.0;
pub const INSIDE_LETTER_PX: f32 = 72.0;
/// A plugin's card on the Plugins page: its height, how narrow it gets, the room between.
pub const TOOL_CARD_PX: f32 = 250.0;
pub const TOOL_CARD_MIN_W_PX: f32 = 320.0;
/// The narrowest a place's tile gets on Home.
pub const PLACE_MIN_W_PX: f32 = 280.0;
/// A sheet of paper's one round corner.
pub fn paper_corner() -> Rems {
    r(22.0)
}
/// A tool's tile on the shelf, and on Home.
pub fn face_height() -> Rems {
    r(170.0)
}
pub fn face_height_small() -> Rems {
    r(120.0)
}
pub fn film_frame() -> (Rems, Rems) {
    (r(72.0), r(54.0))
}
/// The page's rounded top-left corner.
pub fn r_page() -> Rems {
    r(12.0)
}
/// The hotkey recorder in Settings: wide enough for "Press a key or combination".
pub fn hotkey_field_width() -> Rems {
    r(220.0)
}
/// How wide a tab is: up to 190, squeezing evenly to 56 when there are many.
pub const TAB_MAX_PX: f32 = 190.0;
pub const TAB_MIN_PX: f32 = 56.0;
pub fn tab_close_box() -> Rems {
    r(20.0)
}
pub fn search_field_width() -> Rems {
    r(210.0)
}
pub fn caption_btn_width() -> Rems {
    r(42.0)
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
/// Pictures on a wall: how wide each is at least and at most, the gap, the corner, and the
/// height a website's tile starts from.
pub const WALL_TILE_PX: f32 = 230.0;
pub const WALL_MAX_PX: f32 = 340.0;
pub const WALL_GAP_PX: f32 = 8.0;
pub const WALL_CORNER_PX: f32 = 6.0;
pub const SITE_TILE_PX: f32 = 168.0;
/// What a picture says, beside it when it's open.
pub const VIEWER_PANEL_PX: f32 = 360.0;
/// Words over a picture, and the dark they sit on.
pub fn on_picture() -> Hsla {
    rgb(0xFFFFFF).into()
}
/// What's left out of a picture being cut.
pub fn over_photo() -> Hsla {
    Hsla::from(rgb(0x000000)).opacity(0.44)
}
/// Under the words at the foot of a picture that's pointed at.
pub fn foot_fade() -> gpui::Background {
    let black = Hsla::from(rgb(0x000000));
    gpui::linear_gradient(
        180.0,
        gpui::linear_color_stop(black.opacity(0.0), 0.0),
        gpui::linear_color_stop(black.opacity(0.85), 1.0),
    )
}
pub fn under_words() -> gpui::Background {
    let black = Hsla::from(rgb(0x000000));
    gpui::linear_gradient(
        180.0,
        gpui::linear_color_stop(black.opacity(0.15), 0.2),
        gpui::linear_color_stop(black.opacity(0.88), 1.0),
    )
}

/// A profile's or project's cover: its height, and its sides.
pub const COVER_PX: f32 = 212.0;
pub const COVER_PAD_PX: f32 = PAGE_EDGE_PX;
/// Its pictures show from this page width, each at most this wide. A project's words keep
/// at least this much room beside its buttons.
pub const COVER_STRIP_FROM_PX: f32 = 1000.0;
pub const COVER_PICTURE_PX: f32 = 280.0;
pub const COVER_WORDS_PX: f32 = 260.0;
/// Under a cover: the column, the room between its parts, the narrowest step and column, and
/// the height of a picture over your words.
pub const GUIDE_MAX_PX: f32 = 1188.0;
pub const GUIDE_GAP_PX: f32 = 40.0;
/// A guide's words: how wide they run at most, and the room between their parts.
pub const GUIDE_READ_PX: f32 = 640.0;
pub const GUIDE_READ_GAP_PX: f32 = 28.0;
pub const STEP_MIN_PX: f32 = 200.0;
pub const TASTE_MIN_PX: f32 = 320.0;
pub const VOW_MIN_PX: f32 = 220.0;
pub const SAID_PICTURE_PX: f32 = 190.0;
/// Notes side by side.
pub const PAPER_CARD_PX: f32 = 250.0;
pub const PAPER_GAP_PX: f32 = 16.0;
/// A project's page has two columns from this width. Its picture stays between these heights.
pub const STATUS_TWO_FROM_PX: f32 = 720.0;
pub const HERO_MIN_PX: f32 = 180.0;
pub const HERO_MAX_PX: f32 = 420.0;

pub fn inbox_width() -> Rems {
    r(440.0)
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
pub fn gallery_narrow_image_max_h() -> Rems {
    r(260.0)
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
pub fn part_pad_y() -> Rems {
    r(18.0)
}
pub fn reading_width() -> Rems {
    r(760.0)
}
/// A note reads between these sizes, 17 to begin with.
pub const READ_MIN_PX: f32 = 14.0;
pub const READ_PX: f32 = 17.0;
pub const READ_MAX_PX: f32 = 24.0;
/// Settings' Note size choices between Normal and the ends.
pub const READ_SMALL_PX: f32 = 15.0;
pub const READ_LARGE_PX: f32 = 20.0;

/// Settings floats at most this wide, with its groups down the left this wide.
pub const SETTINGS_MAX_PX: f32 = 900.0;
pub const SETTINGS_NAV_PX: f32 = 176.0;
pub const SETTINGS_NAV_GAP_PX: f32 = 2.0;
/// The small dot before a state word, such as Connected or Working.
pub const DOT_PX: f32 = 7.0;

/// The first-start tour: its card beside a lit part, the wider card for a
/// step that asks something, the room kept round a lit part, and how far the card sits off it.
pub const TOUR_CARD_PX: f32 = 420.0;
pub const TOUR_WIDE_PX: f32 = 560.0;
pub const TOUR_LIT_PAD_PX: f32 = 6.0;
pub const TOUR_GAP_PX: f32 = 18.0;
/// How dark the tour makes everything but the lit part, by night and by day.
pub const TOUR_SHADE_NIGHT: f32 = 0.62;
pub const TOUR_SHADE_DAY: f32 = 0.38;

/// Theme pictures in one row of Settings.
pub const THEME_TILES_A_ROW: usize = 4;

/// The parts of a theme's small picture in Settings, in design px: a title bar, a sidebar
/// with a picked place and two names, and a page with a title, a card and a main button
/// beside a field.
pub mod tile {
    pub const BAR: f32 = 9.0;
    pub const SIDE: f32 = 24.0;
    pub const PAD: f32 = 8.0;
    pub const INSET: f32 = 6.0;
    pub const GAP: f32 = 4.0;
    pub const ROUND: f32 = 4.0;
    pub const ROUND_CONTROL: f32 = 3.0;
    pub const ROUND_LINE: f32 = 2.0;
    pub const PLACE_W: f32 = 18.0;
    pub const PLACE_H: f32 = 5.0;
    pub const NAME_W: f32 = 12.0;
    pub const TITLE_W: f32 = 44.0;
    pub const TITLE_H: f32 = 4.0;
    pub const TEXT_W: f32 = 64.0;
    pub const QUIET_W: f32 = 40.0;
    pub const LINE_H: f32 = 3.0;
    pub const BUTTON_W: f32 = 28.0;
    pub const CONTROL_H: f32 = 9.0;
    pub const LABEL_W: f32 = 14.0;
    pub const LABEL_H: f32 = 2.0;
    /// One of Inline's own icons.
    pub const ICON: f32 = 48.0;
    /// The check before the name of what's in use.
    pub const CHECK: f32 = 14.0;
}

/// A theme's small picture in Settings, wide and high.
pub fn theme_tile() -> (Rems, Rems) {
    (r(148.0), r(92.0))
}
/// The sheet a note is written on: its width, its least height, and its corners, with the
/// top right one turned.
pub const PAPER_MAX_PX: f32 = 860.0;
pub const PAPER_MIN_PX: f32 = 520.0;
/// A conversation's column on the Messages page, and the widest one of your messages gets.
pub const CHAT_COLUMN_PX: f32 = 680.0;
pub const CHAT_BUBBLE_MAX_PX: f32 = 470.0;
/// The Knock page's column, and the room beside it on a narrow page.
pub const KNOCK_COLUMN_PX: f32 = 860.0;
pub const KNOCK_PAD_PX: f32 = 24.0;
/// A version's picture in a conversation: the newest big, earlier ones small.
pub fn chat_picture(big: bool) -> (Rems, Rems) {
    if big {
        (r(280.0), r(186.0))
    } else {
        (r(108.0), r(72.0))
    }
}
pub fn r_chat_picture() -> Rems {
    r(10.0)
}
pub fn r_paper() -> Rems {
    r(4.0)
}
pub fn r_paper_turned() -> Rems {
    r(30.0)
}
pub fn paper_pad_x(narrow: bool) -> Rems {
    if narrow { r(28.0) } else { r(76.0) }
}
pub fn paper_pad_y(narrow: bool) -> Rems {
    if narrow { r(32.0) } else { r(56.0) }
}
/// The bar beside a quote, and the line under a link.
pub fn quote_bar() -> Pixels {
    px(2.0)
}
pub fn rule_px() -> Pixels {
    px(1.0)
}
const fn read(font: &'static str, size: f32, line: f32, weight: FontWeight) -> TextStyleToken {
    TextStyleToken {
        font,
        size_px: size,
        line_px: size * line,
        weight,
    }
}
/// A note's own type, all from the size you chose.
pub fn read_text(size: f32) -> TextStyleToken {
    read(SANS, size, 1.6, FontWeight::NORMAL)
}
pub fn read_title(size: f32) -> TextStyleToken {
    read(SANS, size * 1.7, 1.25, FontWeight::SEMIBOLD)
}
pub fn read_heading(size: f32) -> TextStyleToken {
    read(SANS, size * 1.25, 1.3, FontWeight::SEMIBOLD)
}
pub fn read_quote(size: f32) -> TextStyleToken {
    read(SANS, size * 1.2, 1.45, FontWeight::MEDIUM)
}
pub fn read_prompt(size: f32) -> TextStyleToken {
    read(MONO, size * 0.9, 1.6, FontWeight::NORMAL)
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

/// Design px. How wide a menu is, and one row of it.
pub const MENU_PX: f32 = 260.0;
pub const MENU_ROW_PX: f32 = 34.0;
pub fn menu_width() -> Rems {
    r(MENU_PX)
}
pub fn menu_pad() -> Rems {
    r(6.0)
}
pub fn menu_row_height() -> Rems {
    r(MENU_ROW_PX)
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
    let k = drawn_scale(ui_scale);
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
    let k = drawn_scale(ui_scale);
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
    /// The palette for this mode: the theme chosen for it in Settings, else the built-in.
    pub fn palette(self) -> Palette {
        let chosen = CHOSEN.read().ok().and_then(|c| match self {
            ThemeMode::Night => c.0,
            ThemeMode::Day => c.1,
        });
        chosen.unwrap_or_else(|| self.built_in())
    }

    /// Night or Day as Inline ships them.
    pub fn built_in(self) -> Palette {
        match self {
            ThemeMode::Day => Palette::day(),
            ThemeMode::Night => Palette::night(),
        }
    }
}

/// The themes chosen for Night and Day; `None` is the built-in.
static CHOSEN: std::sync::RwLock<(Option<Palette>, Option<Palette>)> =
    std::sync::RwLock::new((None, None));

/// Uses these palettes for Night and Day from now on. Redraw after.
pub fn choose_palettes(night: Option<Palette>, day: Option<Palette>) {
    if let Ok(mut c) = CHOSEN.write() {
        *c = (night, day);
    }
}

/// The palette Inline is drawn in now, kept current as Day and Night change.
#[derive(Debug, Clone, Copy)]
pub struct ActivePalette(pub Palette);

impl gpui::Global for ActivePalette {}

/// The palette to draw with: Night until Inline has set one.
pub fn palette(cx: &gpui::App) -> Palette {
    cx.try_global::<ActivePalette>()
        .map_or_else(|| ThemeMode::Night.palette(), |p| p.0)
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub mode: ThemeMode,
    /// The title bar, the sidebar and the list.
    pub bar: Hsla,
    /// The page itself.
    pub shell: Hsla,
    /// Pressed in: what you type into, and the track a choice sits in.
    pub well: Hsla,
    /// The sheet a note is written on.
    pub paper: Hsla,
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
    /// Text you read at length, a step softer than `text`.
    pub ink: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub danger: Hsla,
    /// The inbox number.
    pub badge: Hsla,
    shadow_lift: Option<(Hsla, Hsla)>,
    shadow_float_color: Hsla,
}

impl Palette {
    pub fn night() -> Self {
        Self {
            mode: ThemeMode::Night,
            bar: rgb(0x181818).into(),
            shell: rgb(0x0D0D0D).into(),
            well: rgb(0x0A0A0A).into(),
            paper: rgb(0x141414).into(),
            surface: rgb(0x161616).into(),
            surface_hi: rgb(0x212121).into(),
            lift: rgb(0x262626).into(),
            float: rgb(0x1A1A1A).into(),
            control: rgb(0x2C2C2C).into(),
            control_hi: rgb(0x383838).into(),
            edge: rgba(0xFFFFFF12).into(),
            line: rgba(0xFFFFFF14).into(),
            line_strong: rgba(0xFFFFFF26).into(),
            text: rgb(0xEDEDED).into(),
            ink: rgb(0xD6D6D6).into(),
            muted: rgb(0xA6A6A6).into(),
            accent: rgb(0xF4F4F4).into(),
            on_accent: rgb(0x121212).into(),
            danger: rgb(0xFF6B6B).into(),
            badge: rgb(0xE5484D).into(),
            shadow_lift: None,
            shadow_float_color: rgba(0x00000073).into(),
        }
    }

    pub fn day() -> Self {
        Self {
            mode: ThemeMode::Day,
            bar: rgb(0xECECEC).into(),
            shell: rgb(0xFAFAFA).into(),
            well: rgb(0xF0F0EF).into(),
            paper: rgb(0xFFFFFF).into(),
            surface: rgb(0xFFFFFF).into(),
            surface_hi: rgb(0xF3F3F3).into(),
            lift: rgb(0xFFFFFF).into(),
            float: rgb(0xFFFFFF).into(),
            control: rgb(0xFFFFFF).into(),
            control_hi: rgb(0xF3F3F3).into(),
            edge: rgba(0x00000017).into(),
            line: rgba(0x00000017).into(),
            line_strong: rgba(0x0000002B).into(),
            text: rgb(0x171717).into(),
            ink: rgb(0x333333).into(),
            muted: rgb(0x5E5E5E).into(),
            accent: rgb(0x1B1B1B).into(),
            on_accent: rgb(0xFFFFFF).into(),
            danger: rgb(0xC92A2A).into(),
            badge: rgb(0xE5484D).into(),
            shadow_lift: Some((rgba(0x00000014).into(), rgba(0x0000000F).into())),
            shadow_float_color: rgba(0x00000030).into(),
        }
    }

    /// Every colour a theme can set, by name (`inline_core::THEME_COLOURS`), as `0xRRGGBBAA`.
    pub fn colours(&self) -> Vec<(&'static str, u32)> {
        let c = |h: Hsla| {
            let r = h.to_rgb();
            let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
            b(r.r) << 24 | b(r.g) << 16 | b(r.b) << 8 | b(r.a)
        };
        vec![
            ("bar", c(self.bar)),
            ("shell", c(self.shell)),
            ("well", c(self.well)),
            ("paper", c(self.paper)),
            ("surface", c(self.surface)),
            ("surface_hi", c(self.surface_hi)),
            ("lift", c(self.lift)),
            ("float", c(self.float)),
            ("control", c(self.control)),
            ("control_hi", c(self.control_hi)),
            ("edge", c(self.edge)),
            ("line", c(self.line)),
            ("line_strong", c(self.line_strong)),
            ("text", c(self.text)),
            ("ink", c(self.ink)),
            ("muted", c(self.muted)),
            ("accent", c(self.accent)),
            ("on_accent", c(self.on_accent)),
            ("danger", c(self.danger)),
            ("badge", c(self.badge)),
        ]
    }

    /// This palette with the named colours (`0xRRGGBBAA`) put in. Unknown names are left out.
    pub fn with_colours<'a>(mut self, colours: impl IntoIterator<Item = (&'a str, u32)>) -> Self {
        for (name, v) in colours {
            let h: Hsla = rgba(v).into();
            let slot = match name {
                "bar" => &mut self.bar,
                "shell" => &mut self.shell,
                "well" => &mut self.well,
                "paper" => &mut self.paper,
                "surface" => &mut self.surface,
                "surface_hi" => &mut self.surface_hi,
                "lift" => &mut self.lift,
                "float" => &mut self.float,
                "control" => &mut self.control,
                "control_hi" => &mut self.control_hi,
                "edge" => &mut self.edge,
                "line" => &mut self.line,
                "line_strong" => &mut self.line_strong,
                "text" => &mut self.text,
                "ink" => &mut self.ink,
                "muted" => &mut self.muted,
                "accent" => &mut self.accent,
                "on_accent" => &mut self.on_accent,
                "danger" => &mut self.danger,
                "badge" => &mut self.badge,
                _ => continue,
            };
            *slot = h;
        }
        self
    }

    /// Text on a photo or on the inbox number, in both modes.
    pub fn on_dark(&self) -> Hsla {
        rgb(0xFFFFFF).into()
    }

    /// The ground under a profile's or project's cover: one plain grey for every place.
    /// Places are told apart by their names and their own pictures, not by a colour each.
    pub fn cover(&self) -> Hsla {
        rgb(match self.mode {
            ThemeMode::Night => 0x262626,
            ThemeMode::Day => 0xE4E4E4,
        })
        .into()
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

    /// Over the window while Go to anything is open.
    pub fn shade(&self) -> Hsla {
        Hsla::from(rgb(0x000000)).opacity(match self.mode {
            ThemeMode::Night => 0.4,
            ThemeMode::Day => 0.25,
        })
    }

    /// Under a sheet of paper: `0 3 10`.
    pub fn shadow_paper(&self, window: &Window) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: Hsla::from(rgb(0x000000)).opacity(match self.mode {
                ThemeMode::Night => 0.2,
                ThemeMode::Day => 0.06,
            }),
            offset: point(px(0.0), to_pixels(window, 3.0)),
            blur_radius: to_pixels(window, 10.0),
            spread_radius: px(0.0),
        }]
    }

    /// Words that read on any colour: near-black on light ones, near-white on dark ones.
    pub fn ink_on(&self, ground: Hsla) -> Hsla {
        let c = Rgba::from(ground);
        let light = c.r * 0.299 + c.g * 0.587 + c.b * 0.114;
        rgb(if light > 0.55 { 0x171717 } else { 0xFFFFFF }).into()
    }

    /// A small tag over a picture, such as a version's number: the same on either theme,
    /// since it sits on the picture. Its ground and its words.
    /// Words laid over a picture's dark fade (a Saved tile pointed at).
    pub fn words_on_picture(&self) -> Hsla {
        Hsla::from(rgb(0xF2F2F2))
    }

    pub fn over_picture(&self) -> (Hsla, Hsla) {
        (
            Hsla::from(rgb(0x000000)).opacity(0.6),
            Hsla::from(rgb(0xFFFFFF)),
        )
    }

    /// The soft shadow under a raised key.
    pub fn shadow_under_key(&self, window: &Window) -> Vec<BoxShadow> {
        self.shadow_key(window).into_iter().take(1).collect()
    }

    /// A raised card's edge, drawn as shadows so it follows the corners: a soft shadow under
    /// it, a hairline ring, and a light along the top edge over the ring.
    pub fn shadow_key(&self, window: &Window) -> Vec<BoxShadow> {
        let line = hairline(window);
        let night = self.mode == ThemeMode::Night;
        vec![
            BoxShadow {
                color: Hsla::from(rgb(0x000000)).opacity(if night { 0.45 } else { 0.10 }),
                offset: point(px(0.0), to_pixels(window, 1.0)),
                blur_radius: to_pixels(window, 2.5),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: self.edge,
                offset: point(px(0.0), px(0.0)),
                blur_radius: crisp(),
                spread_radius: line,
            },
            BoxShadow {
                color: Hsla::from(rgb(0xFFFFFF)).opacity(if night { 0.13 } else { 1.0 }),
                offset: point(px(0.0), -line),
                blur_radius: crisp(),
                spread_radius: px(0.0),
            },
        ]
    }

    /// The edge of a window that is one raised piece: `edge` as it looks on `bar`, since
    /// Windows draws it without see-through.
    pub fn bar_edge(&self) -> Hsla {
        mix(
            self.bar,
            self.edge.opacity(1.0 / self.edge.a.max(0.01)),
            self.edge.a,
        )
    }

    /// The light along the top of a raised piece.
    pub fn top_light(&self) -> Hsla {
        Hsla::from(rgb(0xFFFFFF)).opacity(match self.mode {
            ThemeMode::Night => 0.10,
            ThemeMode::Day => 1.0,
        })
    }

    /// The shade at the top of something pressed in, and the light under it.
    pub fn sunk(&self) -> (Hsla, Hsla) {
        let (dark, light) = match self.mode {
            ThemeMode::Night => (0.55, 0.07),
            ThemeMode::Day => (0.08, 1.0),
        };
        (
            Hsla::from(rgb(0x000000)).opacity(dark),
            Hsla::from(rgb(0xFFFFFF)).opacity(light),
        )
    }

    /// The face of a big raised key: an account, a setting of the recorder.
    pub fn raised_big(&self) -> Hsla {
        match self.mode {
            ThemeMode::Night => mix(self.surface_hi, self.control, 0.2),
            ThemeMode::Day => self.control,
        }
    }

    /// Under a big raised key: like a small one's, and a softer one further out.
    pub fn shadow_raised(&self, window: &Window) -> Vec<BoxShadow> {
        let mut v = self.shadow_key(window);
        v.insert(
            0,
            BoxShadow {
                color: Hsla::from(rgb(0x000000)).opacity(match self.mode {
                    ThemeMode::Night => 0.5,
                    ThemeMode::Day => 0.12,
                }),
                offset: point(px(0.0), to_pixels(window, 4.0)),
                blur_radius: to_pixels(window, 10.0),
                spread_radius: px(0.0),
            },
        );
        v
    }

    /// A key lifted off the rail while it's dragged.
    pub fn shadow_lifted(&self, window: &Window) -> Vec<BoxShadow> {
        let mut v = self.shadow_key(window);
        v.insert(
            0,
            BoxShadow {
                color: Hsla::from(rgb(0x000000)).opacity(match self.mode {
                    ThemeMode::Night => 0.5,
                    ThemeMode::Day => 0.16,
                }),
                offset: point(px(0.0), to_pixels(window, 6.0)),
                blur_radius: to_pixels(window, 16.0),
                spread_radius: px(0.0),
            },
        );
        v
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

/// The blur of a shadow that is a sharp line: a key's outline, the light along its top. Never
/// zero: GPUI's Windows shader divides by it, so a shadow with none isn't drawn at all, and
/// every key turns into a flat pill.
pub fn crisp() -> Pixels {
    px(0.2)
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
    use super::*;

    #[test]
    fn a_palette_gives_its_colours_and_takes_a_themes() {
        for p in [Palette::night(), Palette::day()] {
            assert_eq!(p.with_colours(p.colours()).colours(), p.colours());
        }
        let blue = Palette::night().with_colours([("accent", 0x4C8DFFFF), ("nope", 0)]);
        let got: std::collections::HashMap<_, _> = blue.colours().into_iter().collect();
        assert_eq!(got["accent"], 0x4C8DFFFF);
        assert_eq!(got["shell"], 0x0D0D0DFF);
        assert_eq!(got["edge"], 0xFFFFFF12);

        // A chosen theme is what its mode draws with, until it's let go.
        choose_palettes(Some(blue), None);
        assert_eq!(ThemeMode::Night.palette().colours(), blue.colours());
        assert_eq!(ThemeMode::Day.palette().colours(), Palette::day().colours());
        choose_palettes(None, None);
        assert_eq!(
            ThemeMode::Night.palette().colours(),
            Palette::night().colours()
        );
    }

    #[test]
    fn sizes_come_from_the_design() {
        let styles = [
            SMALL,
            SMALL_MEDIUM,
            SMALL_STRONG,
            BODY,
            BODY_MEDIUM,
            BODY_STRONG,
            LEAD,
            LEAD_STRONG,
            TITLE,
            LARGE,
            SAID,
            DISPLAY,
            COVER,
            CODE,
        ];
        for s in styles {
            assert!(
                [13.0, 15.7, 17.0, 24.0, 34.0, 48.0].contains(&s.size_px),
                "only the six text sizes"
            );
            assert!(matches!(
                s.weight,
                FontWeight::NORMAL | FontWeight::MEDIUM | FontWeight::SEMIBOLD
            ));
        }
        assert_eq!(TINY.size_px, 12.0);
        assert_eq!(CODE.font, MONO);
    }

    #[test]
    fn no_text_draws_under_twelve() {
        for scale in [0.9, 1.0, 1.25] {
            let k = drawn_scale(scale);
            DRAWN_SCALE.store(k.to_bits(), std::sync::atomic::Ordering::Relaxed);
            for s in [TINY, SMALL, BODY] {
                assert!(
                    s.size_design() * k >= MIN_TEXT_PX - 0.001,
                    "{} at {scale}",
                    s.size_px
                );
            }
        }
        // Body at 100% is the agreed 13.5.
        assert!((BODY.size_px * drawn_scale(1.0) - 13.5).abs() < 0.05);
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
}
