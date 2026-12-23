//! What Go to anything can do for you, besides finding things: make, snip, record, and every
//! setting by name.

use gpui::{Context, Window};

use super::MainWindow;
use crate::components::Make;
use crate::hotkey_tray::{AppEvent, HotkeySlot};
use crate::settings::{Appearance, Group, SETTINGS, SettingInfo, find_settings};
use crate::tabs::Kind;
use crate::theme::ThemeMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    Make(Make),
    /// What a hotkey does, whether it has a key or not.
    Slot(HotkeySlot),
    Look(Appearance),
    Names,
    Copy,
    Updates,
    Tour,
    /// Settings, at this one.
    Setting(&'static SettingInfo),
}

/// What it says, other words people type for it, its icon, and what it does.
type Row = (&'static str, &'static str, Kind, Act);

const ACTS: &[Row] = &[
    (
        "New note",
        "write add make create",
        Kind::Notes,
        Act::Make(Make::Note),
    ),
    (
        "New board",
        "canvas add make create draw",
        Kind::Boards,
        Act::Make(Make::Board),
    ),
    (
        "New profile",
        "add make create",
        Kind::Profiles,
        Act::Make(Make::Profile),
    ),
    (
        "New project",
        "add make create",
        Kind::Projects,
        Act::Make(Make::Project),
    ),
    (
        "Snip the screen",
        "screenshot capture picture",
        Kind::Tools,
        Act::Slot(HotkeySlot::Snip),
    ),
    (
        "Record the screen",
        "recorder video start stop",
        Kind::Tools,
        Act::Slot(HotkeySlot::Record),
    ),
    (
        "Pick a colour off the screen",
        "color picker eyedropper hex loupe",
        Kind::Tools,
        Act::Slot(HotkeySlot::Colour),
    ),
    (
        "Show the Ghost, or put it away",
        "overlay teleprompter see-through picture script",
        Kind::Tools,
        Act::Slot(HotkeySlot::Ghost),
    ),
    (
        "Quick note",
        "write box jot",
        Kind::Notes,
        Act::Slot(HotkeySlot::Note),
    ),
    (
        "Quick capture",
        "save idea rule reference",
        Kind::Saved,
        Act::Slot(HotkeySlot::Capture),
    ),
    (
        "Open the Inbox",
        "accept decline waiting",
        Kind::Messages,
        Act::Slot(HotkeySlot::Inbox),
    ),
    (
        "Switch to Night",
        "dark black theme mode",
        Kind::Settings,
        Act::Look(Appearance::Night),
    ),
    (
        "Switch to Day",
        "light white theme mode",
        Kind::Settings,
        Act::Look(Appearance::Day),
    ),
    (
        "Show or hide the sidebar's names",
        "narrow wide labels",
        Kind::Settings,
        Act::Names,
    ),
    (
        "Make a copy of the vault now",
        "backup snapshot zip",
        Kind::Settings,
        Act::Copy,
    ),
    (
        "Look for a newer version",
        "update upgrade check",
        Kind::Settings,
        Act::Updates,
    ),
    (
        "Show the tour",
        "help welcome guide",
        Kind::Settings,
        Act::Tour,
    ),
];

/// How many settings one search brings.
const MOST_SETTINGS: usize = 5;

/// What matches the words typed: how well by its name (`None`, only by its other words), what
/// it says, what it is, its icon.
pub(super) fn acts_for(
    query: &str,
    now: ThemeMode,
    named: impl Fn(&str, &str) -> Option<u8>,
) -> Vec<(Option<u8>, String, &'static str, Kind, Act)> {
    let mut out = Vec::new();
    for (says, words, kind, act) in ACTS {
        // The one you're in is no action.
        let there = match act {
            Act::Look(Appearance::Night) => now == ThemeMode::Night,
            Act::Look(Appearance::Day) => now == ThemeMode::Day,
            _ => false,
        };
        let rank = named(says, query);
        let found = rank.is_some()
            || (query.len() > 2 && inline_core::has_every_word(&format!("{says} {words}"), query));
        if found && !there {
            out.push((rank, says.to_string(), "Do it", *kind, *act));
        }
    }
    if query.len() > 2 {
        let mut settings: Vec<_> = find_settings(query)
            .into_iter()
            .map(|s| (named(s.label, query), s))
            .collect();
        settings.sort_by_key(|(rank, _)| rank.unwrap_or(u8::MAX));
        out.extend(settings.into_iter().take(MOST_SETTINGS).map(|(rank, s)| {
            let place = match s.group {
                Group::Hotkeys => "Its key, in Settings",
                _ => "Setting",
            };
            (
                rank,
                s.label.to_string(),
                place,
                Kind::Settings,
                Act::Setting(s),
            )
        }));
    }
    out
}

/// A setting by its id.
pub(super) fn setting(id: &str) -> Option<&'static SettingInfo> {
    SETTINGS.iter().find(|s| s.id == id)
}

impl MainWindow {
    pub(super) fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            Act::Make(m) => self.make_new(m, None, window, cx),
            Act::Slot(HotkeySlot::Inbox) => {
                self.inbox_open = true;
                cx.notify();
            }
            Act::Slot(slot) => {
                let _ = self.event_tx.try_send(AppEvent::HotkeyPressed(slot));
            }
            Act::Look(app) => self.set_appearance(app, window, cx),
            Act::Names => self.toggle_names(window, cx),
            Act::Copy => self.make_copy_now(cx),
            Act::Updates => {
                if let Some(s) = setting("updates") {
                    self.open_setting(s, window, cx);
                }
                self.check_updates(false, cx);
            }
            Act::Tour => self.start_tour(window, cx),
            Act::Setting(s) => self.open_setting(s, window, cx),
        }
    }

    /// Settings, showing this one alone, as if you'd searched for it.
    pub(super) fn open_setting(
        &mut self,
        s: &'static SettingInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings(cx);
        if !self.settings_open {
            return;
        }
        self.settings_group = s.group;
        // A few words that only this one has, or its group when there are none.
        let alone = find_settings(s.label).len() == 1;
        self.settings_search.update(cx, |i, cx| {
            i.set_value(if alone { s.label } else { "" }, window, cx)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(query: &str) -> Vec<String> {
        let named = |a: &str, b: &str| super::super::shell::name_match(a, b);
        acts_for(query, ThemeMode::Night, named)
            .into_iter()
            .map(|(_, says, ..)| says)
            .collect()
    }

    #[test]
    fn it_finds_things_to_do_and_settings() {
        assert_eq!(found("snip")[0], "Snip the screen");
        assert!(found("screenshot").contains(&"Snip the screen".to_string()));
        assert!(found("backup").contains(&"Make a copy of the vault now".to_string()));
        assert!(found("backup").contains(&"Copies of the vault".to_string()));
        assert!(found("dark").contains(&"Night theme".to_string()));
        // Already in Night, there's nothing to switch to.
        assert!(!found("dark").contains(&"Switch to Night".to_string()));
        assert!(found("light").contains(&"Switch to Day".to_string()));
        assert!(found("motion").contains(&"Motion".to_string()));
        assert!(
            found("n")
                .iter()
                .all(|f| f.contains("N") || f.contains(" n"))
        );
        assert!(found("zebra").is_empty());
    }

    #[test]
    fn each_setting_these_open_is_there() {
        for id in ["updates", "whats_new", "weekly_copy"] {
            assert!(setting(id).is_some(), "{id}");
        }
    }
}
