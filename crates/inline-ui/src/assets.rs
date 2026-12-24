//! Embedded fonts (Geist Sans & Mono, and a board's Excalifont, Nunito and Comic Shanns) and
//! drawn SVG icons (Lucide + Windows caption shapes).

use std::borrow::Cow;

use gpui::{App, AssetSource, Result, SharedString};

/// What the note editor writes Markdown's marks in while they're hidden
/// (`scripts/mark_fonts.py` makes both): no width and nothing drawn, and a dot or a bar
/// for a list or a quote.
const MARKS_HIDDEN: &[u8] = include_bytes!("../assets/fonts/InlineHidden.ttf");
const MARKS_DRAWN: &[u8] = include_bytes!("../assets/fonts/InlineMarks.ttf");
const SANS_400: &[u8] = include_bytes!("../assets/fonts/Geist-Regular.ttf");
const SANS_500: &[u8] = include_bytes!("../assets/fonts/Geist-Medium.ttf");
const SANS_600: &[u8] = include_bytes!("../assets/fonts/Geist-SemiBold.ttf");
const MONO_400: &[u8] = include_bytes!("../assets/fonts/GeistMono-Regular.ttf");
const MONO_500: &[u8] = include_bytes!("../assets/fonts/GeistMono-Medium.ttf");
// A board's hand fonts, from Excalidraw 0.18.1's package:
// Excalifont, its hand-drawn default; Nunito (OFL); Comic Shanns (MIT), for code.
const HAND: &[u8] = include_bytes!("../assets/fonts/Excalifont-Regular.ttf");
/// Pictures a plugin's card shows until there's one of yours: our own renders, made in Blender.
pub const PICTURE_DUNES: &[u8] = include_bytes!("../assets/pictures/dunes.webp");
pub const PICTURE_ARCH: &[u8] = include_bytes!("../assets/pictures/arch.webp");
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
/// Send: drawn heavy, since it sits cut out of a small filled circle.
const ICON_KNOCK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 17V4.75A1.75 1.75 0 0 1 6.75 3h6.5A1.75 1.75 0 0 1 15 4.75V17"/><path d="M3 17h14"/><path d="M11.75 10.25v.01"/></svg>"##;
const ICON_ARROW_UP: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M10 15.5V4.5M5 9.5l5-5 5 5"/></svg>"##;
/// Record a voice memo, and stop it.
const ICON_MIC: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="7.5" y="2.75" width="5" height="9" rx="2.5"/><path d="M4.75 9.5a5.25 5.25 0 0 0 10.5 0M10 14.75v2.5"/></svg>"##;
const ICON_STOP: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="black"><rect x="5" y="5" width="10" height="10" rx="2"/></svg>"##;
const ICON_MESSAGES: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4.75 4h10.5A1.75 1.75 0 0 1 17 5.75v6.5A1.75 1.75 0 0 1 15.25 14H10l-4 3v-3H4.75A1.75 1.75 0 0 1 3 12.25v-6.5A1.75 1.75 0 0 1 4.75 4z"/></svg>"##;
const ICON_NOTES: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M11.25 3.25H5.5A1.5 1.5 0 0 0 4 4.75v10.5a1.5 1.5 0 0 0 1.5 1.5h9a1.5 1.5 0 0 0 1.5-1.5V8z"/><path fill="black" d="M11.25 3.25V6.5A1.5 1.5 0 0 0 12.75 8H16z"/><path d="M7 11.25h6M7 14h3.5"/></svg>"##;
const ICON_SAVED: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3.25h8"/><rect x="3.75" y="5.5" width="12.5" height="11.25" rx="2.25"/><path fill="black" d="M7.75 5.5h4.5v5.25L10 9.25l-2.25 1.5z"/></svg>"##;
const ICON_PROFILES: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3.25" y="3.75" width="13.5" height="12.5" rx="2.5"/><path fill="black" d="M3.25 6.25a2.5 2.5 0 0 1 2.5-2.5h8.5a2.5 2.5 0 0 1 2.5 2.5V8H3.25z"/><path d="M6.25 11h7.5M6.25 13.5h4.5"/></svg>"##;
const ICON_PROJECTS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6a1.75 1.75 0 0 1 1.75-1.75h2.9l1.85 1.9h5.75A1.75 1.75 0 0 1 17 7.9v6.35A1.75 1.75 0 0 1 15.25 16H4.75A1.75 1.75 0 0 1 3 14.25z"/><circle fill="black" cx="13.25" cy="12.25" r="1.5"/></svg>"##;
const ICON_TOOLS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="3.5" width="5.5" height="5.5" rx="1.5"/><rect x="11" y="3.5" width="5.5" height="5.5" rx="1.5"/><rect x="3.5" y="11" width="5.5" height="5.5" rx="1.5"/><rect fill="black" x="11" y="11" width="5.5" height="5.5" rx="1.5"/></svg>"##;
const ICON_SETTINGS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8.52 4.49 L8.94 2.47 A7.6 7.6 0 0 1 11.06 2.47 L11.48 4.49 A5.7 5.7 0 0 1 12.85 5.06 L12.85 5.06 L14.57 3.93 A7.6 7.6 0 0 1 16.07 5.43 L14.94 7.15 A5.7 5.7 0 0 1 15.51 8.52 L15.51 8.52 L17.53 8.94 A7.6 7.6 0 0 1 17.53 11.06 L15.51 11.48 A5.7 5.7 0 0 1 14.94 12.85 L14.94 12.85 L16.07 14.57 A7.6 7.6 0 0 1 14.57 16.07 L12.85 14.94 A5.7 5.7 0 0 1 11.48 15.51 L11.48 15.51 L11.06 17.53 A7.6 7.6 0 0 1 8.94 17.53 L8.52 15.51 A5.7 5.7 0 0 1 7.15 14.94 L7.15 14.94 L5.43 16.07 A7.6 7.6 0 0 1 3.93 14.57 L5.06 12.85 A5.7 5.7 0 0 1 4.49 11.48 L4.49 11.48 L2.47 11.06 A7.6 7.6 0 0 1 2.47 8.94 L4.49 8.52 A5.7 5.7 0 0 1 5.06 7.15 L5.06 7.15 L3.93 5.43 A7.6 7.6 0 0 1 5.43 3.93 L7.15 5.06 A5.7 5.7 0 0 1 8.52 4.49Z"/><circle cx="10" cy="10" r="2.4"/></svg>"##;
/// A quick ring round something, drawn over a picture.
const ICON_RINGED: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 54" fill="none" stroke="black" stroke-width="3" stroke-linecap="round"><ellipse cx="40" cy="27" rx="35" ry="22.5" transform="rotate(-6 40 27)"/></svg>"##;
const ICON_PLUS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 4.5v11M4.5 10h11"/></svg>"##;
const ICON_SIDE_LIST: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="14" height="12" rx="2.5"/><path fill="black" d="M5.5 4H8v12H5.5A2.5 2.5 0 0 1 3 13.5v-7A2.5 2.5 0 0 1 5.5 4z"/></svg>"##;
const ICON_BACK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5 7 10l5 5"/></svg>"##;
const ICON_COPY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M7 7h9v9H7zM13 7V4H4v9h3"/></svg>"##;
const ICON_STAR: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m10 3 2.1 4.5 4.9.6-3.6 3.4.9 4.9L10 14l-4.3 2.4.9-4.9L3 8.1l4.9-.6z"/></svg>"##;
const ICON_STAR_FULL: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="black" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m10 3 2.1 4.5 4.9.6-3.6 3.4.9 4.9L10 14l-4.3 2.4.9-4.9L3 8.1l4.9-.6z"/></svg>"##;
const ICON_BULLETS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8 5.5h9M8 10h9M8 14.5h9M4 5.5h.01M4 10h.01M4 14.5h.01"/></svg>"##;
const ICON_NUMBERS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8.5 5.5H17M8.5 10H17M8.5 14.5H17M3.5 4l1-.5v4M3.2 12.2c1.800-1.200 2.600.3 1.300 1.500L3.200 15.500h2.200"/></svg>"##;
const ICON_PAUSE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="black"><rect x="5.5" y="4.75" width="3" height="10.5" rx="1"/><rect x="11.5" y="4.75" width="3" height="10.5" rx="1"/></svg>"##;
/// Two sliders: what's chosen, to change.
const ICON_MORE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="black"><circle cx="4.5" cy="10" r="1.5"/><circle cx="10" cy="10" r="1.5"/><circle cx="15.5" cy="10" r="1.5"/></svg>"##;
const ICON_CHOICES: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round"><path d="M3 7h14M3 13h14"/><circle fill="black" stroke="none" cx="12.5" cy="7" r="2.4"/><circle fill="black" stroke="none" cx="7.5" cy="13" r="2.4"/></svg>"##;
const ICON_PLAY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6 4l10 6-10 6z"/></svg>"##;
// A bookmark: an outline tab with a notch, in the family's line.
const ICON_BOOKMARK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6.25 3.5h7.5a1 1 0 0 1 1 1v12l-4.75-3.25-4.75 3.25v-12a1 1 0 0 1 1-1z"/></svg>"##;
const ICON_PERSON: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="10" cy="6.75" r="3"/><path fill="black" d="M4.25 16.25a5.75 4.75 0 0 1 11.5 0z"/></svg>"##;
const ICON_EYE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2.75 10S5.5 4.9 10 4.9 17.25 10 17.25 10 14.5 15.1 10 15.1 2.75 10 2.75 10z"/><circle fill="black" cx="10" cy="10" r="1.9"/></svg>"##;
const ICON_HIDE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2.75 10S5.5 4.9 10 4.9 17.25 10 17.25 10 14.5 15.1 10 15.1 2.75 10 2.75 10z"/><path d="M4 16 16 4"/></svg>"##;
const ICON_NEW_TAB: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8 4H5.5A1.5 1.5 0 0 0 4 5.5v9A1.5 1.5 0 0 0 5.5 16h9a1.5 1.5 0 0 0 1.5-1.5V12"/><path d="M11.5 4H16v4.5M16 4l-6.5 6.5"/></svg>"##;
const ICON_PIN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M7.25 3.5h5.5l-.75 5 2.5 2.75h-9L8 8.5z"/><path d="M10 11.25v5.25"/></svg>"##;
const ICON_RENAME: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 16l.75-3.25L13.25 4.25a1.4 1.4 0 0 1 2 0l.5.5a1.4 1.4 0 0 1 0 2L7.25 15.25z"/><path d="M11.75 5.75l2.5 2.5"/></svg>"##;
const ICON_LOCK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="4.5" y="9" width="11" height="7.5" rx="1.75"/><path d="M7 9V6.5a3 3 0 0 1 6 0V9"/></svg>"##;
const ICON_AGENTS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="7.5" cy="7" r="2.5"/><path fill="black" d="M2.75 15.5a4.75 4.25 0 0 1 9.5 0z"/><path d="M12.5 4.75a2.5 2.5 0 0 1 0 4.5M14.25 12a4.5 4.25 0 0 1 3 3.5"/></svg>"##;
const ICON_TRASH: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 5.75h12M8 5.75V4a.75.75 0 0 1 .75-.75h2.5A.75.75 0 0 1 12 4v1.75M5.5 5.75l.65 9.5a1.5 1.5 0 0 0 1.5 1.4h4.7a1.5 1.5 0 0 0 1.5-1.4l.65-9.5"/></svg>"##;
const ICON_RESET: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4.25 9a6 6 0 1 1 .5 4"/><path d="M3.5 5.25 4.25 9l3.75-.75"/></svg>"##;
// A clock running backwards.
const ICON_HISTORY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 10a6.5 6.5 0 1 0 2-4.7L3.5 7"/><path d="M3.5 3.5V7H7"/><path d="M10 6.6V10l2.4 1.6"/></svg>"##;
// An open book with a spark over it.
const ICON_SPELLBOOK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 9.5C8.4 8.2 6 7.8 3 8v8c3-.2 5.4.2 7 1.5 1.6-1.3 4-1.700 7-1.500V8c-3-.2-5.400.2-7 1.500z"/><path d="M10 9.500v8"/><path d="M10 2.200v3.600M8.200 4h3.600"/></svg>"##;
const ICON_BOOKMARK_FULL: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="black" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6.25 3.5h7.5a1 1 0 0 1 1 1v12l-4.75-3.25-4.75 3.25v-12a1 1 0 0 1 1-1z"/></svg>"##;
// A board's own, from the agreed mock.
const ICON_BOARDS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3.5" width="14" height="13" rx="2.75"/><rect x="5.75" y="6.25" width="4.25" height="3.25" rx=".75"/><path d="M7.875 9.5v3.25h3.375"/><circle fill="black" cx="13.25" cy="12.75" r="1.6"/></svg>"##;
const ICON_TOOL_MOVE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3v14M3 10h14M8 5l2-2 2 2M8 15l2 2 2-2M5 8l-2 2 2 2M15 8l2 2-2 2"/></svg>"##;
const ICON_TOOL_SELECT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path fill="black" d="M5.25 3.75 15 9l-4.5 1.5L8.5 15z"/></svg>"##;
const ICON_TOOL_TEXT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 5.75V4.25h10v1.5M10 4.25v11.5M8 15.75h4"/></svg>"##;
const ICON_TOOL_ARROW: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4.75 15.25 15 5M9 5h6v6"/></svg>"##;
const ICON_TOOL_BOX: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="5" width="12" height="10" rx="2.25"/></svg>"##;
const ICON_TOOL_CIRCLE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="10" cy="10" r="6"/></svg>"##;
const ICON_TOOL_DIAMOND: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3.5 16.5 10 10 16.5 3.5 10z"/></svg>"##;
const ICON_TOOL_LINE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 15.5 15.5 4.5"/></svg>"##;
const ICON_TOOL_PEN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4.25 15.75 5 12.5l8.25-8.25a1.77 1.77 0 0 1 2.5 2.5L7.5 15z"/><path d="m11.75 5.75 2.5 2.5"/></svg>"##;
const ICON_FILL_HACHURE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="4" width="12" height="12" rx="2.25"/><path d="M4.5 10 10 4.5M4.75 14.25l9.5-9.5M8 15.5l7.5-7.5" stroke-width="1"/></svg>"##;
const ICON_FILL_CROSS: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="4" width="12" height="12" rx="2.25"/><path d="M4.5 10 10 4.5M4.75 14.25l9.5-9.5M8 15.5l7.5-7.5M10 15.5 4.5 10M5.75 5.25l9 9M10 4.5l5.5 5.5" stroke-width="1"/></svg>"##;
const ICON_FILL_SOLID: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="4" width="12" height="12" rx="2.25" fill="black"/></svg>"##;
const ICON_WIDTH_THIN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10h12" stroke-width="1.25"/></svg>"##;
const ICON_WIDTH_BOLD: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10h12" stroke-width="2.5"/></svg>"##;
const ICON_WIDTH_EXTRA: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10h12" stroke-width="4"/></svg>"##;
const ICON_DASH_SOLID: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10h12" stroke-width="2"/></svg>"##;
const ICON_DASH_DASHED: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10h2.5M8.75 10h2.5M13.5 10H16" stroke-width="2"/></svg>"##;
const ICON_DASH_DOTTED: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10h.01M7 10h.01M10 10h.01M13 10h.01M16 10h.01" stroke-width="2.25"/></svg>"##;
const ICON_SLOPPY_0: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 14.5C7 13.5 12 8 16.5 5.5"/></svg>"##;
const ICON_SLOPPY_1: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 14.5C7 13.5 12 8 16.5 5.5M3.75 13.5c4-.5 8.25-6.25 12.5-8.75"/></svg>"##;
const ICON_SLOPPY_2: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 14.5c2-2.5 3 .5 5-2.5s2.5-.5 4-3 2.5-1 4-3.5M3.75 13c1.75-1 3.25-.25 4.75-2.5s3-1.5 4.25-3.5 2.75-1.5 3.75-2.5"/></svg>"##;
const ICON_EDGE_SHARP: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 15.5V5h10.5"/></svg>"##;
const ICON_EDGE_ROUND: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 15.5V10a5 5 0 0 1 5-5h5.5"/></svg>"##;
const ICON_LINE_UP_LEFT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 3.5v13"/><rect x="6.75" y="5" width="9.25" height="3.5" rx="1"/><rect x="6.75" y="11.5" width="5.25" height="3.5" rx="1"/></svg>"##;
const ICON_LINE_UP_CENTRE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3.5V5M10 8.5v3M10 15v1.5"/><rect x="4.5" y="5" width="11" height="3.5" rx="1"/><rect x="7" y="11.5" width="6" height="3.5" rx="1"/></svg>"##;
const ICON_LINE_UP_RIGHT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M16 3.5v13"/><rect x="4" y="5" width="9.25" height="3.5" rx="1"/><rect x="8" y="11.5" width="5.25" height="3.5" rx="1"/></svg>"##;
const ICON_LINE_UP_TOP: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 4h13"/><rect x="5" y="6.75" width="3.5" height="9.25" rx="1"/><rect x="11.5" y="6.75" width="3.5" height="5.25" rx="1"/></svg>"##;
const ICON_LINE_UP_MIDDLE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 10H5M8.5 10h3M15 10h1.5"/><rect x="5" y="4.5" width="3.5" height="11" rx="1"/><rect x="11.5" y="7" width="3.5" height="6" rx="1"/></svg>"##;
const ICON_LINE_UP_BOTTOM: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 16h13"/><rect x="5" y="4" width="3.5" height="9.25" rx="1"/><rect x="11.5" y="8" width="3.5" height="5.25" rx="1"/></svg>"##;
const ICON_TOOL_MARKER: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M7 11.5 13.25 3.75l3 2.5L10 14z"/><path d="M7 11.5 5.5 15.75 10 14"/><path d="M3.5 17h13"/></svg>"##;
const ICON_ALIGN_LEFT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 5.5h12M4 10h8M4 14.5h10"/></svg>"##;
const ICON_ALIGN_CENTER: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 5.5h12M6 10h8M5 14.5h10"/></svg>"##;
const ICON_ALIGN_RIGHT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 5.5h12M8 10h8M6 14.5h10"/></svg>"##;
const ICON_HEAD_NONE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10h12"/></svg>"##;
const ICON_HEAD_ARROW: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10h12M12 6l4 4-4 4"/></svg>"##;
const ICON_TRAY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 11.5h3.75l1.25 2h4l1.25-2H17v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><path d="M10 3.5v6M7.5 7.25 10 9.75l2.5-2.5"/></svg>"##;
const ICON_SCREEN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="14" height="9.5" rx="1.75"/><path d="M10 13.5v3M7 16.5h6"/></svg>"##;
const ICON_DROP: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3.25c2.7 3 4.6 5.5 4.6 8.2a4.6 4.6 0 0 1-9.2 0c0-2.7 1.9-5.2 4.6-8.2z"/></svg>"##;
const ICON_GHOST: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4.75 16.5V9.25a5.25 5.25 0 0 1 10.5 0v7.25l-1.75-1.4-1.75 1.4L10 15.1l-1.75 1.4-1.75-1.4z"/><path d="M8.25 9.25v.01M11.75 9.25v.01"/></svg>"##;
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
pub const MESSAGES: &str = "icons/messages.svg";
pub const ARROW_UP: &str = "icons/arrow-up.svg";
pub const KNOCK: &str = "icons/knock.svg";
pub const MIC: &str = "icons/mic.svg";
pub const STOP: &str = "icons/stop.svg";
pub const CHECK: &str = "icons/check.svg";
pub const HOME: &str = "icons/home.svg";
pub const NOTES: &str = "icons/notes.svg";
pub const SAVED: &str = "icons/saved.svg";
pub const BOOKMARK: &str = "icons/bookmark.svg";
pub const PERSON: &str = "icons/person.svg";
pub const EYE: &str = "icons/eye.svg";
pub const HIDE: &str = "icons/hide.svg";
pub const NEW_TAB: &str = "icons/new-tab.svg";
pub const PIN: &str = "icons/pin.svg";
pub const RENAME: &str = "icons/rename.svg";
pub const LOCK: &str = "icons/lock.svg";
pub const AGENTS: &str = "icons/agents.svg";
pub const TRASH: &str = "icons/trash.svg";
pub const RESET: &str = "icons/reset.svg";
pub const BOOKMARK_FULL: &str = "icons/bookmark-full.svg";
pub const PROFILES: &str = "icons/profiles.svg";
pub const PROJECTS: &str = "icons/projects.svg";
pub const HISTORY: &str = "icons/history.svg";
pub const SPELLBOOK: &str = "icons/spellbook.svg";
pub const TOOLS: &str = "icons/tools.svg";
pub const SETTINGS: &str = "icons/settings.svg";
pub const PLUS: &str = "icons/plus.svg";
pub const RINGED: &str = "icons/ringed.svg";
pub const SIDE_LIST: &str = "icons/side-list.svg";
pub const BACK: &str = "icons/back.svg";
pub const COPY: &str = "icons/copy.svg";
pub const STAR: &str = "icons/star.svg";
pub const STAR_FULL: &str = "icons/star-full.svg";
pub const BULLETS: &str = "icons/bullets.svg";
pub const NUMBERS: &str = "icons/numbers.svg";
pub const PLAY: &str = "icons/play.svg";
pub const PAUSE: &str = "icons/pause.svg";
pub const MORE: &str = "icons/more.svg";
pub const CHOICES: &str = "icons/choices.svg";
pub const CAPTION_MIN: &str = "icons/caption-min.svg";
pub const CAPTION_MAX: &str = "icons/caption-max.svg";
pub const CAPTION_RESTORE: &str = "icons/caption-restore.svg";
pub const CAPTION_CLOSE: &str = "icons/caption-close.svg";

pub const BOARDS: &str = "icons/boards.svg";
pub const TOOL_MOVE: &str = "icons/tool-move.svg";
pub const TOOL_SELECT: &str = "icons/tool-select.svg";
pub const TOOL_TEXT: &str = "icons/tool-text.svg";
pub const TOOL_ARROW: &str = "icons/tool-arrow.svg";
pub const TOOL_BOX: &str = "icons/tool-box.svg";
pub const TOOL_CIRCLE: &str = "icons/tool-circle.svg";
pub const TOOL_DIAMOND: &str = "icons/tool-diamond.svg";
pub const TOOL_LINE: &str = "icons/tool-line.svg";
pub const TOOL_PEN: &str = "icons/tool-pen.svg";
pub const FILL_HACHURE: &str = "icons/fill-hachure.svg";
pub const FILL_CROSS: &str = "icons/fill-cross.svg";
pub const FILL_SOLID: &str = "icons/fill-solid.svg";
pub const WIDTH_THIN: &str = "icons/width-thin.svg";
pub const WIDTH_BOLD: &str = "icons/width-bold.svg";
pub const WIDTH_EXTRA: &str = "icons/width-extra.svg";
pub const DASH_SOLID: &str = "icons/dash-solid.svg";
pub const DASH_DASHED: &str = "icons/dash-dashed.svg";
pub const DASH_DOTTED: &str = "icons/dash-dotted.svg";
pub const SLOPPY_0: &str = "icons/sloppy-0.svg";
pub const SLOPPY_1: &str = "icons/sloppy-1.svg";
pub const SLOPPY_2: &str = "icons/sloppy-2.svg";
pub const EDGE_SHARP: &str = "icons/edge-sharp.svg";
pub const EDGE_ROUND: &str = "icons/edge-round.svg";
pub const LINE_UP_LEFT: &str = "icons/line-up-left.svg";
pub const LINE_UP_CENTRE: &str = "icons/line-up-centre.svg";
pub const LINE_UP_RIGHT: &str = "icons/line-up-right.svg";
pub const LINE_UP_TOP: &str = "icons/line-up-top.svg";
pub const LINE_UP_MIDDLE: &str = "icons/line-up-middle.svg";
pub const LINE_UP_BOTTOM: &str = "icons/line-up-bottom.svg";
pub const TOOL_MARKER: &str = "icons/tool-marker.svg";
pub const ALIGN_LEFT: &str = "icons/align-left.svg";
pub const ALIGN_CENTER: &str = "icons/align-center.svg";
pub const ALIGN_RIGHT: &str = "icons/align-right.svg";
pub const HEAD_NONE: &str = "icons/head-none.svg";
pub const HEAD_ARROW: &str = "icons/head-arrow.svg";
pub const TRAY: &str = "icons/tray.svg";
pub const SCREEN: &str = "icons/screen.svg";
pub const DROP: &str = "icons/drop.svg";
pub const GHOST: &str = "icons/ghost.svg";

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
            MESSAGES => Some(ICON_MESSAGES),
            ARROW_UP => Some(ICON_ARROW_UP),
            KNOCK => Some(ICON_KNOCK),
            MIC => Some(ICON_MIC),
            STOP => Some(ICON_STOP),
            CHECK => Some(ICON_CHECK),
            HOME => Some(ICON_HOME),
            NOTES => Some(ICON_NOTES),
            SAVED => Some(ICON_SAVED),
            PERSON => Some(ICON_PERSON),
            EYE => Some(ICON_EYE),
            HIDE => Some(ICON_HIDE),
            NEW_TAB => Some(ICON_NEW_TAB),
            PIN => Some(ICON_PIN),
            RENAME => Some(ICON_RENAME),
            LOCK => Some(ICON_LOCK),
            AGENTS => Some(ICON_AGENTS),
            TRASH => Some(ICON_TRASH),
            RESET => Some(ICON_RESET),
            BOOKMARK => Some(ICON_BOOKMARK),
            BOOKMARK_FULL => Some(ICON_BOOKMARK_FULL),
            PROFILES => Some(ICON_PROFILES),
            PROJECTS => Some(ICON_PROJECTS),
            HISTORY => Some(ICON_HISTORY),
            SPELLBOOK => Some(ICON_SPELLBOOK),
            TOOLS => Some(ICON_TOOLS),
            SETTINGS => Some(ICON_SETTINGS),
            PLUS => Some(ICON_PLUS),
            RINGED => Some(ICON_RINGED),
            SIDE_LIST => Some(ICON_SIDE_LIST),
            BACK => Some(ICON_BACK),
            COPY => Some(ICON_COPY),
            STAR => Some(ICON_STAR),
            STAR_FULL => Some(ICON_STAR_FULL),
            BULLETS => Some(ICON_BULLETS),
            NUMBERS => Some(ICON_NUMBERS),
            PLAY => Some(ICON_PLAY),
            PAUSE => Some(ICON_PAUSE),
            MORE => Some(ICON_MORE),
            CHOICES => Some(ICON_CHOICES),
            BOARDS => Some(ICON_BOARDS),
            TOOL_MOVE => Some(ICON_TOOL_MOVE),
            TOOL_SELECT => Some(ICON_TOOL_SELECT),
            TOOL_TEXT => Some(ICON_TOOL_TEXT),
            TOOL_ARROW => Some(ICON_TOOL_ARROW),
            TOOL_BOX => Some(ICON_TOOL_BOX),
            TOOL_CIRCLE => Some(ICON_TOOL_CIRCLE),
            TOOL_DIAMOND => Some(ICON_TOOL_DIAMOND),
            TOOL_LINE => Some(ICON_TOOL_LINE),
            TOOL_PEN => Some(ICON_TOOL_PEN),
            FILL_HACHURE => Some(ICON_FILL_HACHURE),
            FILL_CROSS => Some(ICON_FILL_CROSS),
            FILL_SOLID => Some(ICON_FILL_SOLID),
            WIDTH_THIN => Some(ICON_WIDTH_THIN),
            WIDTH_BOLD => Some(ICON_WIDTH_BOLD),
            WIDTH_EXTRA => Some(ICON_WIDTH_EXTRA),
            DASH_SOLID => Some(ICON_DASH_SOLID),
            DASH_DASHED => Some(ICON_DASH_DASHED),
            DASH_DOTTED => Some(ICON_DASH_DOTTED),
            SLOPPY_0 => Some(ICON_SLOPPY_0),
            SLOPPY_1 => Some(ICON_SLOPPY_1),
            SLOPPY_2 => Some(ICON_SLOPPY_2),
            EDGE_SHARP => Some(ICON_EDGE_SHARP),
            EDGE_ROUND => Some(ICON_EDGE_ROUND),
            LINE_UP_LEFT => Some(ICON_LINE_UP_LEFT),
            LINE_UP_CENTRE => Some(ICON_LINE_UP_CENTRE),
            LINE_UP_RIGHT => Some(ICON_LINE_UP_RIGHT),
            LINE_UP_TOP => Some(ICON_LINE_UP_TOP),
            LINE_UP_MIDDLE => Some(ICON_LINE_UP_MIDDLE),
            LINE_UP_BOTTOM => Some(ICON_LINE_UP_BOTTOM),
            TOOL_MARKER => Some(ICON_TOOL_MARKER),
            ALIGN_LEFT => Some(ICON_ALIGN_LEFT),
            ALIGN_CENTER => Some(ICON_ALIGN_CENTER),
            ALIGN_RIGHT => Some(ICON_ALIGN_RIGHT),
            HEAD_NONE => Some(ICON_HEAD_NONE),
            HEAD_ARROW => Some(ICON_HEAD_ARROW),
            TRAY => Some(ICON_TRAY),
            SCREEN => Some(ICON_SCREEN),
            DROP => Some(ICON_DROP),
            GHOST => Some(ICON_GHOST),
            CAPTION_MIN => Some(ICON_CAPTION_MIN),
            CAPTION_MAX => Some(ICON_CAPTION_MAX),
            CAPTION_RESTORE => Some(ICON_CAPTION_RESTORE),
            CAPTION_CLOSE => Some(ICON_CAPTION_CLOSE),
            _ => crate::brands::drawing(path),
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
            ARROW_UP.into(),
            KNOCK.into(),
            MIC.into(),
            STOP.into(),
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
            HISTORY.into(),
            SPELLBOOK.into(),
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
            PAUSE.into(),
            MORE.into(),
            CHOICES.into(),
            BOARDS.into(),
            TOOL_MOVE.into(),
            TOOL_SELECT.into(),
            TOOL_TEXT.into(),
            TOOL_ARROW.into(),
            TOOL_BOX.into(),
            TOOL_CIRCLE.into(),
            TOOL_DIAMOND.into(),
            TOOL_LINE.into(),
            TOOL_PEN.into(),
            FILL_HACHURE.into(),
            FILL_CROSS.into(),
            FILL_SOLID.into(),
            WIDTH_THIN.into(),
            WIDTH_BOLD.into(),
            WIDTH_EXTRA.into(),
            DASH_SOLID.into(),
            DASH_DASHED.into(),
            DASH_DOTTED.into(),
            SLOPPY_0.into(),
            SLOPPY_1.into(),
            SLOPPY_2.into(),
            EDGE_SHARP.into(),
            EDGE_ROUND.into(),
            LINE_UP_LEFT.into(),
            LINE_UP_CENTRE.into(),
            LINE_UP_RIGHT.into(),
            LINE_UP_TOP.into(),
            LINE_UP_MIDDLE.into(),
            LINE_UP_BOTTOM.into(),
            TOOL_MARKER.into(),
            ALIGN_LEFT.into(),
            ALIGN_CENTER.into(),
            ALIGN_RIGHT.into(),
            HEAD_NONE.into(),
            HEAD_ARROW.into(),
            TRAY.into(),
            CAPTION_MIN.into(),
            CAPTION_MAX.into(),
            CAPTION_RESTORE.into(),
            CAPTION_CLOSE.into(),
        ])
    }
}

/// The fonts a board's words are drawn in, as files, for drawing it without a window.
pub fn fonts() -> [&'static [u8]; 5] {
    [SANS_400, SANS_600, HAND, NUNITO, COMIC_SHANNS]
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
        Cow::Borrowed(MARKS_HIDDEN),
        Cow::Borrowed(MARKS_DRAWN),
    ])
}
