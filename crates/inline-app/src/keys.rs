//! Hotkeys as people write them (`Ctrl+Alt+Space`, `F13`, `Pause`): the keys Inline can
//! register, read from Windows virtual-key codes while recording and from settings.toml.
//!
//! Single keys are allowed. Bare Ctrl, Alt, Shift or Win and mouse buttons are not: Windows'
//! hotkey call can't take them.

use global_hotkey::hotkey::{Code, HotKey, Modifiers};

/// One key Inline can use: its name in settings, its Windows virtual-key code, its code for
/// `global-hotkey`, and whether it's a key you type with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyInfo {
    pub name: &'static str,
    pub vk: u16,
    pub code: Code,
    pub typing: bool,
}

const fn key(name: &'static str, vk: u16, code: Code, typing: bool) -> KeyInfo {
    KeyInfo {
        name,
        vk,
        code,
        typing,
    }
}

/// Every key the recorder accepts. Punctuation is named by the US layout, like Windows does.
pub const KEYS: &[KeyInfo] = &[
    key("A", 0x41, Code::KeyA, true),
    key("B", 0x42, Code::KeyB, true),
    key("C", 0x43, Code::KeyC, true),
    key("D", 0x44, Code::KeyD, true),
    key("E", 0x45, Code::KeyE, true),
    key("F", 0x46, Code::KeyF, true),
    key("G", 0x47, Code::KeyG, true),
    key("H", 0x48, Code::KeyH, true),
    key("I", 0x49, Code::KeyI, true),
    key("J", 0x4A, Code::KeyJ, true),
    key("K", 0x4B, Code::KeyK, true),
    key("L", 0x4C, Code::KeyL, true),
    key("M", 0x4D, Code::KeyM, true),
    key("N", 0x4E, Code::KeyN, true),
    key("O", 0x4F, Code::KeyO, true),
    key("P", 0x50, Code::KeyP, true),
    key("Q", 0x51, Code::KeyQ, true),
    key("R", 0x52, Code::KeyR, true),
    key("S", 0x53, Code::KeyS, true),
    key("T", 0x54, Code::KeyT, true),
    key("U", 0x55, Code::KeyU, true),
    key("V", 0x56, Code::KeyV, true),
    key("W", 0x57, Code::KeyW, true),
    key("X", 0x58, Code::KeyX, true),
    key("Y", 0x59, Code::KeyY, true),
    key("Z", 0x5A, Code::KeyZ, true),
    key("0", 0x30, Code::Digit0, true),
    key("1", 0x31, Code::Digit1, true),
    key("2", 0x32, Code::Digit2, true),
    key("3", 0x33, Code::Digit3, true),
    key("4", 0x34, Code::Digit4, true),
    key("5", 0x35, Code::Digit5, true),
    key("6", 0x36, Code::Digit6, true),
    key("7", 0x37, Code::Digit7, true),
    key("8", 0x38, Code::Digit8, true),
    key("9", 0x39, Code::Digit9, true),
    key("Space", 0x20, Code::Space, true),
    key("Enter", 0x0D, Code::Enter, true),
    key("Tab", 0x09, Code::Tab, true),
    key("Esc", 0x1B, Code::Escape, true),
    key("Backspace", 0x08, Code::Backspace, true),
    key(";", 0xBA, Code::Semicolon, true),
    key("=", 0xBB, Code::Equal, true),
    key(",", 0xBC, Code::Comma, true),
    key("-", 0xBD, Code::Minus, true),
    key(".", 0xBE, Code::Period, true),
    key("/", 0xBF, Code::Slash, true),
    key("`", 0xC0, Code::Backquote, true),
    key("[", 0xDB, Code::BracketLeft, true),
    key("\\", 0xDC, Code::Backslash, true),
    key("]", 0xDD, Code::BracketRight, true),
    key("'", 0xDE, Code::Quote, true),
    key("IntlBackslash", 0xE2, Code::IntlBackslash, true),
    key("Num 0", 0x60, Code::Numpad0, true),
    key("Num 1", 0x61, Code::Numpad1, true),
    key("Num 2", 0x62, Code::Numpad2, true),
    key("Num 3", 0x63, Code::Numpad3, true),
    key("Num 4", 0x64, Code::Numpad4, true),
    key("Num 5", 0x65, Code::Numpad5, true),
    key("Num 6", 0x66, Code::Numpad6, true),
    key("Num 7", 0x67, Code::Numpad7, true),
    key("Num 8", 0x68, Code::Numpad8, true),
    key("Num 9", 0x69, Code::Numpad9, true),
    key("Num *", 0x6A, Code::NumpadMultiply, true),
    key("Num Plus", 0x6B, Code::NumpadAdd, true),
    key("Num -", 0x6D, Code::NumpadSubtract, true),
    key("Num .", 0x6E, Code::NumpadDecimal, true),
    key("Num /", 0x6F, Code::NumpadDivide, true),
    key("F1", 0x70, Code::F1, false),
    key("F2", 0x71, Code::F2, false),
    key("F3", 0x72, Code::F3, false),
    key("F4", 0x73, Code::F4, false),
    key("F5", 0x74, Code::F5, false),
    key("F6", 0x75, Code::F6, false),
    key("F7", 0x76, Code::F7, false),
    key("F8", 0x77, Code::F8, false),
    key("F9", 0x78, Code::F9, false),
    key("F10", 0x79, Code::F10, false),
    key("F11", 0x7A, Code::F11, false),
    key("F12", 0x7B, Code::F12, false),
    key("F13", 0x7C, Code::F13, false),
    key("F14", 0x7D, Code::F14, false),
    key("F15", 0x7E, Code::F15, false),
    key("F16", 0x7F, Code::F16, false),
    key("F17", 0x80, Code::F17, false),
    key("F18", 0x81, Code::F18, false),
    key("F19", 0x82, Code::F19, false),
    key("F20", 0x83, Code::F20, false),
    key("F21", 0x84, Code::F21, false),
    key("F22", 0x85, Code::F22, false),
    key("F23", 0x86, Code::F23, false),
    key("F24", 0x87, Code::F24, false),
    key("Insert", 0x2D, Code::Insert, false),
    key("Delete", 0x2E, Code::Delete, false),
    key("Home", 0x24, Code::Home, false),
    key("End", 0x23, Code::End, false),
    key("PageUp", 0x21, Code::PageUp, false),
    key("PageDown", 0x22, Code::PageDown, false),
    key("Left", 0x25, Code::ArrowLeft, false),
    key("Up", 0x26, Code::ArrowUp, false),
    key("Right", 0x27, Code::ArrowRight, false),
    key("Down", 0x28, Code::ArrowDown, false),
    key("Pause", 0x13, Code::Pause, false),
    key("PrintScreen", 0x2C, Code::PrintScreen, false),
    key("ScrollLock", 0x91, Code::ScrollLock, false),
    key("NumLock", 0x90, Code::NumLock, false),
    key("CapsLock", 0x14, Code::CapsLock, false),
    key("Menu", 0x5D, Code::ContextMenu, false),
    key("Help", 0x2F, Code::Help, false),
    key("BrowserBack", 0xA6, Code::BrowserBack, false),
    key("BrowserForward", 0xA7, Code::BrowserForward, false),
    key("BrowserRefresh", 0xA8, Code::BrowserRefresh, false),
    key("BrowserStop", 0xA9, Code::BrowserStop, false),
    key("BrowserSearch", 0xAA, Code::BrowserSearch, false),
    key("BrowserFavorites", 0xAB, Code::BrowserFavorites, false),
    key("BrowserHome", 0xAC, Code::BrowserHome, false),
    key("VolumeMute", 0xAD, Code::AudioVolumeMute, false),
    key("VolumeDown", 0xAE, Code::AudioVolumeDown, false),
    key("VolumeUp", 0xAF, Code::AudioVolumeUp, false),
    key("NextTrack", 0xB0, Code::MediaTrackNext, false),
    key("PreviousTrack", 0xB1, Code::MediaTrackPrevious, false),
    key("MediaStop", 0xB2, Code::MediaStop, false),
    key("PlayPause", 0xB3, Code::MediaPlayPause, false),
    key("LaunchMail", 0xB4, Code::LaunchMail, false),
    key("LaunchMedia", 0xB5, Code::MediaSelect, false),
    key("LaunchApp1", 0xB6, Code::LaunchApp1, false),
    key("LaunchApp2", 0xB7, Code::LaunchApp2, false),
];

/// Windows sends Ctrl+Pause as `VK_CANCEL` (Break). It's still the Pause key.
const VK_CANCEL: u16 = 0x03;

/// Older names still found in settings files.
fn alias(name: &str) -> &str {
    match name {
        "escape" => "esc",
        "return" => "enter",
        "plus" => "=",
        "minus" => "-",
        "printscreen" | "prtsc" | "print" => "printscreen",
        "pgup" => "pageup",
        "pgdn" => "pagedown",
        "ins" => "insert",
        "del" => "delete",
        other => other,
    }
}

/// The modifier keys, as Windows reports them while a key goes down.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

impl Mods {
    fn any_command(self) -> bool {
        self.ctrl || self.alt || self.win
    }
}

/// A hotkey Inline can register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub mods: Mods,
    pub key: KeyInfo,
}

impl Hotkey {
    /// The key Windows reports for a key press, if it's one Inline can use.
    pub fn from_vk(vk: u16, mods: Mods) -> Option<Self> {
        let vk = if vk == VK_CANCEL { 0x13 } else { vk };
        KEYS.iter()
            .find(|k| k.vk == vk)
            .map(|&key| Self { mods, key })
    }

    /// The name settings.toml stores and Settings shows: `Ctrl+Alt+Space`.
    pub fn spec(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if self.mods.ctrl {
            parts.push("Ctrl");
        }
        if self.mods.alt {
            parts.push("Alt");
        }
        if self.mods.shift {
            parts.push("Shift");
        }
        if self.mods.win {
            parts.push("Win");
        }
        parts.push(self.key.name);
        parts.join("+")
    }

    /// A key you type with, pressed without Ctrl, Alt or Win: it would stop typing anywhere.
    pub fn is_typing_key(&self) -> bool {
        self.key.typing && !self.mods.any_command()
    }

    /// Windows keeps F12 for debuggers at all times (RegisterHotKey's documentation), so it
    /// can't be a hotkey on its own.
    pub fn is_reserved(&self) -> bool {
        self.key.code == Code::F12 && !self.mods.any_command()
    }

    pub fn to_global(self) -> HotKey {
        let mut m = Modifiers::empty();
        if self.mods.ctrl {
            m |= Modifiers::CONTROL;
        }
        if self.mods.alt {
            m |= Modifiers::ALT;
        }
        if self.mods.shift {
            m |= Modifiers::SHIFT;
        }
        if self.mods.win {
            m |= Modifiers::META;
        }
        HotKey::new((!m.is_empty()).then_some(m), self.key.code)
    }
}

/// Reads a hotkey from settings: `Ctrl+Alt+Space`, `Shift+F13`, `Pause`, `Num Plus`.
pub fn parse(spec: &str) -> Result<Hotkey, String> {
    let mut mods = Mods::default();
    let mut found: Option<KeyInfo> = None;
    for raw in spec.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let lower = raw.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => mods.ctrl = true,
            "alt" => mods.alt = true,
            "shift" => mods.shift = true,
            "win" | "super" | "meta" => mods.win = true,
            other => {
                if found.is_some() {
                    return Err(format!("\"{spec}\" has more than one main key."));
                }
                let name = alias(other);
                found = Some(
                    *KEYS
                        .iter()
                        .find(|k| k.name.eq_ignore_ascii_case(name))
                        .ok_or_else(|| format!("Inline doesn't know the key \"{raw}\"."))?,
                );
            }
        }
    }
    let key = found.ok_or_else(|| format!("\"{spec}\" needs a key besides Ctrl, Alt or Shift."))?;
    Ok(Hotkey { mods, key })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_combinations_and_single_keys() {
        for spec in [
            "Ctrl+Alt+Space",
            "Ctrl+Shift+Space",
            "Alt+Shift+Space",
            "Ctrl+Alt+I",
            "F13",
            "F24",
            "Pause",
            "Insert",
            "Shift+F1",
            "Num Plus",
        ] {
            let hk = parse(spec).unwrap();
            assert_eq!(hk.spec(), spec, "round trip of {spec}");
        }
        assert_eq!(parse("ctrl+alt+i").unwrap().spec(), "Ctrl+Alt+I");
        assert_eq!(parse("Control+Escape").unwrap().spec(), "Ctrl+Esc");
        assert!(parse("Ctrl+Alt").is_err());
        assert!(parse("Ctrl+UnknownKey").is_err());
        assert!(parse("A+B").is_err());
    }

    #[test]
    fn maps_virtual_keys_both_ways() {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        assert_eq!(
            Hotkey::from_vk(0x7C, Mods::default()).unwrap().spec(),
            "F13"
        );
        assert_eq!(
            Hotkey::from_vk(0x13, Mods::default()).unwrap().spec(),
            "Pause"
        );
        // Ctrl+Pause arrives as VK_CANCEL.
        assert_eq!(Hotkey::from_vk(0x03, ctrl).unwrap().spec(), "Ctrl+Pause");
        assert!(
            Hotkey::from_vk(0x11, ctrl).is_none(),
            "bare Ctrl is not a key"
        );
        for k in KEYS {
            assert_eq!(parse(k.name).unwrap().key, *k, "{} reads back", k.name);
            assert_eq!(
                KEYS.iter().filter(|o| o.vk == k.vk).count(),
                1,
                "one entry for vk {:#x}",
                k.vk
            );
        }
    }

    #[test]
    fn warns_on_typing_keys_and_refuses_f12() {
        assert!(parse("E").unwrap().is_typing_key());
        assert!(parse("Space").unwrap().is_typing_key());
        assert!(parse("Shift+5").unwrap().is_typing_key());
        assert!(!parse("Ctrl+Alt+E").unwrap().is_typing_key());
        assert!(!parse("F13").unwrap().is_typing_key());
        assert!(parse("F12").unwrap().is_reserved());
        assert!(parse("Shift+F12").unwrap().is_reserved());
        assert!(!parse("Ctrl+F12").unwrap().is_reserved());
        assert!(!parse("F11").unwrap().is_reserved());
    }
}
