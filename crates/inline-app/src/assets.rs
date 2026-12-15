//! Embedded fonts (IBM Plex Sans & Mono) and drawn SVG icons (Lucide + Windows caption shapes).

use std::borrow::Cow;

use gpui::{App, AssetSource, Result, SharedString};

const SANS_400: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf");
const SANS_500: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf");
const SANS_600: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf");
const MONO_400: &[u8] = include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf");
const MONO_500: &[u8] = include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf");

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
pub const CAPTION_MIN: &str = "icons/caption-min.svg";
pub const CAPTION_MAX: &str = "icons/caption-max.svg";
pub const CAPTION_RESTORE: &str = "icons/caption-restore.svg";
pub const CAPTION_CLOSE: &str = "icons/caption-close.svg";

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
            CAPTION_MIN.into(),
            CAPTION_MAX.into(),
            CAPTION_RESTORE.into(),
            CAPTION_CLOSE.into(),
        ])
    }
}

/// Registers the embedded IBM Plex Sans and IBM Plex Mono typefaces with GPUI.
pub fn register_fonts(cx: &App) -> Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(SANS_400),
        Cow::Borrowed(SANS_500),
        Cow::Borrowed(SANS_600),
        Cow::Borrowed(MONO_400),
        Cow::Borrowed(MONO_500),
    ])
}
