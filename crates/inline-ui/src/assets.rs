//! Embedded fonts (Geist Sans & Mono, and a board's Excalifont, Nunito and Comic Shanns) and
//! drawn SVG icons (Lucide + Windows caption shapes).

use std::borrow::Cow;

use gpui::{App, AssetSource, Result, SharedString};

const SANS_400: &[u8] = include_bytes!("../assets/fonts/Geist-Regular.ttf");
const SANS_500: &[u8] = include_bytes!("../assets/fonts/Geist-Medium.ttf");
const SANS_600: &[u8] = include_bytes!("../assets/fonts/Geist-SemiBold.ttf");
const MONO_400: &[u8] = include_bytes!("../assets/fonts/GeistMono-Regular.ttf");
const MONO_500: &[u8] = include_bytes!("../assets/fonts/GeistMono-Medium.ttf");
// A board's hand fonts, from Excalidraw 0.18.1's package:
// Excalifont, its hand-drawn default; Nunito (OFL); Comic Shanns (MIT), for code.
const HAND: &[u8] = include_bytes!("../assets/fonts/Excalifont-Regular.ttf");
const NUNITO: &[u8] = include_bytes!("../assets/fonts/Nunito-Regular.ttf");
const COMIC_SHANNS: &[u8] = include_bytes!("../assets/fonts/ComicShanns-Regular.ttf");

// Drawn SVG icons: Lucide (ISC) normalized to 1.5 px stroke with round caps,
// plus the 10 px Windows 11 caption button shapes. GPUI tints the rendered alpha mask via text_color.
const ICON_CHEVRON_DOWN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 4.5l3 3 3-3"/></svg>"##;
const ICON_CHEVRON_LEFT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M7.5 3L4.5 6l3 3"/></svg>"##;
const ICON_CHEVRON_RIGHT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 3l3 3-3 3"/></svg>"##;
const ICON_CLOSE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7"/></svg>"##;
const ICON_ARROW_LEFT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M9.5 6H2.5M5.5 3L2.5 6l3 3"/></svg>"##;
const ICON_SEARCH: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="9" cy="9" r="5"/><path d="M12.75 12.75 16.5 16.5"/></svg>"##;
const ICON_INBOX: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="14" height="12" rx="2.5"/><path d="M3 11.25h3.75l1.25 2h4l1.25-2H17"/></svg>"##;
const ICON_CHECK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 6.5l2.5 2.5 4.5-5.5"/></svg>"##;
// The shell's own family: a 20 px grid, a 1.5 px line, round ends, and most
// with one small solid part. Settings is a plain gear.
const ICON_HOME: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 9 10 3.75 16.5 9v6.25a1.5 1.5 0 0 1-1.5 1.5H5a1.5 1.5 0 0 1-1.5-1.5z"/><rect fill="black" x="8.5" y="12" width="3" height="4.75" rx=".75"/></svg>"##;
const ICON_NOTES: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M11.25 3.25H5.5A1.5 1.5 0 0 0 4 4.75v10.5a1.5 1.5 0 0 0 1.5 1.5h9a1.5 1.5 0 0 0 1.5-1.5V8z"/><path fill="black" d="M11.25 3.25V6.5A1.5 1.5 0 0 0 12.75 8H16z"/><path d="M7 11.25h6M7 14h3.5"/></svg>"##;
const ICON_SAVED: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3.25h8"/><rect x="3.75" y="5.5" width="12.5" height="11.25" rx="2.25"/><path fill="black" d="M7.75 5.5h4.5v5.25L10 9.25l-2.25 1.5z"/></svg>"##;
const ICON_PROFILES: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3.25" y="3.75" width="13.5" height="12.5" rx="2.5"/><path fill="black" d="M3.25 6.25a2.5 2.5 0 0 1 2.5-2.5h8.5a2.5 2.5 0 0 1 2.5 2.5V8H3.25z"/><path d="M6.25 11h7.5M6.25 13.5h4.5"/></svg>"##;
const ICON_PROJECTS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6a1.75 1.75 0 0 1 1.75-1.75h2.9l1.85 1.9h5.75A1.75 1.75 0 0 1 17 7.9v6.35A1.75 1.75 0 0 1 15.25 16H4.75A1.75 1.75 0 0 1 3 14.25z"/><circle fill="black" cx="13.25" cy="12.25" r="1.5"/></svg>"##;
const ICON_TOOLS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="3.5" width="5.5" height="5.5" rx="1.5"/><rect x="11" y="3.5" width="5.5" height="5.5" rx="1.5"/><rect x="3.5" y="11" width="5.5" height="5.5" rx="1.5"/><rect fill="black" x="11" y="11" width="5.5" height="5.5" rx="1.5"/></svg>"##;
const ICON_SETTINGS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8.52 4.49 L8.94 2.47 A7.6 7.6 0 0 1 11.06 2.47 L11.48 4.49 A5.7 5.7 0 0 1 12.85 5.06 L12.85 5.06 L14.57 3.93 A7.6 7.6 0 0 1 16.07 5.43 L14.94 7.15 A5.7 5.7 0 0 1 15.51 8.52 L15.51 8.52 L17.53 8.94 A7.6 7.6 0 0 1 17.53 11.06 L15.51 11.48 A5.7 5.7 0 0 1 14.94 12.85 L14.94 12.85 L16.07 14.57 A7.6 7.6 0 0 1 14.57 16.07 L12.85 14.94 A5.7 5.7 0 0 1 11.48 15.51 L11.48 15.51 L11.06 17.53 A7.6 7.6 0 0 1 8.94 17.53 L8.52 15.51 A5.7 5.7 0 0 1 7.15 14.94 L7.15 14.94 L5.43 16.07 A7.6 7.6 0 0 1 3.93 14.57 L5.06 12.85 A5.7 5.7 0 0 1 4.49 11.48 L4.49 11.48 L2.47 11.06 A7.6 7.6 0 0 1 2.47 8.94 L4.49 8.52 A5.7 5.7 0 0 1 5.06 7.15 L5.06 7.15 L3.93 5.43 A7.6 7.6 0 0 1 5.43 3.93 L7.15 5.06 A5.7 5.7 0 0 1 8.52 4.49Z"/><circle cx="10" cy="10" r="2.4"/></svg>"##;
const ICON_PLUS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 4.5v11M4.5 10h11"/></svg>"##;
const ICON_SIDE_LIST: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="14" height="12" rx="2.5"/><path fill="black" d="M5.5 4H8v12H5.5A2.5 2.5 0 0 1 3 13.5v-7A2.5 2.5 0 0 1 5.5 4z"/></svg>"##;
const ICON_BACK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5 7 10l5 5"/></svg>"##;
const ICON_COPY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M7 7h9v9H7zM13 7V4H4v9h3"/></svg>"##;
const ICON_STAR: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m10 3 2.1 4.5 4.9.6-3.6 3.4.9 4.9L10 14l-4.3 2.4.9-4.9L3 8.1l4.9-.6z"/></svg>"##;
const ICON_STAR_FULL: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="black" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m10 3 2.1 4.5 4.9.6-3.6 3.4.9 4.9L10 14l-4.3 2.4.9-4.9L3 8.1l4.9-.6z"/></svg>"##;
const ICON_BULLETS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8 5.5h9M8 10h9M8 14.5h9M4 5.5h.01M4 10h.01M4 14.5h.01"/></svg>"##;
const ICON_NUMBERS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8.5 5.5H17M8.5 10H17M8.5 14.5H17M3.5 4l1-.5v4M3.2 12.2c1.800-1.200 2.600.3 1.300 1.500L3.200 15.500h2.200"/></svg>"##;
const ICON_PLAY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6 4l10 6-10 6z"/></svg>"##;
// A bookmark: an outline tab with a notch, in the family's line.
const ICON_BOOKMARK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6.25 3.5h7.5a1 1 0 0 1 1 1v12l-4.75-3.25-4.75 3.25v-12a1 1 0 0 1 1-1z"/></svg>"##;
const ICON_BOOKMARK_FULL: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="black" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6.25 3.5h7.5a1 1 0 0 1 1 1v12l-4.75-3.25-4.75 3.25v-12a1 1 0 0 1 1-1z"/></svg>"##;
// A board's own, from the agreed mock.
const ICON_BOARDS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3.5" width="14" height="13" rx="2.75"/><rect x="5.75" y="6.25" width="4.25" height="3.25" rx=".75"/><path d="M7.875 9.5v3.25h3.375"/><circle fill="black" cx="13.25" cy="12.75" r="1.6"/></svg>"##;
const ICON_TOOL_SELECT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path fill="black" d="M5.25 3.75 15 9l-4.5 1.5L8.5 15z"/></svg>"##;
const ICON_TOOL_TEXT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 5.75V4.25h10v1.5M10 4.25v11.5M8 15.75h4"/></svg>"##;
const ICON_TOOL_ARROW: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4.75 15.25 15 5M9 5h6v6"/></svg>"##;
const ICON_TOOL_BOX: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="5" width="12" height="10" rx="2.25"/></svg>"##;
const ICON_TOOL_CIRCLE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="10" cy="10" r="6"/></svg>"##;
const ICON_TRAY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 11.5h3.75l1.25 2h4l1.25-2H17v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><path d="M10 3.5v6M7.5 7.25 10 9.75l2.5-2.5"/></svg>"##;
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
pub const BOOKMARK: &str = "icons/bookmark.svg";
pub const BOOKMARK_FULL: &str = "icons/bookmark-full.svg";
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
            BOOKMARK => Some(ICON_BOOKMARK),
            BOOKMARK_FULL => Some(ICON_BOOKMARK_FULL),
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
            BOOKMARK.into(),
            BOOKMARK_FULL.into(),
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
        Cow::Borrowed(HAND),
        Cow::Borrowed(NUNITO),
        Cow::Borrowed(COMIC_SHANNS),
    ])
}
