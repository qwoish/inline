//! The main window's profile gallery: walls, the viewer (in place below 900 px),
//! paste/drop add card, and background thumbnail building.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AppContext, Context, Entity, ExternalPaths, IntoElement, ParentElement, Styled, Subscription,
    Window, div,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{ImageInput, secrets};

use super::{ActivePage, MainWindow};
use crate::clipboard::{CapturedImage, ClipboardTracker};
use crate::components::{
    AddPhotoCard, PhotoPanel, StrHandler, TileFace, Viewer, Wall, WallTile, guide_part, guide_width,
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
    pub(super) add_liked: bool,
    pub(super) add_input: Entity<InputState>,
    pub(super) add_error: Option<String>,
    /// Remembers which profile sub-view the user came to Agent view from so `Ctrl+B` returns there.
    pub(super) return_to_gallery: bool,
    pub(super) return_to_workflows: bool,
    thumb_gen: u64,
    _subs: Vec<Subscription>,
}

impl GalleryUi {
    pub(super) fn new(window: &mut Window, cx: &mut Context<MainWindow>) -> Self {
        let add_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("What about it? In your words."));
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
            add_liked: false,
            add_input,
            add_error: None,
            return_to_gallery: false,
            return_to_workflows: false,
            thumb_gen: 0,
            _subs: vec![sub],
        }
    }
}

impl MainWindow {
    pub(super) fn open_gallery(&mut self, cx: &mut Context<Self>) {
        if !self.page.has_photos() {
            return;
        }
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

    fn move_selected_photo(&mut self, target_profile: &str, cx: &mut Context<Self>) {
        let Some(photo) = self.selected_photo() else {
            return;
        };
        self.gallery.move_picker_open = false;
        match self.vault.move_item(&photo.item_id, target_profile) {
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
        self.gallery.add_liked = false;
        self.gallery.add_error = None;
        self.gallery.add_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.scroll_handle.set_offset(gpui::Point::default());
        cx.notify();
    }

    pub(super) fn browse_profile_photo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.file_picker_allowed || self.gallery.add_image.is_some() {
            return;
        }
        let profile = self.page.profile_name.clone();
        let reply = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a profile picture".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = reply.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let image = cx
                .background_executor()
                .spawn(async move { ClipboardTracker::from_file(&path) })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                if view.page.profile_name != profile
                    || view.gallery.add_image.is_some()
                    || !matches!(
                        view.active_page,
                        ActivePage::Profile
                            | ActivePage::Gallery
                            | ActivePage::Workflows
                            | ActivePage::AgentView
                    )
                {
                    return;
                }
                if let Some(image) = image {
                    if matches!(
                        view.active_page,
                        ActivePage::AgentView | ActivePage::Workflows
                    ) {
                        view.active_page = if view.page.has_photos() {
                            ActivePage::Gallery
                        } else {
                            ActivePage::Profile
                        };
                    }
                    view.begin_add_photo(image, window, cx);
                } else {
                    view.push_toast("Choose a supported image file.".into(), None, None, cx);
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
        if matches!(self.active_page, ActivePage::Profile | ActivePage::Gallery) {
            let images: Vec<PathBuf> = paths
                .paths()
                .iter()
                .filter(|p| is_image_file(p))
                .cloned()
                .collect();
            if !images.is_empty()
                && let Some(first) = ClipboardTracker::from_file(&images[0])
            {
                self.gallery.add_queue = images.into_iter().skip(1).collect();
                self.begin_add_photo(first, window, cx);
                return;
            }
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
        if words.is_empty() {
            self.gallery.add_error = Some("Say what you liked or disliked about it.".into());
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
        match self.vault.add_photo(
            &profile,
            self.gallery.add_liked,
            ImageInput::Bytes(img.to_vec()),
            &words,
        ) {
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
                    self.begin_add_photo(next_img, window, cx);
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
                self.gallery.add_liked,
                self.gallery.add_input.clone(),
            )
            .error(self.gallery.add_error.clone())
            .on_kind(cx.listener(|this, i: &usize, _, cx| {
                this.gallery.add_liked = *i == 1;
                cx.notify();
            }))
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
        for kind in inline_core::PhotoKind::ORDER {
            let tiles: Vec<WallTile> = self
                .page
                .photos
                .iter()
                .filter(|p| p.kind == kind)
                .map(|p| WallTile {
                    id: p.id.clone(),
                    face: TileFace::Picture {
                        plays: false,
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
                // Select sits across from the first heading, over nothing else.
                let select = out.is_empty().then(|| {
                    div()
                        .absolute()
                        .top(theme::r(-4.0))
                        .right_0()
                        .child(self.select_button(cx))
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
            self.page
                .switcher
                .iter()
                .filter(|e| e.name != self.page.profile_name)
                .map(|e| (e.name.clone(), e.title.clone()))
                .collect::<Vec<_>>()
        });
        let img_path = photo.image_path.clone();
        let code_of = photo.id.clone();
        Some(
            PhotoPanel::new(pal, photo, self.page.title.clone(), narrow)
                .can_step(can_step)
                .confirming_remove(self.gallery.confirm_remove)
                .move_targets(move_targets)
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

pub(super) fn is_image_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp"
    )
}
