//! The main window's profile gallery: walls, the viewer (in place below 900 px),
//! paste/drop add card, and background thumbnail building.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AppContext, Context, Entity, ExternalPaths, IntoElement, ParentElement, Styled, Subscription,
    Window, div, prelude::FluentBuilder,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{ImageInput, NewReference, PhotoKind, Target, is_clip, secrets};

use super::{ActivePage, MainWindow};
use crate::clip_view::ClipView;
use crate::clipboard::{CapturedImage, ClipboardTracker};
use crate::components::gallery::DescribeBox;
use crate::components::{
    AddPhotoCard, Button, PhotoPanel, StrHandler, TileFace, Viewer, Wall, WallTile, empty_state,
    guide_part, guide_width,
};
use crate::model::PhotoEntry;
use crate::platform;
use crate::theme;

pub(super) struct GalleryUi {
    /// Currently selected photo's `id` (screenshot ref id or reference id).
    pub(super) selected_id: Option<String>,
    pub(super) move_picker_open: bool,
    pub(super) confirm_remove: bool,
    /// Image waiting in the in-place add card (after paste or drop).
    pub(super) add_image: Option<CapturedImage>,
    /// Additional images queued when several image files are dropped at once.
    add_queue: Vec<PathBuf>,
    pub(super) add_kind: PhotoKind,
    /// What a dropped file is called, for a reference's name.
    add_name: Option<String>,
    pub(super) add_input: Entity<InputState>,
    pub(super) add_error: Option<String>,
    /// Remembers which profile sub-view the user came to Agent view from so `Ctrl+B` returns there.
    pub(super) return_to_gallery: bool,
    pub(super) return_to_workflows: bool,
    /// The open reference the words below are about.
    said_for: Option<String>,
    said_input: Entity<InputState>,
    parts: Vec<String>,
    /// How both were when it opened, to know whether there's something to save.
    said_was: (String, Vec<String>),
    /// Going through the references that have no words yet.
    describing: bool,
    /// The open reference's clip.
    clip: Option<Entity<ClipView>>,
    thumb_gen: u64,
    _subs: Vec<Subscription>,
}

impl GalleryUi {
    pub(super) fn new(window: &mut Window, cx: &mut Context<MainWindow>) -> Self {
        let add_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("What is it? A few words."));
        let sub = cx.subscribe_in(&add_input, window, |this, _, ev, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.save_add_photo(window, cx),
            InputEvent::Change => {
                let text = this.gallery.add_input.read(cx).value().to_string();
                if let Some(kind) = secrets::find(&text) {
                    this.gallery.add_error = Some(format!(
                        "This looks like {kind}. Inline won't store secrets."
                    ));
                    cx.notify();
                } else if this.gallery.add_error.is_some() {
                    this.gallery.add_error = None;
                    cx.notify();
                }
            }
            _ => {}
        });
        Self {
            selected_id: None,
            move_picker_open: false,
            confirm_remove: false,
            add_image: None,
            add_queue: Vec::new(),
            add_kind: PhotoKind::Disliked,
            add_name: None,
            add_input,
            add_error: None,
            return_to_gallery: false,
            return_to_workflows: false,
            said_for: None,
            said_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .auto_grow(3, 8)
                    .placeholder("What is it? Short is fine.")
            }),
            parts: Vec::new(),
            said_was: Default::default(),
            describing: false,
            clip: None,
            thumb_gen: 0,
            _subs: vec![sub],
        }
    }
}

impl MainWindow {
    pub(super) fn open_gallery(&mut self, cx: &mut Context<Self>) {
        self.active_page = ActivePage::Gallery;
        self.review_mode = false;
        self.search_open = false;
        self.copied = false;
        self.gallery.selected_id = None;
        self.gallery.move_picker_open = false;
        self.gallery.confirm_remove = false;
        self.scroll_handle.set_offset(gpui::Point::default());
        self.ensure_gallery_thumbs(cx);
        cx.notify();
    }

    /// Resets transient profile/gallery state when switching to a different profile.
    pub(super) fn reset_profile_ui(&mut self, cx: &mut Context<Self>) {
        self.load_about(cx);
        self.open_item_id = None;
        self.closing_item_id = None;
        self.confirm_remove = None;
        self.move_picker_id = None;
        self.cancel_edit_silent();
        self.review_mode = false;
        self.search_open = false;
        self.inbox_open = false;
        self.profile_add_open = false;
        self.copied = false;
        self.workflows.reset();
        self.gallery.selected_id = None;
        self.gallery.move_picker_open = false;
        self.gallery.confirm_remove = false;
        self.gallery.add_image = None;
        self.gallery.add_queue.clear();
        self.gallery.add_error = None;
        self.scroll_handle.set_offset(gpui::Point::default());
    }

    /// Builds any uncached thumbnails for the current profile's photos on a background thread.
    pub(super) fn ensure_gallery_thumbs(&mut self, cx: &mut Context<Self>) {
        let missing: Vec<PathBuf> = self
            .page
            .photos
            .iter()
            .filter(|p| p.thumb_path == p.image_path)
            .map(|p| p.image_path.clone())
            .collect();
        if missing.is_empty() {
            return;
        }
        self.gallery.thumb_gen += 1;
        let generation = self.gallery.thumb_gen;
        let thumbs = self.thumbs.clone();
        let profile = self.page.profile_name.clone();
        cx.spawn(async move |this, cx| {
            let built = cx
                .background_executor()
                .spawn(async move { thumbs.ensure_all(&missing) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.gallery.thumb_gen == generation && view.page.profile_name == profile {
                    view.page.apply_thumbs(&built);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Synchronous thumbnail pass for deterministic `--offscreen` screenshots & benchmarks.
    pub(super) fn build_gallery_thumbs_sync(&mut self) -> Duration {
        let t0 = Instant::now();
        let missing: Vec<PathBuf> = self
            .page
            .photos
            .iter()
            .filter(|p| p.thumb_path == p.image_path)
            .map(|p| p.image_path.clone())
            .collect();
        if !missing.is_empty() {
            let built = self.thumbs.ensure_all(&missing);
            self.page.apply_thumbs(&built);
        }
        t0.elapsed()
    }

    pub(super) fn select_photo(&mut self, id: &str, cx: &mut Context<Self>) {
        self.gallery.selected_id = Some(id.to_string());
        self.gallery.move_picker_open = false;
        self.gallery.confirm_remove = false;
        self.gallery.add_image = None;
        self.gallery.add_error = None;
        cx.notify();
    }

    pub(super) fn close_photo_panel(&mut self, cx: &mut Context<Self>) {
        if self.gallery.selected_id.take().is_some() {
            self.gallery.move_picker_open = false;
            self.gallery.confirm_remove = false;
            cx.notify();
        }
    }

    pub(super) fn step_photo(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.page.photos.len();
        if n == 0 {
            return;
        }
        let next_idx = match self
            .gallery
            .selected_id
            .as_deref()
            .and_then(|id| self.page.photos.iter().position(|p| p.id == id))
        {
            Some(i) => ((i as isize + delta).rem_euclid(n as isize)) as usize,
            None => 0,
        };
        let id = self.page.photos[next_idx].id.clone();
        self.select_photo(&id, cx);
    }

    pub(super) fn selected_photo(&self) -> Option<PhotoEntry> {
        let id = self.gallery.selected_id.as_deref()?;
        self.page.photos.iter().find(|p| p.id == id).cloned()
    }

    fn open_selected_rule(&mut self, cx: &mut Context<Self>) {
        let Some(photo) = self.selected_photo() else {
            return;
        };
        self.gallery.selected_id = None;
        self.gallery.move_picker_open = false;
        self.gallery.confirm_remove = false;
        self.active_page = ActivePage::Profile;
        self.open_item_id = Some(photo.item_id);
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    /// To another profile, or for `project:<name>` a copy among that project's references.
    fn move_selected_photo(&mut self, target: &str, cx: &mut Context<Self>) {
        let Some(photo) = self.selected_photo() else {
            return;
        };
        self.gallery.move_picker_open = false;
        let project = target.strip_prefix("project:");
        let done = match project {
            Some(p) => self.vault.keep_reference(
                &Target::Project(p.into()),
                &photo.text,
                photo.detail.as_deref(),
                Some(ImageInput::Path(photo.image_path.clone())),
            ),
            None => self.vault.move_item(&photo.item_id, target),
        };
        match done {
            Ok(saved) => {
                if project.is_none() {
                    self.advance_after_removal(&photo.id);
                }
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

    pub(super) fn remove_selected_photo(&mut self, cx: &mut Context<Self>) {
        let Some(photo) = self.selected_photo() else {
            return;
        };
        if !self.gallery.confirm_remove {
            self.gallery.confirm_remove = true;
            let pid = photo.id.clone();
            cx.notify();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(theme::REMOVE_CONFIRM_MS))
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.gallery.confirm_remove
                        && view.gallery.selected_id.as_deref() == Some(pid.as_str())
                    {
                        view.gallery.confirm_remove = false;
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        self.gallery.confirm_remove = false;
        let result = if photo.is_saved {
            self.vault
                .archive_note(&format!("id:{}", photo.item_id), true)
        } else {
            self.vault.remove_item(&photo.item_id)
        };
        match result {
            Ok(saved) => {
                self.advance_after_removal(&photo.id);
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

    /// Keeps the panel open on the next photo when removing/moving one, or closes if it was the last.
    fn advance_after_removal(&mut self, removed_id: &str) {
        let idx = self.page.photos.iter().position(|p| p.id == removed_id);
        let remaining: Vec<&PhotoEntry> = self
            .page
            .photos
            .iter()
            .filter(|p| p.id != removed_id)
            .collect();
        self.gallery.selected_id = idx
            .and_then(|i| remaining.get(i).or_else(|| remaining.last()))
            .map(|p| p.id.clone());
        self.gallery.move_picker_open = false;
        self.gallery.confirm_remove = false;
    }

    // ---- Paste & drop add card -----------------------------------------------------------

    pub(super) fn begin_add_photo(
        &mut self,
        image: CapturedImage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.gallery.selected_id = None;
        self.gallery.move_picker_open = false;
        self.gallery.confirm_remove = false;
        self.gallery.add_image = Some(image);
        // A reference needs no words, so nothing holds you up; the other two are a click away.
        self.gallery.add_kind = PhotoKind::Reference;
        self.gallery.add_name = None;
        self.gallery.add_error = None;
        self.gallery.add_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    /// Files for this profile: pictures open the card one after another, clips are kept as
    /// references. False when there's neither.
    pub(super) fn add_files(
        &mut self,
        files: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let clips: Vec<PathBuf> = files.iter().filter(|p| is_clip(p)).cloned().collect();
        let mut pictures = files.iter().filter(|p| is_image_file(p)).cloned();
        let first = pictures.find_map(|p| Some((ClipboardTracker::from_file(&p)?, p)));
        if clips.is_empty() && first.is_none() {
            return false;
        }
        if let Some((image, path)) = first {
            let rest: Vec<PathBuf> = pictures.collect();
            self.begin_add_photo(image, window, cx);
            self.gallery.add_name = Some(name_of(&path));
            self.gallery.add_queue = rest;
        }
        if !clips.is_empty() {
            self.add_references(clips, 0, window, cx);
        }
        true
    }

    /// Pictures and clips as references, just as they are. Reading a clip takes a moment, so
    /// it's done aside; one alone opens for its words. `already` were added just before.
    fn add_references(
        &mut self,
        files: Vec<PathBuf>,
        already: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (vault, profile) = (self.vault.clone(), self.page.profile_name.clone());
        let title = self.page.title.clone();
        let big = |p: &PathBuf| std::fs::metadata(p).is_ok_and(|m| m.len() > 100 << 20);
        if files.iter().any(|p| is_clip(p)) {
            let says = match files.iter().any(big) {
                true => "Making a smaller copy of the clip. A long one takes a minute.",
                false => "Reading the clip\u{2026}",
            };
            self.push_toast(says.into(), None, None, cx);
        }
        let alone = files.len() + already == 1;
        cx.spawn_in(window, async move |this, cx| {
            let mut added = already;
            for path in files {
                let new = NewReference {
                    profile: profile.clone(),
                    title: name_of(&path),
                    file: Some(ImageInput::Path(path)),
                    ..Default::default()
                };
                let vault = vault.clone();
                let made = cx
                    .background_executor()
                    .spawn(async move { vault.add_reference(new) })
                    .await;
                let _ = this.update_in(cx, |view, _, cx| match made {
                    Ok(_) if !alone => added += 1,
                    Ok(saved) => {
                        view.reload_from_vault(cx);
                        view.push_toast(
                            format!("Added to {title}"),
                            saved.op.as_ref().map(|_| "Undo".to_string()),
                            saved.op,
                            cx,
                        );
                        if view.page.profile_name == profile
                            && matches!(view.active_page, ActivePage::Profile | ActivePage::Gallery)
                            && view.gallery.add_image.is_none()
                        {
                            view.active_page = ActivePage::Gallery;
                            view.ensure_gallery_thumbs(cx);
                            view.select_photo(&saved.id, cx);
                        }
                    }
                    Err(e) => view.push_toast(e.to_string(), None, None, cx),
                });
            }
            let _ = this.update_in(cx, |view, _, cx| {
                if added > already {
                    view.reload_from_vault(cx);
                    view.ensure_gallery_thumbs(cx);
                    view.push_toast(format!("Added {added} to {title}"), None, None, cx);
                }
            });
        })
        .detach();
    }

    /// The card's picture, and every other one that was picked with it, without a card each.
    fn add_them_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rest = std::mem::take(&mut self.gallery.add_queue);
        self.gallery.add_kind = PhotoKind::Reference;
        self.save_add_photo(window, cx);
        if self.gallery.add_image.is_some() {
            // It wasn't saved, and the card says why.
            self.gallery.add_queue = rest;
            return;
        }
        self.add_references(rest, 1, window, cx);
    }

    // ---- The user's words about a reference ----------------------------------------------

    /// Runs with each drawing: a reference that was opened brings its words and its clip, and
    /// one that was left keeps what was written, however it was left.
    pub(super) fn sync_describe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self
            .selected_photo()
            .filter(|p| p.kind == PhotoKind::Reference && !p.is_saved);
        let id = now.as_ref().map(|p| p.id.clone());
        if id == self.gallery.said_for {
            // Undone, or changed by an agent, while it's open: show what's saved now, unless
            // something new was being written.
            if let Some(p) = now {
                let saved = (p.user_said.unwrap_or_default(), p.look_at);
                if saved != self.gallery.said_was && self.words_to_keep(cx).is_none() {
                    let input = self.gallery.said_input.clone();
                    input.update(cx, |s, cx| s.set_value(saved.0.clone(), window, cx));
                    self.gallery.parts = saved.1.clone();
                    self.gallery.said_was = saved;
                }
            }
            return;
        }
        if let Some(was) = self.gallery.said_for.take()
            && let Some((said, parts)) = self.words_to_keep(cx)
        {
            cx.defer_in(window, move |this, _, cx| {
                this.keep_words(&was, &said, &parts, cx);
            });
        }
        self.gallery.said_for = id;
        self.gallery.clip = None;
        let Some(photo) = now else {
            self.gallery.describing = false;
            return;
        };
        let said = photo.user_said.unwrap_or_default();
        self.gallery.parts = photo.look_at.clone();
        self.gallery.said_was = (said.clone(), photo.look_at);
        let focus = self.gallery.describing;
        self.gallery.said_input.update(cx, |s, cx| {
            s.set_value(said, window, cx);
            if focus {
                s.focus(window, cx);
            }
        });
        self.gallery.clip = photo.clip.map(|path| cx.new(|cx| ClipView::new(&path, cx)));
    }

    /// The words and parts as they stand, when they aren't what's saved.
    fn words_to_keep(&self, cx: &Context<Self>) -> Option<(String, Vec<String>)> {
        let text = self.gallery.said_input.read(cx).value().to_string();
        let said = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let now = (said, self.gallery.parts.clone());
        (now != self.gallery.said_was).then_some(now)
    }

    fn keep_words(
        &mut self,
        id: &str,
        said: &str,
        parts: &[String],
        cx: &mut Context<Self>,
    ) -> bool {
        match self.vault.describe_reference(id, said, parts) {
            Ok(saved) => {
                self.reload_from_vault(cx);
                self.push_toast(
                    "Saved your words".into(),
                    saved.op.as_ref().map(|_| "Undo".to_string()),
                    saved.op,
                    cx,
                );
                true
            }
            // Removed while its words were open.
            Err(inline_core::Error::NotFound(_)) => true,
            Err(e) => {
                self.push_toast(e.to_string(), None, None, cx);
                false
            }
        }
    }

    /// References with no words yet, after `id` when it's given.
    fn undescribed(&self, id: Option<&str>) -> Vec<String> {
        let photos = &self.page.photos;
        let from = id.and_then(|id| photos.iter().position(|p| p.id == id));
        photos
            .iter()
            .skip(from.map_or(0, |i| i + 1))
            .filter(|p| p.kind == PhotoKind::Reference && !p.is_saved)
            .filter(|p| p.user_said.is_none() && p.look_at.is_empty())
            .map(|p| p.id.clone())
            .collect()
    }

    /// Opens the first reference that has no words yet, or the first of all.
    fn start_describing(&mut self, cx: &mut Context<Self>) {
        let first = self.undescribed(None).into_iter().next().or_else(|| {
            let mut all = self.page.photos.iter();
            all.find(|p| p.kind == PhotoKind::Reference && !p.is_saved)
                .map(|p| p.id.clone())
        });
        if let Some(id) = first {
            self.gallery.describing = true;
            self.select_photo(&id, cx);
        }
    }

    fn save_words(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.gallery.said_for.clone() else {
            return;
        };
        if let Some((said, parts)) = self.words_to_keep(cx) {
            if !self.keep_words(&id, &said, &parts, cx) {
                return;
            }
            self.gallery.said_was = (said, parts);
        }
        if self.gallery.describing {
            self.describe_next(cx);
        }
        cx.notify();
    }

    fn describe_next(&mut self, cx: &mut Context<Self>) {
        let here = self.gallery.said_for.clone();
        match self.undescribed(here.as_deref()).into_iter().next() {
            Some(id) => self.select_photo(&id, cx),
            None => self.close_photo_panel(cx),
        }
    }

    fn describe_box(&self, cx: &mut Context<Self>) -> Option<DescribeBox> {
        let id = self.gallery.said_for.as_deref()?;
        if self.gallery.selected_id.as_deref() != Some(id) {
            return None;
        }
        let me = cx.entity();
        let (save, skip) = (me.clone(), me);
        Some(DescribeBox {
            input: self.gallery.said_input.clone(),
            parts: self.gallery.parts.clone(),
            left: self
                .gallery
                .describing
                .then(|| self.undescribed(Some(id)).len()),
            on_part: Rc::new(cx.listener(|this, part: &str, _, cx| {
                let parts = &mut this.gallery.parts;
                match parts.iter().position(|p| p == part) {
                    Some(i) => {
                        parts.remove(i);
                    }
                    None => parts.push(part.to_string()),
                }
                cx.notify();
            })),
            on_save: Rc::new(move |_, cx| save.update(cx, |this, cx| this.save_words(cx))),
            on_skip: Rc::new(move |_, cx| skip.update(cx, |this, cx| this.describe_next(cx))),
        })
    }

    pub(super) fn browse_profile_photo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gallery.add_image.is_some() {
            // One is waiting already: it's at the top of the page.
            self.active_page = ActivePage::Gallery;
            self.scroll_handle.set_offset(gpui::Point::default());
            cx.notify();
            return;
        }
        if !self.file_picker_allowed {
            return;
        }
        let profile = self.page.profile_name.clone();
        let reply = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Choose pictures or clips".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match reply.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Err(e)) => {
                    let _ = this.update(cx, |view, cx| {
                        view.push_toast(
                            format!("Windows couldn't pick a file: {e}"),
                            None,
                            None,
                            cx,
                        )
                    });
                    return;
                }
                _ => return,
            };
            let _ = this.update_in(cx, |view, window, cx| {
                if view.page.profile_name != profile
                    || view.gallery.add_image.is_some()
                    || !matches!(
                        view.active_page,
                        ActivePage::Profile
                            | ActivePage::Gallery
                            | ActivePage::Workflows
                            | ActivePage::ProfileBoards
                            | ActivePage::AgentView
                    )
                {
                    return;
                }
                if paths.iter().any(|p| is_image_file(p) || is_clip(p)) {
                    view.active_page = ActivePage::Gallery;
                    view.add_files(&paths, window, cx);
                } else {
                    view.push_toast(
                        "Pick a PNG, JPG, GIF or WebP picture, or an MP4, MOV, MKV or WebM video."
                            .into(),
                        None,
                        None,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    /// Hands dropped files to the plugin whose page is open, if it has a use for them.
    pub(super) fn drop_on_plugin(&self, files: &[PathBuf], cx: &mut Context<Self>) -> bool {
        let ActivePage::Plugin(id) = &self.active_page else {
            return false;
        };
        self.tier2
            .iter()
            .find(|r| r.info().id == id.as_str())
            .is_some_and(|p| p.dropped(files, cx))
    }

    /// Handles file drops across the window: image files on a profile page open the add photo
    /// card; everything else is dropped as a link.
    pub(super) fn handle_drop_paths(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.active_page, ActivePage::Profile | ActivePage::Gallery)
            && self.add_files(paths.paths(), window, cx)
        {
            return;
        }
        if matches!(
            self.active_page,
            ActivePage::Project(_) | ActivePage::ProjectAgent(_)
        ) && self.project_editor.is_none()
            && self.add_project_pictures(paths.paths(), window, cx)
        {
            return;
        }
        if self.drop_on_spells(paths.paths(), window, cx) {
            return;
        }
        if self.drop_on_plugin(paths.paths(), cx) {
            return;
        }
        if matches!(self.active_page, ActivePage::Home | ActivePage::Saved)
            && paths
                .paths()
                .iter()
                .any(|path| self.drop_saved_file(path, window, cx))
        {
            return;
        }
        self.drop_paths(paths, cx);
    }

    pub(super) fn cancel_add_photo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.gallery.add_image = None;
        self.gallery.add_queue.clear();
        self.gallery.add_error = None;
        self.focus_handle.focus(window);
        cx.notify();
    }

    pub(super) fn save_add_photo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(img) = self.gallery.add_image.clone() else {
            return;
        };
        let words = self.gallery.add_input.read(cx).value().trim().to_string();
        let reference = self.gallery.add_kind == PhotoKind::Reference;
        if words.is_empty() && !reference {
            self.gallery.add_error = Some("Write a few words about it.".into());
            cx.notify();
            return;
        }
        if let Some(kind) = secrets::find(&words) {
            self.gallery.add_error = Some(format!(
                "This looks like {kind}. Inline won't store secrets."
            ));
            cx.notify();
            return;
        }
        let profile = self.page.profile_name.clone();
        let title = self.page.title.clone();
        let image = ImageInput::Bytes(img.to_vec());
        let saved = if reference {
            let name = self.gallery.add_name.clone().or_else(|| {
                let short = inline_core::truncate(&words, 60);
                (!short.is_empty()).then_some(short)
            });
            self.vault.add_reference(NewReference {
                profile,
                title: name.unwrap_or_else(|| "Picture".into()),
                summary: (!words.is_empty()).then(|| words.clone()),
                file: Some(image),
                user_said: Some(words),
                ..Default::default()
            })
        } else {
            let liked = self.gallery.add_kind == PhotoKind::Liked;
            self.vault.add_photo(&profile, liked, image, &words)
        };
        match saved {
            Ok(saved) => {
                self.gallery.add_image = None;
                self.gallery.add_error = None;
                self.gallery
                    .add_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.active_page = ActivePage::Gallery;
                self.reload_from_vault(cx);
                self.ensure_gallery_thumbs(cx);
                self.push_toast(
                    format!("Added to {title}"),
                    saved.op.as_ref().map(|_| "Undo".to_string()),
                    saved.op,
                    cx,
                );
                if let Some(next_path) =
                    (!self.gallery.add_queue.is_empty()).then(|| self.gallery.add_queue.remove(0))
                    && let Some(next_img) = ClipboardTracker::from_file(&next_path)
                {
                    let kind = self.gallery.add_kind;
                    self.begin_add_photo(next_img, window, cx);
                    self.gallery.add_kind = kind;
                    self.gallery.add_name = Some(name_of(&next_path));
                } else {
                    self.focus_handle.focus(window);
                }
            }
            Err(e) => {
                self.gallery.add_error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    // ---- Rendering -----------------------------------------------------------------------

    pub(super) fn render_add_photo_card(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let img = self.gallery.add_image.as_ref()?;
        let pal = self.theme_mode.palette();
        Some(
            AddPhotoCard::new(
                pal,
                img.preview(),
                self.gallery.add_kind,
                self.gallery.add_input.clone(),
            )
            .error(self.gallery.add_error.clone())
            .on_kind(cx.listener(|this, i: &usize, _, cx| {
                this.gallery.add_kind = *PhotoKind::ORDER.get(*i).unwrap_or(&PhotoKind::Disliked);
                cx.notify();
            }))
            .and_all(
                match self.gallery.add_queue.len() {
                    0 => 0,
                    rest => rest + 1,
                },
                cx.listener(|this, _, window, cx| this.add_them_all(window, cx)),
            )
            .on_cancel(cx.listener(|this, _, window, cx| this.cancel_add_photo(window, cx)))
            .on_save(cx.listener(|this, _, window, cx| this.save_add_photo(window, cx)))
            .into_any_element(),
        )
    }

    /// The pictures this profile was told about: liked, disliked, then references.
    pub(super) fn render_gallery_walls(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let pal = self.theme_mode.palette();
        let on_select: StrHandler = Rc::new(cx.listener(|this, id: &str, _, cx| {
            this.keyboard_focus = false;
            this.select_photo(id, cx);
        }));
        let mut out = Vec::new();
        if !self.page.has_photos() {
            // With a picture waiting in its card, the card says it all.
            if self.gallery.add_image.is_none() {
                out.push(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(theme::s16())
                        .child(empty_state(
                            format!(
                                "No references in {} yet. Add pictures or videos agents should look at, or drop them here.",
                                self.page.title
                            ),
                            pal,
                        ))
                        .child(self.add_reference_button(cx))
                        .into_any_element(),
                );
            }
            return out;
        }
        for kind in inline_core::PhotoKind::ORDER {
            let tiles: Vec<WallTile> = self
                .page
                .photos
                .iter()
                .filter(|p| p.kind == kind)
                .map(|p| WallTile {
                    id: p.id.clone(),
                    face: TileFace::Picture {
                        plays: p.clip.is_some(),
                        path: p.thumb_path.clone(),
                        shape: crate::thumbs::shape(&p.thumb_path),
                        said: p.user_said.is_some(),
                        words: p.user_said.clone().unwrap_or_else(|| p.text.clone()),
                        under: match &p.user_said {
                            Some(said) if !said.trim().eq_ignore_ascii_case(p.text.trim()) => {
                                p.text.clone()
                            }
                            Some(_) => String::new(),
                            None => p.detail.clone().unwrap_or_default(),
                        },
                        disliked: kind == inline_core::PhotoKind::Disliked,
                        marks: Some(p.image_path.clone()),
                    },
                })
                .collect();
            if !tiles.is_empty() {
                // In the guide's column, so the pictures start on the cover's edge.
                let part = guide_part(
                    kind.heading(),
                    None,
                    pal,
                    Wall::new(pal, tiles)
                        .within(guide_width(window))
                        .on_select(on_select.clone())
                        .on_menu(self.item_menu_handler(cx))
                        .picking(self.picking(cx)),
                );
                // Select sits across from the first heading, over nothing else; Describe
                // across from the references.
                let first = out.is_empty();
                let describes = kind == PhotoKind::Reference && !self.picking_now();
                let select = (first || describes).then(|| {
                    div()
                        .absolute()
                        .top(theme::r(-4.0))
                        .right_0()
                        .flex()
                        .gap(theme::s8())
                        .when(first && !self.picking_now(), |el| {
                            el.child(self.add_reference_button(cx))
                        })
                        .when(describes, |el| el.child(self.describe_button(cx)))
                        .when(first, |el| el.child(self.select_button(cx)))
                });
                out.push(
                    div()
                        .relative()
                        .w_full()
                        .child(part)
                        .children(select)
                        .into_any_element(),
                );
            }
        }
        out
    }

    fn add_reference_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("wall-add", "Add a reference", self.theme_mode.palette())
            .keyboard()
            .on_click(cx.listener(|this, _, window, cx| {
                this.keyboard_focus = false;
                this.browse_profile_photo(window, cx);
            }))
    }

    fn describe_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("wall-describe", "Describe", self.theme_mode.palette())
            .icon(crate::assets::TOOL_PEN)
            .keyboard()
            .on_click(cx.listener(|this, _, _, cx| {
                this.keyboard_focus = false;
                this.start_describing(cx);
            }))
    }

    /// The open picture over the page, with what it says beside it.
    pub(super) fn render_viewer(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let on_gallery = matches!(self.active_page, ActivePage::Gallery | ActivePage::Profile);
        let panel = if on_gallery {
            self.render_photo_panel(false, cx)?
        } else {
            self.render_saved_detail(true, cx)?
        };
        let picture = if on_gallery {
            self.selected_photo().map(|p| p.image_path)
        } else {
            self.open_saved_image()
        };
        let clip = self.gallery.clip.clone().filter(|_| on_gallery);
        Some(
            Viewer::new(
                self.theme_mode.palette(),
                picture,
                panel,
                Box::new(cx.listener(|this, _, _, cx| {
                    this.keyboard_focus = false;
                    this.close_saved();
                    this.close_photo_panel(cx);
                    cx.notify();
                })),
            )
            .clip(clip.map(Into::into))
            .into_any_element(),
        )
    }

    pub(super) fn render_photo_panel(
        &self,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let photo = self.selected_photo()?;
        if photo.is_saved {
            return self.render_saved_detail(!narrow, cx);
        }
        let pal = self.theme_mode.palette();
        let can_step = self.page.photos.len() > 1;
        let move_targets = self.gallery.move_picker_open.then(|| {
            self.move_places(photo.clip.is_some())
                .into_iter()
                .map(|(to, title)| match to {
                    Target::Profile(name) => (name, title),
                    to => (to.to_string(), format!("Also in {title}")),
                })
                .collect::<Vec<_>>()
        });
        let img_path = photo.image_path.clone();
        let code_of = photo.id.clone();
        Some(
            PhotoPanel::new(pal, photo, self.page.title.clone(), narrow)
                .can_step(can_step)
                .confirming_remove(self.gallery.confirm_remove)
                .move_targets(move_targets)
                .describe(self.describe_box(cx))
                .on_prev(cx.listener(|this, _, _, cx| {
                    this.keyboard_focus = false;
                    this.step_photo(-1, cx);
                }))
                .on_next(cx.listener(|this, _, _, cx| {
                    this.keyboard_focus = false;
                    this.step_photo(1, cx);
                }))
                .on_close(cx.listener(|this, _, _, cx| {
                    this.keyboard_focus = false;
                    this.close_photo_panel(cx);
                }))
                .on_open_image(cx.listener(move |this, _, _, cx| {
                    if let Err(e) = platform::open_in_external_editor(&img_path) {
                        this.push_toast(e, None, None, cx);
                    }
                }))
                .on_open_rule(cx.listener(|this, _, _, cx| {
                    this.keyboard_focus = false;
                    this.open_selected_rule(cx);
                }))
                .on_copy_id(cx.listener(move |this, _, _, cx| this.copy_id(&code_of, cx)))
                .on_toggle_move(cx.listener(|this, _, _, cx| {
                    this.gallery.move_picker_open = !this.gallery.move_picker_open;
                    cx.notify();
                }))
                .on_move_to(cx.listener(|this, target: &str, _, cx| {
                    this.move_selected_photo(target, cx);
                }))
                .on_remove(cx.listener(|this, _, _, cx| {
                    this.remove_selected_photo(cx);
                }))
                .into_any_element(),
        )
    }
}

/// A file's name as a title: `hand_ref-03.png` is `Hand ref 03`.
pub(super) fn name_of(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let words = stem.replace(['_', '-'], " ");
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => "Picture".into(),
    }
}

pub(super) fn is_image_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp"
    )
}
