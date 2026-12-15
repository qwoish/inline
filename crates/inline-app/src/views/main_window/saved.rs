use gpui::{AnyElement, AppContext, Context, Entity, IntoElement, Window};
use gpui_component::input::InputState;
use inline_core::{ImageInput, NewSaved, Note, Saved, SavedKind, Target};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::{ActivePage, MainWindow};
use crate::components::saved::{
    SavedDetails, saved_actions, saved_button, saved_input, saved_multiline, saved_picture,
    saved_surface, saved_text,
};
use crate::components::{
    Button, ButtonKind, GalleryGrid, PageHeader, Segmented, StrHandler, TitleList, TitleListRow,
    empty_state,
};
use crate::model::PhotoEntry;

#[derive(Default)]
pub(super) struct SavedUi {
    pub index: usize,
    selected: Option<String>,
    editor: Option<SavedEditor>,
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
    pasted: Option<crate::clipboard::CapturedImage>,
}

impl SavedUi {
    pub(super) fn has_draft(&self) -> bool {
        self.editor.is_some()
    }
}

impl MainWindow {
    pub(super) fn can_paste_saved(&self) -> bool {
        !self.menu_open
            && !self.search_open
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
                view.saved.index = usize::from(image.is_some());
                view.begin_saved_editor(None, url, window, cx);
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
            self.saved.index = 0;
            self.begin_saved_editor(None, Some(url), window, cx);
            self.set_saved_draft_about(about, window, cx);
            return true;
        }
        if !super::gallery::is_image_file(path) {
            return false;
        }
        self.open_saved_tab(None, cx);
        self.saved.index = 1;
        self.begin_saved_editor(None, Some(path.to_string_lossy().into_owned()), window, cx);
        self.set_saved_draft_about(about, window, cx);
        true
    }

    pub(super) fn open_saved_tab(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        self.home.saved = self.vault.saved_items();
        if let Some(id) = id {
            self.saved.selected = Some(id.to_owned());
            self.saved.index = usize::from(
                self.home
                    .saved
                    .iter()
                    .any(|n| n.id == id && n.saved_kind() == Some(SavedKind::Picture)),
            );
        }
        self.active_page = ActivePage::Saved;
        cx.notify();
    }

    pub(super) fn refresh_saved_media(&mut self, cx: &mut Context<Self>) {
        self.sync_saved_gallery();
        if self.active_page == ActivePage::Gallery {
            self.ensure_gallery_thumbs(cx);
        }
        self.recent = self.vault.recent_notes(6);
        cx.notify();
    }

    pub(super) fn sync_saved_gallery(&mut self) {
        self.page
            .photos
            .retain(|photo| !photo.id.starts_with("saved:"));
        let target = Target::Profile(self.page.profile_name.clone());
        self.page.photos.extend(
            self.home
                .saved
                .iter()
                .filter(|note| {
                    note.saved_kind() == Some(SavedKind::Picture)
                        && note.about().as_ref() == Some(&target)
                })
                .filter_map(|note| {
                    let path = self
                        .vault
                        .note_parts(note)
                        .into_iter()
                        .flat_map(|part| part.images)
                        .next()?;
                    Some(PhotoEntry {
                        id: format!("saved:{}", note.id),
                        item_id: note.id.clone(),
                        kind: inline_core::PhotoKind::Liked,
                        user_said: None,
                        text: note.title(),
                        detail: None,
                        image_path: path.clone(),
                        thumb_path: self.thumbs.lookup(&path).unwrap_or(path),
                        is_rule: false,
                    })
                }),
        );
    }

    fn selected_saved(&self) -> Option<&Note> {
        let selected = if self.active_page == ActivePage::Gallery {
            self.gallery
                .selected_id
                .as_deref()
                .and_then(|id| id.strip_prefix("saved:"))
        } else {
            self.saved.selected.as_deref()
        };
        self.home
            .saved
            .iter()
            .find(|entry| Some(entry.id.as_str()) == selected)
    }

    pub(super) fn begin_saved_editor(
        &mut self,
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
        let kind =
            original
                .as_ref()
                .and_then(Note::saved_kind)
                .unwrap_or(if self.saved.index == 0 {
                    SavedKind::Website
                } else {
                    SavedKind::Picture
                });
        let address = input
            .or_else(|| original.as_ref().and_then(Note::saved_url))
            .unwrap_or_default();
        let editor = SavedEditor {
            kind,
            address: make(address, window, cx),
            screenshot_path: make(String::new(), window, cx),
            title: make(title, window, cx),
            body: cx.new(|cx| {
                let mut input = InputState::new(window, cx).auto_grow(2, 10);
                input.set_value(body, window, cx);
                input
            }),
            about: make(about, window, cx),
            original,
            error: None,
            pasted: None,
        };
        self.saved.editor = Some(editor);
        cx.notify();
    }

    pub(super) fn dismiss_saved(&mut self, cx: &mut Context<Self>) -> bool {
        if self.saved.editor.take().is_some() || self.saved.selected.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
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
        let result = if let Some(original) = &editor.original {
            let url =
                (original.saved_kind() == Some(SavedKind::Website)).then_some(address.as_str());
            self.vault
                .edit_saved(original, &title, &body, about.as_deref(), url)
        } else {
            let picture = editor.kind == SavedKind::Picture;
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
                self.saved.index = usize::from(editor.kind == SavedKind::Picture);
                self.saved.editor = None;
                self.saved.selected = Some(saved.id.clone());
                self.saved_write(Ok(saved), cx);
            }
            Err(error) => {
                if let Some(editor) = &mut self.saved.editor {
                    editor.error = Some(error.to_string());
                }
                cx.notify();
            }
        }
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

    pub(super) fn render_saved(&self, wide: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let pal = self.theme_mode.palette();
        let switch = Segmented::new(
            "saved-modes",
            vec!["Websites".into(), "Things I like".into()],
            self.saved.index,
            pal,
        )
        .keyboard()
        .on_select(cx.listener(|this, index: &usize, _, cx| {
            if this.saved.editor.is_none() {
                this.saved.index = *index;
                this.saved.selected = None;
                cx.notify();
            }
        }));
        let mut out = vec![
            PageHeader::new(pal, "Saved")
                .trailing(switch)
                .trailing(
                    Button::new("add-saved", "Add", pal)
                        .keyboard()
                        .kind(ButtonKind::Main)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.begin_saved_editor(None, None, window, cx)
                        })),
                )
                .into_any_element(),
        ];
        if let Some(editor) = &self.saved.editor {
            let mut fields = Vec::new();
            if (editor.original.is_none() || editor.kind == SavedKind::Website)
                && editor.pasted.is_none()
            {
                fields.push(saved_input(
                    if editor.kind == SavedKind::Website {
                        "Website address"
                    } else {
                        "Picture file path"
                    },
                    &editor.address,
                    pal,
                ));
            }
            if editor.kind == SavedKind::Website && editor.original.is_none() {
                fields.push(saved_input(
                    "Screenshot file path (optional)",
                    &editor.screenshot_path,
                    pal,
                ));
            }
            fields.push(saved_input("Title", &editor.title, pal));
            fields.push(saved_multiline("Personal note", &editor.body, pal));
            fields.push(saved_input(
                "About (profile:name or project:name)",
                &editor.about,
                pal,
            ));
            if let Some(error) = &editor.error {
                fields.push(saved_text(error.clone(), pal));
            }
            fields.push(saved_actions(vec![
                saved_button(
                    "commit-saved",
                    "Save",
                    pal,
                    cx.listener(|this, _, _, cx| this.save_from_editor(cx)),
                ),
                saved_button(
                    "cancel-saved",
                    "Cancel",
                    pal,
                    cx.listener(|this, _, _, cx| {
                        this.saved.editor = None;
                        cx.notify();
                    }),
                ),
            ]));
            out.push(saved_surface(pal, fields));
        }
        if !wide && let Some(detail) = self.render_saved_detail(false, cx) {
            out.push(detail);
            return out;
        }
        let kind = if self.saved.index == 0 {
            SavedKind::Website
        } else {
            SavedKind::Picture
        };
        let mut groups: std::collections::BTreeMap<(bool, String), Vec<&Note>> = Default::default();
        for entry in self
            .home
            .saved
            .iter()
            .filter(|n| n.saved_kind() == Some(kind))
        {
            let heading = match entry.about() {
                Some(Target::Profile(p)) => (false, self.vault.profile_title(&p)),
                Some(Target::Project(p)) => (
                    false,
                    self.projects_cache
                        .iter()
                        .find(|x| x.name == p)
                        .map_or(p, |x| x.title()),
                ),
                _ => (true, "Other".into()),
            };
            groups.entry(heading).or_default().push(entry);
        }
        if groups.is_empty() {
            out.push(empty_state(
                if self.saved.index == 0 {
                    "No websites saved yet."
                } else {
                    "No pictures saved yet."
                },
                pal,
            ));
        }
        for ((_, heading), entries) in groups {
            let select: StrHandler = Rc::new(cx.listener(|this, id: &str, _, cx| {
                this.saved.selected = Some(id.to_string());
                cx.notify();
            }));
            if kind == SavedKind::Website {
                out.push(
                    TitleList::new(
                        format!("saved-{heading}"),
                        pal,
                        entries
                            .iter()
                            .map(|entry| TitleListRow::plain(entry.id.clone(), entry.title()))
                            .collect(),
                    )
                    .heading(heading)
                    .keyboard()
                    .selected(self.saved.selected.clone())
                    .on_open(select)
                    .into_any_element(),
                );
            } else {
                let images: Vec<_> = entries
                    .iter()
                    .filter_map(|entry| {
                        let path = self
                            .vault
                            .note_parts(entry)
                            .into_iter()
                            .flat_map(|part| part.images)
                            .next()?;
                        Some(PhotoEntry {
                            id: entry.id.clone(),
                            item_id: entry.id.clone(),
                            kind: inline_core::PhotoKind::Liked,
                            user_said: None,
                            text: entry.title(),
                            detail: None,
                            image_path: path.clone(),
                            thumb_path: self.thumbs.lookup(&path).unwrap_or(path),
                            is_rule: false,
                        })
                    })
                    .collect();
                out.push(
                    crate::components::ProfileSection::new(
                        pal,
                        heading,
                        vec![
                            GalleryGrid::new(
                                pal,
                                images,
                                self.saved.selected.clone(),
                                wide && self.saved.selected.is_some(),
                            )
                            .without_headings()
                            .on_select(select)
                            .into_any_element(),
                        ],
                    )
                    .into_any_element(),
                );
            }
        }
        out
    }

    pub(super) fn render_saved_detail(
        &self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let entry = self.selected_saved()?;
        let pal = self.theme_mode.palette();
        let id = entry.id.clone();
        let item = entry.clone();
        let mut detail = vec![PageHeader::new(pal, entry.title()).into_any_element()];
        if let Some(url) = entry.saved_url() {
            detail.push(saved_text(url.clone(), pal));
            detail.push(saved_actions(vec![saved_button(
                "open-site",
                "Open in browser",
                pal,
                cx.listener(move |this, _, _, cx| {
                    if let Err(error) = crate::platform::open_in_external_editor(Path::new(&url)) {
                        this.push_toast(error, None, None, cx);
                    }
                }),
            )]));
        }
        if self.clipboard_allowed
            && entry.saved_kind() == Some(SavedKind::Picture)
            && let Some(path) = self
                .vault
                .note_parts(entry)
                .into_iter()
                .flat_map(|part| part.images)
                .next()
        {
            detail.push(saved_button(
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
        for part in self.vault.note_parts(entry) {
            if !part.text.is_empty() {
                detail.push(saved_text(part.text, pal));
            }
            for image in part.images {
                detail.push(saved_picture(image, pal));
            }
        }
        let share_id = id.clone();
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
        ]));
        detail.push(saved_actions(vec![
            saved_button(
                "edit-saved",
                "Edit or move",
                pal,
                cx.listener(move |this, _, window, cx| {
                    this.open_saved_tab(Some(&item.id), cx);
                    this.begin_saved_editor(Some(item.clone()), None, window, cx);
                }),
            ),
            saved_button(
                "remove-saved",
                "Remove",
                pal,
                cx.listener(move |this, _, _, cx| {
                    let result = this.vault.archive_note(&format!("id:{id}"), true);
                    if result.is_ok() {
                        this.saved.selected = None;
                        this.close_photo_panel(cx);
                    }
                    this.saved_write(result, cx);
                }),
            ),
        ]));
        Some(
            SavedDetails {
                palette: pal,
                children: detail,
                wide,
                on_close: Box::new(cx.listener(|this, _, _, cx| {
                    this.saved.selected = None;
                    this.close_photo_panel(cx);
                    this.close_photo_panel(cx);
                    cx.notify();
                })),
            }
            .into_any_element(),
        )
    }
}
