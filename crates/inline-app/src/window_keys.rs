//! The keys that work in Inline's window: one list, read by the window when a key is pressed
//! and shown in Settings › Hotkeys, so the page can't say something that isn't so.

use gpui::Keystroke;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKey {
    Go,
    GoProfile,
    Find,
    NewTab,
    CloseTab,
    ReopenTab,
    NextTab,
    TabBefore,
    Back,
    Forward,
    Undo,
    Redo,
    Capture,
    Names,
    AgentView,
    CopyForAgents,
    OpenFile,
    DayNight,
    Settings,
    Bigger,
    Smaller,
    NormalSize,
}

/// What a key does, what to press as people write it, and the same as GPUI writes it. A key
/// that can be pressed two ways has both; the first is shown first.
pub struct KeyLine {
    pub does: WindowKey,
    pub words: &'static str,
    pub shown: &'static str,
    pub pressed: &'static [&'static str],
}

const fn line(
    does: WindowKey,
    words: &'static str,
    shown: &'static str,
    pressed: &'static [&'static str],
) -> KeyLine {
    KeyLine {
        does,
        words,
        shown,
        pressed,
    }
}

pub const WINDOW: [KeyLine; 22] = [
    line(WindowKey::Go, "Go to anything", "Ctrl+K", &["ctrl-k"]),
    line(
        WindowKey::GoProfile,
        "Go to a profile or project",
        "Ctrl+P",
        &["ctrl-p"],
    ),
    line(
        WindowKey::Find,
        "Find on this page: a note, a board, Saved, the Clipboard",
        "Ctrl+F",
        &["ctrl-f"],
    ),
    line(WindowKey::Undo, "Undo, anywhere", "Ctrl+Z", &["ctrl-z"]),
    line(
        WindowKey::Redo,
        "Do it again",
        "Ctrl+Shift+Z or Ctrl+Y",
        &["ctrl-shift-z", "ctrl-y"],
    ),
    line(WindowKey::NewTab, "New tab", "Ctrl+T", &["ctrl-t"]),
    line(WindowKey::CloseTab, "Close the tab", "Ctrl+W", &["ctrl-w"]),
    line(
        WindowKey::ReopenTab,
        "Open the tab you closed again",
        "Ctrl+Shift+T",
        &["ctrl-shift-t"],
    ),
    line(WindowKey::NextTab, "Next tab", "Ctrl+Tab", &["ctrl-tab"]),
    line(
        WindowKey::TabBefore,
        "Tab before",
        "Ctrl+Shift+Tab",
        &["ctrl-shift-tab"],
    ),
    line(WindowKey::Back, "Back", "Alt+Left", &["alt-left"]),
    line(WindowKey::Forward, "Forward", "Alt+Right", &["alt-right"]),
    line(
        WindowKey::Capture,
        "Write something down",
        "Ctrl+N",
        &["ctrl-n"],
    ),
    line(
        WindowKey::Names,
        "Show or hide the sidebar's names",
        "Ctrl+\\",
        &["ctrl-\\"],
    ),
    line(
        WindowKey::AgentView,
        "What agents read of this profile or project",
        "Ctrl+B",
        &["ctrl-b"],
    ),
    line(
        WindowKey::CopyForAgents,
        "Copy Main and this page for an agent",
        "Ctrl+Shift+C",
        &["ctrl-shift-c"],
    ),
    line(
        WindowKey::OpenFile,
        "Open this page's file",
        "Ctrl+Shift+E",
        &["ctrl-shift-e"],
    ),
    line(
        WindowKey::DayNight,
        "Day or Night",
        "Ctrl+Shift+D",
        &["ctrl-shift-d"],
    ),
    line(WindowKey::Settings, "Settings", "Ctrl+,", &["ctrl-,"]),
    line(
        WindowKey::Bigger,
        "Everything bigger",
        "Ctrl+=",
        &["ctrl-=", "ctrl-+"],
    ),
    line(
        WindowKey::Smaller,
        "Everything smaller",
        "Ctrl+-",
        &["ctrl--"],
    ),
    line(WindowKey::NormalSize, "Normal size", "Ctrl+0", &["ctrl-0"]),
];

/// What this key does in the window, if anything.
pub fn pressed(ks: &Keystroke) -> Option<WindowKey> {
    let m = ks.modifiers;
    if !(m.control || m.alt) || m.platform || (m.control && m.alt) {
        return None;
    }
    let key = ks.key.to_ascii_lowercase();
    let mut said = String::new();
    for (on, word) in [(m.control, "ctrl-"), (m.alt, "alt-"), (m.shift, "shift-")] {
        if on {
            said.push_str(word);
        }
    }
    said.push_str(&key);
    // A plus is typed with Shift on most keyboards.
    if said == "ctrl-shift-+" || said == "ctrl-shift-=" {
        said = "ctrl-+".into();
    }
    WINDOW
        .iter()
        .find(|l| l.pressed.contains(&said.as_str()))
        .map(|l| l.does)
}

/// Keys that only mean something on one kind of page: the page, then what and which.
pub type PageKeys = (&'static str, Vec<(&'static str, &'static str)>);

pub fn on_pages() -> Vec<PageKeys> {
    let mut board = crate::components::board::tool_keys();
    board.extend([
        ("See the whole board", "0"),
        ("Normal size", "1"),
        ("See what's picked", "2"),
        ("Move the board", "Space and drag"),
        ("Pick everything", "Ctrl+A"),
        ("Move what's picked", "Arrow keys"),
        ("Copy what's picked", "Ctrl+C"),
        ("Make a second one", "Ctrl+D"),
        ("Bring to the front", "]"),
        ("Send to the back", "["),
        ("Lock or unlock", "Ctrl+L"),
        ("Bigger or smaller words", "Ctrl+Shift+> and <"),
        ("Remove what's picked", "Delete"),
    ]);
    vec![
        ("On a board", board),
        ("In a note", vec![("Bold", "Ctrl+B"), ("Italic", "Ctrl+I")]),
        ("In a recording", crate::player::KEYS.to_vec()),
        (
            "On a big picture",
            vec![
                ("The one before or after", "Left, Right"),
                ("Closer or further", "+ and -"),
                ("The whole picture", "0"),
                ("Copy it", "Ctrl+C"),
                ("Delete it", "Delete"),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_that_is_listed_does_what_the_list_says() {
        for l in &WINDOW {
            for p in l.pressed {
                let ks = Keystroke::parse(p).unwrap();
                assert_eq!(pressed(&ks), Some(l.does), "{p}");
            }
            // What's shown is what's pressed.
            let shown: Vec<String> = l
                .shown
                .split(" or ")
                .map(|s| s.replace('+', "-").to_lowercase())
                .collect();
            for s in &shown {
                assert!(
                    l.pressed.contains(&s.as_str()),
                    "{s} isn't in {:?}",
                    l.pressed
                );
            }
        }
        assert_eq!(pressed(&Keystroke::parse("k").unwrap()), None);
        assert_eq!(pressed(&Keystroke::parse("ctrl-alt-k").unwrap()), None);
        assert_eq!(pressed(&Keystroke::parse("ctrl-shift-k").unwrap()), None);
    }

    #[test]
    fn no_key_is_listed_twice() {
        let mut all: Vec<&str> = WINDOW.iter().flat_map(|l| l.pressed).copied().collect();
        let n = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), n);
        for (page, keys) in on_pages() {
            let mut shown: Vec<&str> = keys.iter().map(|k| k.1).collect();
            let n = shown.len();
            shown.sort_unstable();
            shown.dedup();
            assert_eq!(shown.len(), n, "{page}");
        }
    }
}
