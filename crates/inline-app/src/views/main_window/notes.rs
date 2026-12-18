//! The main window's Notes: the Notes tab, note and letter pages, the lists under project
//! and profile pages, `Link…`, and links made by dropping a file.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    AppContext, Context, Entity, ExternalPaths, IntoElement, KeyDownEvent, Subscription, Window,
    prelude::FluentBuilder,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{ImageInput, Target};

use super::{ActivePage, EditTarget, MainWindow};
use crate::clipboard::{self, CapturedImage};
use crate::components::{
    ActionMenu, AddBox, AgentSheet, Anchor, Button, ButtonKind, DatedParts, FloatAlign, KeyHandler,
    PageHeader, PartLook, PasteHandler, SearchPanel, SearchRow, Segmented, StrHandler, TitleList,
    TitleListRow, anchored, back_link, dismiss_layer, empty_state, float_at,
};
use crate::notes_model::{
    AboutLists, LinkOpen, LinkRow, NotePage, NotesModel, TitleRow, local_date_in, notes_about_item,
    remind_label,
};
use crate::platform;
use crate::theme;

const LINK_PLACEHOLDER: &str = "Search, or paste a web address or a path";
const NO_NOTES: &str = "No notes yet. New note starts one, or use Quick capture.";
const NO_LETTERS: &str = "No letters yet. A letter reaches every agent in a project or profile until one says it has read it.";

/// What the `…` menu on a note or letter page does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum MenuAction {
    Remind(i64),
    ClearRemind,
    OpenInEditor,
    SendAgain,
    Archive,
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
    /// Where the note page goes back to.
    back: ActivePage,
    /// 0 Letter, 1 What agents see.
    pub(super) letter_view: usize,
    add_input: Entity<InputState>,
    add_image: Option<CapturedImage>,
    /// The voice memo playing now.
    playing: Option<PathBuf>,
    /// Counts plays, so an earlier memo's end doesn't stop a later one's button.
    plays: u64,
    menu_open: bool,
    menu_anchor: Anchor,
    pub(super) link_open: bool,
    link_anchor: Anchor,
    link_input: Entity<InputState>,
    link_rows: Vec<LinkPick>,
    link_selected: usize,
    /// What's about the open project or profile page.
    about: AboutLists,
    about_of: Option<Target>,
    /// Notes about the opened rule, by its id.
    item_notes: RefCell<Option<(String, Vec<TitleRow>)>>,
    _subs: Vec<Subscription>,
}

impl NotesUi {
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
        NotesUi {
            model: NotesModel::default(),
            view: 0,
            page: None,
            back: ActivePage::Notes,
            letter_view: 0,
            add_input,
            add_image: None,
            playing: None,
            plays: 0,
            menu_open: false,
            menu_anchor: Anchor::default(),
            link_open: false,
            link_anchor: Anchor::default(),
            link_input,
            link_rows: Vec::new(),
            link_selected: 0,
            about: AboutLists::default(),
            about_of: None,
            item_notes: RefCell::new(None),
            _subs: vec![sub],
        }
    }

    /// A float of the notes pages is open (the `…` menu or `Link…`).
    pub(super) fn float_open(&self) -> bool {
        self.menu_open || self.link_open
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
        let loaded = {
            let _batch = self.vault.read_batch_with_profiles(&self.profiles_cache);
            NotePage::load(&self.vault, id)
        };
        match loaded {
            Ok(page) => {
                if !matches!(self.active_page, ActivePage::Note(_)) {
                    self.notes.back = match &self.active_page {
                        ActivePage::AgentView | ActivePage::Gallery => ActivePage::Profile,
                        ActivePage::ProjectAgent(n) => ActivePage::Project(n.clone()),
                        p => p.clone(),
                    };
                }
                if page.letter && self.notes.back == ActivePage::Notes {
                    self.notes.view = 1;
                }
                self.notes.add_image = None;
                self.notes
                    .add_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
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
    fn leave_page_state(&mut self) {
        self.cancel_edit_silent();
        self.menu_open = false;
        self.search_open = false;
        self.open_fix = None;
        self.notes.menu_open = false;
        self.notes.link_open = false;
        self.copied = false;
        self.scroll_handle.set_offset(gpui::Point::default());
    }

    /// `← Notes`, or back to the page the note was opened from.
    pub(super) fn note_back(&mut self, cx: &mut Context<Self>) {
        match self.notes.back.clone() {
            ActivePage::Home => self.go_home(cx),
            ActivePage::Project(n) | ActivePage::ProjectAgent(n) => self.open_project(&n, cx),
            ActivePage::Profile | ActivePage::Gallery | ActivePage::AgentView => {
                self.leave_page_state();
                self.load_about(cx);
                self.active_page = ActivePage::Profile;
                cx.notify();
            }
            _ => self.open_notes_tab(None, cx),
        }
    }

    fn back_label(&self) -> String {
        match &self.notes.back {
            ActivePage::Home => "Home".into(),
            ActivePage::Project(_) | ActivePage::ProjectAgent(_) => self
                .project
                .as_ref()
                .map(|m| m.title.clone())
                .unwrap_or_else(|| "Back".into()),
            ActivePage::Profile | ActivePage::Gallery | ActivePage::AgentView => {
                self.page.title.clone()
            }
            _ if self.notes.view == 1 => "Letters".into(),
            _ => "Notes".into(),
        }
    }

    /// Reloads whatever notes the open page shows, after a save or a change on disk.
    pub(super) fn reload_notes(&mut self, cx: &mut Context<Self>) {
        *self.notes.item_notes.borrow_mut() = None;
        match self.active_page.clone() {
            ActivePage::Notes => self.notes.model = NotesModel::load(&self.vault),
            ActivePage::Note(id) => {
                let _batch = self.vault.read_batch_with_profiles(&self.profiles_cache);
                self.notes.page = NotePage::load(&self.vault, &id).ok();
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
        if self.notes.add_image.is_some() || self.edit_target.is_some() {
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
        let Some((id, title)) = self
            .notes
            .page
            .as_ref()
            .map(|p| (p.id.clone(), p.title.clone()))
        else {
            return;
        };
        self.start_editor(
            EditTarget::NoteTitle {
                id,
                expected: title.clone(),
            },
            title,
            false,
            window,
            cx,
        );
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
                None => {
                    out.push(("Remind me tomorrow".to_string(), MenuAction::Remind(1)));
                    out.push(("Remind me next week".to_string(), MenuAction::Remind(7)));
                }
            }
            out.push(("Open in editor".to_string(), MenuAction::OpenInEditor));
        }
        out.push(("Archive".to_string(), MenuAction::Archive));
        out
    }

    fn pick_menu(&mut self, i: usize, cx: &mut Context<Self>) {
        self.notes.menu_open = false;
        let Some((_, action)) = self.menu_actions().into_iter().nth(i) else {
            cx.notify();
            return;
        };
        let Some(id) = self.note_id() else {
            return;
        };
        match action {
            MenuAction::Remind(days) => {
                let r = self
                    .vault
                    .set_note_remind(&format!("id:{id}"), Some(&local_date_in(days)));
                self.saved(r, cx);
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
                    self.note_back(cx);
                    self.saved(Ok(saved), cx);
                }
                Err(e) => self.push_toast(e.to_string(), None, None, cx),
            },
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
                profile: String::new(),
                profile_title: place.to_string(),
                section: String::new(),
                item_id: None,
                text,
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
                            profile: h.profile.clone(),
                            profile_title: place.to_string(),
                            section: h.section,
                            item_id: Some(id.clone()),
                            text: h.text,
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
            LinkOpen::Profile(p) => self.navigate_to(&p, true, cx),
            LinkOpen::Project(p) => self.open_project(&p, cx),
            LinkOpen::Url(u) => self.open_external(Path::new(&u), cx),
            LinkOpen::File(f) => self.open_external(&f, cx),
            LinkOpen::Nothing => {}
        }
    }

    fn open_external(&mut self, path: &Path, cx: &mut Context<Self>) {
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
                self.navigate_to(&name, true, cx);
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
        if self.notes.menu_open {
            self.notes.menu_open = false;
            cx.notify();
            return true;
        }
        match self.active_page {
            ActivePage::Note(_) => {
                self.note_back(cx);
                true
            }
            ActivePage::Notes => {
                self.go_home(cx);
                true
            }
            _ => false,
        }
    }

    // ---- Rendering -----------------------------------------------------------------------

    /// The Notes tab.
    pub(super) fn render_notes_tab(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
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
        .tooltip("Quick capture", Some("Ctrl+N"))
        .on_click(cx.listener(|this, _, _, cx| {
            this.keyboard_focus = false;
            this.open_capture_here(cx);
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
        let open = self.open_note_handler(cx);
        for (i, g) in groups.iter().enumerate() {
            out.push(
                TitleList::new(format!("notes-group-{i}"), pal, title_rows(&g.rows))
                    .heading(g.heading.clone())
                    .on_open(open.clone())
                    .into_any_element(),
            );
        }
        out
    }

    fn open_note_handler(&self, cx: &mut Context<Self>) -> StrHandler {
        Rc::new(cx.listener(|this, id: &str, window, cx| {
            this.keyboard_focus = false;
            this.open_note(id, window, cx);
        }))
    }

    /// A note or letter page.
    pub(super) fn render_note_page(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let pal = self.theme_mode.palette();
        let Some(p) = self.notes.page.clone() else {
            let mut out = vec![empty_state("This note isn't there any more.", pal)];
            if let Some(input) = &self.edit_input {
                out.push(
                    self.inline_editor("missing-note-draft", input, cx)
                        .multi_line(true)
                        .into_any_element(),
                );
            }
            return out;
        };
        let mut out = vec![back_link(
            self.back_label(),
            pal,
            Box::new(cx.listener(|this, _, _, cx| {
                this.keyboard_focus = false;
                this.note_back(cx);
            })),
        )];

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
        let on_edit_title = (!editing_title).then(|| {
            Box::new(cx.listener(|this, _, window, cx| {
                this.keyboard_focus = false;
                this.begin_edit_note_title(window, cx);
            })) as crate::components::ClickHandler
        });
        let mut header = PageHeader::new(pal, p.title.clone())
            .title_editor(title_editor)
            .on_edit_title(on_edit_title)
            .when(p.line.clone());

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
            header = header.trailing(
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
                header = header.trailing(
                    Button::new("letter-send", "Send", pal)
                        .kind(ButtonKind::Main)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.keyboard_focus = false;
                            this.send_letter(cx);
                        })),
                );
            }
        } else {
            header = header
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
        header = header.trailing(anchored(self.notes.menu_anchor.clone(), more));
        out.push(header.into_any_element());

        if p.letter && self.notes.letter_view == 1 {
            out.push(
                AgentSheet::new(pal, p.agent_text.clone().unwrap_or_default()).into_any_element(),
            );
            return out;
        }

        let editing_part = match self.edit_target {
            Some(EditTarget::NotePart { index: i, .. }) => self.edit_input.as_ref().map(|input| {
                (
                    if self.edit_conflict { usize::MAX } else { i },
                    self.inline_editor("note-part-editor", input, cx)
                        .multi_line(true)
                        .into_any_element(),
                )
            }),
            _ => None,
        };
        let note_id = p.id.clone();
        let add_box = (!p.letter).then(|| {
            let input = self.notes.add_input.clone();
            let on_key: KeyHandler = Rc::new(move |ev: &KeyDownEvent, window, cx| {
                let k = &ev.keystroke;
                if k.key == "enter" && k.modifiers.shift && !k.modifiers.control {
                    input.update(cx, |s, cx| s.insert("\n", window, cx));
                    return true;
                }
                false
            });
            let weak = cx.entity().downgrade();
            let note_id_at_paste = p.id.clone();
            let on_paste: PasteHandler = Rc::new(move |_, cx| {
                if !platform::clipboard_has_image() {
                    return false;
                }
                let weak = weak.clone();
                let target_note = note_id_at_paste.clone();
                cx.spawn(async move |cx| {
                    let img = cx
                        .background_executor()
                        .spawn(async move { clipboard::read_pasted_image() })
                        .await;
                    if let Some(img) = img {
                        let _ = weak.update(cx, |this, cx| {
                            if this.note_id().as_deref() == Some(target_note.as_str()) {
                                this.notes.add_image = Some(img);
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
                true
            });
            AddBox::new(
                pal,
                self.notes.add_input.clone(),
                self.notes.add_image.as_ref().map(|i| i.preview()),
            )
            .on_submit(Box::new(
                cx.listener(|this, _, window, cx| this.add_entry(window, cx)),
            ))
            .on_key(on_key)
            .on_paste(on_paste)
            .on_drop_image(Box::new(cx.listener(|this, _, _, cx| {
                this.notes.add_image = None;
                cx.notify();
            })))
            .when(self.voice_on(), |b| {
                let here =
                    crate::first_party::voice::recording(cx).is_some_and(|r| r.note == note_id);
                let id = note_id.clone();
                b.record(
                    if here { "Stop" } else { "Record" },
                    Box::new(cx.listener(move |this, _, _, cx| this.toggle_recording(&id, cx))),
                )
            })
            .into_any_element()
        });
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
        out.push(
            DatedParts::new(pal, parts)
                .editing(editing_part)
                .last(add_box)
                .on_edit(Rc::new(cx.listener(move |this, i: &usize, window, cx| {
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
                            "That entry changed. Select it again to edit the current text.".into(),
                            None,
                            None,
                            cx,
                        );
                        return;
                    }
                    this.keyboard_focus = false;
                    this.begin_edit_note_part(*i, window, cx);
                })))
                .on_open_image(Rc::new(cx.listener(|this, path: &str, _, cx| {
                    this.open_external(Path::new(path), cx);
                })))
                .on_play(
                    self.notes.playing.clone(),
                    Rc::new(cx.listener(|this, path: &str, _, cx| this.toggle_memo(path, cx))),
                )
                .into_any_element(),
        );
        if !p.linked.is_empty() {
            out.push(self.linked_list("note-linked", &p.linked, cx));
        }
        out
    }

    fn linked_list(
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

    /// `Letters`, `Notes` and `Linked` under a project or profile page's sheet.
    pub(super) fn render_about(
        &self,
        target: &Target,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let pal = self.theme_mode.palette();
        let about = self.ensure_about(target);
        let open = self.open_note_handler(cx);
        let mut out = Vec::new();
        for (id, heading, rows) in [
            ("about-letters", "Letters", &about.letters),
            ("about-notes", "Notes", &about.notes),
        ] {
            if !rows.is_empty() {
                out.push(
                    TitleList::new(id, pal, title_rows(rows))
                        .heading(heading)
                        .on_open(open.clone())
                        .into_any_element(),
                );
            }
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
                .on_select(Rc::new(cx.listener(|this, i: &usize, _, cx| {
                    this.pick_menu(*i, cx);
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
                .for_links(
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
    fn toggle_recording(&mut self, note: &str, cx: &mut Context<Self>) {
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
    fn toggle_memo(&mut self, path: &str, cx: &mut Context<Self>) {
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
