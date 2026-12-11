//! Two-way app settings stored in `%APPDATA%\Inline\settings.toml`.

use std::fs;
use std::path::{Path, PathBuf};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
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
    pub hotkey: String,
    pub appearance: Appearance,
    pub ui_scale: f32,
    pub start_at_login: bool,
    pub vault: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_HOTKEY.to_string(),
            appearance: Appearance::FollowWindows,
            ui_scale: 1.0,
            start_at_login: false,
            vault: None,
        }
    }
}

impl AppSettings {
    pub fn default_path() -> PathBuf {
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

/// Parses a human-readable hotkey string such as `"Ctrl+Alt+Space"` or `"Ctrl+Shift+I"`.
pub fn parse_hotkey(spec: &str) -> Result<HotKey, String> {
    let mut mods = Modifiers::empty();
    let mut code: Option<Code> = None;

    for raw in spec.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        match raw.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "alt" => mods |= Modifiers::ALT,
            "shift" => mods |= Modifiers::SHIFT,
            "win" | "super" | "meta" => mods |= Modifiers::META,
            "space" => code = Some(Code::Space),
            "enter" | "return" => code = Some(Code::Enter),
            "tab" => code = Some(Code::Tab),
            "a" => code = Some(Code::KeyA),
            "b" => code = Some(Code::KeyB),
            "c" => code = Some(Code::KeyC),
            "d" => code = Some(Code::KeyD),
            "e" => code = Some(Code::KeyE),
            "f" => code = Some(Code::KeyF),
            "g" => code = Some(Code::KeyG),
            "h" => code = Some(Code::KeyH),
            "i" => code = Some(Code::KeyI),
            "j" => code = Some(Code::KeyJ),
            "k" => code = Some(Code::KeyK),
            "l" => code = Some(Code::KeyL),
            "m" => code = Some(Code::KeyM),
            "n" => code = Some(Code::KeyN),
            "o" => code = Some(Code::KeyO),
            "p" => code = Some(Code::KeyP),
            "q" => code = Some(Code::KeyQ),
            "r" => code = Some(Code::KeyR),
            "s" => code = Some(Code::KeyS),
            "t" => code = Some(Code::KeyT),
            "u" => code = Some(Code::KeyU),
            "v" => code = Some(Code::KeyV),
            "w" => code = Some(Code::KeyW),
            "x" => code = Some(Code::KeyX),
            "y" => code = Some(Code::KeyY),
            "z" => code = Some(Code::KeyZ),
            other => return Err(format!("Unknown key \"{other}\" in hotkey \"{spec}\".")),
        }
    }

    let Some(key) = code else {
        return Err(format!(
            "Hotkey \"{spec}\" needs a main key (like Space or I)."
        ));
    };
    if mods.is_empty() {
        return Err("Hotkey needs at least one modifier (Ctrl, Alt or Shift).".into());
    }
    Ok(HotKey::new(Some(mods), key))
}

/// Curated preset hotkeys offered in Settings › General.
pub const HOTKEY_PRESETS: [&str; 4] = [
    "Ctrl+Alt+Space",
    "Ctrl+Shift+Space",
    "Alt+Shift+Space",
    "Ctrl+Alt+I",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_hotkeys_and_rejects_bad_ones() {
        for preset in HOTKEY_PRESETS {
            assert!(parse_hotkey(preset).is_ok(), "failed on {preset}");
        }
        assert!(parse_hotkey("Space").is_err());
        assert!(parse_hotkey("Ctrl+Alt").is_err());
        assert!(parse_hotkey("Ctrl+UnknownKey").is_err());
    }

    #[test]
    fn settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let s = AppSettings {
            hotkey: "Ctrl+Shift+Space".into(),
            appearance: Appearance::Night,
            ui_scale: 1.25,
            start_at_login: true,
            vault: Some(r"C:\vault".into()),
        };
        s.save(&path).unwrap();
        let loaded = AppSettings::load(&path);
        assert_eq!(loaded.hotkey, "Ctrl+Shift+Space");
        assert_eq!(loaded.appearance, Appearance::Night);
        assert!((loaded.ui_scale - 1.25).abs() < 0.001);
        assert!(loaded.start_at_login);
        assert_eq!(loaded.vault.as_deref(), Some(r"C:\vault"));
    }
}
