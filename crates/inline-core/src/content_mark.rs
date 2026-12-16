//! What changed in a vault's content since a moment, from the change journal: nothing, only
//! notes, or something else (profiles, projects, reviews, the vault folder itself). The
//! desktop asks this when its window comes back, instead of checking every file's size and
//! time, and it also sees edits that keep both. `.inline/` is Inline's own bookkeeping and
//! never counts.

use std::collections::HashSet;
use std::path::Path;

use crate::Vault;
use crate::changes::{Folder, Mark};

/// A journal position and the folders it watches. Taken before reading the vault, so
/// anything changed while reading shows up next time.
#[derive(Debug, Clone)]
pub struct ContentMark {
    mark: Mark,
    /// The `.inline` folder, whose own records in the vault folder don't count.
    own: u64,
    notes: HashSet<u64>,
    other: HashSet<u64>,
}

/// What changed since a [`ContentMark`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentChange {
    Nothing,
    /// Only `notes/` (including note images).
    NotesOnly,
    Other,
}

/// Adds the id of `dir` and of every folder under it (not starting with `.`) to `out`.
/// A missing folder adds nothing; its creation shows up in its parent.
fn collect_folders(dir: &Path, out: &mut HashSet<u64>) -> Option<()> {
    let Some(folder) = Folder::open(dir) else {
        return (!dir.exists()).then_some(());
    };
    out.insert(folder.mark().folder);
    for entry in folder.list().ok()? {
        if !entry.is_file && !entry.reparse && !entry.name.starts_with('.') {
            collect_folders(&dir.join(&entry.name), out)?;
        }
    }
    Some(())
}

impl Vault {
    /// The journal position of this vault's content now, or `None` without a change journal
    /// (callers then compare files themselves).
    pub fn content_mark(&self) -> Option<ContentMark> {
        let root = Folder::open(self.root())?;
        let mark = root.mark();
        let own = root
            .list()
            .ok()?
            .into_iter()
            .find(|entry| entry.name == ".inline")
            .map_or(0, |entry| entry.id);
        let mut notes = HashSet::new();
        collect_folders(&self.path(crate::notes::NOTES_DIR), &mut notes)?;
        let mut other = HashSet::new();
        for name in ["profiles", "projects", "reviews"] {
            collect_folders(&self.path(name), &mut other)?;
        }
        Some(ContentMark {
            mark,
            own,
            notes,
            other,
        })
    }

    /// What changed in this vault's content since `since`. `None` when the journal can't
    /// vouch for the whole time: treat it as a change. When nothing changed, `since` moves
    /// up to now, so a window that stays open keeps each check short.
    pub fn content_changes_since(&self, since: &mut ContentMark) -> Option<ContentChange> {
        let root = Folder::open(self.root())?;
        if root.mark().folder != since.mark.folder {
            return None;
        }
        let mut notes = false;
        let mut other = false;
        root.records_since(&since.mark, |record| {
            if since.notes.contains(&record.parent) {
                notes = true;
            } else if since.other.contains(&record.parent)
                || (record.parent == since.mark.folder && record.file != since.own)
            {
                other = true;
            }
        })?;
        Some(if other {
            ContentChange::Other
        } else if notes {
            ContentChange::NotesOnly
        } else {
            since.mark.usn = root.mark().usn;
            ContentChange::Nothing
        })
    }
}
