//! Embedded fonts (Geist Sans & Mono) and drawn SVG icons (Lucide + Windows caption shapes).

use std::borrow::Cow;

use gpui::{App, AssetSource, Result, SharedString};

const SANS_400: &[u8] = include_bytes!("../assets/fonts/Geist-Regular.ttf");
const SANS_500: &[u8] = include_bytes!("../assets/fonts/Geist-Medium.ttf");
const SANS_600: &[u8] = include_bytes!("../assets/fonts/Geist-SemiBold.ttf");
const MONO_400: &[u8] = include_bytes!("../assets/fonts/GeistMono-Regular.ttf");
const MONO_500: &[u8] = include_bytes!("../assets/fonts/GeistMono-Medium.ttf");

// Drawn SVG icons: Lucide (ISC) normalized to 1.5 px stroke with round caps,
// plus the 10 px Windows 11 caption button shapes. GPUI tints the rendered alpha mask via text_color.
const ICON_CHEVRON_DOWN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 4.5l3 3 3-3"/></svg>"##;
const ICON_CHEVRON_LEFT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M7.5 3L4.5 6l3 3"/></svg>"##;
const ICON_CHEVRON_RIGHT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 3l3 3-3 3"/></svg>"##;
const ICON_CLOSE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7"/></svg>"##;
const ICON_ARROW_LEFT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M9.5 6H2.5M5.5 3L2.5 6l3 3"/></svg>"##;
const ICON_SEARCH: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="7.25" cy="7.25" r="4.75"/><path d="M10.8 10.8L13.75 13.75"/></svg>"##;
const ICON_INBOX: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2 9.5v2A1.5 1.5 0 0 0 3.5 13h9a1.5 1.5 0 0 0 1.5-1.5v-2L12.2 4a1 1 0 0 0-1-.8H4.8a1 1 0 0 0-1 .8L2 9.5h3.5l1 1.5h3l1-1.5H14"/></svg>"##;
const ICON_CHECK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 6.5l2.5 2.5 4.5-5.5"/></svg>"##;
// The shell's own, drawn on a 20 px grid.
const ICON_HOME: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 9.5 10 4l7 5.5V16a1 1 0 0 1-1 1h-3.5v-4.5h-5V17H4a1 1 0 0 1-1-1z"/></svg>"##;
const ICON_NOTES: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 3h7l3.5 3.5V17H5zM8 9h5M8 12.5h5"/></svg>"##;
const ICON_SAVED: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3h8v14l-4-3.2L6 17z"/></svg>"##;
const ICON_PROFILES: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3 3 6.5l7 3.5 7-3.5zM3.5 10l6.5 3.3 6.5-3.3M3.5 13.4l6.5 3.3 6.5-3.3"/></svg>"##;
const ICON_PROJECTS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 5.5a1 1 0 0 1 1-1h3.6l1.8 2H16a1 1 0 0 1 1 1V15a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z"/></svg>"##;
const ICON_TOOLS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M7.5 2.5V6M12.5 2.5V6M5 6h10v3.5a5 5 0 0 1-10 0zM10 14.5v3"/></svg>"##;
const ICON_SETTINGS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6.5h6.5M14.5 6.5H17M3 13.5h2.5M10.5 13.5H17M12 4a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM8 11a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5z"/></svg>"##;
const ICON_PLUS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 4v12M4 10h12"/></svg>"##;
const ICON_SIDE_LIST: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 4.5h14v11H3zM8 4.5v11"/></svg>"##;
const ICON_BACK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 4 6 10l6 6"/></svg>"##;
const ICON_COPY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M7 7h9v9H7zM13 7V4H4v9h3"/></svg>"##;
const ICON_STAR: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m10 3 2.1 4.5 4.9.6-3.6 3.4.9 4.9L10 14l-4.3 2.4.9-4.9L3 8.1l4.9-.6z"/></svg>"##;
const ICON_STAR_FULL: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="black" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m10 3 2.1 4.5 4.9.6-3.6 3.4.9 4.9L10 14l-4.3 2.4.9-4.9L3 8.1l4.9-.6z"/></svg>"##;
const ICON_BULLETS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8 5.5h9M8 10h9M8 14.5h9M4 5.5h.01M4 10h.01M4 14.5h.01"/></svg>"##;
const ICON_NUMBERS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8.5 5.5H17M8.5 10H17M8.5 14.5H17M3.5 4l1-.5v4M3.2 12.2c1.800-1.200 2.600.3 1.300 1.500L3.200 15.500h2.200"/></svg>"##;
const ICON_PLAY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6 4l10 6-10 6z"/></svg>"##;
// A board's own, from the agreed mock.
const ICON_BOARDS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 4h6v5H3zM12 11h5v5h-5zM6 9v4.5h6"/></svg>"##;
const ICON_TOOL_SELECT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 3.5 15.5 9l-4.6 1.6L9 15.5z"/></svg>"##;
const ICON_TOOL_TEXT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 5V4h10v1M10 4v12M8 16h4"/></svg>"##;
const ICON_TOOL_ARROW: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 16 16 4M8.5 4H16v7.5"/></svg>"##;
const ICON_TOOL_BOX: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 5h12v10H4z"/></svg>"##;
const ICON_TOOL_CIRCLE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 4.5c4 0 7 2.4 7 5.5s-3 5.5-7 5.5-7-2.4-7-5.5 3-5.5 7-5.5z"/></svg>"##;
const ICON_TRAY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 4h12v9H4zM7 16.5h6"/></svg>"##;
const ICON_CAPTION_MIN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10" fill="none" stroke="black" stroke-width="1"><path d="M0 5.5h10"/></svg>"##;
const ICON_CAPTION_MAX: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10" fill="none" stroke="black" stroke-width="1"><rect x="0.5" y="0.5" width="9" height="9"/></svg>"##;
const ICON_CAPTION_RESTORE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10" fill="none" stroke="black" stroke-width="1"><rect x="0.5" y="2.5" width="7" height="7"/><path d="M2.5 2.5V0.5h7v7H7.5"/></svg>"##;
const ICON_CAPTION_CLOSE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10" fill="none" stroke="black" stroke-width="1"><path d="M0.5 0.5l9 9M9.5 0.5l-9 9"/></svg>"##;

pub const CHEVRON_DOWN: &str = "icons/chevron-down.svg";
pub const CHEVRON_LEFT: &str = "icons/chevron-left.svg";
pub const CHEVRON_RIGHT: &str = "icons/chevron-right.svg";
pub const CLOSE: &str = "icons/close.svg";
pub const ARROW_LEFT: &str = "icons/arrow-left.svg";
pub const SEARCH: &str = "icons/search.svg";
pub const INBOX: &str = "icons/inbox.svg";
pub const CHECK: &str = "icons/check.svg";
pub const HOME: &str = "icons/home.svg";
pub const NOTES: &str = "icons/notes.svg";
pub const SAVED: &str = "icons/saved.svg";
pub const PROFILES: &str = "icons/profiles.svg";
pub const PROJECTS: &str = "icons/projects.svg";
pub const TOOLS: &str = "icons/tools.svg";
pub const SETTINGS: &str = "icons/settings.svg";
pub const PLUS: &str = "icons/plus.svg";
pub const SIDE_LIST: &str = "icons/side-list.svg";
pub const BACK: &str = "icons/back.svg";
pub const COPY: &str = "icons/copy.svg";
pub const STAR: &str = "icons/star.svg";
pub const STAR_FULL: &str = "icons/star-full.svg";
pub const BULLETS: &str = "icons/bullets.svg";
pub const NUMBERS: &str = "icons/numbers.svg";
pub const PLAY: &str = "icons/play.svg";
pub const CAPTION_MIN: &str = "icons/caption-min.svg";
pub const CAPTION_MAX: &str = "icons/caption-max.svg";
pub const CAPTION_RESTORE: &str = "icons/caption-restore.svg";
pub const CAPTION_CLOSE: &str = "icons/caption-close.svg";

pub const BOARDS: &str = "icons/boards.svg";
pub const TOOL_SELECT: &str = "icons/tool-select.svg";
pub const TOOL_TEXT: &str = "icons/tool-text.svg";
pub const TOOL_ARROW: &str = "icons/tool-arrow.svg";
pub const TOOL_BOX: &str = "icons/tool-box.svg";
pub const TOOL_CIRCLE: &str = "icons/tool-circle.svg";
pub const TRAY: &str = "icons/tray.svg";

pub struct InlineAssets;

impl AssetSource for InlineAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes = match path {
            CHEVRON_DOWN => Some(ICON_CHEVRON_DOWN),
            CHEVRON_LEFT => Some(ICON_CHEVRON_LEFT),
            CHEVRON_RIGHT => Some(ICON_CHEVRON_RIGHT),
            CLOSE => Some(ICON_CLOSE),
            ARROW_LEFT => Some(ICON_ARROW_LEFT),
            SEARCH => Some(ICON_SEARCH),
            INBOX => Some(ICON_INBOX),
            CHECK => Some(ICON_CHECK),
            HOME => Some(ICON_HOME),
            NOTES => Some(ICON_NOTES),
            SAVED => Some(ICON_SAVED),
            PROFILES => Some(ICON_PROFILES),
            PROJECTS => Some(ICON_PROJECTS),
            TOOLS => Some(ICON_TOOLS),
            SETTINGS => Some(ICON_SETTINGS),
            PLUS => Some(ICON_PLUS),
            SIDE_LIST => Some(ICON_SIDE_LIST),
            BACK => Some(ICON_BACK),
            COPY => Some(ICON_COPY),
            STAR => Some(ICON_STAR),
            STAR_FULL => Some(ICON_STAR_FULL),
            BULLETS => Some(ICON_BULLETS),
            NUMBERS => Some(ICON_NUMBERS),
            PLAY => Some(ICON_PLAY),
            BOARDS => Some(ICON_BOARDS),
            TOOL_SELECT => Some(ICON_TOOL_SELECT),
            TOOL_TEXT => Some(ICON_TOOL_TEXT),
            TOOL_ARROW => Some(ICON_TOOL_ARROW),
            TOOL_BOX => Some(ICON_TOOL_BOX),
            TOOL_CIRCLE => Some(ICON_TOOL_CIRCLE),
            TRAY => Some(ICON_TRAY),
            CAPTION_MIN => Some(ICON_CAPTION_MIN),
            CAPTION_MAX => Some(ICON_CAPTION_MAX),
            CAPTION_RESTORE => Some(ICON_CAPTION_RESTORE),
            CAPTION_CLOSE => Some(ICON_CAPTION_CLOSE),
            _ => None,
        };
        Ok(bytes.map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(vec![
            CHEVRON_DOWN.into(),
            CHEVRON_LEFT.into(),
            CHEVRON_RIGHT.into(),
            CLOSE.into(),
            ARROW_LEFT.into(),
            SEARCH.into(),
            INBOX.into(),
            CHECK.into(),
            HOME.into(),
            NOTES.into(),
            SAVED.into(),
            PROFILES.into(),
            PROJECTS.into(),
            TOOLS.into(),
            SETTINGS.into(),
            PLUS.into(),
            SIDE_LIST.into(),
            BACK.into(),
            COPY.into(),
            STAR.into(),
            STAR_FULL.into(),
            BULLETS.into(),
            NUMBERS.into(),
            PLAY.into(),
            BOARDS.into(),
            TOOL_SELECT.into(),
            TOOL_TEXT.into(),
            TOOL_ARROW.into(),
            TOOL_BOX.into(),
            TOOL_CIRCLE.into(),
            TRAY.into(),
            CAPTION_MIN.into(),
            CAPTION_MAX.into(),
            CAPTION_RESTORE.into(),
            CAPTION_CLOSE.into(),
        ])
    }
}

/// Registers the embedded Geist and Geist Mono typefaces with GPUI.
pub fn register_fonts(cx: &App) -> Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(SANS_400),
        Cow::Borrowed(SANS_500),
        Cow::Borrowed(SANS_600),
        Cow::Borrowed(MONO_400),
        Cow::Borrowed(MONO_500),
    ])
}
