//! Two-way app settings stored in `%APPDATA%\Inline\settings.toml`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::theme::ThemeMode;

pub const DEFAULT_HOTKEY: &str = "Ctrl+Alt+Space";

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

/// The sizing `ui_scale` is measured against: 2 is the smaller look.
pub const LOOK_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Shows or hides Inline. Any key or combination (keys.rs).
    pub hotkey: String,
    /// Snips part of the screen, then opens Quick capture with it. Off until you record one.
    pub snip_hotkey: Option<String>,
    pub appearance: Appearance,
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
    /// Tools kept at the front of the shelf, by address (tabs.rs).
    pub tools_pinned: Vec<String>,
    /// The sidebar shows its places' names; hidden, it's pictures and icons alone.
    pub sidebar_names: bool,
    /// The sidebar's groups folded away: `projects`, `profiles`, `library`.
    pub sidebar_folded: Vec<String>,
    /// Bookmarked profiles and projects, by identity (`profile:ui`, `project:lantern`): they
    /// stay in the sidebar when their group is folded.
    pub bookmarks: Vec<String>,
    /// How wide the sidebar is with its names, in px at 100%, as you dragged it.
    pub list_px: f32,
    /// How big a note reads, in px.
    pub note_size: f32,
    /// Profiles whose References show as a board rather than a grid (`profile:<name>`).
    pub boards_for: Vec<String>,
    /// For each board, when the newest thing an agent added was there while you looked, so
    /// a dot shows only for what came after.
    pub boards_seen: std::collections::BTreeMap<String, String>,
    /// The tab in front, and every open tab, so they come back when Inline opens again.
    pub tab: usize,
    pub tabs: Vec<crate::tabs::KeptTab>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_HOTKEY.to_string(),
            snip_hotkey: None,
            appearance: Appearance::FollowWindows,
            ui_scale: 1.0,
            look: 0,
            start_at_login: false,
            vault: None,
            plugins_off: Vec::new(),
            knock_exe: None,
            tools_pinned: Vec::new(),
            sidebar_names: true,
            sidebar_folded: Vec::new(),
            bookmarks: Vec::new(),
            list_px: crate::theme::LIST_PX,
            note_size: crate::theme::READ_PX,
            boards_for: Vec::new(),
            boards_seen: Default::default(),
            tab: 0,
            tabs: Vec::new(),
        }
    }
}

impl AppSettings {
    pub fn default_path() -> PathBuf {
        if let Some(p) = std::env::var_os("INLINE_SETTINGS").filter(|v| !v.is_empty()) {
            return PathBuf::from(p);
        }
        let base = std::env::var_os("APPDATA")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("Inline").join("settings.toml")
    }

    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut s: Self = toml::from_str(&text).unwrap_or_default();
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
        s.snip_hotkey = s.snip_hotkey.filter(|h| !h.trim().is_empty());
        s
    }

    /// Writes the open tabs, whether the list shows and a note's size, and nothing else, so a page opened
    /// from a launch flag can't keep that flag's theme or size. A settings file that can't be
    /// read is left for you to fix.
    pub fn save_shell(&self, path: &Path) -> Result<(), String> {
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
        kept.sidebar_folded = self.sidebar_folded.clone();
        kept.bookmarks = self.bookmarks.clone();
        kept.list_px = self.list_px;
        kept.note_size = self.note_size;
        kept.boards_for = self.boards_for.clone();
        kept.boards_seen = self.boards_seen.clone();
        kept.save(path)
    }

    pub fn bookmarked(&self, key: &str) -> bool {
        self.bookmarks.iter().any(|b| b == key)
    }

    /// Bookmarks a place or takes its bookmark off. Each place is kept once, however often
    /// it's asked, and a file edited by hand with a place twice is tidied here.
    pub fn set_bookmark(&mut self, key: &str, on: bool) {
        self.bookmarks.retain(|b| b != key);
        if on {
            self.bookmarks.push(key.to_string());
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let s = AppSettings {
            hotkey: "Ctrl+Shift+Space".into(),
            snip_hotkey: Some("F13".into()),
            appearance: Appearance::Night,
            ui_scale: 1.25,
            look: LOOK_VERSION,
            start_at_login: true,
            vault: Some(r"C:\vault".into()),
            plugins_off: vec!["snip".into()],
            knock_exe: None,
            tools_pinned: vec!["tool:units".into()],
            sidebar_names: false,
            sidebar_folded: vec!["library".into()],
            bookmarks: vec!["profile:ui".into()],
            list_px: 300.0,
            note_size: 19.0,
            boards_for: vec!["profile:ui".into()],
            boards_seen: [("ideas".to_string(), "2026-12-19T10:00:00Z".to_string())].into(),
            tab: 1,
            tabs: crate::tabs::Tabs::default().keep(),
        };
        s.save(&path).unwrap();
        let loaded = AppSettings::load(&path);
        assert_eq!(loaded.hotkey, "Ctrl+Shift+Space");
        assert_eq!(loaded.snip_hotkey.as_deref(), Some("F13"));
        assert_eq!(loaded.plugins_off, ["snip"]);
        assert_eq!((loaded.tab, loaded.tabs.len()), (1, 1));
        assert!(!loaded.sidebar_names);
        assert_eq!(loaded.sidebar_folded, ["library"]);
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
            list_px: 9999.0,
            tabs: crate::tabs::Tabs::default().keep(),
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
