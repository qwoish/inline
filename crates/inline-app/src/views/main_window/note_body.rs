//! A note is one page you write on: click anywhere and you're writing
//! there. Its whole text is one editor that saves itself a moment after you stop, through
//! `set_note_body_checked`, so it never writes over something it hasn't seen: what Quick
//! capture or a voice memo adds at the end while you write is put under your writing, and
//! anything else that changed meanwhile is written over with `Undo` offered.

use std::path::Path;
use std::time::Duration;

use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage, Subscription,
    Window, div, img, prelude::FluentBuilder,
};
use gpui_component::input::{Input, InputEvent, InputState, Paste};
use inline_core::{Error, ImageInput};

use super::MainWindow;
use crate::clipboard;
use crate::components::{Button, ButtonKind, icon_button, tooltip_view};
use crate::notes_model::NotePage;
use crate::platform;
use crate::theme::{self, TextStyled};

/// How long after the last key a note saves.
const SAVE_AFTER: Duration = Duration::from_millis(700);

/// The open note's editor.
pub(super) struct BodyEditor {
    pub id: String,
    pub input: Entity<InputState>,
    /// The text on disk the editor started from, or last saved.
    base: String,
    /// What's in the editor isn't on disk yet.
    dirty: bool,
    /// Counts changes, so only the last one's wait saves.
    turn: u64,
    _sub: Subscription,
}

/// The text as the note's file keeps it: no trailing blank lines, one newline at the end.
fn as_saved(text: &str) -> String {
    let t = text.trim_end();
    if t.is_empty() {
        String::new()
    } else {
        format!("{t}\n")
    }
}

/// What to do when the file changed under the editor.
#[derive(Debug, PartialEq, Eq)]
enum Meanwhile {
    /// Nothing of yours is waiting: show what's on disk.
    Take,
    /// Something was added at the end: put it under your writing.
    Append(String),
    /// It changed some other way: yours is saved over it.
    Over,
}

fn meanwhile(base: &str, disk: &str, mine: &str, dirty: bool) -> Meanwhile {
    if !dirty || as_saved(mine) == disk {
        return Meanwhile::Take;
    }
    match disk.strip_prefix(base) {
        Some(tail) => Meanwhile::Append(format!(
            "{}\n\n{}",
            mine.trim_end(),
            tail.trim_start_matches('\n')
        )),
        None => Meanwhile::Over,
    }
}

impl MainWindow {
    /// Keeps the open note's editor in step with the note: made when a note opens (the last
    /// one's writing saved first), and told when the file changes on disk.
    pub(super) fn sync_note_body(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.active_page, super::ActivePage::Note(_)) {
            crate::note_editor::apply(self.theme_mode.palette(), cx);
        }
        let Some((id, disk)) = self
            .notes
            .page
            .as_ref()
            .filter(|p| !p.letter && matches!(self.active_page, super::ActivePage::Note(_)))
            .map(|p| (p.id.clone(), p.body.clone()))
        else {
            return;
        };
        let Some(b) = self.notes.body.as_mut().filter(|b| b.id == id) else {
            self.save_note_body(cx);
            self.notes.body = Some(self.new_body_editor(id, disk, window, cx));
            return;
        };
        if disk == b.base {
            return;
        }
        let input = b.input.clone();
        let mine = input.read(cx).value().to_string();
        let what = meanwhile(&b.base, &disk, &mine, b.dirty);
        b.base = disk.clone();
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        let show = |text: String, window: &mut Window, cx: &mut Context<Self>| {
            input.update(cx, |s, cx| {
                let at = s.cursor_position();
                s.set_value(text, window, cx);
                if focused {
                    s.set_cursor_position(at, window, cx);
                }
            });
        };
        match what {
            Meanwhile::Take => {
                b.dirty = false;
                if as_saved(&mine) != disk {
                    show(disk.trim_end().to_string(), window, cx);
                }
            }
            Meanwhile::Append(merged) => {
                show(merged, window, cx);
                self.save_note_body_soon(cx);
            }
            Meanwhile::Over => {
                self.notes.wrote_over = true;
                self.save_note_body_soon(cx);
            }
        }
    }

    fn new_body_editor(
        &mut self,
        id: String,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> BodyEditor {
        crate::note_editor::register();
        let shown = text.trim_end().to_string();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .code_editor(crate::note_editor::MARKDOWN)
                .line_number(false)
                .searchable(false)
                .soft_wrap(true)
                .placeholder("Write anything")
                .default_value(shown)
        });
        let sub = cx.subscribe_in(&input, window, |this, input, ev, _, cx| {
            if let InputEvent::Change = ev
                && let Some(b) = this.notes.body.as_mut().filter(|b| &b.input == input)
            {
                b.dirty = as_saved(&input.read(cx).value()) != b.base;
                if b.dirty {
                    this.save_note_body_soon(cx);
                }
                cx.notify();
            }
        });
        BodyEditor {
            id,
            input,
            base: text,
            dirty: false,
            turn: 0,
            _sub: sub,
        }
    }

    /// Saves a moment after the last change.
    fn save_note_body_soon(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.notes.body.as_mut() else {
            return;
        };
        b.turn += 1;
        let turn = b.turn;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                if this.notes.body.as_ref().is_some_and(|b| b.turn == turn) {
                    this.save_note_body(cx);
                }
            });
        })
        .detach();
    }

    /// Writes what's in the open note's editor, if anything is waiting.
    pub(super) fn save_note_body(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.notes.body.as_mut().filter(|b| b.dirty) else {
            return;
        };
        let text = b.input.read(cx).value().to_string();
        let spec = format!("id:{}", b.id);
        match self.vault.set_note_body_checked(&spec, &b.base, &text) {
            Ok(saved) => {
                b.base = as_saved(&text);
                b.dirty = false;
                let over = std::mem::take(&mut self.notes.wrote_over);
                if saved.op.is_some() {
                    self.reload_notes(cx);
                }
                if over {
                    self.push_toast(
                        "This note had changed on disk. Yours is saved over it.".into(),
                        saved.op.as_ref().map(|_| "Undo".to_string()),
                        saved.op,
                        cx,
                    );
                }
            }
            // Changed meanwhile: read it again, and the editor works out what to do.
            Err(Error::Conflict(_)) => self.reload_notes(cx),
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        cx.notify();
    }

    /// There's writing in the open note that isn't saved yet.
    pub(super) fn note_body_waiting(&self) -> bool {
        self.notes.body.as_ref().is_some_and(|b| b.dirty)
    }

    /// `Ctrl+V` with a picture: it's kept beside the note and goes in where you're writing.
    fn paste_picture_into_note(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !platform::clipboard_has_image() {
            return false;
        }
        let Some((id, input)) = self
            .notes
            .body
            .as_ref()
            .map(|b| (b.id.clone(), b.input.clone()))
        else {
            return false;
        };
        cx.spawn_in(window, async move |this, cx| {
            let picture = cx
                .background_executor()
                .spawn(async move { clipboard::read_pasted_image() })
                .await;
            let Some(picture) = picture else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                match this
                    .vault
                    .add_note_picture(&format!("id:{id}"), ImageInput::Bytes(picture.to_vec()))
                {
                    Ok(line) => input.update(cx, |s, cx| {
                        // On a line of its own.
                        let before = s.value()[..s.cursor().min(s.value().len())].ends_with('\n')
                            || s.cursor() == 0;
                        let lead = if before { "" } else { "\n" };
                        s.insert(format!("{lead}{line}\n"), window, cx);
                    }),
                    Err(e) => this.push_toast(e.to_string(), None, None, cx),
                }
            });
        })
        .detach();
        true
    }

    /// A note's page: one sheet down to the foot of the window, its title, then the text to
    /// write in, then the pictures and memos in it.
    pub(super) fn render_note_sheet(
        &self,
        p: &NotePage,
        title: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pal = self.theme_mode.palette();
        let narrow = theme::layout_width(window) < theme::NARROW_WIDTH;
        let editor = self.notes.body.as_ref().filter(|b| b.id == p.id).map(|b| {
            div()
                .id("note-body")
                .flex_1()
                .min_h_0()
                .w_full()
                .cursor_text()
                .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                    if this.paste_picture_into_note(window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .child(
                    Input::new(&b.input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .p_0()
                        .h_full()
                        .text_color(pal.ink)
                        .text_token(theme::read_text(self.settings.note_size)),
                )
        });

        let pictures: Vec<_> = p.parts.iter().flat_map(|x| x.images.clone()).collect();
        let memos: Vec<_> = p.parts.iter().flat_map(|x| x.sounds.clone()).collect();
        let things = (!pictures.is_empty() || !memos.is_empty()).then(|| {
            let mut row = div()
                .w_full()
                .pt(theme::s16())
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme::s12());
            for (i, path) in pictures.into_iter().enumerate() {
                let open = path.to_string_lossy().into_owned();
                row = row.child(
                    div()
                        .id(SharedString::from(format!("note-pic-{i}")))
                        .h(theme::add_thumb_height())
                        .rounded(theme::r(8.0))
                        .overflow_hidden()
                        .border(theme::hairline(window))
                        .border_color(pal.line_strong)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_external(Path::new(&open), cx)
                        }))
                        .child(img(path).h_full().object_fit(ObjectFit::Contain)),
                );
            }
            for (i, (label, path)) in memos.into_iter().enumerate() {
                let playing = self.notes.playing.as_ref() == Some(&path);
                let play = path.to_string_lossy().into_owned();
                row = row.child(
                    Button::new(
                        SharedString::from(format!("note-memo-{i}")),
                        if playing {
                            format!("Stop {label}")
                        } else {
                            label
                        },
                        pal,
                    )
                    .kind(ButtonKind::Quiet)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_memo(&play, cx))),
                );
            }
            row
        });

        // A memo goes at the end of the note. The microphone sits beside the title, as the
        // writing bar has no room for it.
        let record = self.voice_on().then(|| {
            let id = p.id.clone();
            let here = crate::first_party::voice::recording(cx).is_some_and(|r| r.note == id);
            let (face, tip) = if here {
                (crate::assets::STOP, "Stop recording")
            } else {
                (crate::assets::MIC, "Record a voice memo into this note")
            };
            icon_button("note-record", face, pal, window, cx)
                .tooltip(move |_, cx| tooltip_view(tip, None, pal, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.keyboard_focus = false;
                    this.toggle_recording(&id, cx);
                }))
        });
        let sheet = div()
            .w_full()
            .max_w(theme::r(theme::PAPER_MAX_PX))
            .h_full()
            .flex()
            .flex_col()
            .pl(theme::paper_pad_x(narrow))
            .pr(theme::paper_pad_x(narrow))
            .pt(theme::paper_pad_y(narrow))
            .pb(theme::s24())
            .rounded_t(theme::r_paper())
            .rounded_tr(theme::r_paper_turned())
            .bg(pal.paper)
            .border_t(theme::hairline(window))
            .border_l(theme::hairline(window))
            .border_r(theme::hairline(window))
            .border_color(pal.line)
            .shadow(pal.shadow_paper(window))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(theme::s12())
                    .child(div().flex_1().min_w_0().child(title))
                    .children(record),
            )
            .children(editor)
            .children(things)
            .when(!p.linked.is_empty(), |el| {
                el.child(div().pt(theme::s16()).child(self.linked_list(
                    "note-linked",
                    &p.linked,
                    cx,
                )))
            });
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .pt(theme::s12())
            .pl(theme::page_pad_x(narrow))
            .pr(theme::page_pad_x(narrow))
            .flex()
            .justify_center()
            .child(sheet)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_added_at_the_end_goes_under_your_writing() {
        let base = "Lamp.\n";
        let disk = "Lamp.\n\n## 2026-12-21 10:00 UTC\nFrom Quick capture.\n";
        assert_eq!(
            meanwhile(base, disk, "Lamp, warm.", true),
            Meanwhile::Append(
                "Lamp, warm.\n\n## 2026-12-21 10:00 UTC\nFrom Quick capture.\n".into()
            )
        );
    }

    #[test]
    fn with_nothing_waiting_the_disk_wins_and_otherwise_yours_does() {
        assert_eq!(meanwhile("A\n", "B\n", "A", false), Meanwhile::Take);
        assert_eq!(meanwhile("A\n", "B\n", "B", true), Meanwhile::Take);
        assert_eq!(meanwhile("A\n", "B\n", "A, more", true), Meanwhile::Over);
    }

    #[test]
    fn saved_text_ends_with_one_newline() {
        assert_eq!(as_saved("a\n\n\n"), "a\n");
        assert_eq!(as_saved("  \n"), "");
    }
}
