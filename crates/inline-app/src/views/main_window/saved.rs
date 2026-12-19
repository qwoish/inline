use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, PathPromptOptions, SharedString, Window,
};
use gpui_component::input::InputState;
use inline_core::{ImageInput, NewSaved, Note, NotePart, Saved, SavedKind, Target};

use super::{ActivePage, MainWindow};
use crate::components::saved::{
    SavedDetails, saved_actions, saved_button, saved_button_kind, saved_detail_title, saved_error,
    saved_input, saved_multiline, saved_muted, saved_pasted_preview, saved_picture, saved_surface,
    saved_text, saved_url_link,
};
use crate::components::{
    Button, ButtonKind, Hero, PageTop, Segmented, StrHandler, TileFace, Wall, WallTile,
    at_the_edges, empty_state, page_stack,
};
use crate::model::display_author;
use crate::theme;

#[derive(Default)]
pub(super) struct SavedUi {
    /// 0 everything, 1 pictures, 2 websites.
    pub index: usize,
    /// Only what's about this profile or project, by its name on the page.
    about: Option<String>,
    selected: Option<String>,
    editor: Option<SavedEditor>,
    entries: Vec<SavedEntryView>,
    confirm_remove: Option<String>,
    thumb_gen: u64,
}

#[derive(Clone)]
struct SavedEntryView {
    note: Note,
    about_heading: (bool, String),
    parts: Vec<NotePart>,
    first_image: Option<PathBuf>,
    thumb_path: Option<PathBuf>,
    by_label: String,
}

struct SavedEditor {
    kind: SavedKind,
    address: Entity<InputState>,
    screenshot_path: Entity<InputState>,
    title: Entity<InputState>,
    body: Entity<InputState>,
    about: Entity<InputState>,
    original: Option<Note>,
    error: Option<String>,
    conflict: bool,
    pasted: Option<crate::clipboard::CapturedImage>,
}

impl SavedUi {
    pub(super) fn has_draft(&self) -> bool {
        self.editor.is_some()
    }

    pub(super) fn selected_id(&self) -> Option<&str> {
        self.selected.as_deref()
    }
}

impl MainWindow {
    pub(super) fn can_paste_saved(&self) -> bool {
        !self.search_open
            && !self.inbox_open
            && self.edit_input.is_none()
            && self.project_editor.is_none()
            && self.gallery.add_image.is_none()
            && !self.saved.has_draft()
            && (self.active_page != ActivePage::Workflows || !self.workflows.has_draft())
            && matches!(
                self.active_page,
                ActivePage::Home
                    | ActivePage::Saved
                    | ActivePage::Notes
                    | ActivePage::Profile
                    | ActivePage::Gallery
                    | ActivePage::AgentView
                    | ActivePage::Workflows
                    | ActivePage::Project(_)
                    | ActivePage::ProjectAgent(_)
            )
    }

    fn capture_about(&self) -> Option<String> {
        match &self.active_page {
            ActivePage::Project(name) | ActivePage::ProjectAgent(name) => {
                Some(format!("project:{name}"))
            }
            ActivePage::Profile
            | ActivePage::Gallery
            | ActivePage::AgentView
            | ActivePage::Workflows => Some(format!("profile:{}", self.page.profile_name)),
            _ => None,
        }
    }

    fn set_saved_draft_about(
        &self,
        about: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (Some(editor), Some(about)) = (&self.saved.editor, about) {
            editor
                .about
                .update(cx, |input, cx| input.set_value(about, window, cx));
        }
    }

    pub(super) fn paste_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.active_page.clone();
        let profile = self.page.profile_name.clone();
        let about = self.capture_about();
        cx.spawn_in(window, async move |this, cx| {
            let (url, image) = cx
                .background_executor()
                .spawn(async {
                    let url = crate::clipboard::read_pasted_url();
                    let image = if url.is_none() {
                        crate::clipboard::read_pasted_image()
                    } else {
                        None
                    };
                    (url, image)
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                if view.active_page != page
                    || view.page.profile_name != profile
                    || !view.can_paste_saved()
                    || (url.is_none() && image.is_none())
                {
                    return;
                }
                if matches!(view.active_page, ActivePage::Profile | ActivePage::Gallery)
                    && let Some(image) = &image
                {
                    view.begin_add_photo(image.clone(), window, cx);
                    return;
                }
                view.open_saved_tab(None, cx);
                let kind = if image.is_some() {
                    SavedKind::Picture
                } else {
                    SavedKind::Website
                };
                view.begin_saved_editor(kind, None, url, window, cx);
                view.set_saved_draft_about(about, window, cx);
                if let Some(editor) = &mut view.saved.editor {
                    editor.pasted = image;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn drop_saved_file(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.saved.has_draft() {
            return false;
        }
        let about = self.capture_about();
        if let Some(url) = super::notes::url_of_shortcut(path) {
            self.open_saved_tab(None, cx);
            self.begin_saved_editor(SavedKind::Website, None, Some(url), window, cx);
            self.set_saved_draft_about(about, window, cx);
            return true;
        }
        if !super::gallery::is_image_file(path) {
            return false;
        }
        self.open_saved_tab(None, cx);
        self.begin_saved_editor(
            SavedKind::Picture,
            None,
            Some(path.to_string_lossy().into_owned()),
            window,
            cx,
        );
        self.set_saved_draft_about(about, window, cx);
        true
    }

    pub(super) fn open_saved_tab(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        self.home.saved = self.vault.saved_items();
        self.rebuild_saved_entries();
        if let Some(id) = id {
            self.saved.selected = Some(id.to_owned());
            // Something picked by name shows whatever was filtered before.
            self.saved.index = 0;
            self.saved.about = None;
        }
        self.saved.confirm_remove = None;
        self.active_page = ActivePage::Saved;
        self.search_open = false;
        self.inbox_open = false;
        self.profile_add_open = false;
        self.ensure_saved_thumbs(cx);
        cx.notify();
    }

    pub(super) fn rebuild_saved_entries(&mut self) {
        let profile_titles: std::collections::HashMap<&str, String> = self
            .profiles_cache
            .iter()
            .map(|p| (p.name.as_str(), p.title()))
            .collect();
        self.saved.entries = self
            .home
            .saved
            .iter()
            .map(|note| {
                let about_heading = match note.about() {
                    Some(Target::Profile(p)) => (
                        false,
                        profile_titles
                            .get(p.as_str())
                            .cloned()
                            .unwrap_or_else(|| self.vault.profile_title(&p)),
                    ),
                    Some(Target::Project(p)) => (
                        false,
                        self.projects_cache
                            .iter()
                            .find(|x| x.name == p)
                            .map_or(p, |x| x.title()),
                    ),
                    _ => (true, "Other".into()),
                };
                let parts = self.vault.note_parts(note);
                let first_image = parts
                    .iter()
                    .flat_map(|part| part.images.iter())
                    .next()
                    .cloned();
                let thumb_path = first_image
                    .as_ref()
                    .map(|p| self.thumbs.lookup(p).unwrap_or_else(|| p.clone()));
                let by_label = display_author(note.by());
                SavedEntryView {
                    note: note.clone(),
                    about_heading,
                    parts,
                    first_image,
                    thumb_path,
                    by_label,
                }
            })
            .collect();
        if let Some(ref sel) = self.saved.selected
            && !self.saved.entries.iter().any(|e| &e.note.id == sel)
        {
            self.saved.selected = None;
        }
        if let Some(ref cid) = self.saved.confirm_remove
            && !self.saved.entries.iter().any(|e| &e.note.id == cid)
        {
            self.saved.confirm_remove = None;
        }
    }

    /// The small copy of a saved thing's picture.
    pub(super) fn saved_picture(&self, id: &str) -> Option<PathBuf> {
        let entry = self.saved.entries.iter().find(|e| e.note.id == id)?;
        entry.thumb_path.clone()
    }

    pub(super) fn newest_saved_picture(&self) -> Option<PathBuf> {
        let newest = self
            .saved
            .entries
            .iter()
            .filter(|e| e.note.saved_kind() == Some(SavedKind::Picture))
            .max_by(|a, b| a.note.id.cmp(&b.note.id))?;
        newest.thumb_path.clone()
    }

    /// Starts decoding Saved's small pictures without showing them, so the page opens whole.
    /// Only small copies already made: a full photo isn't worth holding for a page not open.
    pub(super) fn warm_saved(&mut self, cx: &mut Context<Self>) {
        const WARM: usize = 48;
        if self.saved.entries.is_empty() {
            self.home.saved = self.vault.saved_items();
            self.rebuild_saved_entries();
        }
        for e in self.saved.entries.iter().take(WARM) {
            if let (Some(t), Some(orig)) = (&e.thumb_path, &e.first_image)
                && t != orig
            {
                let _ = cx.fetch_asset::<gpui::ImgResourceLoader>(&gpui::Resource::Path(
                    t.as_path().into(),
                ));
            }
        }
    }

    pub(super) fn ensure_saved_thumbs(&mut self, cx: &mut Context<Self>) {
        let missing: Vec<PathBuf> = self
            .saved
            .entries
            .iter()
            .filter_map(|e| {
                let img = e.first_image.as_ref()?;
                let cur = e.thumb_path.as_ref()?;
                (cur == img && img.is_file()).then(|| img.clone())
            })
            .collect();
        if missing.is_empty() {
            return;
        }
        self.saved.thumb_gen += 1;
        let generation = self.saved.thumb_gen;
        let thumbs = self.thumbs.clone();
        cx.spawn(async move |this, cx| {
            let built = cx
                .background_executor()
                .spawn(async move { thumbs.ensure_all(&missing) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.saved.thumb_gen == generation {
                    for entry in &mut view.saved.entries {
                        if let Some(ref img) = entry.first_image
                            && let Some(t) = built.get(img)
                        {
                            entry.thumb_path = Some(t.clone());
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn refresh_saved_media(&mut self, cx: &mut Context<Self>) {
        self.rebuild_saved_entries();
        if self.active_page == ActivePage::Gallery {
            self.ensure_gallery_thumbs(cx);
        } else if self.active_page == ActivePage::Saved {
            self.ensure_saved_thumbs(cx);
        }
        self.recent = self.vault.recent_notes(super::RECENT);
        cx.notify();
    }

    fn selected_saved(&self) -> Option<&SavedEntryView> {
        let selected = if self.active_page == ActivePage::Gallery {
            self.selected_photo()
                .filter(|p| p.is_saved)
                .map(|p| p.item_id)
        } else {
            self.saved.selected.clone()
        }?;
        self.saved
            .entries
            .iter()
            .find(|entry| entry.note.id == selected)
    }

    /// What the wall shows, newest first.
    fn shown_saved(&self) -> Vec<&SavedEntryView> {
        let about = self.saved.about.as_ref();
        let mut shown: Vec<&SavedEntryView> = self
            .saved
            .entries
            .iter()
            .filter(|e| match self.saved.index {
                1 => e.note.saved_kind() == Some(SavedKind::Picture),
                2 => e.note.saved_kind() == Some(SavedKind::Website),
                _ => true,
            })
            .filter(|e| about.is_none_or(|a| &e.about_heading.1 == a))
            .collect();
        shown.sort_by(|a, b| b.note.id.cmp(&a.note.id));
        shown
    }

    fn visible_saved_ids(&self) -> Vec<String> {
        self.shown_saved()
            .iter()
            .map(|e| e.note.id.clone())
            .collect()
    }

    /// The newest picture kept about a place, and everything else kept about it.
    pub(super) fn saved_about(&self, target: &Target) -> (Option<Hero>, Vec<WallTile>) {
        let mut about: Vec<&SavedEntryView> = self
            .saved
            .entries
            .iter()
            .filter(|e| e.note.about().as_ref() == Some(target))
            .collect();
        about.sort_by(|a, b| b.note.id.cmp(&a.note.id));
        let first = about
            .iter()
            .position(|e| e.note.saved_kind() == Some(SavedKind::Picture));
        let hero = first.map(|i| about.remove(i)).and_then(|e| {
            let path = e.first_image.clone()?;
            Some(Hero {
                id: e.note.id.clone(),
                name: e.note.title(),
                shape: crate::thumbs::shape(e.thumb_path.as_ref().unwrap_or(&path)),
                path,
            })
        });
        (hero, about.into_iter().map(saved_tile).collect())
    }

    /// Small copies of the newest pictures kept about a place, up to three, for its tile.
    pub(super) fn place_pictures(&self, target: &Target) -> Vec<PathBuf> {
        let mut about: Vec<&SavedEntryView> = self
            .saved
            .entries
            .iter()
            .filter(|e| {
                e.note.saved_kind() == Some(SavedKind::Picture)
                    && e.note.about().as_ref() == Some(target)
            })
            .collect();
        about.sort_by(|a, b| b.note.id.cmp(&a.note.id));
        about
            .into_iter()
            .filter_map(|e| e.thumb_path.clone().or_else(|| e.first_image.clone()))
            .take(3)
            .collect()
    }

    pub(super) fn open_saved_image(&self) -> Option<PathBuf> {
        self.selected_saved()?.first_image.clone()
    }

    pub(super) fn close_saved(&mut self) {
        self.saved.selected = None;
        self.saved.confirm_remove = None;
    }

    pub(super) fn step_saved(&mut self, delta: isize, cx: &mut Context<Self>) {
        let ids = self.visible_saved_ids();
        let n = ids.len();
        if n == 0 {
            return;
        }
        let next = match self
            .saved
            .selected
            .as_deref()
            .and_then(|id| ids.iter().position(|x| x == id))
        {
            Some(i) => ((i as isize + delta).rem_euclid(n as isize)) as usize,
            None => 0,
        };
        self.saved.selected = Some(ids[next].clone());
        self.saved.confirm_remove = None;
        cx.notify();
    }

    pub(super) fn begin_saved_editor(
        &mut self,
        kind: SavedKind,
        original: Option<Note>,
        input: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saved.has_draft() {
            return;
        }
        let make = |value: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(value, window, cx);
                input
            })
        };
        let title = original.as_ref().map(Note::title).unwrap_or_default();
        let about = original
            .as_ref()
            .and_then(Note::about)
            .map(|target| target.to_string())
            .unwrap_or_default();
        let body = original.as_ref().map(Note::saved_note).unwrap_or_default();
        let kind = original.as_ref().and_then(Note::saved_kind).unwrap_or(kind);
        let address = input
            .or_else(|| original.as_ref().and_then(Note::saved_url))
            .unwrap_or_default();
        let address_input = make(address, window, cx);
        let title_input = make(title, window, cx);
        if original.is_some() {
            title_input.update(cx, |s, cx| s.focus(window, cx));
        } else {
            address_input.update(cx, |s, cx| s.focus(window, cx));
        }
        let editor = SavedEditor {
            kind,
            address: address_input,
            screenshot_path: make(String::new(), window, cx),
            title: title_input,
            body: cx.new(|cx| {
                let mut input = InputState::new(window, cx).auto_grow(2, 10);
                input.set_value(body, window, cx);
                input
            }),
            about: make(about, window, cx),
            original,
            error: None,
            conflict: false,
            pasted: None,
        };
        self.saved.editor = Some(editor);
        cx.notify();
    }

    fn browse_saved_image(
        &mut self,
        for_screenshot: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.file_picker_allowed || self.saved.editor.is_none() {
            return;
        }
        let reply = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(if for_screenshot {
                "Choose a screenshot".into()
            } else {
                "Choose a picture".into()
            }),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = reply.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |view, window, cx| {
                let Some(editor) = &mut view.saved.editor else {
                    return;
                };
                let value = path.to_string_lossy().into_owned();
                if for_screenshot {
                    editor
                        .screenshot_path
                        .update(cx, |s, cx| s.set_value(value, window, cx));
                } else {
                    editor.pasted = None;
                    editor
                        .address
                        .update(cx, |s, cx| s.set_value(value, window, cx));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reload_saved_edit_latest(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.saved.editor else {
            return;
        };
        let Some(id) = editor.original.as_ref().map(|n| n.id.clone()) else {
            editor.conflict = false;
            editor.error = None;
            cx.notify();
            return;
        };
        match self.vault.find_note(&format!("id:{id}")) {
            Ok(latest) => {
                editor.original = Some(latest);
                editor.conflict = false;
                editor.error = None;
                self.push_toast(
                    "Loaded the latest version. Click Save to apply your changes.".into(),
                    None,
                    None,
                    cx,
                );
            }
            Err(_) => {
                editor.original = None;
                editor.conflict = false;
                editor.error = Some(
                    "That saved item was removed. Click Save to save your draft as new.".into(),
                );
            }
        }
        cx.notify();
    }

    pub(super) fn dismiss_saved(&mut self, cx: &mut Context<Self>) -> bool {
        if self.saved.editor.take().is_some() {
            cx.notify();
            return true;
        }
        if self.saved.selected.take().is_some() {
            self.saved.confirm_remove = None;
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn save_from_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.saved.editor else {
            return;
        };
        let address = editor.address.read(cx).value().trim().to_string();
        let title = editor.title.read(cx).value().to_string();
        let body = editor.body.read(cx).value().to_string();
        let about = editor.about.read(cx).value().trim().to_string();
        let about = (!about.is_empty()).then_some(about);
        let kind = editor.kind;
        let result = if let Some(original) = &editor.original {
            let url =
                (original.saved_kind() == Some(SavedKind::Website)).then_some(address.as_str());
            self.vault
                .edit_saved(original, &title, &body, about.as_deref(), url)
        } else {
            let picture = kind == SavedKind::Picture;
            self.vault.save_item(NewSaved {
                title: Some(title),
                body,
                about,
                share: Some(false),
                image: if let Some(image) = &editor.pasted {
                    Some(ImageInput::Bytes(image.to_vec()))
                } else {
                    let path = if picture {
                        address.clone()
                    } else {
                        editor.screenshot_path.read(cx).value().trim().to_string()
                    };
                    (!path.is_empty()).then(|| ImageInput::Path(PathBuf::from(path)))
                },
                url: (!picture).then_some(address),
            })
        };
        match result {
            Ok(saved) => {
                self.saved.index = 0;
                self.saved.about = None;
                self.saved.editor = None;
                self.saved.selected = Some(saved.id.clone());
                self.saved_write(Ok(saved), cx);
            }
            Err(inline_core::Error::Conflict(msg)) => {
                if let Some(editor) = &mut self.saved.editor {
                    editor.error = Some(msg);
                    editor.conflict = true;
                }
                self.reload_from_vault(cx);
                cx.notify();
            }
            Err(error) => {
                if let Some(editor) = &mut self.saved.editor {
                    editor.error = Some(error.to_string());
                    editor.conflict = false;
                }
                cx.notify();
            }
        }
    }

    pub(super) fn remove_saved_click(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.active_page == ActivePage::Gallery {
            self.remove_selected_photo(cx);
            return;
        }
        if self.saved.confirm_remove.as_deref() != Some(id) {
            let owned = id.to_string();
            self.saved.confirm_remove = Some(owned.clone());
            cx.notify();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(theme::REMOVE_CONFIRM_MS))
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.saved.confirm_remove.as_deref() == Some(owned.as_str()) {
                        view.saved.confirm_remove = None;
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        self.saved.confirm_remove = None;
        let ids = self.visible_saved_ids();
        let next_sel = ids.iter().position(|x| x == id).and_then(|i| {
            let rem: Vec<&String> = ids.iter().filter(|x| x.as_str() != id).collect();
            rem.get(i).or_else(|| rem.last()).map(|s| (*s).clone())
        });
        let result = self.vault.archive_note(&format!("id:{id}"), true);
        if result.is_ok() {
            self.saved.selected = next_sel;
        }
        self.saved_write(result, cx);
    }

    fn saved_write(&mut self, result: inline_core::Result<Saved>, cx: &mut Context<Self>) {
        match result {
            Ok(saved) => {
                if saved.op.is_some() {
                    self.reload_from_vault(cx);
                }
                self.push_toast(
                    saved.message,
                    saved.op.as_ref().map(|_| "Undo".into()),
                    saved.op,
                    cx,
                );
            }
            Err(error) => self.push_toast(error.to_string(), None, None, cx),
        }
    }

    pub(super) fn render_saved(&self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.theme_mode.palette();
        let switch = Segmented::new(
            "saved-modes",
            vec!["Everything".into(), "Pictures".into(), "Websites".into()],
            self.saved.index,
            pal,
        )
        .keyboard()
        .on_select(cx.listener(|this, index: &usize, _, cx| {
            if this.saved.editor.is_none() {
                this.saved.index = *index;
                this.close_saved();
                cx.notify();
            }
        }));
        let mut top = PageTop::new(pal, "Saved").beside(switch);
        let abouts: std::collections::BTreeSet<(bool, &str)> = self
            .saved
            .entries
            .iter()
            .map(|e| (e.about_heading.0, e.about_heading.1.as_str()))
            .collect();
        if abouts.len() > 1 {
            for (i, (_, name)) in abouts.into_iter().enumerate() {
                let on = self.saved.about.as_deref() == Some(name);
                let pick = (!on).then(|| name.to_string());
                top = top.beside(
                    Button::new(
                        gpui::ElementId::NamedInteger("saved-about".into(), i as u64),
                        name.to_string(),
                        pal,
                    )
                    .kind(ButtonKind::Quiet)
                    .selected(on)
                    .keyboard()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.saved.about = pick.clone();
                        this.close_saved();
                        cx.notify();
                    })),
                );
            }
        }
        let top = top.child(
            Button::new("add-saved", "Add", pal)
                .keyboard()
                .kind(ButtonKind::Main)
                .on_click(cx.listener(|this, _, window, cx| {
                    let kind = if this.saved.index == 1 {
                        SavedKind::Picture
                    } else {
                        SavedKind::Website
                    };
                    this.begin_saved_editor(kind, None, None, window, cx)
                })),
        );
        let mut out = vec![top.into_any_element()];
        if let Some(editor) = &self.saved.editor {
            let mut fields = Vec::new();
            if editor.original.is_none() {
                fields.push(saved_actions(vec![
                    Segmented::new(
                        "saved-editor-kind",
                        vec!["Website".into(), "Thing I like".into()],
                        usize::from(editor.kind == SavedKind::Picture),
                        pal,
                    )
                    .keyboard()
                    .on_select(cx.listener(|this, idx: &usize, _, cx| {
                        if let Some(editor) = &mut this.saved.editor {
                            editor.kind = if *idx == 0 {
                                SavedKind::Website
                            } else {
                                SavedKind::Picture
                            };
                            editor.error = None;
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
                ]));
            }
            if let Some(pasted) = &editor.pasted {
                fields.push(saved_pasted_preview(pasted.preview(), pal));
                fields.push(saved_actions(vec![saved_button_kind(
                    "clear-pasted-saved",
                    "Use a file instead",
                    ButtonKind::Quiet,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        if let Some(editor) = &mut this.saved.editor {
                            editor.pasted = None;
                            cx.notify();
                        }
                    }),
                )]));
            } else if editor.original.is_none() || editor.kind == SavedKind::Website {
                fields.push(saved_input(
                    if editor.kind == SavedKind::Website {
                        "Website address"
                    } else {
                        "Picture file path"
                    },
                    &editor.address,
                    pal,
                ));
                if editor.kind == SavedKind::Picture && self.file_picker_allowed {
                    fields.push(saved_actions(vec![saved_button_kind(
                        "browse-saved-picture",
                        "Choose file\u{2026}",
                        ButtonKind::Quiet,
                        pal,
                        cx.listener(|this, _, window, cx| {
                            this.browse_saved_image(false, window, cx)
                        }),
                    )]));
                }
            }
            if editor.kind == SavedKind::Website
                && editor.original.is_none()
                && editor.pasted.is_none()
            {
                fields.push(saved_input(
                    "Screenshot file path (optional)",
                    &editor.screenshot_path,
                    pal,
                ));
                if self.file_picker_allowed {
                    fields.push(saved_actions(vec![saved_button_kind(
                        "browse-saved-screenshot",
                        "Choose screenshot\u{2026}",
                        ButtonKind::Quiet,
                        pal,
                        cx.listener(|this, _, window, cx| {
                            this.browse_saved_image(true, window, cx)
                        }),
                    )]));
                }
            }
            fields.push(saved_input("Title", &editor.title, pal));
            fields.push(saved_multiline("Personal note", &editor.body, pal));
            fields.push(saved_input(
                "About (optional: profile:name or project:name)",
                &editor.about,
                pal,
            ));
            let mut about_pills: Vec<AnyElement> = self
                .page
                .switcher
                .iter()
                .map(|p| {
                    let target = format!("profile:{}", p.name);
                    Button::new(
                        SharedString::from(format!("saved-about-profile-{}", p.name)),
                        SharedString::from(p.title.clone()),
                        pal,
                    )
                    .kind(ButtonKind::Quiet)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_saved_draft_about(Some(target.clone()), window, cx);
                    }))
                    .into_any_element()
                })
                .collect();
            for project in &self.projects_cache {
                let target = format!("project:{}", project.name);
                about_pills.push(
                    Button::new(
                        SharedString::from(format!("saved-about-project-{}", project.name)),
                        SharedString::from(project.title()),
                        pal,
                    )
                    .kind(ButtonKind::Quiet)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_saved_draft_about(Some(target.clone()), window, cx);
                    }))
                    .into_any_element(),
                );
            }
            if !about_pills.is_empty() {
                fields.push(saved_actions(about_pills));
            }
            if let Some(error) = &editor.error {
                fields.push(saved_error(error.clone(), pal));
            }
            let mut actions = vec![
                saved_button_kind(
                    "commit-saved",
                    "Save",
                    ButtonKind::Main,
                    pal,
                    cx.listener(|this, _, _, cx| this.save_from_editor(cx)),
                ),
                saved_button_kind(
                    "cancel-saved",
                    "Cancel",
                    ButtonKind::Quiet,
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.saved.editor = None;
                        cx.notify();
                    }),
                ),
            ];
            if editor.conflict {
                actions.insert(
                    1,
                    saved_button(
                        "reload-saved-latest",
                        "Reload latest",
                        pal,
                        cx.listener(|this, _, _, cx| this.reload_saved_edit_latest(cx)),
                    ),
                );
            }
            fields.push(saved_actions(actions));
            out.push(at_the_edges(saved_surface(pal, fields)).into_any_element());
        }
        if !wide
            && self.saved.editor.is_none()
            && let Some(detail) = self.render_saved_detail(false, cx)
        {
            out.push(at_the_edges(detail).into_any_element());
            return page_stack(out);
        }
        let tiles: Vec<WallTile> = self.shown_saved().into_iter().map(saved_tile).collect();
        if tiles.is_empty() && self.saved.editor.is_none() {
            out.push(
                at_the_edges(empty_state(
                    "Nothing here yet. Drop a picture, paste a picture or a link with Ctrl+V, or use Add.",
                    pal,
                ))
                .into_any_element(),
            );
        }
        let select: StrHandler = Rc::new(cx.listener(|this, id: &str, _, cx| {
            this.saved.selected = Some(id.to_string());
            this.saved.confirm_remove = None;
            cx.notify();
        }));
        out.push(
            Wall::new(pal, tiles)
                .on_select(select)
                .on_menu(self.item_menu_handler(cx))
                .into_any_element(),
        );
        page_stack(out)
    }

    pub(super) fn render_saved_detail(
        &self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let view = self.selected_saved()?;
        let entry = &view.note;
        let pal = self.theme_mode.palette();
        let id = entry.id.clone();
        let item = entry.clone();
        let in_gallery = self.active_page == ActivePage::Gallery;
        let confirming = if in_gallery {
            self.gallery.confirm_remove
        } else {
            self.saved.confirm_remove.as_deref() == Some(id.as_str())
        };
        let mut detail = Vec::new();
        for (idx, part) in view.parts.iter().enumerate() {
            for (img_idx, image) in part.images.iter().enumerate() {
                // The viewer has the first one, large.
                if wide && view.first_image.as_ref() == Some(image) {
                    continue;
                }
                let open_path = image.clone();
                detail.push(saved_picture(
                    format!("saved-pic-{id}-{idx}-{img_idx}"),
                    image.clone(),
                    pal,
                    Some(Box::new(cx.listener(move |this, _, _, cx| {
                        if let Err(error) = crate::platform::open_in_external_editor(&open_path) {
                            this.push_toast(error, None, None, cx);
                        }
                    }))),
                ));
            }
        }
        // Your words come first, then what it's called.
        let words: Vec<String> = view
            .parts
            .iter()
            .filter(|p| !p.text.trim().is_empty())
            .map(|p| p.text.trim().to_string())
            .collect();
        if words.is_empty() {
            detail.push(saved_detail_title(entry.title(), pal));
        } else {
            let words = words.join("\n");
            detail.push(saved_detail_title(format!("\u{201c}{words}\u{201d}"), pal));
            detail.push(saved_text(entry.title(), pal));
        }
        if let Some(url) = entry.saved_url() {
            let link_url = url.clone();
            detail.push(saved_url_link(
                format!("saved-url-{id}"),
                url.clone(),
                pal,
                Box::new(cx.listener(move |this, _, _, cx| {
                    if let Err(error) = crate::platform::open_url(&link_url) {
                        this.push_toast(error, None, None, cx);
                    }
                })),
            ));
        }
        detail.push(saved_muted(
            if view.about_heading.0 {
                format!("Saved by {}.", view.by_label)
            } else {
                format!(
                    "Saved by {}, about {}.",
                    view.by_label, view.about_heading.1
                )
            },
            pal,
        ));
        let mut primary_actions = Vec::new();
        if let Some(url) = entry.saved_url() {
            primary_actions.push(saved_button(
                "open-site",
                "Open in browser",
                pal,
                cx.listener(move |this, _, _, cx| {
                    if let Err(error) = crate::platform::open_url(&url) {
                        this.push_toast(error, None, None, cx);
                    }
                }),
            ));
        }
        if self.clipboard_allowed
            && entry.saved_kind() == Some(SavedKind::Picture)
            && let Some(path) = view.first_image.clone()
        {
            primary_actions.push(saved_button(
                "copy-saved-image",
                "Copy picture",
                pal,
                cx.listener(move |this, _, _, cx| {
                    if let Some(image) = crate::clipboard::ClipboardTracker::from_file(&path) {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image.preview()));
                        this.push_toast("Copied picture.".into(), None, None, cx);
                    }
                }),
            ));
        }
        if !primary_actions.is_empty() {
            detail.push(saved_actions(primary_actions));
        }
        let share_id = id.clone();
        let share_hint = if entry.is_shared() {
            "Agents can find it."
        } else {
            "Only you see it."
        };
        detail.push(saved_actions(vec![
            Segmented::new(
                "saved-share",
                vec!["Private".into(), "Shared".into()],
                usize::from(entry.is_shared()),
                pal,
            )
            .keyboard()
            .on_select(cx.listener(move |this, choice: &usize, _, cx| {
                let result = this
                    .vault
                    .set_note_share(&format!("id:{share_id}"), *choice == 1);
                this.saved_write(result, cx);
            }))
            .into_any_element(),
            saved_muted(share_hint.into(), pal),
        ]));
        let remove_id = id.clone();
        detail.push(saved_actions(vec![
            saved_button_kind(
                "edit-saved",
                "Edit or move",
                ButtonKind::Quiet,
                pal,
                cx.listener(move |this, _, window, cx| {
                    this.open_saved_tab(Some(&item.id), cx);
                    this.begin_saved_editor(
                        SavedKind::Picture,
                        Some(item.clone()),
                        None,
                        window,
                        cx,
                    );
                }),
            ),
            saved_button_kind(
                "remove-saved",
                if confirming {
                    "Click again to remove"
                } else {
                    "Remove"
                },
                if confirming {
                    ButtonKind::Danger
                } else {
                    ButtonKind::Quiet
                },
                pal,
                cx.listener(move |this, _, _, cx| this.remove_saved_click(&remove_id, cx)),
            ),
        ]));
        let can_step = if in_gallery {
            self.page.photos.len() > 1
        } else {
            self.visible_saved_ids().len() > 1
        };
        let on_prev = can_step.then(|| {
            Box::new(cx.listener(move |this, _, _, cx| {
                this.keyboard_focus = false;
                if in_gallery {
                    this.step_photo(-1, cx);
                } else {
                    this.step_saved(-1, cx);
                }
            })) as crate::components::ClickHandler
        });
        let on_next = can_step.then(|| {
            Box::new(cx.listener(move |this, _, _, cx| {
                this.keyboard_focus = false;
                if in_gallery {
                    this.step_photo(1, cx);
                } else {
                    this.step_saved(1, cx);
                }
            })) as crate::components::ClickHandler
        });
        Some(
            SavedDetails {
                palette: pal,
                back_label: if in_gallery { "Gallery" } else { "Saved" }.into(),
                children: detail,
                can_step,
                on_prev,
                on_next,
                wide,
                on_close: Box::new(cx.listener(|this, _, _, cx| {
                    this.saved.selected = None;
                    this.saved.confirm_remove = None;
                    this.close_photo_panel(cx);
                    cx.notify();
                })),
            }
            .into_any_element(),
        )
    }
}

/// A saved thing on a wall: its picture, or a website's name.
fn saved_tile(e: &SavedEntryView) -> WallTile {
    let title = e.note.title();
    let text = e.note.saved_note();
    let site = e
        .note
        .saved_url()
        .map(|u| super::home::site_name(&u))
        .unwrap_or_default();
    let face = match &e.thumb_path {
        Some(path) => TileFace::Picture {
            path: path.clone(),
            shape: crate::thumbs::shape(path),
            said: !text.is_empty(),
            under: match (text.is_empty(), site.is_empty()) {
                (false, _) => title.clone(),
                (true, false) => site,
                (true, true) if e.about_heading.0 => String::new(),
                (true, true) => e.about_heading.1.clone(),
            },
            words: if text.is_empty() { title } else { text },
            disliked: false,
            marks: e.first_image.clone(),
        },
        None => TileFace::Site { site, title, text },
    };
    WallTile {
        id: e.note.id.clone(),
        face,
    }
}
