//! Two-way app settings stored in `%APPDATA%\Inline\settings.toml`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::hotkey_tray::HotkeySlot;
use crate::theme::ThemeMode;

pub const DEFAULT_HOTKEY: &str = "Ctrl+Alt+Space";
pub const DEFAULT_RECORD_HOTKEY: &str = "Ctrl+Alt+R";
pub const DEFAULT_NOTE_HOTKEY: &str = "Ctrl+Alt+N";
pub const DEFAULT_COLOUR_HOTKEY: &str = "Ctrl+Alt+P";
/// O as in over: Ctrl+Alt+G is a much used key in Photoshop.
pub const DEFAULT_GHOST_HOTKEY: &str = "Ctrl+Alt+O";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    Day,
    Night,
    #[default]
    FollowWindows,
}

impl Appearance {
    pub fn resolve(self, windows_dark: bool) -> ThemeMode {
        match self {
            Appearance::Day => ThemeMode::Day,
            Appearance::Night => ThemeMode::Night,
            Appearance::FollowWindows => {
                if windows_dark {
                    ThemeMode::Night
                } else {
                    ThemeMode::Day
                }
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Appearance::Day => "Day",
            Appearance::Night => "Night",
            Appearance::FollowWindows => "Follow Windows",
        }
    }
}

/// How much things move: as Windows says (Reduce motion), less, or in full.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    #[default]
    FollowWindows,
    Less,
    Full,
}

impl Motion {
    /// Whether things should hardly move, given Windows' Reduce motion.
    pub fn reduce(self, windows_reduces: bool) -> bool {
        match self {
            Motion::FollowWindows => windows_reduces,
            Motion::Less => true,
            Motion::Full => false,
        }
    }
}

/// Where Inline looks for a newer version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateFrom {
    Off,
    Github,
    Folder,
}

impl UpdateFrom {
    /// What Inline does then, for Settings and the tour.
    pub const fn says(self) -> &'static str {
        match self {
            UpdateFrom::Off => {
                "Inline doesn't look for newer versions. They're on its page on GitHub."
            }
            UpdateFrom::Github => {
                "Once a day Inline asks GitHub for the newest version number. Nothing about you or your vault goes along, and nothing is downloaded until you press Update."
            }
            UpdateFrom::Folder => {
                "Inline looks in this folder when it starts and once a day, and asks before it updates."
            }
        }
    }
}

/// The sizing `ui_scale` is measured against: 2 is the smaller look.
pub const LOOK_VERSION: u32 = 2;

/// A window's place and size when it isn't maximized, in screen pixels as Windows counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptPlace {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    #[serde(default)]
    pub maximized: bool,
}

/// How the sidebar is arranged and what's hidden, before or after a change, for undo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arranged {
    order: Vec<String>,
    hidden: Vec<String>,
    own: Vec<OwnHead>,
    added: Vec<String>,
    bookmarks: Vec<String>,
    boxes: std::collections::BTreeMap<String, String>,
}

/// A category you made in the sidebar: its key there (`#own:1`) and its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnHead {
    pub key: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Shows or hides Inline. Any key or combination (keys.rs).
    pub hotkey: String,
    /// Snips part of the screen, then opens Quick capture with it. Off until you record one.
    pub snip_hotkey: Option<String>,
    /// Starts or stops recording the screen. Empty: off.
    pub record_hotkey: String,
    /// Shows or puts away the Quick note. Empty: off.
    pub note_hotkey: String,
    /// The note the Quick note is on, by id, and where its box stood, in screen pixels.
    pub quick_note: Option<String>,
    /// The hotkeys that are off until you pick a key, by their setting.
    pub hotkeys: std::collections::BTreeMap<String, String>,
    /// Projects from before 0.16 were given their boards.
    pub project_boards: bool,
    pub quick_at: Option<(i32, i32)>,
    pub appearance: Appearance,
    /// Inline's own icon in the taskbar, the tray, Start and notifications is the dark one.
    pub dark_icon: bool,
    pub ui_scale: f32,
    /// Which sizing `ui_scale` was chosen under. A scale chosen before the smaller look
    /// (`LOOK_VERSION`) goes back to 100% once, since 100% is now what the user picked.
    pub look: u32,
    pub start_at_login: bool,
    pub vault: Option<String>,
    /// Tier 2 plugins turned off, by id: by you, or by Inline after one crashed.
    pub plugins_off: Vec<String>,
    /// Where knock.exe is, for the Knock tab. Unset: `knock` on PATH.
    pub knock_exe: Option<String>,
    /// Plugins starred before 0.13; they're bookmarks now.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools_pinned: Vec<String>,
    /// The sidebar shows its places' names; hidden, it's pictures and icons alone.
    pub sidebar_names: bool,
    /// The Spellbook reads like a dictionary instead of a wall of pictures.
    pub spells_listed: bool,
    /// The Library as a tile of icons with their names under them, instead of beside them.
    pub library_keys: bool,
    /// The sidebar's groups folded away: `projects`, `profiles`, `library`.
    pub sidebar_folded: Vec<String>,
    /// The sidebar's order once you've moved something, headings among the rest (side.rs).
    pub sidebar_order: Vec<String>,
    /// What you've hidden from the sidebar, by key.
    pub sidebar_hidden: Vec<String>,
    /// The categories you made in the sidebar.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sidebar_own: Vec<OwnHead>,
    /// Boards, notes and plugins you put in the sidebar, by key.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sidebar_added: Vec<String>,
    /// Bookmarked places, by key (`profile:ui`, `messages`, `plugin:recorder`): they lead
    /// their group in the sidebar and stay when it's folded.
    pub bookmarks: Vec<String>,
    /// Boxes hidden on a project's page and what they said then, by `project/box`. One that
    /// says something else shows again.
    pub boxes_hidden: std::collections::BTreeMap<String, String>,
    /// How wide the sidebar is with its names, in px at 100%, as you dragged it.
    pub list_px: f32,
    /// How big a note reads, in px.
    pub note_size: f32,
    /// Markdown's marks, such as # and **, show in a note while you write.
    pub note_marks: bool,
    /// Profiles whose References show as a board rather than a grid (`profile:<name>`).
    pub boards_for: Vec<String>,
    /// For each board, when the newest thing an agent added was there while you looked, so
    /// a dot shows only for what came after.
    pub boards_seen: std::collections::BTreeMap<String, String>,
    /// The tab in front, and every open tab, so they come back when Inline opens again.
    pub tab: usize,
    pub tabs: Vec<crate::tabs::KeptTab>,
    /// Where the window was and how big, so it opens there again.
    pub place: Option<KeptPlace>,
    /// What was typed on Home and not kept yet when Inline closed.
    pub home_draft: String,
    /// The theme for Night and the theme for Day, by name (themes folder). Unset: the built-in.
    pub theme_night: Option<String>,
    pub theme_day: Option<String>,
    /// Inline opens the tabs you had when it starts again.
    pub reopen_tabs: bool,
    /// Quick capture takes a picture you copied in the last 30 seconds.
    pub attach_copied: bool,
    /// Pictures you copy are kept on the Clipboard page. On a first start nothing is, until the
    /// tour has said so.
    pub keep_copied: bool,
    /// Quick capture opens after a snip, to write about it. Off, a snip only goes to the clipboard.
    pub snip_note: bool,
    /// Windows says so when an agent saves something, with Accept and Decline.
    pub notices: bool,
    /// Days a conversation everyone answered is kept; 0 keeps it always.
    pub keep_days: u32,
    /// Hours without a word before an agent goes to Earlier on the Knock page.
    pub earlier_after_hours: u32,
    pub motion: Motion,
    /// The first-start tour was seen (or skipped). A settings file from before the tour
    /// counts as seen; only a first start without one shows it.
    pub tour_seen: bool,
    /// Where a newer version is looked for. Unset until you pick: see [`AppSettings::updates_from`].
    pub update_from: Option<UpdateFrom>,
    /// You were told that Inline asks GitHub, so it may.
    pub update_told: bool,
    /// The folder Inline looks in for a newer version (`latest.json`), when that's what you picked.
    pub update_folder: Option<String>,
    /// A copy of the vault every week, in a folder you picked, and when the last one was made.
    pub weekly_copy: bool,
    pub weekly_folder: Option<String>,
    pub weekly_copied: u64,
    /// When you were last told that none could be made, or when you picked the folder.
    pub weekly_told: u64,
    /// The file is there and couldn't be read, so nothing is saved over it.
    #[serde(skip)]
    pub held: bool,
    /// The version that ran last, to say once what a newer one brings.
    pub version_seen: String,
    /// When Inline last looked there, in seconds since 1970, so it looks once a day.
    pub update_checked: u64,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_HOTKEY.to_string(),
            snip_hotkey: None,
            record_hotkey: DEFAULT_RECORD_HOTKEY.to_string(),
            note_hotkey: DEFAULT_NOTE_HOTKEY.to_string(),
            quick_note: None,
            hotkeys: Default::default(),
            project_boards: false,
            quick_at: None,
            appearance: Appearance::FollowWindows,
            dark_icon: false,
            ui_scale: 1.0,
            look: 0,
            start_at_login: false,
            vault: None,
            plugins_off: Vec::new(),
            knock_exe: None,
            tools_pinned: Vec::new(),
            sidebar_names: true,
            spells_listed: false,
            library_keys: false,
            sidebar_folded: Vec::new(),
            sidebar_order: Vec::new(),
            sidebar_hidden: Vec::new(),
            sidebar_own: Vec::new(),
            sidebar_added: Vec::new(),
            boxes_hidden: Default::default(),
            bookmarks: Vec::new(),
            list_px: crate::theme::LIST_PX,
            note_size: crate::theme::READ_PX,
            note_marks: false,
            boards_for: Vec::new(),
            boards_seen: Default::default(),
            tab: 0,
            tabs: Vec::new(),
            place: None,
            home_draft: String::new(),
            theme_night: None,
            theme_day: None,
            reopen_tabs: true,
            attach_copied: true,
            keep_copied: true,
            snip_note: false,
            notices: true,
            keep_days: inline_core::KEEP_DAYS as u32,
            earlier_after_hours: (inline_core::QUIET_AFTER_MS / 3_600_000) as u32,
            motion: Motion::FollowWindows,
            tour_seen: true,
            update_from: None,
            update_told: false,
            update_folder: None,
            weekly_copy: false,
            weekly_folder: None,
            weekly_copied: 0,
            weekly_told: 0,
            held: false,
            version_seen: String::new(),
            update_checked: 0,
        }
    }
}

impl AppSettings {
    /// Whether copied pictures are kept: asked for, and the Clipboard is on.
    pub fn keeps_copied(&self) -> bool {
        let clipboard = crate::first_party::clipboard_view::ID;
        self.keep_copied && !self.plugins_off.iter().any(|o| o == clipboard)
    }

    /// The key for one of the hotkeys; none when it's off, or what it's for is.
    pub fn hotkey_for(&self, slot: HotkeySlot) -> Option<String> {
        let on = |plugin: &str| !self.plugins_off.iter().any(|o| o == plugin);
        match slot {
            HotkeySlot::Show => Some(self.hotkey.clone()),
            HotkeySlot::Snip => self.snip_hotkey.clone(),
            HotkeySlot::Record => {
                on(crate::first_party::recorder::ID).then(|| self.record_hotkey.clone())
            }
            HotkeySlot::Note => Some(self.note_hotkey.clone()),
            HotkeySlot::Pause if !on(crate::first_party::recorder::ID) => None,
            HotkeySlot::Clipboard if !on(crate::first_party::clipboard_view::ID) => None,
            HotkeySlot::Colour if !on(crate::first_party::colours::ID) => None,
            HotkeySlot::Ghost if !on(crate::first_party::ghost::ID) => None,
            _ => (self.hotkeys.get(slot.setting()).cloned())
                .or_else(|| Self::comes_with(slot).map(String::from)),
        }
        .filter(|k| !k.trim().is_empty())
    }

    /// The key one of the later hotkeys has until you change it.
    fn comes_with(slot: HotkeySlot) -> Option<&'static str> {
        match slot {
            HotkeySlot::Colour => Some(DEFAULT_COLOUR_HOTKEY),
            HotkeySlot::Ghost => Some(DEFAULT_GHOST_HOTKEY),
            _ => None,
        }
    }

    /// Keeps a key for a hotkey, or turns it off. Show always has one.
    pub fn set_hotkey(&mut self, slot: HotkeySlot, key: Option<String>) {
        match slot {
            HotkeySlot::Show => self.hotkey = key.unwrap_or_else(|| DEFAULT_HOTKEY.into()),
            HotkeySlot::Snip => self.snip_hotkey = key,
            HotkeySlot::Record => self.record_hotkey = key.unwrap_or_default(),
            HotkeySlot::Note => self.note_hotkey = key.unwrap_or_default(),
            _ => {
                self.hotkeys.remove(slot.setting());
                // Off is written down for one that comes with a key.
                let off = Self::comes_with(slot).map(|_| String::new());
                if let Some(key) = key.or(off) {
                    self.hotkeys.insert(slot.setting().into(), key);
                }
            }
        }
    }

    pub fn default_path() -> PathBuf {
        if let Some(p) = std::env::var_os("INLINE_SETTINGS").filter(|v| !v.is_empty()) {
            return PathBuf::from(p);
        }
        inline_core::settings_dir().join("settings.toml")
    }

    #[cfg(test)]
    pub fn load(path: &Path) -> Self {
        Self::load_reporting(path).0
    }

    /// Reads the settings file. A setting that can't be read (a hand edit gone wrong) is left
    /// out and every other one kept; the file as it was is copied beside it first, and the
    /// second value says so, to tell the user.
    pub fn load_reporting(path: &Path) -> (Self, Option<String>) {
        let text = match read_patiently(path) {
            Ok(Some(text)) => text,
            // No settings yet: the first start, so the tour shows.
            Ok(None) => {
                return (
                    Self {
                        tour_seen: false,
                        keep_copied: false,
                        ..Self::default()
                    },
                    None,
                );
            }
            // They're there, so they're never written over.
            Err(e) => {
                let said = format!(
                    "Inline couldn't open your settings, so it started with its own and saves none. \
                     Quit and start it again to get yours back. ({e})"
                );
                return (
                    Self {
                        held: true,
                        ..Self::default()
                    },
                    Some(said),
                );
            }
        };
        match toml::from_str::<Self>(&text) {
            Ok(s) => (s.tidied(), None),
            Err(_) => {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let backup = path.with_extension(format!("toml.unreadable-{stamp}"));
                let kept = fs::copy(path, &backup).is_ok();
                let (s, dropped) = match text.parse::<toml::Table>() {
                    Ok(table) => Self::salvage(table),
                    Err(_) => (Self::default(), Vec::new()),
                };
                let what = if dropped.is_empty() {
                    "settings.toml couldn't be read, so Inline started with its own settings."
                        .to_string()
                } else {
                    format!(
                        "Some of settings.toml couldn't be read ({}), so {} back to how Inline starts.",
                        dropped.join(", "),
                        if dropped.len() == 1 {
                            "that is"
                        } else {
                            "those are"
                        }
                    )
                };
                let saved = if kept {
                    format!(" The file as it was is in {}.", backup.display())
                } else {
                    String::new()
                };
                (s.tidied(), Some(format!("{what}{saved}")))
            }
        }
    }

    /// Where a newer version is looked for: what you picked, a folder chosen before there was a
    /// choice, or else GitHub. Nowhere while your settings can't be read, since they may say Off.
    pub fn updates_from(&self) -> UpdateFrom {
        match self.update_from {
            _ if self.held => UpdateFrom::Off,
            Some(from) => from,
            None if self.update_folder.is_some() => UpdateFrom::Folder,
            None => UpdateFrom::Github,
        }
    }

    /// Every setting in `table` that reads on its own, and the names of those that don't.
    fn salvage(table: toml::Table) -> (Self, Vec<String>) {
        let mut good = toml::Table::new();
        let mut bad = Vec::new();
        for (k, v) in table {
            let mut one = toml::Table::new();
            one.insert(k.clone(), v.clone());
            if toml::Value::Table(one).try_into::<Self>().is_ok() {
                good.insert(k, v);
            } else {
                bad.push(k);
            }
        }
        let mut kept: Self = toml::Value::Table(good).try_into().unwrap_or_default();
        // It may have said Off, so you're told again before Inline asks GitHub.
        kept.update_told &= !bad.iter().any(|k| k == "update_from");
        (kept, bad)
    }

    /// Odd values back in range, empty ones unset.
    fn tidied(self) -> Self {
        let mut s = self;
        s.ui_scale = s.ui_scale.clamp(0.90, 1.50);
        if s.look < LOOK_VERSION {
            s.ui_scale = 1.0;
            s.look = LOOK_VERSION;
        }
        s.note_size = if s.note_size.is_finite() {
            s.note_size
                .clamp(crate::theme::READ_MIN_PX, crate::theme::READ_MAX_PX)
        } else {
            crate::theme::READ_PX
        };
        s.list_px = if s.list_px.is_finite() {
            s.list_px
                .clamp(crate::theme::LIST_MIN_PX, crate::theme::LIST_MAX_PX)
        } else {
            crate::theme::LIST_PX
        };
        if s.hotkey.trim().is_empty() {
            s.hotkey = DEFAULT_HOTKEY.to_string();
        }
        for key in std::mem::take(&mut s.tools_pinned) {
            s.set_bookmark(&key, true);
        }
        s.snip_hotkey = s.snip_hotkey.filter(|h| !h.trim().is_empty());
        s.theme_night = s.theme_night.filter(|t| !t.trim().is_empty());
        s.theme_day = s.theme_day.filter(|t| !t.trim().is_empty());
        s.update_folder = s.update_folder.filter(|t| !t.trim().is_empty());
        s.weekly_folder = s.weekly_folder.filter(|t| !t.trim().is_empty());
        s.keep_days = s.keep_days.min(3650);
        s.earlier_after_hours = s.earlier_after_hours.clamp(1, 24 * 7);
        if !s.reopen_tabs {
            s.tabs.clear();
            s.tab = 0;
        }
        s
    }

    /// Writes the open tabs, whether the list shows and a note's size, and nothing else, so a page opened
    /// from a launch flag can't keep that flag's theme or size. A settings file that can't be
    /// read is left for you to fix.
    pub fn save_shell(&self, path: &Path) -> Result<(), String> {
        self.may_save()?;
        let mut kept = match fs::read_to_string(path) {
            Ok(text) => toml::from_str::<Self>(&text)
                .map_err(|e| format!("{} can't be read: {e}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            // Something else has it open. Starting from defaults would lose your settings.
            Err(e) => return Err(format!("{} can't be read: {e}", path.display())),
        };
        kept.tabs = self.tabs.clone();
        kept.tab = self.tab;
        kept.sidebar_names = self.sidebar_names;
        kept.spells_listed = self.spells_listed;
        kept.boxes_hidden = self.boxes_hidden.clone();
        kept.sidebar_folded = self.sidebar_folded.clone();
        kept.sidebar_order = self.sidebar_order.clone();
        kept.sidebar_hidden = self.sidebar_hidden.clone();
        kept.sidebar_own = self.sidebar_own.clone();
        kept.sidebar_added = self.sidebar_added.clone();
        kept.bookmarks = self.bookmarks.clone();
        kept.tools_pinned = self.tools_pinned.clone();
        kept.list_px = self.list_px;
        kept.note_size = self.note_size;
        kept.note_marks = self.note_marks;
        kept.boards_for = self.boards_for.clone();
        kept.boards_seen = self.boards_seen.clone();
        kept.place = self.place;
        kept.quick_note = self.quick_note.clone();
        kept.quick_at = self.quick_at;
        kept.home_draft = self.home_draft.clone();
        kept.save(path)
    }

    /// The part of the settings that arranging the sidebar and hiding things changes.
    pub fn arranged(&self) -> Arranged {
        Arranged {
            order: self.sidebar_order.clone(),
            hidden: self.sidebar_hidden.clone(),
            own: self.sidebar_own.clone(),
            added: self.sidebar_added.clone(),
            bookmarks: self.bookmarks.clone(),
            boxes: self.boxes_hidden.clone(),
        }
    }

    /// Takes the change `from` one `to` another over. What it didn't touch stays as it is now.
    pub fn arrange(&mut self, from: &Arranged, to: &Arranged) {
        fn take<T: Clone + PartialEq>(mine: &mut T, from: &T, to: &T) {
            if from != to {
                *mine = to.clone();
            }
        }
        take(&mut self.sidebar_order, &from.order, &to.order);
        take(&mut self.sidebar_hidden, &from.hidden, &to.hidden);
        take(&mut self.sidebar_own, &from.own, &to.own);
        take(&mut self.sidebar_added, &from.added, &to.added);
        take(&mut self.bookmarks, &from.bookmarks, &to.bookmarks);
        take(&mut self.boxes_hidden, &from.boxes, &to.boxes);
    }

    pub fn bookmarked(&self, key: &str) -> bool {
        self.bookmarks.iter().any(|b| b == key)
    }

    pub fn hidden(&self, key: &str) -> bool {
        self.sidebar_hidden.iter().any(|k| k == key)
    }

    /// A category you made in the sidebar, by its key.
    pub fn own_head(&self, key: &str) -> Option<&OwnHead> {
        self.sidebar_own.iter().find(|h| h.key == key)
    }

    /// Makes a category with this name and says what its key is.
    pub fn add_own_head(&mut self, name: &str) -> String {
        let key = (1..)
            .map(|n| format!("{}{n}", crate::side::OWN))
            .find(|k| self.own_head(k).is_none() && !self.sidebar_order.contains(k))
            .unwrap_or_default();
        self.sidebar_own.push(OwnHead {
            key: key.clone(),
            name: name.to_string(),
        });
        key
    }

    /// Takes a category away. What was in it goes back to where it came from, and what was
    /// only in the sidebar for it leaves the sidebar.
    pub fn remove_own_head(&mut self, key: &str) {
        let rows = crate::side::under(&self.sidebar_order, key).to_vec();
        self.sidebar_order.retain(|k| k != key && !rows.contains(k));
        self.sidebar_added.retain(|k| !rows.contains(k));
        self.sidebar_own.retain(|h| h.key != key);
        self.sidebar_hidden.retain(|k| k != key);
        let fold = key.trim_start_matches('#').to_string();
        self.sidebar_folded.retain(|k| *k != fold);
    }

    /// Whether a board, a note or a plugin has a row in the sidebar.
    pub fn in_sidebar(&self, key: &str) -> bool {
        self.bookmarked(key) || self.sidebar_added.iter().any(|k| k == key)
    }

    /// Takes a place out of the sidebar, or puts it back.
    pub fn set_hidden(&mut self, key: &str, on: bool) {
        self.sidebar_hidden.retain(|k| k != key);
        if on {
            self.sidebar_hidden.push(key.to_string());
        }
    }

    /// Bookmarks a place or takes its bookmark off. Each place is kept once, however often
    /// it's asked, and a file edited by hand with a place twice is tidied here.
    pub fn set_bookmark(&mut self, key: &str, on: bool) {
        self.bookmarks.retain(|b| b != key);
        if on {
            self.bookmarks.push(key.to_string());
        }
    }

    /// Not while your own file couldn't be read: these aren't the settings in it.
    fn may_save(&self) -> Result<(), String> {
        match self.held {
            true => {
                Err("Inline couldn't open them when it started. Quit it and start it again.".into())
            }
            false => Ok(()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.may_save()?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)
                .map_err(|e| format!("Could not create settings folder: {e}"))?;
        }
        let body = toml::to_string_pretty(self)
            .map_err(|e| format!("Could not serialize settings: {e}"))?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, body).map_err(|e| format!("Could not write settings: {e}"))?;
        fs::rename(&tmp, path).map_err(|e| format!("Could not save settings: {e}"))?;
        Ok(())
    }
}

/// Where this run's settings are, once `main` has said.
static AT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn use_file(path: &Path) {
    let _ = AT.set(path.to_path_buf());
}

/// A file that's kept beside the settings, so it's never cleared as a cache is.
pub fn beside(name: &str) -> PathBuf {
    let at = AT.get().cloned();
    at.unwrap_or_else(AppSettings::default_path)
        .with_file_name(name)
}

/// The settings file's text, or None when there is none. Something else can have the file for a
/// moment (a virus scanner, a backup), so it's tried for two seconds.
fn read_patiently(path: &Path) -> Result<Option<String>, String> {
    let mut tries = 0;
    let bytes = loop {
        match fs::read(path) {
            Ok(b) => break b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) if tries == 20 => return Err(e.to_string()),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
        tries += 1;
    };
    Ok(Some(as_text(bytes)))
}

/// A file saved as UTF-16, as some editors do, reads the same. Whatever else isn't UTF-8 comes
/// out as something that isn't settings, and is copied aside like any other damaged file.
fn as_text(bytes: Vec<u8>) -> String {
    let wide = |b: &[u8], read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = b.as_chunks::<2>().0.iter().map(|p| read(*p)).collect();
        String::from_utf16_lossy(&units)
    };
    match &bytes[..] {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(&bytes).into_owned(),
    }
}

/// A group of Settings, in the order the page shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    General,
    Hotkeys,
    Capture,
    Notes,
    Agents,
    Appearance,
    Plugins,
    Data,
    About,
}

impl Group {
    pub const ALL: [Group; 9] = [
        Group::General,
        Group::Hotkeys,
        Group::Capture,
        Group::Notes,
        Group::Agents,
        Group::Appearance,
        Group::Plugins,
        Group::Data,
        Group::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::General => "General",
            Group::Hotkeys => "Hotkeys",
            Group::Capture => "Capture",
            Group::Notes => "Notes",
            Group::Agents => "Agents",
            Group::Appearance => "Appearance",
            Group::Plugins => "Plugins",
            Group::Data => "Your files",
            Group::About => "About",
        }
    }
}

/// One setting as Settings shows it and search finds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingInfo {
    pub id: &'static str,
    pub group: Group,
    pub label: &'static str,
    pub sentence: &'static str,
    /// Other words people search with.
    pub words: &'static str,
}

const fn info(
    id: &'static str,
    group: Group,
    label: &'static str,
    sentence: &'static str,
    words: &'static str,
) -> SettingInfo {
    SettingInfo {
        id,
        group,
        label,
        sentence,
        words,
    }
}

/// Every setting, in page order.
pub const SETTINGS: &[SettingInfo] = &[
    info(
        "start_at_login",
        Group::General,
        "Start at login",
        "Keeps Inline in the tray when Windows starts.",
        "startup boot launch windows tray",
    ),
    info(
        "reopen_tabs",
        Group::General,
        "Reopen your tabs",
        "When Inline starts, the tabs you had open come back.",
        "restore session pages",
    ),
    info(
        "tour",
        Group::General,
        "Tour",
        "The short walk through Inline from the first start.",
        "tour help start welcome guide introduction tutorial",
    ),
    info(
        "hotkey",
        Group::Hotkeys,
        "Show or hide Inline",
        "From any app. Click a key to change it, then press any key or combination.",
        "shortcut keyboard open key hotkey",
    ),
    info(
        "find_hotkey",
        Group::Hotkeys,
        "Go to anything",
        "Brings Inline up with the search open.",
        "search find open jump shortcut keyboard key hotkey",
    ),
    info(
        "note_hotkey",
        Group::Hotkeys,
        "Quick note",
        "A small box to write in, over whatever you're doing. It's kept in Notes.",
        "text box write jot shortcut keyboard key hotkey",
    ),
    info(
        "capture_hotkey",
        Group::Hotkeys,
        "Quick capture",
        "Saves something for your agents, from any app.",
        "save idea reference rule shortcut keyboard key hotkey",
    ),
    info(
        "snip_hotkey",
        Group::Hotkeys,
        "Snip the screen",
        "It goes to your clipboard, and to the Quick note if that's open.",
        "screenshot picture shortcut keyboard key hotkey",
    ),
    info(
        "record_hotkey",
        Group::Hotkeys,
        "Record the screen",
        "Starts a recording, and stops it.",
        "recorder video clip shortcut keyboard key hotkey",
    ),
    info(
        "pause_hotkey",
        Group::Hotkeys,
        "Pause the recording",
        "Holds a recording where it is, then goes on with it.",
        "recorder video resume shortcut keyboard key hotkey",
    ),
    info(
        "knock_hotkey",
        Group::Hotkeys,
        "Knock",
        "Every agent, and what they're doing.",
        "agents messages shortcut keyboard key hotkey",
    ),
    info(
        "inbox_hotkey",
        Group::Hotkeys,
        "Inbox",
        "What agents saved that waits for you.",
        "accept decline waiting shortcut keyboard key hotkey",
    ),
    info(
        "clipboard_hotkey",
        Group::Hotkeys,
        "Clipboard",
        "What you copied lately.",
        "copy paste history shortcut keyboard key hotkey",
    ),
    info(
        "colour_hotkey",
        Group::Hotkeys,
        "Pick a colour",
        "Click any colour you see to copy it. It's kept in Colours.",
        "color picker eyedropper hex shortcut keyboard key hotkey",
    ),
    info(
        "ghost_hotkey",
        Group::Hotkeys,
        "Ghost",
        "Shows your see-through picture or script over everything, and puts it away.",
        "overlay teleprompter reference trace shortcut keyboard key hotkey",
    ),
    info(
        "window_keys",
        Group::Hotkeys,
        "While you're in Inline",
        "These always work.",
        "shortcuts list keys tab ctrl shortcut keyboard key hotkey",
    ),
    info(
        "snip_note",
        Group::Capture,
        "Write about a snip",
        "Quick capture opens after every snip. Off, a snip only goes to your clipboard; hold Shift as you take one to write about it.",
        "screenshot note rule popup window panel",
    ),
    info(
        "attach_copied",
        Group::Capture,
        "Attach a picture you just copied",
        "Quick capture takes a picture copied in the last 30 seconds.",
        "clipboard paste screenshot image",
    ),
    info(
        "keep_copied",
        Group::Capture,
        "Keep pictures you copy",
        "They're on the Clipboard page for 30 days. One that a program marks as private, as password managers do, is never kept.",
        "clipboard history save image screenshot privacy",
    ),
    info(
        "note_size",
        Group::Notes,
        "Note size",
        "How big a note's words read. A\u{2212} and A+ over a note change it too.",
        "font text size bigger smaller zoom read",
    ),
    info(
        "note_marks",
        Group::Notes,
        "Formatting marks",
        "Show # and ** in a note. Off, you see only how it looks.",
        "markdown hashtag stars hide symbols",
    ),
    info(
        "claude_code",
        Group::Agents,
        "Claude Code",
        "Starts every Claude Code session with Main, and gives it Inline's tools.",
        "ai mcp hook connect setup messages",
    ),
    info(
        "other_tools",
        Group::Agents,
        "Other AI tools",
        "Copy what connects Codex, Cursor or any tool that reads AGENTS.md or MCP.",
        "ai mcp codex cursor agents.md connect setup",
    ),
    info(
        "notices",
        Group::Agents,
        "Tell me when an agent saves something",
        "A Windows notification to accept or decline it from. What you leave waits in the Inbox.",
        "notification toast accept decline review popup",
    ),
    info(
        "keep_days",
        Group::Agents,
        "Keep answered conversations",
        "How long a conversation everyone answered stays. Older ones are cleared when you pick, and each time Inline starts.",
        "messages delete clear history retention old",
    ),
    info(
        "earlier_after",
        Group::Agents,
        "Move an agent to Earlier",
        "On the Knock page, an agent that's said nothing for this long moves to Earlier.",
        "knock quiet idle working past",
    ),
    info(
        "appearance",
        Group::Appearance,
        "Day or Night",
        "Follows Windows unless you pick Day or Night.",
        "dark light mode theme",
    ),
    info(
        "theme_night",
        Group::Appearance,
        "Night theme",
        "The colours Inline uses at night.",
        "dark colour color accent theme",
    ),
    info(
        "theme_day",
        Group::Appearance,
        "Day theme",
        "The colours Inline uses by day.",
        "light colour color accent theme",
    ),
    info(
        "dark_icon",
        Group::Appearance,
        "Inline's icon",
        "In the taskbar, the tray, Start and notifications.",
        "logo dark light pale black white app picture shortcut",
    ),
    info(
        "ui_scale",
        Group::Appearance,
        "Size",
        "Scales text, spacing and controls together. Ctrl+= and Ctrl+- work too.",
        "zoom bigger smaller font text size scale",
    ),
    info(
        "sidebar_names",
        Group::Appearance,
        "Names in the sidebar",
        "Shows each place's name beside its picture. Off, the sidebar is pictures and icons.",
        "labels icons narrow",
    ),
    info(
        "library_keys",
        Group::Appearance,
        "The Library",
        "Its places with the names beside their icons, or under them as keys.",
        "sidebar tiles keys names beside notes saved boards history",
    ),
    info(
        "library_shown",
        Group::Appearance,
        "Shown in the Library",
        "Click one to hide it or bring it back. Ctrl+K finds a hidden one all the same.",
        "sidebar hide show hidden library knock notes saved boards plugins history",
    ),
    info(
        "motion",
        Group::Appearance,
        "Motion",
        "How much things move as they open and close.",
        "animation reduce movement",
    ),
    info(
        "plugins",
        Group::Plugins,
        "Plugins",
        "Turn each one on or off. One that stops working is turned off for you.",
        "tools extensions turn off knock knock.exe snip clipboard voice",
    ),
    info(
        "vault",
        Group::Data,
        "Vault folder",
        "Where your profiles, notes and pictures are kept, as plain files.",
        "files location storage folder",
    ),
    info(
        "copies",
        Group::Data,
        "Copies of the vault",
        "A zip of the vault, made before every update and when you ask. The newest three are kept.",
        "backup snapshot copy zip restore",
    ),
    info(
        "weekly_copy",
        Group::Data,
        "A copy every week",
        "Another zip of the vault, in a folder you pick, such as one on another drive. The newest four are kept. If the drive is out, it's made when it's back.",
        "backup weekly snapshot zip drive automatic",
    ),
    info(
        "settings_file",
        Group::Data,
        "Settings file",
        "These settings, saved here as you change them and kept on this PC only. To change the file by hand, quit Inline first.",
        "toml config file",
    ),
    info(
        "themes_folder",
        Group::Data,
        "Themes folder",
        "Put a theme file here and it shows under Night theme or Day theme. Make a theme copies the colours you see now, Night or Day, into a new file and opens it. Save it and come back to Inline to see it.",
        "theme colour color files",
    ),
    info(
        "version",
        Group::About,
        "Version",
        "",
        "about number release build which",
    ),
    info(
        "updates",
        Group::About,
        "Updates",
        UpdateFrom::Github.says(),
        "update upgrade version new release install folder github online internet check automatic",
    ),
    info(
        "whats_new",
        Group::About,
        "What's new",
        "",
        "whats changed changes news version release",
    ),
    info(
        "program",
        Group::About,
        "Where Inline is",
        "The app itself. Your notes and settings are kept somewhere else.",
        "about install folder program exe location",
    ),
];

/// The settings whose words hold every word of the search, in page order. An empty search
/// is all of them.
pub fn find_settings(query: &str) -> Vec<&'static SettingInfo> {
    SETTINGS
        .iter()
        .filter(|s| {
            let text = format!("{} {} {} {}", s.label, s.sentence, s.words, s.group.label());
            inline_core::has_every_word(&text, query)
        })
        .collect()
}

/// The themes folder: `themes` beside `settings.toml`.
pub fn themes_dir(settings_path: &Path) -> PathBuf {
    settings_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("themes")
}

/// The palette a chosen theme makes, if it's there, reads and is for that mode.
pub fn theme_palette(
    themes: &[inline_core::ThemeEntry],
    name: Option<&str>,
    mode: ThemeMode,
) -> Option<crate::theme::Palette> {
    let name = name?;
    let night = mode == ThemeMode::Night;
    themes
        .iter()
        .filter_map(|e| e.theme.as_ref().ok())
        .find(|t| t.name.eq_ignore_ascii_case(name) && t.night == night)
        .map(|t| {
            mode.built_in()
                .with_colours(t.colours.iter().map(|(k, v)| (k.as_str(), *v)))
        })
}

/// Reads the themes folder and draws Night and Day in the themes chosen for them. A chosen
/// theme that's gone, broken or for the other mode leaves its mode built-in. Returns what's
/// in the folder, for Settings.
pub fn apply_themes(settings: &AppSettings, dir: &Path) -> Vec<inline_core::ThemeEntry> {
    let themes = inline_core::all_themes(dir);
    crate::theme::choose_palettes(
        theme_palette(&themes, settings.theme_night.as_deref(), ThemeMode::Night),
        theme_palette(&themes, settings.theme_day.as_deref(), ThemeMode::Day),
    );
    themes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_come_from_where_you_said_and_an_unreadable_choice_is_asked_about_again() {
        let s = |text: &str| {
            let table = text.parse::<toml::Table>().unwrap();
            AppSettings::salvage(table).0
        };
        assert_eq!(s("").updates_from(), UpdateFrom::Github);
        assert!(!s("").update_told);
        assert_eq!(
            s("update_folder = 'C:\\R'").updates_from(),
            UpdateFrom::Folder
        );
        assert_eq!(s("update_from = 'off'").updates_from(), UpdateFrom::Off);
        assert!(s("update_from = 'off'\nupdate_told = true").update_told);
        assert!(!s("update_from = 'no'\nupdate_told = true").update_told);
        let held = AppSettings {
            held: true,
            ..AppSettings::default()
        };
        assert_eq!(held.updates_from(), UpdateFrom::Off);
    }

    #[test]
    fn settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let s = AppSettings {
            hotkey: "Ctrl+Shift+Space".into(),
            snip_hotkey: Some("F13".into()),
            record_hotkey: "Ctrl+Alt+F9".into(),
            note_hotkey: String::new(),
            hotkeys: [("knock_hotkey".to_string(), "F14".to_string())].into(),
            project_boards: true,
            quick_note: Some("01J".into()),
            quick_at: Some((-300, 40)),
            appearance: Appearance::Night,
            dark_icon: true,
            ui_scale: 1.25,
            look: LOOK_VERSION,
            start_at_login: true,
            vault: Some(r"C:\vault".into()),
            plugins_off: vec!["snip".into()],
            knock_exe: None,
            tools_pinned: Vec::new(),
            sidebar_order: vec!["notes".into(), "#library".into()],
            sidebar_hidden: vec!["boards".into()],
            sidebar_own: vec![OwnHead {
                key: "#own:1".into(),
                name: "Game art".into(),
            }],
            sidebar_added: vec!["board:ideas".into()],
            boxes_hidden: [("inline/unset".into(), "Which command".into())].into(),
            sidebar_names: false,
            library_keys: true,
            spells_listed: true,
            sidebar_folded: vec!["library".into()],
            bookmarks: vec!["profile:ui".into()],
            list_px: 300.0,
            note_size: 19.0,
            note_marks: true,
            boards_for: vec!["profile:ui".into()],
            boards_seen: [("ideas".to_string(), "2026-12-19T10:00:00Z".to_string())].into(),
            tab: 1,
            tabs: crate::tabs::Tabs::default().keep(),
            place: None,
            home_draft: String::new(),
            theme_night: Some("Slate".into()),
            theme_day: None,
            reopen_tabs: true,
            attach_copied: false,
            keep_copied: false,
            snip_note: true,
            notices: false,
            keep_days: 0,
            earlier_after_hours: 24,
            motion: Motion::Less,
            tour_seen: true,
            update_from: Some(UpdateFrom::Folder),
            update_told: true,
            update_folder: Some(r"C:\Shared\Inline releases".into()),
            update_checked: 1_766_327_405,
            weekly_copy: true,
            weekly_folder: Some(r"E:\Backups".into()),
            weekly_copied: 1_766_327_000,
            weekly_told: 1_766_327_000,
            held: false,
            version_seen: "0.20.0".into(),
        };
        s.save(&path).unwrap();
        let loaded = AppSettings::load(&path);
        assert_eq!(loaded.hotkey, "Ctrl+Shift+Space");
        assert_eq!(loaded.snip_hotkey.as_deref(), Some("F13"));
        assert_eq!(loaded.record_hotkey, "Ctrl+Alt+F9");
        assert_eq!(loaded.hotkey_for(HotkeySlot::Note), None);
        assert_eq!(loaded.hotkey_for(HotkeySlot::Knock).as_deref(), Some("F14"));
        assert_eq!(loaded.hotkey_for(HotkeySlot::Inbox), None);
        // One that comes with a key can be off, and stays off.
        let mut two = loaded.clone();
        assert_eq!(
            two.hotkey_for(HotkeySlot::Ghost).as_deref(),
            Some("Ctrl+Alt+O")
        );
        two.set_hotkey(HotkeySlot::Ghost, None);
        two.save(&path).unwrap();
        assert_eq!(AppSettings::load(&path).hotkey_for(HotkeySlot::Ghost), None);
        // Every hotkey has its row in Settings.
        for slot in HotkeySlot::ALL {
            assert!(SETTINGS.iter().any(|i| i.id == slot.setting()));
        }
        assert_eq!(loaded.quick_at, Some((-300, 40)));
        assert_eq!(loaded.plugins_off, ["snip"]);
        assert_eq!((loaded.tab, loaded.tabs.len()), (1, 1));
        assert_eq!(loaded.theme_night.as_deref(), Some("Slate"));
        assert_eq!(loaded.update_checked, 1_766_327_405);
        assert!(loaded.weekly_copy && loaded.weekly_copied == 1_766_327_000);
        assert_eq!(loaded.weekly_folder.as_deref(), Some(r"E:\Backups"));
        assert_eq!(loaded.version_seen, "0.20.0");
        assert!(
            !loaded.attach_copied && !loaded.keep_copied && loaded.snip_note && !loaded.notices
        );
        assert_eq!((loaded.keep_days, loaded.earlier_after_hours), (0, 24));
        assert_eq!(loaded.motion, Motion::Less);
        assert!(!loaded.sidebar_names);
        assert_eq!(loaded.sidebar_folded, ["library"]);
        assert_eq!(loaded.sidebar_order, ["notes", "#library"]);
        assert_eq!(loaded.sidebar_hidden, ["boards"]);
        assert_eq!(loaded.own_head("#own:1").unwrap().name, "Game art");
        assert_eq!(loaded.sidebar_added, ["board:ideas"]);
        assert!(loaded.library_keys);
        assert_eq!(loaded.boxes_hidden["inline/unset"], "Which command");
        assert_eq!(loaded.bookmarks, ["profile:ui"]);
        assert!((loaded.list_px - 300.0).abs() < 0.001);
        assert_eq!(loaded.boards_for, ["profile:ui"]);
        assert!((loaded.note_size - 19.0).abs() < 0.001);
        assert_eq!(loaded.appearance, Appearance::Night);
        assert!((loaded.ui_scale - 1.25).abs() < 0.001);
        assert!(loaded.start_at_login);
        assert_eq!(loaded.vault.as_deref(), Some(r"C:\vault"));
    }
}

#[cfg(test)]
mod old_files {
    use super::*;

    #[test]
    fn keeping_tabs_changes_nothing_else_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "hotkey = \"Ctrl+Alt+I\"\nappearance = \"day\"\n").unwrap();
        // A window opened with a launch flag for Night.
        let flagged = AppSettings {
            appearance: Appearance::Night,
            sidebar_names: false,
            library_keys: true,
            list_px: 9999.0,
            tabs: crate::tabs::Tabs::default().keep(),
            place: Some(KeptPlace {
                left: -1920,
                top: 40,
                right: -600,
                bottom: 900,
                maximized: true,
            }),
            home_draft: "Ask Sam about \"the\" lamp".into(),
            ..AppSettings::load(&path)
        };
        flagged.save_shell(&path).unwrap();
        let kept = AppSettings::load(&path);
        assert_eq!(kept.appearance, Appearance::Day);
        assert_eq!(kept.hotkey, "Ctrl+Alt+I");
        assert!(!kept.sidebar_names);
        // The list's width is kept, within its limits.
        assert!((kept.list_px - crate::theme::LIST_MAX_PX).abs() < 0.001);
        assert_eq!(kept.tabs.len(), 1);
        assert_eq!(kept.place, flagged.place);
        assert_eq!(kept.home_draft, flagged.home_draft);

        // One you're halfway through editing by hand is never written over.
        fs::write(&path, "hotkey = ").unwrap();
        assert!(flagged.save_shell(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "hotkey = ");

        // Nor is one that can't be read at all, here because it's a folder.
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(flagged.save_shell(&path).is_err());
    }

    #[test]
    fn settings_that_cant_be_opened_are_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        // A folder can't be read as a file, like one another program holds.
        fs::create_dir(&path).unwrap();
        let (s, said) = AppSettings::load_reporting(&path);
        assert!(s.held && s.tour_seen && said.is_some());
        assert!(s.save(&path).is_err() && s.save_shell(&path).is_err());
        fs::remove_dir(&path).unwrap();
        assert!(s.save(&path).is_err() && !path.exists());

        // Saved as UTF-16, it's the same settings.
        let text = "hotkey = \"Ctrl+Alt+I\"\nui_scale = 1.0\n";
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        fs::write(&path, bytes).unwrap();
        let (s, said) = AppSettings::load_reporting(&path);
        assert_eq!((s.hotkey.as_str(), said), ("Ctrl+Alt+I", None));
        assert!(!s.held);
    }

    #[test]
    fn a_settings_file_from_before_2e_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(
            &path,
            "hotkey = \"Ctrl+Alt+I\"\nappearance = \"night\"\nui_scale = 1.0\nstart_at_login = false\n",
        )
        .unwrap();
        let loaded = AppSettings::load(&path);
        assert_eq!(loaded.hotkey, "Ctrl+Alt+I");
        assert_eq!(loaded.snip_hotkey, None);
        assert_eq!(loaded.appearance, Appearance::Night);
    }

    #[test]
    fn a_scale_chosen_before_the_smaller_look_goes_back_to_100_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "ui_scale = 0.9\n").unwrap();
        let loaded = AppSettings::load(&path);
        assert!((loaded.ui_scale - 1.0).abs() < 0.001);
        assert_eq!(loaded.look, LOOK_VERSION);
        // Chosen since, it stays.
        let s = AppSettings {
            ui_scale: 0.9,
            ..loaded
        };
        s.save(&path).unwrap();
        assert!((AppSettings::load(&path).ui_scale - 0.9).abs() < 0.001);
    }

    #[test]
    fn one_bad_line_loses_only_itself_and_the_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(
            &path,
            "hotkey = \"Ctrl+Alt+K\"\nkeep_days = \"seven\"\nupdate_folder = 'C:\\Releases'\n",
        )
        .unwrap();
        let (s, said) = AppSettings::load_reporting(&path);
        assert_eq!(s.hotkey, "Ctrl+Alt+K");
        assert_eq!(s.update_folder.as_deref(), Some(r"C:\Releases"));
        assert_eq!(s.updates_from(), UpdateFrom::Folder);
        assert_eq!(s.keep_days, 30);
        let said = said.unwrap();
        assert!(said.contains("(keep_days)"), "{said}");
        let kept: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains("unreadable"))
            .collect();
        assert_eq!(kept.len(), 1);
        assert!(
            fs::read_to_string(kept[0].path())
                .unwrap()
                .contains("seven")
        );
        // Not TOML at all: Inline's own settings, and still the file kept.
        fs::write(&path, "hotkey = [").unwrap();
        let (s, said) = AppSettings::load_reporting(&path);
        assert_eq!(s.hotkey, DEFAULT_HOTKEY);
        assert!(said.unwrap().contains("couldn't be read"));
    }

    #[test]
    fn the_tour_shows_only_on_a_first_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let first = AppSettings::load(&path);
        assert!(!first.tour_seen && first.update_folder.is_none());
        // Nothing you copy is kept before the tour said so.
        assert!(!first.keep_copied);
        // Someone who used Inline before the tour isn't shown it unasked.
        fs::write(&path, "appearance = \"night\"\nupdate_folder = \" \"\n").unwrap();
        let before = AppSettings::load(&path);
        assert!(before.tour_seen && before.keep_copied);
        assert_eq!(before.update_folder, None);
        let mut s = first;
        s.tour_seen = true;
        s.update_folder = Some(r"C:\Users\Zoë\OneDrive\Inline releases".into());
        s.save(&path).unwrap();
        let again = AppSettings::load(&path);
        assert!(again.tour_seen);
        assert_eq!(again.update_folder, s.update_folder);
    }

    #[test]
    fn a_file_from_before_stage_10_keeps_how_inline_behaved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "appearance = \"night\"\ntab = 0\n").unwrap();
        let s = AppSettings::load(&path);
        assert!(s.reopen_tabs && s.attach_copied && s.notices);
        assert_eq!((s.keep_days, s.earlier_after_hours), (30, 6));
        assert_eq!(
            (s.motion, s.theme_night.clone()),
            (Motion::FollowWindows, None)
        );
        assert!(Motion::FollowWindows.reduce(true) && !Motion::FollowWindows.reduce(false));
        assert!(Motion::Less.reduce(false) && !Motion::Full.reduce(true));

        // Not reopening tabs starts with none, and odd numbers come back in range.
        let mut s = AppSettings {
            reopen_tabs: false,
            earlier_after_hours: 0,
            keep_days: 99_999,
            theme_day: Some("  ".into()),
            ..AppSettings::default()
        };
        s.tabs = crate::tabs::Tabs::default().keep();
        s.save(&path).unwrap();
        let s = AppSettings::load(&path);
        assert!(s.tabs.is_empty());
        assert_eq!((s.earlier_after_hours, s.keep_days), (1, 3650));
        assert_eq!(s.theme_day, None);
    }

    #[test]
    fn a_chosen_theme_colours_its_mode_only() {
        let colour = |p: crate::theme::Palette, k: &str| {
            p.colours()
                .into_iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v)
        };
        // Night with Day's accent, written as a theme file would be.
        let day_accent = colour(crate::theme::Palette::day(), "accent").unwrap();
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("slate.toml"),
            format!(
                "name = \"Slate\"\nmode = \"night\"\n[colours]\naccent = \"#{day_accent:08X}\"\n"
            ),
        )
        .unwrap();
        let themes = inline_core::read_themes(dir.path());
        let slate = theme_palette(&themes, Some("slate"), ThemeMode::Night).unwrap();
        assert_eq!(colour(slate, "accent"), Some(day_accent));
        assert_eq!(
            colour(slate, "shell"),
            colour(crate::theme::Palette::night(), "shell")
        );
        // A Night theme isn't used for Day, and one that's gone is the built-in.
        assert!(theme_palette(&themes, Some("Slate"), ThemeMode::Day).is_none());
        assert!(theme_palette(&themes, Some("Gone"), ThemeMode::Night).is_none());
        assert!(theme_palette(&themes, None, ThemeMode::Night).is_none());
    }

    #[test]
    fn the_themes_that_come_with_inline_are_easy_to_read() {
        let dir = tempfile::tempdir().unwrap();
        let themes = inline_core::all_themes(dir.path());
        assert_eq!(themes.len(), inline_core::EXAMPLE_THEMES.len());
        for t in themes.iter().map(|e| e.theme.as_ref().unwrap()) {
            let mode = if t.night {
                ThemeMode::Night
            } else {
                ThemeMode::Day
            };
            let p = theme_palette(&themes, Some(&t.name), mode).unwrap();
            let colours = p
                .colours()
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect();
            assert_eq!(
                inline_core::theme_warnings(&colours),
                Vec::<String>::new(),
                "{}",
                t.name
            );
        }
        // Night and Day themselves too.
        for p in [crate::theme::Palette::night(), crate::theme::Palette::day()] {
            let colours = p
                .colours()
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect();
            assert!(inline_core::theme_warnings(&colours).is_empty());
        }
    }

    #[test]
    fn every_colour_a_theme_names_is_one_the_palette_has() {
        let names: Vec<&str> = crate::theme::Palette::night()
            .colours()
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(names, inline_core::THEME_COLOURS);
    }

    #[test]
    fn search_finds_settings_by_the_words_people_use() {
        let ids = |q: &str| find_settings(q).iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(find_settings("").len(), SETTINGS.len());
        assert_eq!(ids("dark"), ["appearance", "theme_night", "dark_icon"]);
        assert_eq!(ids("Font"), ["note_size", "ui_scale"]);
        assert_eq!(
            ids("clipboard"),
            [
                "snip_hotkey",
                "clipboard_hotkey",
                "snip_note",
                "attach_copied",
                "keep_copied",
                "plugins"
            ]
        );
        assert_eq!(ids("shortcut screen"), ["snip_hotkey", "record_hotkey"]);
        assert_eq!(ids("update"), ["copies", "updates"]);
        assert_eq!(ids("version"), ["version", "updates", "whats_new"]);
        assert_eq!(ids("backup"), ["copies", "weekly_copy"]);
        assert_eq!(ids("tutorial"), ["tour"]);
        assert!(ids("nothing like this").is_empty());
        // Every group has something, and the page reads them in group order.
        for g in Group::ALL {
            assert!(SETTINGS.iter().any(|s| s.group == g), "{g:?}");
        }
        let order: Vec<usize> = SETTINGS
            .iter()
            .map(|s| Group::ALL.iter().position(|g| *g == s.group).unwrap())
            .collect();
        assert!(order.is_sorted());
    }

    #[test]
    fn a_starred_tool_becomes_a_bookmark() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, "tools_pinned = [\"tool:units\"]\n").unwrap();
        let s = AppSettings::load(&path);
        assert!(s.bookmarked("tool:units") && s.tools_pinned.is_empty());
    }

    #[test]
    fn undoing_a_move_keeps_what_was_done_to_the_rest() {
        let mut s = AppSettings {
            sidebar_order: vec!["home".into(), "notes".into()],
            ..AppSettings::default()
        };
        let was = s.arranged();
        s.sidebar_order.reverse();
        let now = s.arranged();
        s.set_hidden("saved", true);
        s.arrange(&now, &was);
        assert_eq!(s.sidebar_order, ["home", "notes"]);
        assert!(s.hidden("saved"));
        s.arrange(&was, &now);
        assert_eq!(s.sidebar_order, ["notes", "home"]);
    }

    #[test]
    fn a_place_is_bookmarked_once() {
        let mut s = AppSettings::default();
        s.set_bookmark("project:lantern", true);
        s.set_bookmark("project:lantern", true);
        s.set_bookmark("profile:ui", true);
        assert_eq!(s.bookmarks, ["project:lantern", "profile:ui"]);
        s.bookmarks.push("profile:ui".into());
        s.set_bookmark("profile:ui", true);
        assert_eq!(s.bookmarks, ["project:lantern", "profile:ui"]);
        s.set_bookmark("project:lantern", false);
        assert!(!s.bookmarked("project:lantern"));
        assert!(s.bookmarked("profile:ui"));
    }
}
