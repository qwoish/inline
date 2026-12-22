//! The Quick note: a small box over whatever you're doing, on a hotkey. It
//! stays on top until you put it away, keeps what you write in Notes as you go, and a snip
//! taken while it's up goes in where you're writing.
//!
//! Its window is made the first time it's asked for, and hidden after that.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, AppContext, AsyncApp, Bounds, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Subscription, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowKind, WindowOptions, div,
};
use gpui_component::Root;
use gpui_component::input::{InputEvent, InputState};
use inline_core::{ImageInput, NewNote, QuickText, Vault, picture_words};

use crate::clipboard::CapturedImage;
use crate::components::quick_note::{NOTE_H_PX, NOTE_W_PX, QuickNotePanel};
use crate::platform;
use crate::theme::{self, ThemeMode};

/// How long after the last key it's saved.
const SAVE_AFTER: Duration = Duration::from_millis(400);
const COPIED_FOR: Duration = Duration::from_millis(1500);

pub struct QuickInit {
    pub vault: Vault,
    pub mode: ThemeMode,
    pub ui_scale: f32,
    /// The note it was on, by id.
    pub note: Option<String>,
    /// Where you dragged the box, in screen pixels.
    pub place: Option<(i32, i32)>,
    pub clipboard_allowed: bool,
}

/// What to have ready for next time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Keep {
    /// The note it's on, by id.
    Note(Option<String>),
    /// Where you dragged the box.
    Place((i32, i32)),
}

pub type KeepCallback = Rc<dyn Fn(Keep, &mut App)>;

pub struct QuickNote {
    vault: Vault,
    mode: ThemeMode,
    input: Entity<InputState>,
    note: Option<String>,
    /// The file's text as last read or written.
    base: String,
    written: QuickText,
    dirty: bool,
    turn: u64,
    error: Option<String>,
    copied: bool,
    clipboard_allowed: bool,
    hwnd: Option<isize>,
    /// Where it was put when it last came up, so only a place you gave it is kept.
    put_at: Option<(i32, i32)>,
    /// Windows draws the box's round edge; otherwise the box draws a line of its own.
    rounded: bool,
    keep: KeepCallback,
    _changes: Subscription,
}

impl QuickNote {
    fn new(
        init: QuickInit,
        keep: KeepCallback,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        theme::apply_ui_scale(window, init.ui_scale);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line(true)
                .soft_wrap(true)
                .searchable(false)
                .placeholder("Write anything. It's kept as you go.")
        });
        let changes = cx.subscribe_in(&input, window, |this, _, ev, _, cx| {
            if let InputEvent::Change = ev {
                this.changed(cx);
            }
        });
        let hwnd = platform::hwnd_of(window);
        let me = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = me.update(cx, |this, cx| this.put_away(cx));
            false
        });
        let mut this = Self {
            vault: init.vault,
            mode: init.mode,
            input,
            note: init.note,
            base: String::new(),
            written: QuickText::default(),
            dirty: false,
            turn: 0,
            error: None,
            copied: false,
            clipboard_allowed: init.clipboard_allowed,
            hwnd,
            put_at: None,
            rounded: hwnd.is_some_and(platform::round_corners),
            keep,
            _changes: changes,
        };
        this.read_again(window, cx);
        this
    }

    fn set_look(
        &mut self,
        mode: ThemeMode,
        scale: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mode = mode;
        theme::apply_ui_scale(window, scale);
        cx.notify();
    }

    /// The note as it is now: it may have been written in, or thrown away, in Notes.
    fn read_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dirty {
            return;
        }
        let found = self.note.as_ref().and_then(|id| {
            let n = self.vault.find_note(&format!("id:{id}")).ok()?;
            (!n.is_archived()).then(|| n.body().to_string())
        });
        if found.is_none() {
            self.note = None;
        }
        self.base = found.unwrap_or_default();
        self.written = QuickText::parse(&self.base);
        self.show_text(window, cx);
    }

    /// Puts the kept text in the box, with the caret at its end.
    fn show_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.written.text.clone();
        self.input.update(cx, |s, cx| {
            if s.value().as_ref() != text {
                s.set_value("", window, cx);
                s.insert(text, window, cx);
            }
        });
        self.dirty = false;
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        if text.trim_end() == self.written.text.trim_end() {
            return;
        }
        self.written.text = text;
        self.dirty = true;
        self.copied = false;
        self.turn += 1;
        let turn = self.turn;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                if this.turn == turn {
                    this.save(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Writes what's here to its note, which is made with the first words.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        if !self.dirty {
            return;
        }
        let body = self.written.body();
        if body.is_empty() {
            // An emptied note is thrown away when the box is put away, so undo still works.
            self.dirty = false;
            self.error = None;
            return;
        }
        // Thrown away in Notes meanwhile: these words get a new one.
        if let Some(id) = &self.note
            && self.vault.find_note(&format!("id:{id}")).is_err()
        {
            self.note = None;
        }
        let result = match &self.note {
            Some(id) => self
                .vault
                .write_note_body(&format!("id:{id}"), &self.base, &body)
                .map(|w| {
                    self.base = w.body;
                    w.saved.id
                }),
            None => self
                .vault
                .add_note(NewNote {
                    body: body.clone(),
                    ..Default::default()
                })
                .map(|s| {
                    self.base = body;
                    s.id
                }),
        };
        match result {
            Ok(id) => {
                self.dirty = false;
                self.error = None;
                if self.note.as_ref() != Some(&id) {
                    self.note = Some(id);
                    (self.keep)(Keep::Note(self.note.clone()), cx);
                }
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    /// A snip taken while it's up: kept beside the note, and named where you're writing.
    fn attach(&mut self, image: &CapturedImage, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.written.next_name();
        let was = self.input.read(cx).value().to_string();
        self.input.update(cx, |s, cx| {
            let (text, at) = (s.value(), s.cursor());
            let before = text.get(..at).and_then(|t| t.chars().next_back());
            let after = text.get(at..).and_then(|t| t.chars().next());
            s.insert(picture_words(&name, before, after), window, cx);
        });
        // Its words first, so there's a note to keep the picture beside.
        self.changed(cx);
        self.save(cx);
        // The words couldn't be kept, and the foot says why.
        if self.error.is_some() {
            return self.without_picture(was, window, cx);
        }
        let Some(id) = self.note.clone() else {
            return;
        };
        let bytes = ImageInput::Bytes(image.to_vec());
        match self.vault.add_note_picture(&format!("id:{id}"), bytes) {
            Ok(line) => {
                let file = line.trim_start_matches("![](").trim_end_matches(')');
                self.written.pictures.push((name, file.to_string()));
                self.dirty = true;
                self.save(cx);
            }
            Err(e) => {
                let why = e.to_string();
                self.without_picture(was, window, cx);
                self.save(cx);
                self.error = Some(why);
            }
        }
        cx.notify();
    }

    /// The words as they were before a picture that couldn't be kept.
    fn without_picture(&mut self, was: String, window: &mut Window, cx: &mut Context<Self>) {
        self.written.text = was;
        self.show_text(window, cx);
        self.dirty = true;
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let words = self.written.to_copy(&self.vault.root().join("notes"));
        if self.clipboard_allowed {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(words));
        }
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_FOR).await;
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// Leaves this one in Notes and starts with an empty box.
    fn start_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        if self.error.is_some() {
            return;
        }
        self.leave_out_an_empty_note();
        self.note = None;
        self.base.clear();
        self.written = QuickText::default();
        (self.keep)(Keep::Note(None), cx);
        self.show_text(window, cx);
        self.input.update(cx, |s, cx| s.focus(window, cx));
    }

    /// A note you emptied doesn't stay behind.
    fn leave_out_an_empty_note(&mut self) {
        if self.written.text.trim().is_empty()
            && let Some(id) = self.note.take()
        {
            let _ = self.vault.delete_note(&format!("id:{id}"));
            self.base.clear();
            self.written = QuickText::default();
        }
    }

    fn put_away(&mut self, cx: &mut Context<Self>) {
        self.save(cx);
        self.leave_out_an_empty_note();
        if let Some(hwnd) = self.hwnd {
            if let Some(place) = platform::corner_of(hwnd).filter(|p| self.put_at != Some(*p)) {
                (self.keep)(Keep::Place(place), cx);
            }
            cx.spawn(async move |_, _| platform::hide_window(hwnd))
                .detach();
        }
    }
}

impl Render for QuickNote {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.written.text.trim().is_empty();
        let said = match &self.error {
            Some(e) => Some((e.clone(), true)),
            None => (!empty && !self.dirty).then(|| ("Saved".to_string(), false)),
        };
        let hwnd = self.hwnd;
        if let Some(hwnd) = hwnd {
            super::main_window::frame_in(hwnd, self.mode.palette().bar_edge());
        }
        div()
            .size_full()
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    this.put_away(cx);
                }
            }))
            .child(
                QuickNotePanel::new(self.mode.palette(), self.input.clone())
                    .edge(!self.rounded)
                    .said(said)
                    .empty(empty)
                    .copied(self.copied)
                    .on_drag(move |_, _| {
                        if let Some(hwnd) = hwnd {
                            platform::drag_window(hwnd);
                        }
                    })
                    .on_close(Box::new(cx.listener(|this, _, _, cx| this.put_away(cx))))
                    .on_copy(Box::new(cx.listener(|this, _, _, cx| this.copy(cx))))
                    .on_new(Box::new(
                        cx.listener(|this, _, window, cx| this.start_new(window, cx)),
                    )),
            )
    }
}

#[derive(Clone)]
struct Open {
    window: WindowHandle<Root>,
    view: Entity<QuickNote>,
    hwnd: isize,
}

/// The Quick note's one window, shared by the hotkey, the tray and the snip.
#[derive(Clone, Default)]
pub struct QuickSlot {
    open: Rc<RefCell<Option<Open>>>,
}

impl QuickSlot {
    /// The hotkey: puts it away when you're writing in it, and brings it up otherwise.
    pub fn toggle(
        &self,
        init: impl FnOnce(&mut AsyncApp) -> Option<QuickInit>,
        keep: KeepCallback,
        cx: &mut AsyncApp,
    ) {
        let known = self.open.borrow().clone();
        if let Some(o) = known.as_ref().filter(|o| platform::in_front(o.hwnd)) {
            let _ = o.view.update(cx, |v, cx| v.put_away(cx));
            return;
        }
        let Some(init) = init(cx) else { return };
        let (place, scale) = (init.place, init.ui_scale);
        let open = match known {
            Some(o) => {
                let _ = o.window.update(cx, |_, window, cx| {
                    o.view.update(cx, |v, cx| {
                        v.set_look(init.mode, scale, window, cx);
                        v.read_again(window, cx);
                    })
                });
                o
            }
            None => match self.make(init, keep, cx) {
                Some(o) => {
                    *self.open.borrow_mut() = Some(o.clone());
                    o
                }
                None => return,
            },
        };
        // Outside GPUI's updates, so it hears what Windows says about the window.
        platform::place_note(open.hwnd, place, size_at(scale), true);
        let put_at = platform::corner_of(open.hwnd);
        let _ = open.view.update(cx, |v, _| v.put_at = put_at);
        let _ = open
            .window
            .update(cx, |_, window, cx| focus(&open.view, window, cx));
    }

    fn make(&self, init: QuickInit, keep: KeepCallback, cx: &mut AsyncApp) -> Option<Open> {
        let mut view = None;
        let window = cx
            .update(|cx| {
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::default())),
                    // With a clear titlebar GPUI keeps room for a resize border.
                    titlebar: Some(TitlebarOptions {
                        title: Some("Inline Quick note".into()),
                        appears_transparent: false,
                        ..Default::default()
                    }),
                    focus: false,
                    show: false,
                    is_resizable: false,
                    kind: WindowKind::PopUp,
                    ..Default::default()
                };
                cx.open_window(options, |window, cx| {
                    let v = cx.new(|cx| QuickNote::new(init, keep, window, cx));
                    view = Some(v.clone());
                    cx.new(|cx| Root::new(v, window, cx))
                })
            })
            .ok()?
            .ok()?;
        let view = view?;
        let hwnd = view.read_with(cx, |v, _| v.hwnd).ok()??;
        Some(Open { window, view, hwnd })
    }

    /// A snip that just reached the clipboard: goes in the note when it's up. Says whether
    /// it did.
    pub fn take_snip(&self, image: &CapturedImage, cx: &mut App) -> bool {
        let Some(o) = self.open.borrow().clone() else {
            return false;
        };
        if platform::corner_of(o.hwnd).is_none() {
            return false;
        }
        let image = image.clone();
        let done = o
            .window
            .update(cx, |_, window, cx| {
                o.view.update(cx, |v, cx| v.attach(&image, window, cx));
                focus(&o.view, window, cx);
            })
            .is_ok();
        // Back to the box, to go on writing.
        cx.spawn(async move |_| platform::show_and_focus_window(o.hwnd))
            .detach();
        done
    }

    /// Day or night, or another size, picked in Settings.
    pub fn set_look(&self, mode: ThemeMode, scale: f32, cx: &mut App) {
        let Some(o) = self.open.borrow().clone() else {
            return;
        };
        let _ = o.window.update(cx, |_, window, cx| {
            o.view
                .update(cx, |v, cx| v.set_look(mode, scale, window, cx))
        });
        cx.spawn(async move |_| {
            if platform::corner_of(o.hwnd).is_some() {
                platform::place_note(o.hwnd, None, size_at(scale), false);
            }
        })
        .detach();
    }

    /// Writes what isn't written yet, before Inline quits. False when it can't be and the box
    /// was away, so it's worth showing why first.
    pub fn ready_to_quit(&self, cx: &mut App) -> bool {
        let Some(o) = self.open.borrow().clone() else {
            return true;
        };
        let kept = o.view.update(cx, |v, cx| {
            v.save(cx);
            v.leave_out_an_empty_note();
            v.error.is_none()
        });
        kept || platform::corner_of(o.hwnd).is_some()
    }
}

fn focus(view: &Entity<QuickNote>, window: &mut Window, cx: &mut App) {
    let input = view.read(cx).input.clone();
    input.update(cx, |s, cx| s.focus(window, cx));
}

/// What the box draws at a UI scale, in px at 100%.
fn size_at(ui_scale: f32) -> (f32, f32) {
    let k = theme::drawn_scale(ui_scale);
    (NOTE_W_PX * k, NOTE_H_PX * k)
}
