//! Closing the window and quitting. Closing puts the window away behind the tray icon, with
//! everything in it as it was. Quitting first keeps what can be kept, and asks when
//! something can't be, so writing is never dropped without a word.

use gpui::{Context, Window};
use inline_core::secrets;

use super::MainWindow;
use crate::first_party::voice;
use crate::hotkey_tray::AppEvent;
use crate::platform;
use crate::views::quick_note::{Keep, QuickInit};

/// What the message's button carries instead of a change to undo.
const QUIT_ANYWAY: &str = "quit-anyway";

/// What closing the window does, and whether its place is remembered.
#[derive(Debug, Clone, Copy, Default)]
pub struct Closing {
    /// There's a tray icon (or hotkey) to open Inline with again.
    pub to_tray: bool,
    /// Not for a test run's window, which sits off the screen.
    pub keep_place: bool,
}

/// How often it's checked whether the window can be seen.
const LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(20);

impl MainWindow {
    /// Lets go of full-size pictures while nobody can see the window. It's drawn once without
    /// them, since what was drawn last still uses them, and again when it comes back.
    pub(super) fn watch_out_of_sight(window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let mut away = false;
            loop {
                cx.background_executor().timer(LOOK_EVERY).await;
                let seen = this.update_in(cx, |this, window, cx| {
                    let Some(hwnd) = this.hwnd else {
                        return true;
                    };
                    if platform::on_show(hwnd) {
                        if std::mem::take(&mut this.out_of_sight) {
                            cx.notify();
                        }
                        return true;
                    }
                    // Away twice in a row, so putting it down for a moment costs nothing.
                    if away && !this.out_of_sight {
                        this.out_of_sight = true;
                        window.defer(cx, |window, cx| {
                            window.refresh();
                            window.draw(cx).clear();
                            // Drawn again the moment it's back.
                            window.refresh();
                        });
                    }
                    false
                });
                match seen {
                    Ok(seen) => away = !seen,
                    Err(_) => break,
                }
            }
        })
        .detach();
    }

    /// The window was told to close. True lets it.
    pub(super) fn close_asked(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.closing.to_tray {
            let ready = self.ready_to_quit(window, cx);
            if ready {
                // Quick capture's hidden window would keep Inline running with no way back.
                cx.defer(|cx| cx.quit());
            }
            return ready;
        }
        self.save_note_body(cx);
        if self.edit_target.is_some() {
            self.save_edit(window, cx);
        }
        self.keep_for_next_time(cx);
        if let Some(hwnd) = self.hwnd {
            // After this update, so GPUI sees the window go.
            cx.spawn(async move |_, _| platform::hide_window(hwnd))
                .detach();
        }
        false
    }

    /// Keeps everything that can be, and says whether Inline can quit without losing
    /// anything. If not, it says what's left, with `Quit anyway`.
    pub fn ready_to_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.keep_for_next_time(cx);
        let cache = self.vault.plugin_cache_dir(voice::ID);
        let memo = voice::stop_now(&self.vault, &cache, cx);
        let memo_lost = memo.is_err();
        if let Err(e) = memo {
            self.push_toast(e, None, None, cx);
        }
        // Finished here, since a video without its end can't be played.
        if let Err(e) = crate::first_party::recorder::stop_now(cx) {
            self.push_toast(format!("The recording wasn't saved: {e}"), None, None, cx);
        }
        crate::first_party::ghost::put_away(cx);
        let mut waiting = !self.ready_to_leave(window, cx);
        if let Err(e) = self.finish_boards(cx) {
            self.push_toast(e, None, None, cx);
            waiting = true;
        }
        if !waiting && let Some(said) = self.not_kept(cx) {
            self.push_toast(said, None, None, cx);
            waiting = true;
        }
        if waiting || memo_lost {
            self.push_toast(
                "Inline is still open, so nothing is lost.".into(),
                Some("Quit anyway".into()),
                Some(QUIT_ANYWAY.into()),
                cx,
            );
        }
        !waiting && !memo_lost
    }

    /// Windows is about to go off or sign you out. Asked first (`now` is false), when something
    /// can still call it off, then told: after that there's no more time.
    pub fn session_ends(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_for_next_time(cx);
        self.save_note_body(cx);
        self.keep_changed_word(cx);
        if self.edit_target.is_some() {
            self.save_edit(window, cx);
        }
        let _ = self.finish_boards(cx);
        if !now {
            return;
        }
        self.keep_unsaved_word(cx);
        let cache = self.vault.plugin_cache_dir(voice::ID);
        let _ = voice::stop_now(&self.vault, &cache, cx);
        let _ = crate::first_party::recorder::stop_now(cx);
        crate::first_party::ghost::put_away(cx);
    }

    /// Where the window is and what's typed on Home, written to the settings file.
    pub fn keep_for_next_time(&mut self, cx: &mut Context<Self>) {
        if self.closing.keep_place
            && let Some(place) = self.hwnd.and_then(platform::place_of)
        {
            self.settings.place = Some(place);
        }
        let draft = self.catch_input.read(cx).value().trim().to_string();
        self.settings.home_draft = if secrets::find(&draft).is_none() {
            draft
        } else {
            String::new()
        };
        self.keep_tabs();
    }

    /// What the Quick note opens with.
    pub fn quick_init(&self) -> QuickInit {
        QuickInit {
            vault: self.vault.clone(),
            mode: self.theme_mode,
            ui_scale: self.settings.ui_scale,
            note: self.settings.quick_note.clone(),
            place: self.settings.quick_at,
            clipboard_allowed: self.clipboard_allowed,
        }
    }

    /// The Quick note's note or place, for next time.
    pub fn keep_quick(&mut self, keep: Keep) {
        match keep {
            Keep::Note(id) => self.settings.quick_note = id,
            Keep::Place(at) => self.settings.quick_at = Some(at),
        }
        self.keep_tabs();
    }

    /// Words typed somewhere that quitting would lose.
    fn not_kept(&self, cx: &gpui::App) -> Option<String> {
        if let Some(kind) = secrets::find(&self.catch_input.read(cx).value()) {
            return Some(format!(
                "What's typed on Home looks like {kind}, so Inline won't keep it."
            ));
        }
        if self.saved.has_unsaved_form(cx) {
            return Some("There's a form in Saved you haven't saved.".into());
        }
        if self.settings.held && !self.settings.home_draft.is_empty() {
            return Some(
                "What's typed on Home can't be kept: Inline couldn't open your settings.".into(),
            );
        }
        if self.has_unsaved_word(cx) {
            return Some("There's a new word in the Spellbook you haven't saved.".into());
        }
        if crate::player::is_saving(cx) {
            return Some("Your new video isn't finished.".into());
        }
        if self.messages.has_unsent(cx) {
            return Some("There's a message you haven't sent.".into());
        }
        if self.notes.has_unadded(cx) {
            return Some("There's something you were adding to a letter or a note.".into());
        }
        self.tier2.iter().find_map(|p| p.unsaved(cx))
    }

    /// Why the Show hotkey does nothing, if another app has it.
    pub(super) fn show_key_trouble(&self) -> Option<String> {
        self.hotkey_notes[crate::hotkey_tray::HotkeySlot::Show.index()]
            .as_ref()
            .filter(|n| n.error)
            .map(|n| format!("{} Pick another in Settings › Hotkeys.", n.text))
    }

    /// `Quit anyway` was picked in a message, rather than `Undo`.
    pub(super) fn quit_anyway_picked(&self, op: &str) -> bool {
        let picked = op == QUIT_ANYWAY;
        if picked {
            let _ = self.event_tx.try_send(AppEvent::QuitAnyway);
        }
        picked
    }
}
