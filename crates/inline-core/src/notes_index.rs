//! The notes index: each note's metadata, kept up to date without reading unchanged notes.
//!
//! Markdown stays the truth. The index is disposable: `.inline/notes-meta.tsv` on disk (for
//! vaults with many notes) and a copy in memory that also keeps parsed notes for the life of
//! the process. A refresh trusts an entry only when the change journal ([`crate::changes`])
//! vouches that its file hasn't been touched since the index's mark. Otherwise it reads the
//! file and compares its SHA-256 digest, as every scan did before the journal was used.
//!
//! Inline's own writes need no special handling: they reach the journal like any other.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard};

use crate::changes::{Folder, Mark};
use crate::frontmatter::Doc;
use crate::notes::{NOTES_DIR, Note};
use crate::store::sha256_hex;
use crate::{Result, Vault};

const NOTES_META_CACHE: &str = ".inline/notes-meta.tsv";
const NOTES_META_HEADER: &str = "v5";
/// Smaller vaults read every note quickly and keep no index file.
const NOTES_META_MIN_FILES: usize = 64;
/// How far the journal may move past the index file's mark before a look that changed
/// nothing still rewrites the file, so later processes keep reading only a little of it.
const SAVE_AFTER_JOURNAL_BYTES: i64 = 256 << 10;

pub(crate) const META_FLAG_FOR: u8 = 1 << 0;
pub(crate) const META_FLAG_SHARE: u8 = 1 << 1;
pub(crate) const META_FLAG_REMIND: u8 = 1 << 2;
pub(crate) const META_FLAG_ARCHIVED: u8 = 1 << 3;
pub(crate) const META_FLAG_LINKS: u8 = 1 << 4;
pub(crate) const META_FLAG_ABOUT: u8 = 1 << 5;
pub(crate) const META_FLAG_SAVED: u8 = 1 << 6;

/// What note queries filter on before reading a note.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct NoteMeta {
    digest: String,
    pub(crate) flags: u8,
    pub(crate) id: String,
    pub(crate) about: String,
}

impl NoteMeta {
    fn from_note(note: &Note, digest: String) -> Self {
        let about = note
            .about()
            .map(|target| target.to_string())
            .unwrap_or_default();
        let flags = [
            (note.is_letter(), META_FLAG_FOR),
            (note.is_shared(), META_FLAG_SHARE),
            (note.remind().is_some(), META_FLAG_REMIND),
            (note.is_archived(), META_FLAG_ARCHIVED),
            (note.doc.meta.contains_key("links"), META_FLAG_LINKS),
            (!about.is_empty(), META_FLAG_ABOUT),
            (note.saved_kind().is_some(), META_FLAG_SAVED),
        ]
        .into_iter()
        .filter_map(|(has, flag)| has.then_some(flag))
        .fold(0, |flags, flag| flags | flag);
        Self {
            digest,
            flags,
            id: note.id.clone(),
            about,
        }
    }
}

#[derive(Clone)]
struct Entry {
    /// The file id the entry was read from; 0 means never trust it without reading.
    file: u64,
    /// The journal showed a change to this file without a close yet: it may still be
    /// written, so it is read again until a close is seen.
    unsettled: bool,
    meta: NoteMeta,
    /// Parsed in this process, when something asked for it.
    note: Option<Note>,
}

struct NotesIndex {
    dir: PathBuf,
    /// Everything before this journal position is reflected in `entries`.
    mark: Option<Mark>,
    /// The mark in the index file, to decide when a quiet look still rewrites it.
    saved_mark: Option<Mark>,
    entries: HashMap<String, Entry>,
    /// Files that couldn't be read or parsed in the last refresh.
    problems: Vec<String>,
}

static NOTES_INDEX: Mutex<Option<NotesIndex>> = Mutex::new(None);

fn lock_index() -> MutexGuard<'static, Option<NotesIndex>> {
    // A panic while holding the lock leaves at worst a stale index, which the next
    // refresh validates like any other.
    NOTES_INDEX
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn parse_note(
    bytes: &[u8],
    name: String,
    rel: String,
) -> std::result::Result<Note, String> {
    let text = std::str::from_utf8(bytes).map_err(|error| format!("{rel}: {error}"))?;
    let doc = Doc::parse(text).map_err(|error| format!("{rel}: {error}"))?;
    Ok(Note {
        id: doc.get_str("id").unwrap_or_else(|| rel.clone()),
        name,
        rel,
        doc,
    })
}

/// Enough of a SHA-256 digest to tell two versions of a note apart.
fn content_digest(bytes: &[u8]) -> String {
    let mut digest = sha256_hex(bytes);
    digest.truncate(32);
    digest
}

fn note_rel(stem: &str) -> String {
    format!("{NOTES_DIR}/{stem}.md")
}

/// The notes folder's Markdown files as `(stem, file id)`, ids 0 without a journal.
fn list_notes(dir: &Path, folder: Option<&Folder>) -> Option<Vec<(String, u64)>> {
    if let Some(folder) = folder {
        let listed = folder.list().ok()?;
        return Some(
            listed
                .into_iter()
                .filter_map(|entry| {
                    let stem = entry.name.strip_suffix(".md")?;
                    if stem.starts_with('.') || !entry.is_file {
                        return None;
                    }
                    // Links aren't notes, as before; other reparse points (cloud files) are.
                    if entry.reparse
                        && !fs::symlink_metadata(dir.join(&entry.name))
                            .is_ok_and(|meta| meta.file_type().is_file())
                    {
                        return None;
                    }
                    Some((stem.to_owned(), entry.id))
                })
                .collect(),
        );
    }
    let entries = fs::read_dir(dir).ok()?;
    Some(
        entries
            .flatten()
            .filter_map(|entry| {
                let file = entry.file_name().into_string().ok()?;
                let stem = file.strip_suffix(".md")?;
                (!stem.starts_with('.') && entry.file_type().is_ok_and(|kind| kind.is_file()))
                    .then(|| (stem.to_owned(), 0))
            })
            .collect(),
    )
}

/// Brings the in-memory index for `dir` up to date and returns it locked, or `None` when
/// the notes folder can't be listed.
fn refresh(vault: &Vault, dir: &Path) -> Option<MutexGuard<'static, Option<NotesIndex>>> {
    // Locked first: the journal position must not be older than the index's mark, or a
    // refresh racing another thread would fall back to reading every note.
    let mut guard = lock_index();
    let folder = Folder::open(dir);
    let listed = list_notes(dir, folder.as_ref())?;
    let use_file = listed.len() >= NOTES_META_MIN_FILES;
    let cache_path = vault.path(NOTES_META_CACHE);
    if guard.as_ref().is_none_or(|index| index.dir != dir) {
        let mut index = NotesIndex {
            dir: dir.to_path_buf(),
            mark: None,
            saved_mark: None,
            entries: HashMap::new(),
            problems: Vec::new(),
        };
        if use_file
            && let Ok(raw) = fs::read_to_string(&cache_path)
            && let Some((mark, entries)) = parse_index_file(&raw)
        {
            index.mark = mark;
            index.saved_mark = mark;
            index.entries = entries;
        }
        *guard = Some(index);
    }
    let index = guard.as_mut()?;
    let now = folder.as_ref().map(Folder::mark);
    let changes = match (&folder, index.mark, now) {
        (Some(folder), Some(old), Some(now)) if old.folder == now.folder => {
            let files: HashSet<u64> = index
                .entries
                .values()
                .map(|e| e.file)
                .filter(|&f| f != 0)
                .collect();
            folder.changes_since(&old, &HashSet::from([now.folder]), &files)
        }
        _ => None,
    };

    let mut old = std::mem::take(&mut index.entries);
    let mut kept = HashMap::with_capacity(listed.len());
    let mut to_read = Vec::new();
    for (stem, file) in listed {
        let entry = old.remove(&stem);
        let trusted = match (&changes, &entry) {
            (Some(changes), Some(entry)) => {
                entry.file != 0
                    && entry.file == file
                    && !entry.unsettled
                    && !changes.contains_key(&file)
            }
            _ => false,
        };
        match entry {
            Some(entry) if trusted => {
                kept.insert(stem, entry);
            }
            _ => {
                // Still unsettled unless this look saw the file's close.
                let unsettled = match changes.as_ref().and_then(|c| c.get(&file)) {
                    Some(closed) => !closed,
                    None => changes.is_some() && entry.as_ref().is_some_and(|e| e.unsettled),
                };
                to_read.push((stem, file, unsettled, entry));
            }
        }
    }
    let mut changed = !old.is_empty();
    let results = crate::util::par_map(to_read, |(stem, file, unsettled, previous)| {
        let rel = note_rel(&stem);
        let bytes = match fs::read(dir.join(format!("{stem}.md"))) {
            Ok(bytes) => bytes,
            Err(error) => return Err(format!("{rel}: {error}")),
        };
        let digest = content_digest(&bytes);
        if let Some(previous) = previous.filter(|p| p.meta.digest == digest) {
            let same = previous.file == file && previous.unsettled == unsettled;
            return Ok((
                stem,
                Entry {
                    file,
                    unsettled,
                    ..previous
                },
                !same,
            ));
        }
        let note = parse_note(&bytes, stem.clone(), rel)?;
        let meta = NoteMeta::from_note(&note, digest);
        Ok((
            stem,
            Entry {
                file,
                unsettled,
                meta,
                note: Some(note),
            },
            true,
        ))
    });
    let mut problems = Vec::new();
    for result in results {
        match result {
            Ok((stem, entry, differs)) => {
                changed |= differs;
                kept.insert(stem, entry);
            }
            Err(problem) => problems.push(problem),
        }
    }
    changed |= problems != index.problems;
    index.entries = kept;
    index.problems = problems;
    index.mark = now;

    if use_file {
        let moved_far = match (index.saved_mark, now) {
            (Some(saved), Some(now)) => {
                saved.journal != now.journal
                    || saved.folder != now.folder
                    || now.usn - saved.usn > SAVE_AFTER_JOURNAL_BYTES
            }
            (None, None) => false,
            _ => true,
        };
        if (changed || moved_far) && save_index_file(&cache_path, now, &index.entries).is_ok() {
            index.saved_mark = now;
        }
    }
    Some(guard)
}

/// Notes whose metadata passes `keep` or whose file name is `name`, each read and parsed
/// at most once per process while it stays unchanged.
fn select(
    index: &mut NotesIndex,
    keep: &(impl Fn(&NoteMeta) -> bool + Sync),
    name: Option<&str>,
) -> (Vec<Note>, Vec<String>) {
    let wanted = |stem: &str, meta: &NoteMeta| {
        name.is_some_and(|name| name.eq_ignore_ascii_case(stem)) || keep(meta)
    };
    let missing: Vec<String> = index
        .entries
        .iter()
        .filter(|(stem, entry)| entry.note.is_none() && wanted(stem, &entry.meta))
        .map(|(stem, _)| stem.clone())
        .collect();
    let dir = index.dir.clone();
    let parsed = crate::util::par_map(missing, |stem| {
        let rel = note_rel(&stem);
        let bytes = match fs::read(dir.join(format!("{stem}.md"))) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return (stem, None),
            Err(error) => return (stem, Some(Err(format!("{rel}: {error}")))),
        };
        let digest = content_digest(&bytes);
        let parsed = parse_note(&bytes, stem.clone(), rel).map(|note| (note, digest));
        (stem, Some(parsed))
    });
    let mut problems = index.problems.clone();
    let mut gone = Vec::new();
    for (stem, result) in parsed {
        match result {
            Some(Ok((note, digest))) => {
                if let Some(entry) = index.entries.get_mut(&stem) {
                    // Changed since the refresh: filter on what it says now. Digest, metadata
                    // and note always describe the same bytes; the journal (or the digest)
                    // shows the change to the next refresh.
                    if entry.meta.digest != digest {
                        entry.meta = NoteMeta::from_note(&note, digest);
                    }
                    entry.note = Some(note);
                }
            }
            Some(Err(problem)) => problems.push(problem),
            None => gone.push(stem),
        }
    }
    let mut out: Vec<Note> = index
        .entries
        .iter()
        .filter(|(stem, entry)| !gone.contains(stem) && wanted(stem, &entry.meta))
        .filter_map(|(_, entry)| entry.note.clone())
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.rel.cmp(&b.rel)));
    (out, problems)
}

impl Vault {
    /// Every note, oldest first, and the files that couldn't be read.
    pub fn notes(&self) -> (Vec<Note>, Vec<String>) {
        self.notes_by_meta(|_| true)
    }

    /// The note files that couldn't be read, as vault paths (`notes/x.md`), so the app can
    /// say a file was skipped instead of letting a damaged note look deleted.
    pub fn unreadable_notes(&self) -> Vec<String> {
        let (_, problems) = self.notes_by_meta(|_| false);
        let mut files: Vec<String> = problems
            .iter()
            .map(|p| {
                p.split_once(": ")
                    .map_or(p.as_str(), |(rel, _)| rel)
                    .to_string()
            })
            .collect();
        files.sort();
        files.dedup();
        files
    }

    /// Notes whose indexed metadata passes `keep_meta`.
    pub(crate) fn notes_by_meta(
        &self,
        keep_meta: impl Fn(&NoteMeta) -> bool + Sync,
    ) -> (Vec<Note>, Vec<String>) {
        self.notes_by_meta_or_name(keep_meta, None)
    }

    pub(crate) fn notes_by_meta_or_name(
        &self,
        keep_meta: impl Fn(&NoteMeta) -> bool + Sync,
        name: Option<&str>,
    ) -> (Vec<Note>, Vec<String>) {
        let dir = self.path(NOTES_DIR);
        let in_batch = READ_BATCH.with(|batch| batch.borrow().depth > 0);
        let refreshed = READ_BATCH.with(|batch| batch.borrow().notes.as_deref() == Some(&*dir));
        let mut guard = if in_batch && refreshed {
            let guard = lock_index();
            if guard.as_ref().is_some_and(|index| index.dir == dir) {
                Some(guard)
            } else {
                drop(guard);
                refresh(self, &dir)
            }
        } else {
            refresh(self, &dir)
        };
        let Some(index) = guard.as_mut().and_then(|g| g.as_mut()) else {
            return (Vec::new(), Vec::new());
        };
        if in_batch {
            READ_BATCH.with(|batch| batch.borrow_mut().notes = Some(dir.clone()));
        }
        select(index, &keep_meta, name)
    }

    /// Starts a read batch on this thread: until the returned guard drops, note lookups
    /// share one refresh of the notes index, so one desktop action checks the notes folder
    /// once. For read-only model building: any vault write ends the shared refresh.
    #[must_use = "the batch ends when the guard drops"]
    pub fn read_batch(&self) -> ReadBatchGuard {
        READ_BATCH.with(|batch| batch.borrow_mut().depth += 1);
        ReadBatchGuard {
            _not_send: std::marker::PhantomData,
        }
    }

    /// Like [`Vault::read_batch`], and profile item lookups in the batch (ids, backlinks)
    /// use the items of `profiles`, already loaded by the caller, instead of reading every
    /// item file again. A write in the batch drops them and lookups read the files.
    #[must_use = "the batch ends when the guard drops"]
    pub fn read_batch_with_profiles(&self, profiles: &[crate::vault::Profile]) -> ReadBatchGuard {
        let guard = self.read_batch();
        READ_BATCH.with(|batch| {
            let mut batch = batch.borrow_mut();
            if batch.items.is_none() {
                let items = profiles.iter().flat_map(|p| p.items().cloned()).collect();
                batch.items = Some(Rc::new(items));
            }
        });
        guard
    }
}

/// Ends a [`Vault::read_batch`] when dropped. Tied to the thread that started it.
pub struct ReadBatchGuard {
    _not_send: std::marker::PhantomData<Rc<()>>,
}

impl Drop for ReadBatchGuard {
    fn drop(&mut self) {
        READ_BATCH.with(|batch| {
            let mut batch = batch.borrow_mut();
            batch.depth = batch.depth.saturating_sub(1);
            if batch.depth == 0 {
                batch.notes = None;
                batch.items = None;
            }
        });
    }
}

struct ReadBatch {
    depth: u32,
    /// The notes folder already refreshed in this batch.
    notes: Option<PathBuf>,
    /// Profile items the caller already loaded, for this batch only.
    items: Option<Rc<Vec<crate::vault::Item>>>,
}

thread_local! {
    static READ_BATCH: RefCell<ReadBatch> = const {
        RefCell::new(ReadBatch {
            depth: 0,
            notes: None,
            items: None,
        })
    };
}

/// Ends this thread's shared refresh. Called whenever the vault write lock changes hands.
pub(crate) fn clear_read_batch() {
    READ_BATCH.with(|batch| {
        let mut batch = batch.borrow_mut();
        batch.notes = None;
        batch.items = None;
    });
}

/// Profile items seeded into this thread's read batch, if any.
pub(crate) fn read_batch_items() -> Option<Rc<Vec<crate::vault::Item>>> {
    READ_BATCH.with(|batch| batch.borrow().items.clone())
}

/// Index file: a header line `v5 <checksum> <journal> <folder> <usn>` (journal fields `-`
/// without a mark), then one tab-separated line per note:
/// `stem digest flags id about file unsettled`.
type IndexFile = (Option<Mark>, HashMap<String, Entry>);

fn parse_index_file(raw: &str) -> Option<IndexFile> {
    let (header, body) = raw.split_once('\n')?;
    let mut cols = header.split('\t');
    if cols.next()? != NOTES_META_HEADER {
        return None;
    }
    let checksum = cols.next()?;
    let mark_cols = [cols.next()?, cols.next()?, cols.next()?];
    if cols.next().is_some() {
        return None;
    }
    let signed = format!("{}\n{body}", mark_cols.join("\t"));
    if sha256_hex(signed.as_bytes()) != checksum {
        return None;
    }
    let mark = match mark_cols {
        ["-", "-", "-"] => None,
        [journal, folder, usn] => Some(Mark {
            journal: journal.parse().ok()?,
            folder: folder.parse().ok()?,
            usn: usn.parse().ok()?,
        }),
    };
    let mut entries = HashMap::with_capacity(body.len() / 120);
    for line in body.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        let [stem, digest, flags, id, about, file, unsettled] = cols[..] else {
            return None;
        };
        let entry = Entry {
            file: file.parse().ok()?,
            unsettled: match unsettled {
                "0" => false,
                "1" => true,
                _ => return None,
            },
            meta: NoteMeta {
                digest: digest.to_owned(),
                flags: flags.parse().ok()?,
                id: id.to_owned(),
                about: about.to_owned(),
            },
            note: None,
        };
        if entries.insert(stem.to_owned(), entry).is_some() {
            return None;
        }
    }
    Some((mark, entries))
}

fn save_index_file(
    path: &Path,
    mark: Option<Mark>,
    entries: &HashMap<String, Entry>,
) -> Result<()> {
    use std::fmt::Write;
    let mut body = String::with_capacity(entries.len() * 120);
    let mut stems: Vec<&String> = entries.keys().collect();
    stems.sort_unstable();
    for stem in stems {
        let entry = &entries[stem];
        let meta = &entry.meta;
        if [stem.as_str(), &meta.id, &meta.about]
            .iter()
            .any(|field| field.contains(['\n', '\r', '\t']))
        {
            // Not representable: left out, so the next process reads that note.
            continue;
        }
        let _ = writeln!(
            body,
            "{stem}\t{}\t{}\t{}\t{}\t{}\t{}",
            meta.digest,
            meta.flags,
            meta.id,
            meta.about,
            entry.file,
            u8::from(entry.unsettled)
        );
    }
    let mark_cols = match mark {
        Some(m) => format!("{}\t{}\t{}", m.journal, m.folder, m.usn),
        None => "-\t-\t-".to_owned(),
    };
    let checksum = sha256_hex(format!("{mark_cols}\n{body}").as_bytes());
    crate::util::cache_write(
        path,
        format!("{NOTES_META_HEADER}\t{checksum}\t{mark_cols}\n{body}").as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_file_round_trips_and_rejects_damage() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("index.tsv");
        let note = parse_note(
            b"---\nid: A1\nfor: agents\nabout: 'profile:main'\n---\nHi\n",
            "a".into(),
            "notes/a.md".into(),
        )
        .unwrap();
        let entry = Entry {
            file: 42,
            unsettled: true,
            meta: NoteMeta::from_note(&note, "d".into()),
            note: Some(note),
        };
        let mark = Some(Mark {
            journal: 7,
            folder: 9,
            usn: 1234,
        });
        let entries = HashMap::from([("a".to_owned(), entry)]);
        save_index_file(&path, mark, &entries).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        let (read_mark, read) = parse_index_file(&raw).unwrap();
        assert_eq!(read_mark, mark);
        let a = &read["a"];
        assert_eq!((a.file, a.unsettled), (42, true));
        assert_eq!(a.meta, entries["a"].meta);
        assert!(a.note.is_none());

        // Any edit to the body or the mark invalidates the whole file.
        assert!(parse_index_file(&raw.replace("1234", "1235")).is_none());
        assert!(parse_index_file(&raw.replace("\t42\t", "\t43\t")).is_none());
        assert!(parse_index_file(&raw.replacen("v5", "v4", 1)).is_none());

        save_index_file(&path, None, &entries).unwrap();
        let (none, _) = parse_index_file(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(none.is_none());
    }
}
