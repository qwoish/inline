//! The main window's Notes: the Notes tab, note and letter pages, the lists under project
//! and profile pages, `Link…`, and links made by dropping a file.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    AppContext, Context, Entity, EntityInputHandler, ExternalPaths, Focusable, IntoElement,
    KeyDownEvent, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState, Position};
use inline_core::{ImageInput, Target};

use super::{ActivePage, EditTarget, MainWindow};
use crate::clipboard::CapturedImage;
use crate::components::How;
use crate::components::remind_panel::{RemindPanel, RemindPick};
use crate::components::{
    ActionMenu, AgentSheet, Anchor, Button, ButtonKind, DatedParts, FloatAlign, NotePaper,
    NoteTitle, PageHeader, PartLook, PenBar, SearchPanel, SearchRow, Segmented, TitleList,
    TitleListRow, anchored, dismiss_layer, empty_state, float_at, guide_part, guide_width,
    note_width,
};
use crate::markdown::{self, Pen};
use crate::notes_model::{
    AboutLists, LinkOpen, LinkRow, Month, NotePage, NotesModel, TitleRow, clock, local_date_in,
    local_moment, next_monday, notes_about_item, remind_label,
};
use crate::platform;
use crate::tabs::{Address, ProfileView};
use crate::theme;

const LINK_PLACEHOLDER: &str = "Search, or paste a web address or a path";
/// What a note is called until you name it.
pub(super) const NEW_NOTE: &str = "New note";
/// How many names a list starts with, and how many more each press of Show more adds. Every
/// name drawn costs memory and time on every frame, and Go to anything finds the rest.
const NAMES: usize = 20;
const MORE_NAMES: usize = 100;
/// How many notes show as paper at the top of All notes.
const LATELY: usize = 6;
const NO_NOTES: &str = "No notes yet. New note starts one, or use Quick capture.";
const NO_LETTERS: &str = "No letters yet. A letter reaches every agent in a project or profile until one says it has read it.";

/// What the `…` menu on a note or letter page does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum MenuAction {
    Remind,
    ClearRemind,
    OpenInEditor,
    SendAgain,
    Archive,
    Delete,
}

/// One row of the `Link…` panel: how it reads, and the target it links.
#[derive(Debug, Clone)]
pub(super) struct LinkPick {
    row: SearchRow,
    target: String,
}

pub(super) struct NotesUi {
    model: NotesModel,
    /// 0 Notes, 1 Letters.
    pub(super) view: usize,
    pub(super) page: Option<NotePage>,
    /// 0 Letter, 1 What agents see.
    pub(super) letter_view: usize,
    add_input: Entity<InputState>,
    add_image: Option<CapturedImage>,
    /// What was being added to notes you've since left, by id.
    drafts: std::collections::HashMap<String, (String, Option<CapturedImage>)>,
    /// The voice memo playing now.
    pub(super) playing: Option<PathBuf>,
    /// The open note's editor.
    pub(super) body: Option<super::note_body::BodyEditor>,
    /// Editors of the notes you were in before, the last one last.
    pub(super) kept: Vec<super::note_body::BodyEditor>,
    /// Counts plays, so an earlier memo's end doesn't stop a later one's button.
    plays: u64,
    pub(super) menu_open: bool,
    menu_anchor: Anchor,
    /// When the open note should come back, being picked: the month shown, and the day.
    remind: Option<(Month, String)>,
    remind_time: Entity<InputState>,
    pub(super) link_open: bool,
    link_anchor: Anchor,
    link_input: Entity<InputState>,
    link_rows: Vec<LinkPick>,
    link_selected: usize,
    /// What's about the open project or profile page.
    about: AboutLists,
    about_of: Option<Target>,
    /// How many names each long list shows, once you've asked for more.
    listed: std::collections::HashMap<String, usize>,
    /// Notes about the opened rule, by its id.
    item_notes: RefCell<Option<(String, Vec<TitleRow>)>>,
    _subs: Vec<Subscription>,
}

impl NotesUi {
    /// Something typed or pasted to add to a letter or a note, and not added.
    pub(super) fn has_unadded(&self, cx: &gpui::App) -> bool {
        self.add_image.is_some()
            || !self.drafts.is_empty()
            || !self.add_input.read(cx).value().trim().is_empty()
    }

    pub(super) fn new(window: &mut Window, cx: &mut Context<MainWindow>) -> Self {
        let add_input = cx.new(|cx| {
            InputState::new(window, cx)
                .auto_grow(1, theme::NOTES_MAX_ROWS)
                .placeholder("Add to this note")
        });
        let link_input = cx.new(|cx| InputState::new(window, cx).placeholder(LINK_PLACEHOLDER));
        let sub = cx.subscribe_in(&link_input, window, |this, _, ev, window, cx| match ev {
            InputEvent::Change => this.refresh_link_rows(cx),
            InputEvent::PressEnter { .. } => {
                let i = this.notes.link_selected;
                this.pick_link(i, window, cx);
            }
            _ => {}
        });
        let remind_time = cx.new(|cx| InputState::new(window, cx).placeholder("09:00"));
        let time_sub = cx.subscribe_in(&remind_time, window, |this, _, ev, _, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.set_reminder(cx);
            }
        });
        NotesUi {
            kept: Vec::new(),
            model: NotesModel::default(),
            view: 0,
            page: None,
            drafts: std::collections::HashMap::new(),
            letter_view: 0,
            add_input,
            add_image: None,
            playing: None,
            body: None,
            plays: 0,
            menu_open: false,
            menu_anchor: Anchor::default(),
            remind: None,
            remind_time,
            link_open: false,
            link_anchor: Anchor::default(),
            link_input,
            link_rows: Vec::new(),
            link_selected: 0,
            about: AboutLists::default(),
            about_of: None,
            listed: std::collections::HashMap::new(),
            item_notes: RefCell::new(None),
            _subs: vec![sub, time_sub],
        }
    }

    /// A float of the notes pages is open (the `…` menu or `Link…`).
    pub(super) fn float_open(&self) -> bool {
        self.menu_open || self.link_open || self.remind.is_some()
    }
}

impl MainWindow {
    // ---- Opening -------------------------------------------------------------------------

    pub(super) fn open_notes_tab(&mut self, view: Option<usize>, cx: &mut Context<Self>) {
        self.notes.model = NotesModel::load(&self.vault);
        if let Some(v) = view {
            self.notes.view = v;
        }
        self.leave_page_state();
        self.active_page = ActivePage::Notes;
        cx.notify();
    }

    /// Opens a note or letter, remembering the page it was opened from.
    pub(super) fn open_note(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // The last note's writing is saved before its editor goes. If it can't be, that note
        // opens instead, with the reason.
        let writing = self.notes.body.as_ref().map(|b| b.id.clone());
        let kept_here = writing.filter(|b| b != id).filter(|_| {
            self.save_note_body(cx);
            self.note_body_waiting()
        });
        let id = kept_here.as_deref().unwrap_or(id);
        let loaded = {
            let _batch = self.vault.read_batch_with_profiles(&self.profiles_cache);
            NotePage::load(&self.vault, id)
        };
        match loaded {
            Ok(page) => {
                // What you'd begun adding to the note before stays with it.
                if let Some(old) = self.notes.page.as_ref().map(|p| p.id.clone())
                    && old != page.id
                {
                    let text = self.notes.add_input.read(cx).value().to_string();
                    let image = self.notes.add_image.take();
                    if text.trim().is_empty() && image.is_none() {
                        self.notes.drafts.remove(&old);
                    } else {
                        self.notes.drafts.insert(old, (text, image));
                    }
                    let (text, image) = self.notes.drafts.remove(&page.id).unwrap_or_default();
                    self.notes.add_image = image;
                    self.notes
                        .add_input
                        .update(cx, |s, cx| s.set_value(text, window, cx));
                }
                self.notes.letter_view = 0;
                self.active_page = ActivePage::Note(page.id.clone());
                self.notes.page = Some(page);
                self.leave_page_state();
                cx.notify();
            }
            Err(e) => self.push_toast(e, None, None, cx),
        }
    }

    /// Closes what belongs to the page being left.
    pub(super) fn leave_page_state(&mut self) {
        self.stop_picking();
        self.cancel_edit_silent();
        self.search_open = false;
        self.open_fix = None;
        self.notes.menu_open = false;
        self.notes.remind = None;
        self.notes.link_open = false;
        self.copied = false;
        self.scroll_handle.set_offset(gpui::Point::default());
    }

    /// Leaves a note that's been put away, and takes it out of every tab.
    fn leave_note(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_edit_silent();
        self.shell.tabs.forget(&Address::Note(id.to_string()));
        self.show_tab(window, cx);
    }

    /// A new note to write on, opened with its title ready to type over.
    pub(super) fn new_note(
        &mut self,
        about: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let made = self.vault.add_note(inline_core::NewNote {
            title: Some(NEW_NOTE.into()),
            about,
            ..Default::default()
        });
        match made {
            Ok(saved) => {
                self.reload_from_vault(cx);
                self.go_to(&Address::Note(saved.id.clone()), How::Here, window, cx);
                if self.active_page == ActivePage::Note(saved.id) {
                    self.begin_edit_note_title(window, cx);
                }
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    /// Reloads whatever notes the open page shows, after a save or a change on disk.
    pub(super) fn reload_notes(&mut self, cx: &mut Context<Self>) {
        *self.notes.item_notes.borrow_mut() = None;
        self.shell.notes_changed();
        match self.active_page.clone() {
            ActivePage::Notes => self.notes.model = NotesModel::load(&self.vault),
            ActivePage::Note(id) => {
                let _batch = self.vault.read_batch_with_profiles(&self.profiles_cache);
                let was = self.notes.page.take().map(|p| p.title);
                self.notes.page = NotePage::load(&self.vault, &id).ok();
                // Deleted somewhere else while you write in it: you write on.
                let writing = self.note_body_waiting()
                    && self.notes.body.as_ref().is_some_and(|b| b.id == id);
                if self.notes.page.is_none() && writing {
                    self.keep_as_new_note(was, cx);
                }
            }
            ActivePage::Project(_) | ActivePage::Profile | ActivePage::Gallery => {
                self.load_about(cx)
            }
            _ => {}
        }
    }

    /// The lists under a project or profile page.
    pub(super) fn load_about(&mut self, _cx: &mut Context<Self>) {
        let target = match &self.active_page {
            ActivePage::Project(n) => Some(Target::Project(n.clone())),
            ActivePage::Note(_) => None,
            _ => Some(Target::Profile(self.page.profile_name.clone())),
        };
        if let Some(t) = target {
            let _batch = self.vault.read_batch_with_profiles(&self.profiles_cache);
            self.notes.about = AboutLists::load(&self.vault, &t);
            self.notes.about_of = Some(t);
        }
    }

    fn ensure_about(&self, target: &Target) -> AboutLists {
        if self.notes.about_of.as_ref() == Some(target) {
            self.notes.about.clone()
        } else {
            let _batch = self.vault.read_batch_with_profiles(&self.profiles_cache);
            AboutLists::load(&self.vault, target)
        }
    }

    // ---- Changing a note -----------------------------------------------------------------

    /// True while the open note has unfinished draft text, an attached image, or an active inline editor.
    pub(super) fn has_active_note_draft(&self, cx: &gpui::App) -> bool {
        if self.notes.add_image.is_some() || self.edit_target.is_some() || self.note_body_waiting()
        {
            return true;
        }
        !self.notes.add_input.read(cx).value().trim().is_empty()
    }

    fn note_id(&self) -> Option<String> {
        self.notes.page.as_ref().map(|p| p.id.clone())
    }

    /// Shows a save's message with `Undo`, and reloads.
    pub(super) fn saved(
        &mut self,
        r: inline_core::Result<inline_core::Saved>,
        cx: &mut Context<Self>,
    ) {
        match r {
            Ok(saved) => {
                self.reload_from_vault(cx);
                self.push_toast(
                    saved.message.trim_end_matches('.').to_string(),
                    saved.op.as_ref().map(|_| "Undo".to_string()),
                    saved.op,
                    cx,
                );
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    pub(super) fn begin_edit_note_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, title, blank)) = self
            .notes
            .page
            .as_ref()
            .map(|p| (p.id.clone(), p.title.clone(), p.is_blank()))
        else {
            return;
        };
        // A new note starts with nothing to delete first.
        let fresh = blank && title == NEW_NOTE;
        self.start_editor(
            EditTarget::NoteTitle {
                id,
                expected: title.clone(),
            },
            if fresh { String::new() } else { title },
            false,
            window,
            cx,
        );
        if fresh && let Some(input) = &self.edit_input {
            input.update(cx, |s, cx| s.set_placeholder(NEW_NOTE, window, cx));
        }
    }

    pub(super) fn begin_edit_note_part(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(note) = self.notes.page.as_ref() else {
            return;
        };
        // Only a letter is still edited part by part. A note is written on as one page: a
        // second editor under it, never drawn, took the page's own writing for a conflict and
        // then nothing let you leave the note.
        if !note.letter {
            if let Some(b) = self.notes.body.as_ref().filter(|b| b.id == note.id) {
                b.input.update(cx, |s, cx| s.focus(window, cx));
            }
            return;
        }
        let Some(expected) = inline_core::NotePartEdit::capture(
            note.parts.iter().map(|part| part.edit_key.clone()),
            index,
        ) else {
            return;
        };
        let Some(part) = note.parts.get(index) else {
            return;
        };
        self.start_editor(
            EditTarget::NotePart {
                id: note.id.clone(),
                index,
                expected,
            },
            part.text.clone(),
            true,
            window,
            cx,
        );
    }

    /// The add box's `Enter`: a dated entry, with the pasted image.
    fn add_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.note_id() else {
            return;
        };
        let text = self.notes.add_input.read(cx).value().trim().to_string();
        let image = self
            .notes
            .add_image
            .as_ref()
            .map(|i| ImageInput::Bytes(i.to_vec()));
        if text.is_empty() && image.is_none() {
            return;
        }
        match self.vault.append_note(&format!("id:{id}"), &text, image) {
            Ok(saved) => {
                self.notes.add_image = None;
                self.notes
                    .add_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.saved(Ok(saved), cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    fn set_note_shared(&mut self, shared: bool, cx: &mut Context<Self>) {
        if let Some(id) = self.note_id() {
            let r = self.vault.set_note_share(&format!("id:{id}"), shared);
            self.saved(r, cx);
        }
    }

    fn send_letter(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.note_id() {
            let r = self.vault.resend(&format!("id:{id}"));
            self.saved(r, cx);
        }
    }

    fn menu_actions(&self) -> Vec<(String, MenuAction)> {
        let Some(p) = &self.notes.page else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if p.letter {
            if p.read {
                out.push(("Send again".to_string(), MenuAction::SendAgain));
            }
        } else {
            match &p.remind {
                Some(d) => out.push((
                    format!("Clear the reminder for {}", remind_label(d)),
                    MenuAction::ClearRemind,
                )),
                None => out.push(("Remind me\u{2026}".to_string(), MenuAction::Remind)),
            }
            out.push(("Open in editor".to_string(), MenuAction::OpenInEditor));
        }
        out.push(("Archive".to_string(), MenuAction::Archive));
        out.push(("Delete".to_string(), MenuAction::Delete));
        out
    }

    fn pick_menu(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.notes.menu_open = false;
        let Some((_, action)) = self.menu_actions().into_iter().nth(i) else {
            cx.notify();
            return;
        };
        let Some(id) = self.note_id() else {
            return;
        };
        match action {
            MenuAction::Remind => {
                let tomorrow = local_date_in(1);
                self.notes.remind = Some((Month::of(&tomorrow), tomorrow));
                self.notes.remind_time.update(cx, |s, cx| {
                    s.set_value("09:00", window, cx);
                    s.focus(window, cx);
                });
                cx.notify();
            }
            MenuAction::ClearRemind => {
                let r = self.vault.set_note_remind(&format!("id:{id}"), None);
                self.saved(r, cx);
            }
            MenuAction::OpenInEditor => {
                if let Some(path) = self.notes.page.as_ref().map(|p| p.path.clone())
                    && let Err(e) = platform::open_in_external_editor(&path)
                {
                    self.push_toast(e, None, None, cx);
                }
            }
            MenuAction::SendAgain => self.send_letter(cx),
            MenuAction::Archive => match self.vault.archive_note(&format!("id:{id}"), true) {
                Ok(saved) => {
                    self.leave_note(&id, window, cx);
                    self.saved(Ok(saved), cx);
                }
                Err(e) => self.push_toast(e.to_string(), None, None, cx),
            },
            MenuAction::Delete => self.delete_note(&id, window, cx),
        }
    }

    /// Deletes a note, with Undo on the toast, and leaves it if it's open.
    pub(super) fn delete_note(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // What's waiting is saved first, so putting the note back brings it back too.
        let writing = self.notes.body.as_ref().is_some_and(|b| b.id == id);
        if writing {
            self.save_note_body(cx);
        }
        match self.vault.delete_note(&format!("id:{id}")) {
            Ok(saved) => {
                self.notes.kept.retain(|b| b.id != id);
                if writing {
                    self.notes.body = None;
                }
                if self.active_page == ActivePage::Note(id.to_string()) {
                    self.leave_note(id, window, cx);
                } else {
                    // Another note may be mid-edit; only the tabs that held this one change.
                    let tabs = self.shell.tabs.all().len();
                    self.shell.tabs.forget(&Address::Note(id.to_string()));
                    if self.shell.tabs.all().len() != tabs {
                        self.show_tab(window, cx);
                    }
                }
                self.saved(Ok(saved), cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    fn remind_picked(&mut self, pick: &RemindPick, cx: &mut Context<Self>) {
        match pick {
            RemindPick::At(when) => self.remind_on(when, cx),
            RemindPick::Set => self.set_reminder(cx),
            RemindPick::Month(by) => {
                if let Some((month, _)) = &mut self.notes.remind {
                    *month = month.moved(*by);
                }
                cx.notify();
            }
            RemindPick::Day(date) => {
                if let Some((_, day)) = &mut self.notes.remind {
                    *day = date.clone();
                }
                cx.notify();
            }
        }
    }

    /// The day picked and the time typed. A time it can't read, or one that's past, is said.
    fn set_reminder(&mut self, cx: &mut Context<Self>) {
        let Some((_, day)) = &self.notes.remind else {
            return;
        };
        let typed = self.notes.remind_time.read(cx).value();
        let typed = if typed.trim().is_empty() {
            "09:00"
        } else {
            typed.trim()
        };
        let Some(time) = clock(typed) else {
            let says = format!("\u{201c}{typed}\u{201d} isn't a time. Type one such as 18:30.");
            self.push_toast(says, None, None, cx);
            return;
        };
        let when = format!("{day} {time}");
        if when <= local_moment() {
            self.push_toast("That's already past.".into(), None, None, cx);
            return;
        }
        self.remind_on(&when, cx);
    }

    fn remind_on(&mut self, when: &str, cx: &mut Context<Self>) {
        self.notes.remind = None;
        let Some(id) = self.note_id() else { return };
        match self.vault.set_note_remind(&format!("id:{id}"), Some(when)) {
            Ok(mut saved) => {
                saved.message = format!("It comes back to you on {}.", remind_label(when));
                self.saved(Ok(saved), cx);
            }
            Err(e) => self.push_toast(e.to_string(), None, None, cx),
        }
    }

    /// A reminder's `Done` on Home: clears it.
    pub(super) fn clear_reminder(&mut self, id: &str, cx: &mut Context<Self>) {
        let r = self.vault.set_note_remind(&format!("id:{id}"), None);
        self.saved(r, cx);
    }

    // ---- Links ---------------------------------------------------------------------------

    /// What carries links on the open page: the note, the project or the profile.
    fn link_holder(&self) -> Option<String> {
        match &self.active_page {
            ActivePage::Note(id) => Some(id.clone()),
            ActivePage::Project(n) => Some(format!("project:{n}")),
            ActivePage::Profile | ActivePage::Gallery => {
                Some(format!("profile:{}", self.page.profile_name))
            }
            _ => None,
        }
    }

    fn open_link_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notes.link_open = true;
        self.notes.menu_open = false;
        self.notes
            .link_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.refresh_link_rows(cx);
        self.notes
            .link_input
            .update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub(super) fn close_link_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notes.link_open = false;
        self.focus_handle.focus(window);
        cx.notify();
    }

    /// Matching notes, profiles, projects, rules and references; a typed web address or
    /// path first.
    fn refresh_link_rows(&mut self, cx: &mut Context<Self>) {
        let query = self.notes.link_input.read(cx).value().trim().to_string();
        let low = query.to_lowercase();
        let own = self.note_id().unwrap_or_default();
        let mut rows = Vec::new();
        let pick = |text: String, place: &str, target: String| LinkPick {
            row: SearchRow {
                text,
                place: place.to_string(),
            },
            target,
        };
        if !query.is_empty() {
            let is_url = low.starts_with("http://") || low.starts_with("https://");
            let path = PathBuf::from(query.trim_matches('"'));
            if is_url {
                rows.push(pick(query.clone(), "Web address", format!("url:{query}")));
            } else if path.is_absolute() && path.exists() {
                let t = self.vault.file_target(&path);
                rows.push(pick(query.clone(), "File", t.to_string()));
            }
        }
        if !low.is_empty() {
            for s in self.vault.note_list(inline_core::NoteFilter::All) {
                if s.id != own && s.title.to_lowercase().contains(&low) {
                    let place = if s.letter { "Letter" } else { "Note" };
                    rows.push(pick(s.title, place, format!("id:{}", s.id)));
                }
            }
            for p in self.vault.projects().0 {
                if p.title().to_lowercase().contains(&low) || p.name.contains(&low) {
                    rows.push(pick(p.title(), "Project", format!("project:{}", p.name)));
                }
            }
        }
        for e in &self.page.switcher {
            if low.is_empty() || e.title.to_lowercase().contains(&low) {
                rows.push(pick(
                    e.title.clone(),
                    "Profile",
                    format!("profile:{}", e.name),
                ));
            }
        }
        if !low.is_empty() {
            let titles: std::collections::HashMap<&str, &str> = self
                .page
                .switcher
                .iter()
                .map(|e| (e.name.as_str(), e.title.as_str()))
                .collect();
            for h in self.vault.search_filtered(&query).unwrap_or_default() {
                if let Some(id) = h.id {
                    let place = titles.get(h.profile.as_str()).copied().unwrap_or("");
                    rows.push(LinkPick {
                        row: SearchRow {
                            text: h.text,
                            place: if h.section.is_empty() {
                                place.to_string()
                            } else {
                                format!("{place} · {}", h.section)
                            },
                        },
                        target: format!("id:{id}"),
                    });
                }
            }
        }
        rows.truncate(40);
        self.notes.link_rows = rows;
        self.notes.link_selected = 0;
        cx.notify();
    }

    fn pick_link(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(holder), Some(p)) = (self.link_holder(), self.notes.link_rows.get(i).cloned())
        else {
            return;
        };
        self.close_link_panel(window, cx);
        let r = self.vault.add_link(&holder, &p.target, None);
        self.saved(r, cx);
    }

    pub(super) fn move_link_selection(&mut self, down: bool, cx: &mut Context<Self>) {
        let n = self.notes.link_rows.len();
        if n > 0 {
            self.notes.link_selected = if down {
                (self.notes.link_selected + 1) % n
            } else {
                (self.notes.link_selected + n - 1) % n
            };
            cx.notify();
        }
    }

    fn link_rows_here(&self) -> Vec<LinkRow> {
        match &self.active_page {
            ActivePage::Note(_) => self
                .notes
                .page
                .as_ref()
                .map(|p| p.linked.clone())
                .unwrap_or_default(),
            _ => self.notes.about.linked.clone(),
        }
    }

    /// Opens what a link row points at: an item on its page, a web address in the
    /// browser, a file in its app.
    fn open_link(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self
            .link_rows_here()
            .into_iter()
            .find(|r| r.target == target)
        else {
            return;
        };
        match row.open {
            LinkOpen::Id(id) => self.open_by_id(&id, window, cx),
            LinkOpen::Profile(p) => self.navigate_to(&p, cx),
            LinkOpen::Project(p) => self.open_project(&p, cx),
            LinkOpen::Url(u) => self.open_external(Path::new(&u), cx),
            LinkOpen::File(f) => self.open_external(&f, cx),
            LinkOpen::Nothing => {}
        }
    }

    pub(super) fn open_external(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Err(e) = platform::open_in_external_editor(path) {
            self.push_toast(e, None, None, cx);
        }
    }

    /// A note opens its page; a rule, reference or memory opens on its profile's page.
    fn open_by_id(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.vault.find_note(&format!("id:{id}")).is_ok() {
            self.open_note(id, window, cx);
            return;
        }
        for name in self.vault.profile_names().unwrap_or_default() {
            if let Ok(p) = self.vault.load(&name)
                && let Some(item) = p.items().find(|i| i.id == id)
            {
                let item_id = item.id.clone();
                self.navigate_to(&name, cx);
                self.load_about(cx);
                self.open_item_id = Some(item_id);
                cx.notify();
                return;
            }
        }
        self.push_toast(format!("Nothing has the id {id} any more."), None, None, cx);
    }

    fn relink(&mut self, target: &str, cx: &mut Context<Self>) {
        let Some(holder) = self.link_holder() else {
            return;
        };
        let Some(new) = self
            .link_rows_here()
            .into_iter()
            .find(|r| r.target == target)
            .and_then(|r| r.relink)
        else {
            return;
        };
        let r = self.vault.relink(&holder, target, &new);
        self.saved(r, cx);
    }

    fn remove_link(&mut self, target: &str, cx: &mut Context<Self>) {
        if let Some(holder) = self.link_holder() {
            let r = self.vault.remove_link(&holder, target);
            self.saved(r, cx);
        }
    }

    /// Dropping files on a note, project or profile page links them there; a `.url`
    /// shortcut links its web address.
    pub(super) fn drop_paths(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let Some(holder) = self.link_holder() else {
            return;
        };
        let mut last = None;
        let mut count = 0usize;
        for path in paths.paths() {
            let target = match url_of_shortcut(path) {
                Some(u) => format!("url:{u}"),
                None => self.vault.file_target(path).to_string(),
            };
            match self.vault.add_link(&holder, &target, None) {
                Ok(s) => {
                    count += 1;
                    last = Some(s);
                }
                Err(e) => {
                    self.push_toast(e.to_string(), None, None, cx);
                    return;
                }
            }
        }
        if let Some(mut s) = last {
            if count > 1 {
                s.message = format!(
                    "Linked {} things. Undo takes back the last",
                    crate::components::count_word(count)
                );
            }
            self.saved(Ok(s), cx);
        }
    }

    /// The `--note-*` launch flags, for checks and screenshots.
    pub(super) fn note_launch(
        &mut self,
        opts: &super::LaunchOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(text) = opts.start_note_add.clone() {
            self.notes
                .add_input
                .update(cx, |s, cx| s.set_value(text, window, cx));
            self.add_entry(window, cx);
        }
        if let Some(draft) = opts.start_note_draft.clone() {
            self.notes
                .add_input
                .update(cx, |s, cx| s.set_value(draft, window, cx));
        }
        if let Some(i) = opts.start_note_edit {
            self.begin_edit_note_part(i, window, cx);
            if let Some(draft) = opts.start_note_edit_text.clone()
                && let Some(input) = &self.edit_input
            {
                input.update(cx, |s, cx| s.set_value(draft, window, cx));
            }
            if let Some(ms) = opts.start_note_edit_save_after_ms {
                let reselect = opts.start_note_edit_reselect;
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(ms))
                        .await;
                    let _ = this.update_in(cx, |view, window, cx| view.save_edit(window, cx));
                    if let Some(index) = reselect {
                        let pause = std::time::Duration::from_millis(ms);
                        cx.background_executor().timer(pause).await;
                        let selected = this.update_in(cx, |view, window, cx| {
                            if !view.edit_conflict {
                                return false;
                            }
                            view.begin_edit_note_part(index, window, cx);
                            !view.edit_conflict
                        });
                        if selected.is_ok_and(|selected| selected) {
                            cx.background_executor().timer(pause).await;
                            let _ =
                                this.update_in(cx, |view, window, cx| view.save_edit(window, cx));
                        }
                    }
                })
                .detach();
            }
        }
        if opts.start_note_menu {
            self.notes.menu_open = true;
        }
        if let Some(q) = opts.start_note_link.clone() {
            self.open_link_panel(window, cx);
            self.notes
                .link_input
                .update(cx, |s, cx| s.set_value(q, window, cx));
            self.refresh_link_rows(cx);
        }
    }

    // ---- Keys ----------------------------------------------------------------------------

    /// Esc on a notes page: closes its float, then goes back.
    pub(super) fn notes_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.notes.link_open {
            self.close_link_panel(window, cx);
            return true;
        }
        if self.notes.menu_open || self.notes.remind.is_some() {
            self.notes.menu_open = false;
            self.notes.remind = None;
            cx.notify();
            return true;
        }
        if matches!(self.active_page, ActivePage::Note(_) | ActivePage::Notes) {
            self.go_back(window, cx);
            return true;
        }
        false
    }

    // ---- Rendering -----------------------------------------------------------------------

    /// The Notes tab.
    pub(super) fn render_notes_tab(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let pal = self.theme_mode.palette();
        let letters = self.notes.view == 1;
        let modes = Segmented::new(
            "notes-modes",
            vec!["Notes".into(), "Letters".into()],
            self.notes.view,
            pal,
        )
        .on_select(cx.listener(|this, i: &usize, _, cx| {
            this.keyboard_focus = false;
            this.notes.view = *i;
            cx.notify();
        }));
        let new = Button::new(
            "notes-new",
            if letters { "New letter" } else { "New note" },
            pal,
        )
        .kind(ButtonKind::Main)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.keyboard_focus = false;
            if letters {
                this.open_capture_here(cx);
            } else {
                this.new_note(None, window, cx);
            }
        }));
        let mut out = vec![
            PageHeader::new(pal, "Notes")
                .trailing(modes)
                .trailing(new)
                .into_any_element(),
        ];
        let groups = if letters {
            &self.notes.model.letters
        } else {
            &self.notes.model.notes
        };
        if groups.is_empty() {
            out.push(empty_state(
                if letters { NO_LETTERS } else { NO_NOTES },
                pal,
            ));
            return out;
        }
        // The ones you touched last, as the paper they're written on. Then every one by name.
        let lately: Vec<_> = self
            .recent
            .iter()
            .filter(|n| !letters && n.saved_kind().is_none() && !n.is_letter())
            .take(LATELY)
            .map(|n| {
                let words = crate::notes_model::words_under(&n.title(), n.body());
                self.paper_card("lately", &n.id, &n.title(), &words, cx)
            })
            .collect();
        if !lately.is_empty() {
            out.push(guide_part(
                "Lately",
                None,
                pal,
                crate::components::grid(
                    lately,
                    theme::PAPER_CARD_PX,
                    guide_width(window),
                    theme::PAPER_GAP_PX,
                    false,
                ),
            ));
        }
        for (i, g) in groups.iter().enumerate() {
            out.push(self.note_names(
                format!("notes-{letters}-{}", g.heading),
                format!("notes-group-{i}"),
                Some(&g.heading),
                &g.rows,
                cx,
            ));
        }
        out
    }

    /// Notes by name, the latest first, with Show more when the list is long. `key` says
    /// which list it is, so each one remembers how far you've opened it.
    fn note_names(
        &self,
        key: String,
        id: String,
        heading: Option<&str>,
        rows: &[TitleRow],
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let pal = self.theme_mode.palette();
        let shown = self.notes.listed.get(&key).copied().unwrap_or(NAMES);
        // A few over is shown rather than hidden behind a press.
        let cut = rows.len() > shown + NAMES / 2;
        let first = if cut { &rows[..shown] } else { rows };
        let mut list = TitleList::new(id, pal, title_rows(first))
            .notes(self.go_handler(cx), self.go_menu_handler(cx));
        if let Some(h) = heading {
            list = list.heading(h.to_string());
        }
        if cut {
            list = list.on_more(cx.listener(move |this, _, _, cx| {
                this.notes.listed.insert(key.clone(), shown + MORE_NAMES);
                cx.notify();
            }));
        }
        list.into_any_element()
    }

    /// A note or letter page.
    pub(super) fn render_note_page(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let pal = self.theme_mode.palette();
        let Some(p) = self.notes.page.clone() else {
            let mut gone =
                NotePaper::new(pal).child(empty_state("This note isn't there any more.", pal));
            if let Some(input) = &self.edit_input {
                gone = gone.child(
                    self.inline_editor("missing-note-draft", input, cx)
                        .multi_line(true),
                );
            }
            return gone.into_any_element();
        };

        let editing_title = matches!(self.edit_target, Some(EditTarget::NoteTitle { .. }));
        let title_editor = if editing_title && let Some(input) = &self.edit_input {
            Some(
                self.inline_editor("note-title-editor", input, cx)
                    .style(theme::DISPLAY)
                    .hint("Enter to save")
                    .into_any_element(),
            )
        } else {
            None
        };
        if p.letter && self.notes.letter_view == 1 {
            return note_width(
                AgentSheet::new(pal, p.agent_text.clone().unwrap_or_default()),
                false,
            )
            .into_any_element();
        }
        let on_edit_title = (!editing_title).then(|| {
            Box::new(cx.listener(|this, _, window, cx| {
                this.keyboard_focus = false;
                this.begin_edit_note_title(window, cx);
            })) as crate::components::ClickHandler
        });
        let place = p.place.clone().map(|(name, target)| {
            (
                name,
                Box::new(cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                    this.keyboard_focus = false;
                    let to = match &target {
                        Target::Project(n) => Address::Project(n.clone(), false),
                        Target::Profile(n) => Address::Profile(n.clone(), ProfileView::Guide),
                        _ => return,
                    };
                    this.go_to(&to, How::Here, window, cx);
                })) as crate::components::ClickHandler,
            )
        });
        // A note is one page to write on; a letter keeps its dated parts.
        if !p.letter {
            let title = NoteTitle::new(pal, p.title.clone(), "")
                .editor(title_editor)
                .on_edit(on_edit_title)
                .place(place);
            return self.render_note_sheet(&p, title.into_any_element(), window, cx);
        }
        let mut paper = NotePaper::new(pal).child(
            NoteTitle::new(pal, p.title.clone(), p.line.clone())
                .editor(title_editor)
                .on_edit(on_edit_title)
                .place(place),
        );
        let editing_part = match self.edit_target {
            Some(EditTarget::NotePart { index: i, .. }) => self.edit_input.as_ref().map(|input| {
                (
                    if self.edit_conflict { usize::MAX } else { i },
                    self.inline_editor("note-part-editor", input, cx)
                        .multi_line(true)
                        .style(theme::read_text(self.settings.note_size))
                        .into_any_element(),
                )
            }),
            _ => None,
        };
        let parts: Vec<PartLook> = p
            .parts
            .iter()
            .map(|x| PartLook {
                date: x.date.clone(),
                text: x.text.clone(),
                images: x.images.clone(),
                sounds: x.sounds.clone(),
            })
            .collect();
        let displayed_id = p.id.clone();
        let displayed_parts: Vec<_> = p.parts.iter().map(|part| part.edit_key.clone()).collect();
        paper = paper.child(
            DatedParts::new(pal, parts, self.settings.note_size)
                .editing(editing_part)
                .on_write(Rc::new(cx.listener(
                    move |this, (i, line): &(usize, Option<usize>), window, cx| {
                        let displayed =
                            inline_core::NotePartEdit::capture(displayed_parts.iter().cloned(), *i);
                        let current = this
                            .notes
                            .page
                            .as_ref()
                            .filter(|note| note.id == displayed_id)
                            .and_then(|note| {
                                inline_core::NotePartEdit::capture(
                                    note.parts.iter().map(|part| part.edit_key.clone()),
                                    *i,
                                )
                            });
                        if current.is_none() || current != displayed {
                            this.push_toast(
                                "That entry changed. Select it again to edit the current text."
                                    .into(),
                                None,
                                None,
                                cx,
                            );
                            return;
                        }
                        this.keyboard_focus = false;
                        // What's open is saved first; if it can't be, you stay on it.
                        if !this.edit_conflict
                            && this.edit_target.is_some()
                            && !this.ready_to_leave(window, cx)
                        {
                            return;
                        }
                        this.begin_edit_note_part(*i, window, cx);
                        this.cursor_to_line(*line, window, cx);
                    },
                )))
                .on_link(Rc::new(cx.listener(|this, url: &str, _, cx| {
                    if let Err(e) = platform::open_url(url) {
                        this.push_toast(e, None, None, cx);
                    }
                })))
                .on_copy(Rc::new(cx.listener(|this, words: &str, _, cx| {
                    this.copy_words(words.to_string(), "Copied the prompt", cx);
                })))
                .on_open_image(Rc::new(cx.listener(|this, path: &str, _, cx| {
                    this.open_external(Path::new(path), cx);
                })))
                .on_play(
                    self.notes.playing.clone(),
                    Rc::new(cx.listener(|this, path: &str, _, cx| this.toggle_memo(path, cx))),
                ),
        );
        if !p.linked.is_empty() {
            paper = paper.child(self.linked_list("note-linked", &p.linked, cx));
        }
        paper.into_any_element()
    }

    /// The bar over a note: how the words look, how big they read, and what you can do with
    /// the whole note.
    pub(super) fn render_pen_bar(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let pal = self.theme_mode.palette();
        let p = self.notes.page.as_ref()?;
        let plain = p.letter && self.notes.letter_view == 1;
        let style = self.pen_input(cx).map_or(Pen::Text, |input| {
            let s = input.read(cx);
            markdown::style_at(&s.value(), s.cursor())
        });
        let mut bar = PenBar::new(pal, style);
        if !plain {
            bar = bar
                .on_pen(Rc::new(cx.listener(|this, pen: &Pen, window, cx| {
                    this.keyboard_focus = false;
                    this.use_pen(*pen, window, cx);
                })))
                .on_size(cx.listener(|this, by: &f32, _, cx| {
                    this.settings.note_size = (this.settings.note_size + by)
                        .clamp(theme::READ_MIN_PX, theme::READ_MAX_PX);
                    this.keep_tabs();
                    cx.notify();
                }));
            if !p.letter {
                bar = bar.on_marks(
                    self.settings.note_marks,
                    cx.listener(|this, on: &bool, _, cx| {
                        this.set_note_marks(*on, cx);
                        this.keep_tabs();
                    }),
                );
            }
        }
        let more = Button::new("note-more", "\u{2026}", pal)
            .kind(ButtonKind::Quiet)
            .tooltip("More", None)
            .on_click(cx.listener(|this, _, _, cx| {
                this.keyboard_focus = false;
                this.notes.menu_open = !this.notes.menu_open;
                this.notes.link_open = false;
                cx.notify();
            }));
        if p.letter {
            bar = bar.trailing(
                Segmented::new(
                    "letter-modes",
                    vec!["Letter".into(), "What agents see".into()],
                    self.notes.letter_view,
                    pal,
                )
                .on_select(cx.listener(|this, i: &usize, _, cx| {
                    this.keyboard_focus = false;
                    this.notes.letter_view = *i;
                    cx.notify();
                })),
            );
            if p.proposed {
                bar = bar.trailing(
                    Button::new("letter-send", "Send", pal)
                        .kind(ButtonKind::Main)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.keyboard_focus = false;
                            this.send_letter(cx);
                        })),
                );
            }
        } else {
            bar = bar
                .trailing(
                    Segmented::new(
                        "note-share",
                        vec!["Private".into(), "Shared".into()],
                        usize::from(p.shared),
                        pal,
                    )
                    .on_select(cx.listener(|this, i: &usize, _, cx| {
                        this.keyboard_focus = false;
                        this.set_note_shared(*i == 1, cx);
                    })),
                )
                .trailing(anchored(
                    self.notes.link_anchor.clone(),
                    Button::new("note-link", "Link\u{2026}", pal)
                        .kind(ButtonKind::Quiet)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.keyboard_focus = false;
                            this.open_link_panel(window, cx);
                        })),
                ));
        }
        bar = bar.trailing(anchored(self.notes.menu_anchor.clone(), more));
        Some(bar.into_any_element())
    }

    /// The text the writing bar works on: the part being edited, or what's being added.
    fn pen_input(&self, cx: &gpui::App) -> Option<Entity<InputState>> {
        // A note's page is one editor: the bar works on it.
        if let Some(b) = self
            .notes
            .body
            .as_ref()
            .filter(|b| Some(&b.id) == self.note_id().as_ref())
            && !matches!(self.edit_target, Some(EditTarget::NoteTitle { .. }))
        {
            return Some(b.input.clone());
        }
        if matches!(self.edit_target, Some(EditTarget::NotePart { .. })) && !self.edit_conflict {
            return self.edit_input.clone();
        }
        let adding = !self.notes.add_input.read(cx).value().is_empty();
        (self.edit_target.is_none() && adding).then(|| self.notes.add_input.clone())
    }

    /// Does what a button on the writing bar says. With nothing being written it starts on
    /// the last part.
    fn use_pen(&mut self, pen: Pen, window: &mut Window, cx: &mut Context<Self>) {
        if self.pen_input(cx).is_none() {
            if self.edit_target.is_some() && !self.ready_to_leave(window, cx) {
                return;
            }
            let last = self.notes.page.as_ref().map_or(0, |p| p.parts.len());
            self.begin_edit_note_part(last.saturating_sub(1), window, cx);
            self.cursor_to_line(Some(usize::MAX), window, cx);
        }
        let Some(input) = self.pen_input(cx) else {
            return;
        };
        input.update(cx, |s, cx| {
            let text = s.value().to_string();
            let sel = s
                .selected_text_range(true, window, cx)
                .map_or(0..0, |sel| sel.range);
            let sel = markdown::from_utf16(&text, sel.start)..markdown::from_utf16(&text, sel.end);
            let change = markdown::pen(&text, sel, pen);
            let range = markdown::to_utf16(&text, change.range.start)
                ..markdown::to_utf16(&text, change.range.end);
            s.replace_text_in_range(Some(range), &change.text, window, cx);
            let mut after = text;
            after.replace_range(change.range, &change.text);
            let (line, column) = markdown::spot(&after, change.cursor);
            s.set_cursor_position(Position::new(line, column), window, cx);
        });
        cx.notify();
    }

    /// Ctrl+B and Ctrl+I while writing.
    pub(super) fn pen_keys(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mods = ev.keystroke.modifiers;
        let pen = match ev.keystroke.key.as_str() {
            "b" => Pen::Bold,
            "i" => Pen::Italic,
            _ => return false,
        };
        let on_note = matches!(self.active_page, ActivePage::Note(_));
        // Only in the text being written: Ctrl+B in a search box isn't for the note.
        let writing_in_it = self
            .pen_input(cx)
            .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window));
        if !on_note || !mods.control || mods.alt || mods.shift || !writing_in_it {
            return false;
        }
        self.use_pen(pen, window, cx);
        true
    }

    /// Puts the cursor at the end of a line of what's being edited.
    fn cursor_to_line(&mut self, line: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(line), Some(input)) = (line, self.edit_input.clone()) else {
            return;
        };
        input.update(cx, |s, cx| {
            let text = s.value().to_string();
            let line = line.min(text.split('\n').count().saturating_sub(1));
            let end = text.split('\n').nth(line).map_or(0, |l| l.chars().count());
            s.set_cursor_position(Position::new(line as u32, end as u32), window, cx);
        });
    }

    pub(super) fn linked_list(
        &self,
        id: &'static str,
        rows: &[LinkRow],
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let pal = self.theme_mode.palette();
        let rows = rows
            .iter()
            .map(|r| TitleListRow {
                key: r.target.clone(),
                title: r.title.clone(),
                missing: r.missing,
                relink: r.relink.is_some(),
                removable: r.own,
            })
            .collect();
        TitleList::new(id, pal, rows)
            .heading("Linked")
            .on_open(Rc::new(cx.listener(|this, t: &str, window, cx| {
                this.keyboard_focus = false;
                this.open_link(t, window, cx);
            })))
            .on_relink(Rc::new(cx.listener(|this, t: &str, _, cx| {
                this.relink(t, cx);
            })))
            .on_remove(Rc::new(cx.listener(|this, t: &str, _, cx| {
                this.remove_link(t, cx);
            })))
            .into_any_element()
    }

    /// Notes, letters and links about a project or profile, under its page.
    pub(super) fn render_about(
        &self,
        target: &Target,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let pal = self.theme_mode.palette();
        let about = self.ensure_about(target);
        let mut out = Vec::new();
        for (id, heading, papers) in [
            ("about-notes", "Notes", &about.notes),
            ("about-letters", "Letters", &about.letters),
        ] {
            if papers.is_empty() {
                continue;
            }
            let (shown, rest) = papers.split_at(papers.len().min(crate::notes_model::PAPERS));
            let cards = shown
                .iter()
                .map(|p| self.paper_card(id, &p.id, &p.title, &p.text, cx))
                .collect();
            let mut body = vec![crate::components::grid(
                cards,
                theme::PAPER_CARD_PX,
                guide_width(window),
                theme::PAPER_GAP_PX,
                false,
            )];
            if !rest.is_empty() {
                let rows: Vec<TitleRow> = rest
                    .iter()
                    .map(|p| TitleRow {
                        id: p.id.clone(),
                        title: p.title.clone(),
                    })
                    .collect();
                body.push(self.note_names(format!("{id}-{target:?}"), id.into(), None, &rows, cx));
            }
            out.push(guide_part(
                heading,
                None,
                pal,
                crate::components::page_stack(body),
            ));
        }
        if !about.linked.is_empty() {
            out.push(self.linked_list("about-linked", &about.linked, cx));
        }
        out
    }

    /// Notes about the opened rule, for its last line.
    pub(super) fn item_notes(&self, id: &str) -> Vec<TitleRow> {
        if let Some((cached, rows)) = self.notes.item_notes.borrow().as_ref()
            && cached == id
        {
            return rows.clone();
        }
        let rows = notes_about_item(&self.vault, id);
        *self.notes.item_notes.borrow_mut() = Some((id.to_string(), rows.clone()));
        rows
    }

    /// The `…` menu and the `Link…` panel, over the window.
    pub(super) fn render_note_floats(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let pal = self.theme_mode.palette();
        if self.notes.menu_open {
            let items = self.menu_actions().into_iter().map(|(l, _)| l).collect();
            let menu = ActionMenu::new("note-menu", pal, items)
                .on_select(Rc::new(cx.listener(|this, i: &usize, window, cx| {
                    this.pick_menu(*i, window, cx);
                })))
                .into_any_element();
            let placed = float_at(
                "note-menu-float",
                self.notes.menu_anchor.get(),
                FloatAlign::Right,
                menu,
                window,
                cx,
            );
            return Some(dismiss_layer(
                "note-menu-layer",
                placed,
                cx.listener(|this, _, _, cx| {
                    this.notes.menu_open = false;
                    cx.notify();
                }),
            ));
        }
        if let Some((month, picked)) = self.notes.remind.clone() {
            let at_nine = |day: String| format!("{day} 09:00");
            let today = local_date_in(0);
            let panel = RemindPanel {
                palette: pal,
                month,
                picked,
                quick: vec![
                    ("Tomorrow, 09:00".into(), at_nine(local_date_in(1))),
                    ("Next Monday, 09:00".into(), at_nine(next_monday(&today))),
                ],
                today,
                time: self.notes.remind_time.clone(),
                on_pick: Rc::new(
                    cx.listener(|this, pick: &RemindPick, _, cx| this.remind_picked(pick, cx)),
                ),
            };
            let placed = float_at(
                "remind-float",
                self.notes.menu_anchor.get(),
                FloatAlign::Right,
                panel.into_any_element(),
                window,
                cx,
            );
            return Some(dismiss_layer(
                "remind-layer",
                placed,
                cx.listener(|this, _, _, cx| {
                    this.notes.remind = None;
                    cx.notify();
                }),
            ));
        }
        if self.notes.link_open {
            let query_empty = self.notes.link_input.read(cx).value().trim().is_empty();
            return Some(
                SearchPanel::new(
                    pal,
                    self.notes.link_input.clone(),
                    self.notes.link_anchor.get(),
                    query_empty,
                    self.notes.link_rows.iter().map(|p| p.row.clone()).collect(),
                    self.notes.link_selected,
                )
                .says(
                    "Type a title, or paste a web address or a path.",
                    "Nothing matches. Paste a web address or a full path to link it.",
                )
                .on_pick(cx.listener(|this, i: &usize, window, cx| {
                    this.pick_link(*i, window, cx);
                }))
                .on_dismiss(cx.listener(|this, _, window, cx| {
                    this.close_link_panel(window, cx);
                }))
                .into_any_element(),
            );
        }
        None
    }
}

fn title_rows(rows: &[TitleRow]) -> Vec<TitleListRow> {
    rows.iter()
        .map(|r| TitleListRow::plain(r.id.clone(), r.title.clone()))
        .collect()
}

/// The web address in a Windows `.url` shortcut (`URL=` under `[InternetShortcut]`).
pub(super) fn url_of_shortcut(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    if ext != "url" {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("URL="))
        .map(|u| u.trim().to_string())
        .find(|u| {
            let low = u.to_ascii_lowercase();
            low.starts_with("https://") || low.starts_with("http://")
        })
}

impl MainWindow {
    /// Record starts a voice memo for this note; Stop saves it next to the note.
    pub(super) fn toggle_recording(&mut self, note: &str, cx: &mut Context<Self>) {
        match crate::first_party::voice::recording(cx) {
            Some(r) if r.note == note => {
                let cache = self.vault.plugin_cache_dir(crate::first_party::voice::ID);
                crate::first_party::voice::stop(self.vault.clone(), cache, cx);
            }
            Some(_) => self.push_toast(
                "A memo is already recording for another note. Stop it first.".into(),
                None,
                None,
                cx,
            ),
            None => {
                if let Err(e) = crate::first_party::voice::start(note, cx) {
                    self.push_toast(e, None, None, cx);
                }
            }
        }
        cx.notify();
    }

    /// Turns Stop back into Play when the memo has played to its end.
    fn end_memo_after(&mut self, seconds: Option<f64>, cx: &mut Context<Self>) {
        let Some(length) = seconds.and_then(|s| std::time::Duration::try_from_secs_f64(s).ok())
        else {
            return;
        };
        let play = self.notes.plays;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(length).await;
            let _ = this.update(cx, |this, cx| {
                if this.notes.plays == play {
                    this.notes.playing = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Plays a memo in place, or stops it.
    pub(super) fn toggle_memo(&mut self, path: &str, cx: &mut Context<Self>) {
        let path = PathBuf::from(path);
        if self.notes.playing.as_ref() == Some(&path) {
            crate::platform::sound::stop();
            self.notes.playing = None;
        } else {
            match crate::platform::sound::play(&path) {
                Ok(()) => {
                    let length = inline_core::wav_seconds(&path);
                    self.notes.playing = Some(path);
                    self.notes.plays += 1;
                    self.end_memo_after(length, cx);
                }
                Err(e) => self.push_toast(e, None, None, cx),
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_shortcut_gives_its_address() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("Zed issue.url");
        std::fs::write(
            &p,
            "[{000214A0-0000-0000-C000-000000000046}]\r\nProp3=19,11\r\n[InternetShortcut]\r\nIDList=\r\nURL=https://github.com/zed-industries/zed/issues/1\r\n",
        )
        .unwrap();
        assert_eq!(
            url_of_shortcut(&p).as_deref(),
            Some("https://github.com/zed-industries/zed/issues/1")
        );
        let txt = dir.path().join("notes.txt");
        std::fs::write(&txt, "URL=https://example.com").unwrap();
        assert_eq!(url_of_shortcut(&txt), None);
    }
}
