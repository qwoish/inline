//! Parsed item files (rules, references, memory) kept in memory for the life of the process.
//!
//! A look at a folder reuses a parsed file only when the change journal
//! ([`crate::changes`]) vouches that it hasn't been touched since the folder's last look;
//! everything else is read and parsed again. Without a journal every file is read, as
//! before. Nothing is written to disk: a new process reads its folders once.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::changes::{Folder, Mark};
use crate::frontmatter::Doc;

/// One `.md` file of a folder: its name and what parsing it gave.
pub(crate) type FolderFile = (String, std::result::Result<Doc, String>);

struct Cached {
    /// The file id it was read from; 0 means never trust it without reading.
    id: u64,
    /// Changed without a close yet: read again until a close is seen.
    unsettled: bool,
    doc: std::result::Result<Doc, String>,
}

#[derive(Default)]
struct FolderCache {
    mark: Option<Mark>,
    files: HashMap<String, Cached>,
}

static CACHE: Mutex<Option<HashMap<PathBuf, FolderCache>>> = Mutex::new(None);

fn lock_cache() -> MutexGuard<'static, Option<HashMap<PathBuf, FolderCache>>> {
    // A panic while holding the lock leaves at worst stale entries, which the next look
    // validates like any other.
    CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The `.md` files of a folder (not starting with `.`) with their ids, 0 without a journal.
fn list(dir: &Path, folder: Option<&Folder>) -> std::io::Result<Vec<(String, u64)>> {
    let keep = |name: &str| name.ends_with(".md") && !name.starts_with('.');
    if let Some(folder) = folder {
        return Ok(folder
            .list()?
            .into_iter()
            .filter(|entry| keep(&entry.name))
            .map(|entry| (entry.name, entry.id))
            .collect());
    }
    Ok(fs::read_dir(dir)?
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| keep(name))
        .map(|name| (name, 0))
        .collect())
}

/// Reads the `.md` files of each folder in `dirs`, parsing only files the journal can't
/// vouch for, in one parallel pass across all folders. One result per folder, in order;
/// a missing folder gives its `NotFound` error.
pub(crate) fn read_folders(dirs: &[PathBuf]) -> Vec<std::io::Result<Vec<FolderFile>>> {
    // Locked first, so no folder's journal position is older than its cached mark.
    let mut guard = lock_cache();
    let mut listed = Vec::with_capacity(dirs.len());
    for dir in dirs {
        let folder = Folder::open(dir);
        let files = list(dir, folder.as_ref());
        listed.push((folder, files));
    }
    let cache = guard.get_or_insert_with(HashMap::new);

    // Per folder: the files kept as they are and the ones to read.
    let mut plans = Vec::with_capacity(dirs.len());
    let mut to_read = Vec::new();
    for (index, (dir, (folder, files))) in dirs.iter().zip(listed).enumerate() {
        let files = match files {
            Ok(files) => files,
            Err(error) => {
                cache.remove(dir);
                plans.push(Err(error));
                continue;
            }
        };
        let mut old = cache.remove(dir).unwrap_or_default();
        let now = folder.as_ref().map(Folder::mark);
        let changes = match (&folder, old.mark, now) {
            (Some(folder), Some(mark), Some(now)) if mark.folder == now.folder => {
                let ids: HashSet<u64> = old.files.values().map(|c| c.id).collect();
                folder.changes_since(&mark, &HashSet::from([now.folder]), &ids)
            }
            _ => None,
        };
        let mut kept = HashMap::with_capacity(files.len());
        let mut order = Vec::with_capacity(files.len());
        for (name, id) in files {
            let cached = old.files.remove(&name);
            let trusted = match (&changes, &cached) {
                (Some(changes), Some(c)) => {
                    c.id != 0 && c.id == id && !c.unsettled && !changes.contains_key(&id)
                }
                _ => false,
            };
            match cached {
                Some(cached) if trusted => {
                    kept.insert(name.clone(), cached);
                }
                cached => {
                    let unsettled = match changes.as_ref().and_then(|c| c.get(&id)) {
                        Some(closed) => !closed,
                        None => changes.is_some() && cached.is_some_and(|c| c.unsettled),
                    };
                    to_read.push((index, dir.join(&name), name.clone(), id, unsettled));
                }
            }
            order.push(name);
        }
        plans.push(Ok((now, kept, order)));
    }

    let read = crate::util::par_map(to_read, |(index, path, name, id, unsettled)| {
        let cached = match fs::read_to_string(&path) {
            Ok(text) => Cached {
                id,
                unsettled,
                doc: Doc::parse(&text).map_err(|e| e.to_string()),
            },
            // A failed read (a locked file, say) is tried again next time.
            Err(error) => Cached {
                id: 0,
                unsettled,
                doc: Err(error.to_string()),
            },
        };
        (index, name, cached)
    });
    for (index, name, cached) in read {
        if let Some(Ok((_, kept, _))) = plans.get_mut(index) {
            kept.insert(name, cached);
        }
    }

    dirs.iter()
        .zip(plans)
        .map(|(dir, plan)| {
            let (mark, files, order) = plan?;
            let out = order
                .into_iter()
                .filter_map(|name| {
                    let doc = files.get(&name)?.doc.clone();
                    Some((name, doc))
                })
                .collect();
            cache.insert(dir.clone(), FolderCache { mark, files });
            Ok(out)
        })
        .collect()
}
