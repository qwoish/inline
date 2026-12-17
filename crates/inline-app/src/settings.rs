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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Shows or hides Inline. Any key or combination (keys.rs).
    pub hotkey: String,
    /// Snips part of the screen, then opens Quick capture with it. Off until you record one.
    pub snip_hotkey: Option<String>,
    pub appearance: Appearance,
    pub ui_scale: f32,
    pub start_at_login: bool,
    pub vault: Option<String>,
    /// Tier 2 plugins turned off, by id: by you, or by Inline after one crashed.
    pub plugins_off: Vec<String>,
    /// Where knock.exe is, for the Knock tab. Unset: `knock` on PATH.
    pub knock_exe: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_HOTKEY.to_string(),
            snip_hotkey: None,
            appearance: Appearance::FollowWindows,
            ui_scale: 1.0,
            start_at_login: false,
            vault: None,
            plugins_off: Vec::new(),
            knock_exe: None,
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
        if s.hotkey.trim().is_empty() {
            s.hotkey = DEFAULT_HOTKEY.to_string();
        }
        s.snip_hotkey = s.snip_hotkey.filter(|h| !h.trim().is_empty());
        s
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
            start_at_login: true,
            vault: Some(r"C:\vault".into()),
            plugins_off: vec!["snip".into()],
            knock_exe: None,
        };
        s.save(&path).unwrap();
        let loaded = AppSettings::load(&path);
        assert_eq!(loaded.hotkey, "Ctrl+Shift+Space");
        assert_eq!(loaded.snip_hotkey.as_deref(), Some("F13"));
        assert_eq!(loaded.plugins_off, ["snip"]);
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
}
