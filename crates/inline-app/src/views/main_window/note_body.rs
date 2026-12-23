//! A note is one page you write on: click anywhere and you're writing
//! there. Its whole text is one editor that saves itself a moment after you stop, and when
//! you leave, quit or close the window, through `write_note_body`, which works out what
//! changed meanwhile: what Quick capture or a voice memo adds at the end while you write is
//! put under your writing, and anything else is written over with `Undo` offered.

use std::path::Path;
use std::time::Duration;

use gpui::{
    AnyElement, AppContext, Context, Entity, EntityInputHandler, Focusable, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Subscription, Window, div, prelude::FluentBuilder,
};
use gpui_component::input::{Input, InputEvent, InputState, Paste};
use inline_core::{BodyHow, Error, ImageInput, NewNote, note_text_as_saved};

use super::MainWindow;
use crate::clipboard;
use crate::components::{Button, ButtonKind, icon_button, tooltip_view};
use crate::notes_model::NotePage;
use crate::platform;
use crate::theme::{self, TextStyled};

/// How long after the last key a note saves.
const SAVE_AFTER: Duration = Duration::from_millis(700);

/// How many notes you were in before keep their editor, for their undo.
const KEPT: usize = 8;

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
    /// Added at the end of the note while you wrote, saved under your writing, and still to
    /// show under it in the editor.
    under: Option<String>,
    /// The text at the last change, to see what Backspace took.
    was: String,
    _sub: Subscription,
}

/// The editor's text and the note's file text say the same thing.
fn same_text(editor: &str, file: &str) -> bool {
    note_text_as_saved(editor) == note_text_as_saved(file)
}

/// UTF-16 length, as the editor counts ranges.
fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Replaces the editor's text from byte `from` to the end as an edit of its own: no jump to
/// the top, and Undo still lines up. The cursor stays where it was if you're writing.
fn replace_from(
    input: &Entity<InputState>,
    from: usize,
    text: &str,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let focused = input.read(cx).focus_handle(cx).is_focused(window);
    input.update(cx, |s, cx| {
        let value = s.value().to_string();
        let from = from.min(value.len());
        let at = s.cursor_position();
        s.replace_text_in_range(Some(len16(&value[..from])..len16(&value)), text, window, cx);
        if focused {
            s.set_cursor_position(at, window, cx);
        }
    });
}

impl MainWindow {
    /// Keeps the open note's editor in step with the note: made when a note opens (the last
    /// one's writing saved first), and told when the file changes on disk.
    pub(super) fn sync_note_body(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.active_page, super::ActivePage::Note(_)) {
            crate::note_editor::apply(self.theme_mode.palette(), cx);
        }
        // What was added under your writing goes into the editor.
        if let Some(b) = self.notes.body.as_mut()
            && let Some(tail) = b.under.take()
        {
            let input = b.input.clone();
            let value = input.read(cx).value().to_string();
            let mine = value.trim_end().len();
            let lead = if mine == 0 { "" } else { "\n\n" };
            replace_from(&input, mine, &format!("{lead}{tail}"), window, cx);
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
        if self.notes.body.as_ref().is_none_or(|b| b.id != id) {
            // The last note's writing is saved first. The save works out anything written
            // there meanwhile, so it only fails for something you have to put right, and
            // `open_note` keeps you on that note until then.
            self.save_note_body(cx);
            if self.note_body_waiting() {
                return;
            }
            // One you wrote in before comes back with its own undo and where you were in it.
            let there = self.notes.kept.iter().position(|b| b.id == id);
            let next = match there {
                Some(i) => {
                    let b = self.notes.kept.remove(i);
                    self.show_marks(&b.input, cx);
                    b
                }
                None => self.new_body_editor(id, disk.clone(), window, cx),
            };
            if let Some(left) = self.notes.body.replace(next) {
                self.notes.kept.push(left);
                if self.notes.kept.len() > KEPT {
                    self.notes.kept.remove(0);
                }
            }
            if there.is_none() {
                return;
            }
            // What was changed on disk meanwhile goes in below, as an edit of its own.
            cx.notify();
        }
        let Some(b) = self.notes.body.as_mut() else {
            return;
        };
        if disk == b.base {
            return;
        }
        if b.dirty {
            // Yours is waiting: saving now puts both together.
            self.save_note_body(cx);
            return;
        }
        b.base = disk.clone();
        let input = b.input.clone();
        if !same_text(&input.read(cx).value(), &disk) {
            replace_from(&input, 0, disk.trim_end(), window, cx);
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
                .default_value(shown.clone())
        });
        self.show_marks(&input, cx);
        let sub = cx.subscribe_in(&input, window, |this, input, ev, window, cx| {
            if let InputEvent::Change = ev
                && let Some(b) = this.notes.body.as_mut().filter(|b| &b.input == input)
            {
                let now = input.read(cx).value().to_string();
                let was = std::mem::replace(&mut b.was, now.clone());
                if !this.settings.note_marks
                    && let Some(rest) = crate::note_editor::left_of_a_mark(&was, &now)
                {
                    b.was.replace_range(rest.clone(), "");
                    input.update(cx, |s, cx| {
                        let range = len16(&now[..rest.start])..len16(&now[..rest.end]);
                        s.replace_text_in_range(Some(range), "", window, cx);
                    });
                }
                b.dirty = !same_text(&input.read(cx).value(), &b.base);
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
            under: None,
            was: shown,
            _sub: sub,
        }
    }

    /// Hides Markdown's marks in a note's editor, or shows them, as the setting says.
    fn show_marks(&self, input: &Entity<InputState>, cx: &mut gpui::App) {
        let hide = !self.settings.note_marks;
        input.update(cx, |s, cx| {
            s.set_swaps(
                hide.then(|| std::rc::Rc::new(crate::note_editor::marks) as _),
                cx,
            );
        });
    }

    /// Shows or hides the marks in notes from now on.
    pub(super) fn set_note_marks(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.note_marks = on;
        if let Some(input) = self.notes.body.as_ref().map(|b| b.input.clone()) {
            self.show_marks(&input, cx);
        }
        cx.notify();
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
        let Some(b) = self.notes.body.as_ref().filter(|b| b.dirty) else {
            return;
        };
        let mine = b.input.read(cx).value().to_string();
        let spec = format!("id:{}", b.id);
        match self.vault.write_note_body(&spec, &b.base, &mine) {
            Ok(wrote) => {
                if let Some(b) = self.notes.body.as_mut() {
                    b.base = wrote.body;
                    b.dirty = false;
                    if let BodyHow::UnderYours(tail) = &wrote.how {
                        b.under = Some(tail.clone());
                    }
                }
                if wrote.saved.op.is_some() {
                    self.reload_notes(cx);
                }
                if wrote.how == BodyHow::Over {
                    self.push_toast(
                        "This note had changed on disk. Yours is saved over it.".into(),
                        wrote.saved.op.as_ref().map(|_| "Undo".to_string()),
                        wrote.saved.op,
                        cx,
                    );
                }
            }
            // The note was deleted somewhere else. The writing isn't lost with it.
            Err(Error::NotFound(_)) => {
                let title = self.notes.page.as_ref().map(|p| p.title.clone());
                self.keep_as_new_note(title, cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
        cx.notify();
    }

    /// The note you're writing in is gone from the disk. Its writing goes on in a new note of
    /// the same name, in the same place on screen.
    pub(super) fn keep_as_new_note(&mut self, title: Option<String>, cx: &mut Context<Self>) {
        let Some(mut b) = self.notes.body.take() else {
            return;
        };
        let mine = b.input.read(cx).value().to_string();
        if mine.trim().is_empty() {
            return;
        }
        let made = self.vault.add_note(NewNote {
            title,
            body: mine.clone(),
            ..Default::default()
        });
        let page =
            made.and_then(|saved| NotePage::load(&self.vault, &saved.id).map_err(Error::NotFound));
        let said = match page {
            Ok(page) => {
                let old = std::mem::replace(&mut b.id, page.id.clone());
                b.base.clone_from(&page.body);
                b.dirty = false;
                self.notes.body = Some(b);
                if self.active_page == super::ActivePage::Note(old.clone()) {
                    self.active_page = super::ActivePage::Note(page.id.clone());
                    self.notes.page = Some(page);
                    self.sync_tabs();
                }
                self.shell.tabs.forget(&crate::tabs::Address::Note(old));
                self.shell.notes_changed();
                "This note was deleted somewhere else. What you wrote is kept as a new one.".into()
            }
            Err(e) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(mine));
                format!("This note was deleted somewhere else. What you wrote is copied. {e}")
            }
        };
        self.push_toast(said, None, None, cx);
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
                        .child(
                            crate::pictures::show(path)
                                .h_full()
                                .object_fit(ObjectFit::Contain),
                        ),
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
    fn the_same_words_with_other_line_ends_are_the_same_text() {
        assert!(same_text("foo", "foo\n"));
        assert!(same_text("foo\n\n", "foo"));
        assert!(!same_text("foo", "foo bar\n"));
    }

    #[test]
    fn ranges_count_as_the_editor_does() {
        assert_eq!(len16("a\u{1F600}b"), 4);
    }
}
