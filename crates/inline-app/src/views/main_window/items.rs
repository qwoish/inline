//! What a right-click offers on a saved thing, a photo in a profile or a recording.

use std::path::PathBuf;

use gpui::Context;

use super::MainWindow;
use super::clips::clip_file;
use super::places::Named;
use super::shell::MenuPick;
use crate::components::MenuTitle;
use crate::first_party::recorder;
use crate::platform;

impl MainWindow {
    /// Its own file: the picture as it was saved, or the recording.
    pub(super) fn item_file(&self, id: &str) -> Option<PathBuf> {
        clip_file(id)
            .or_else(|| self.photo(id).map(|p| p.image_path.clone()))
            .or_else(|| self.saved_file(id))
    }

    fn photo(&self, id: &str) -> Option<&crate::model::PhotoEntry> {
        self.page.photos.iter().find(|p| p.id == id)
    }

    pub(super) fn item_title(&self, id: &str) -> Option<MenuTitle> {
        let words = |s: &str| s.lines().next().unwrap_or_default().trim().to_string();
        let title = |picture, name| MenuTitle {
            picture,
            icon: None,
            name,
        };
        if let Some((still, name)) = self.clip_face(id) {
            return Some(title(still, name));
        }
        if let Some(p) = self.photo(id) {
            return Some(title(Some(p.thumb_path.clone()), words(&p.text)));
        }
        let name = self.saved_name(id)?;
        Some(title(self.saved_picture(id), words(&name)))
    }

    pub(super) fn item_picks(&self, id: &str) -> Vec<MenuPick> {
        let clip = clip_file(id).is_some();
        let mut picks = Vec::new();
        if self.item_file(id).is_some() {
            picks.extend([MenuPick::CopyPicture, MenuPick::ShowInFolder]);
        }
        // A recording is a file, with nothing here to put on a board.
        if !clip && !picks.is_empty() {
            picks.extend([MenuPick::DrawOn, MenuPick::InSpellbook]);
        }
        if !clip {
            picks.insert(picks.len().min(1), MenuPick::OnBoard);
        }
        // A reference's words are its rule's; a saved thing and a recording have a name.
        if clip || self.photo(id).is_none_or(|p| p.is_saved) {
            picks.push(MenuPick::Rename);
        }
        picks.push(MenuPick::Remove);
        picks
    }

    pub(super) fn rename_item(
        &mut self,
        id: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let of = clip_file(id).map_or_else(|| Named::Note(id.into()), Named::Recording);
        self.start_rename(of, window, cx);
    }

    pub(super) fn copy_item(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(path) = clip_file(id) {
            recorder::copy_clip(path, cx);
            return;
        }
        if let Some(path) = self.item_file(id)
            && self.clipboard_allowed
            && let Some(image) = crate::clipboard::ClipboardTracker::from_file(&path)
        {
            cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image.preview()));
            self.push_toast("Copied picture.".into(), None, None, cx);
        }
    }

    pub(super) fn show_item(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.file_picker_allowed
            && let Some(path) = self.item_file(id)
            && let Err(e) = platform::select_in_explorer(&path)
        {
            self.push_toast(e, None, None, cx);
        }
    }

    /// Takes it out of Inline, with Undo; a recording waits 30 days in its folder's Removed.
    pub(super) fn remove_item(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.remove_clip(id, cx) {
            return;
        }
        let photo = self.photo(id).filter(|p| !p.is_saved);
        let result = match photo.map(|p| p.item_id.clone()) {
            Some(item) => self.vault.remove_item(&item),
            None => self.vault.archive_note(&format!("id:{id}"), true),
        };
        self.saved_write(result, cx);
    }
}
