//! Copies of the vault: a zip made before every update and
//! whenever asked (`inl snapshot`), the newest few kept.
//!
//! A copy holds every file in the vault except `.inline\history` (the vault's own undo
//! history, which can be large and is made again) and the lock files. It is written under a
//! temporary name and renamed when complete, so a half-made copy never looks like a copy.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::{Error, Result};

/// How many copies are kept unless the caller says otherwise.
pub const KEEP_COPIES: usize = 3;

/// How often, and how far apart, a file that another program has is tried again.
const TRIES: usize = 20;
const AGAIN: Duration = Duration::from_millis(100);

const PREFIX: &str = "Vault ";
const SUFFIX: &str = " UTC.zip";

/// A finished copy of the vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    pub path: PathBuf,
    pub bytes: u64,
    /// When it was made, as in its name: `2026-12-21 at 14.30.05`, UTC.
    pub made: String,
}

/// Where copies go when no folder was picked: a folder named after the vault, beside it
/// (`%USERPROFILE%\Inline copies` for the usual vault). Not under the cache, which is
/// Inline's to delete, and not inside the vault, which would copy the copies.
pub fn default_copies_dir(vault: &Path) -> PathBuf {
    let name = vault
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "Vault".into());
    vault
        .parent()
        .unwrap_or(vault)
        .join(format!("{name} copies"))
}

/// Zips `vault` into `into`, then keeps only the newest `keep` copies there.
pub fn make_copy(vault: &Path, into: &Path, now_secs: u64, keep: usize) -> Result<Copy> {
    if !vault.is_dir() {
        return Err(Error::NotFound(format!(
            "Can't find the vault at {}.",
            vault.display()
        )));
    }
    if inside(into, vault) {
        return Err(Error::Invalid(
            "Copies can't go inside the vault itself. Pick a folder outside it.".into(),
        ));
    }
    fs::create_dir_all(into).map_err(|e| Error::io(into.display(), e))?;
    let made = stamp(now_secs);
    // The name is taken by making it, so copies started in the same second (the app's
    // button and an agent's `inl snapshot`) each get their own; each writes its own
    // temporary file.
    let mut n = 1;
    let (name, path) = loop {
        let name = if n == 1 {
            format!("{PREFIX}{made}{SUFFIX}")
        } else {
            format!("{PREFIX}{made} ({n}){SUFFIX}")
        };
        let path = into.join(&name);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => break (name, path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 1000 => n += 1,
            Err(e) => return Err(Error::io(path.display(), e)),
        }
    };
    let part = into.join(format!("{name}.{}.part", std::process::id()));
    if let Err(e) = write_zip(vault, &part) {
        let _ = fs::remove_file(&part);
        let _ = fs::remove_file(&path);
        return Err(e);
    }
    if let Err(e) = fs::rename(&part, &path) {
        let _ = fs::remove_file(&part);
        let _ = fs::remove_file(&path);
        return Err(Error::io(path.display(), e));
    }
    let bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    prune(into, keep.max(1));
    let made = name
        .as_str()
        .strip_prefix(PREFIX)
        .and_then(|n| n.strip_suffix(SUFFIX))
        .unwrap_or(&made)
        .to_string();
    Ok(Copy { path, bytes, made })
}

/// The copies in `dir`, newest first.
pub fn list_copies(dir: &Path) -> Vec<Copy> {
    let Ok(list) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Copy> = list
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            let made = n.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?.to_string();
            let bytes = e.metadata().map(|m| m.len()).unwrap_or(0);
            Some(Copy {
                path: e.path(),
                bytes,
                made,
            })
        })
        .collect();
    // The stamp sorts by time; "(2)" sorts after the plain name made the same second.
    out.sort_by(|a, b| b.made.cmp(&a.made));
    out
}

fn prune(dir: &Path, keep: usize) {
    for old in list_copies(dir).into_iter().skip(keep) {
        let _ = fs::remove_file(old.path);
    }
}

/// `2026-12-21 at 14.30.05`: sorts by time and is allowed in a Windows file name.
fn stamp(secs: u64) -> String {
    // 2026-12-21T14:30:05Z
    let t = crate::util::rfc3339(secs);
    format!("{} at {}", &t[..10], t[11..19].replace(':', "."))
}

/// Whether `a` (which may not exist yet) is `b` or inside it.
fn inside(a: &Path, b: &Path) -> bool {
    let Ok(b) = fs::canonicalize(b) else {
        return false;
    };
    let mut rest = Vec::new();
    let mut at = a;
    loop {
        if let Ok(real) = fs::canonicalize(at) {
            return rest
                .iter()
                .rev()
                .fold(real, |p, n| p.join(n))
                .starts_with(&b);
        }
        match (at.parent(), at.file_name()) {
            (Some(up), Some(name)) => {
                rest.push(name.to_os_string());
                at = up;
            }
            _ => return false,
        }
    }
}

/// What a copy leaves out, by the path inside the vault with `/` between parts.
fn left_out(rel: &str) -> bool {
    rel == ".inline/history"
        || rel.starts_with(".inline/history/")
        || rel == ".inline/write.pending"
        || (rel.starts_with(".inline/") && rel.ends_with(".lock"))
        // What Inline is halfway through writing: it has the real name a moment later.
        || rel
            .rsplit('/')
            .next()
            .is_some_and(|n| n.starts_with('.') && n.ends_with(".tmp"))
}

/// Opens a file or a folder to copy. One that another program has for a moment, or that's on
/// its way out, is tried again. None when it's gone.
fn patiently<T>(path: &Path, open: impl Fn(&Path) -> std::io::Result<T>) -> Result<Option<T>> {
    let mut tries = 0;
    loop {
        match open(path) {
            Ok(t) => return Ok(Some(t)),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) if tries == TRIES => return Err(Error::io(path.display(), e)),
            Err(_) => std::thread::sleep(AGAIN),
        }
        tries += 1;
    }
}

fn write_zip(vault: &Path, part: &Path) -> Result<()> {
    let file = fs::File::create(part).map_err(|e| Error::io(part.display(), e))?;
    let mut zip = ZipWriter::new(file);
    let mut stack = vec![(vault.to_path_buf(), String::new())];
    let mut buf = vec![0u8; 64 * 1024];
    while let Some((dir, rel)) = stack.pop() {
        // One that went away while the copy was made isn't part of the vault any more.
        let list = match patiently(&dir, |d| fs::read_dir(d))? {
            Some(l) => l,
            None if rel.is_empty() => {
                return Err(Error::NotFound(format!("{} isn't there.", dir.display())));
            }
            None => continue,
        };
        let mut entries: Vec<_> = list.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            let inner = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            if left_out(&inner) {
                continue;
            }
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                zip.add_directory(format!("{inner}/"), SimpleFileOptions::default())
                    .map_err(|err| Error::Io(format!("{inner}: {err}")))?;
                stack.push((e.path(), inner));
                continue;
            }
            let path = e.path();
            let Some(mut src) = patiently(&path, |p| fs::File::open(p))? else {
                continue;
            };
            let size = src.metadata().map(|m| m.len()).unwrap_or(0);
            let opts = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .large_file(size > u32::MAX as u64);
            zip.start_file(inner.as_str(), opts)
                .map_err(|err| Error::Io(format!("{inner}: {err}")))?;
            loop {
                let n = src
                    .read(&mut buf)
                    .map_err(|err| Error::io(path.display(), err))?;
                if n == 0 {
                    break;
                }
                zip.write_all(&buf[..n])
                    .map_err(|err| Error::io(part.display(), err))?;
            }
        }
    }
    let file = zip
        .finish()
        .map_err(|err| Error::Io(format!("{}: {err}", part.display())))?;
    file.sync_all().map_err(|e| Error::io(part.display(), e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str) -> PathBuf {
        let d = std::env::temp_dir()
            .join("inline-copies-test")
            .join(format!("{name} Zoë {}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("place");
        d
    }

    fn names(zip: &Path) -> Vec<String> {
        let mut z = zip::ZipArchive::new(fs::File::open(zip).expect("open")).expect("zip");
        let mut out: Vec<String> = (0..z.len())
            .map(|i| {
                z.by_index(i)
                    .expect("entry")
                    .name()
                    .expect("name")
                    .to_string()
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn a_copy_holds_the_vault_without_its_history() {
        let root = place("holds");
        let vault = root.join("My vault");
        fs::create_dir_all(vault.join("notes/Grocery ünï")).expect("notes");
        fs::create_dir_all(vault.join(".inline/history/ab")).expect("history");
        fs::write(vault.join("notes/Grocery ünï/list.md"), "milk").expect("note");
        fs::write(vault.join(".inline/history/ab/1"), "old").expect("old");
        fs::write(vault.join(".inline/log.jsonl"), "{}").expect("log");
        fs::write(vault.join(".inline/write.lock"), "").expect("lock");
        let into = default_copies_dir(&vault);
        assert_eq!(into, root.join("My vault copies"));
        let copy = make_copy(&vault, &into, 1_766_327_405, 3).expect("copy");
        assert_eq!(copy.made, "2025-12-21 at 14.30.05");
        assert_eq!(
            names(&copy.path),
            [
                ".inline/",
                ".inline/log.jsonl",
                "notes/",
                "notes/Grocery ünï/",
                "notes/Grocery ünï/list.md"
            ]
        );
        let mut z = zip::ZipArchive::new(fs::File::open(&copy.path).expect("open")).expect("zip");
        let mut text = String::new();
        z.by_name("notes/Grocery ünï/list.md")
            .expect("note")
            .read_to_string(&mut text)
            .expect("read");
        assert_eq!(text, "milk");
        assert_eq!(
            fs::read_to_string(vault.join("notes/Grocery ünï/list.md")).expect("still"),
            "milk"
        );
    }

    #[test]
    fn a_copy_is_made_while_the_vault_is_written_to() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let root = place("busy");
        let vault = root.join("v");
        fs::create_dir_all(vault.join(".inline")).expect("vault");
        fs::create_dir_all(vault.join("notes/going")).expect("notes");
        fs::write(vault.join("a.md"), "a").expect("a");
        fs::write(vault.join(".inline/write.pending"), "x").expect("pending");
        fs::write(vault.join(".spellbook.toml.01ABC.tmp"), "x").expect("half");
        fs::write(vault.join("mine.tmp"), "kept").expect("mine");
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                // A file and a folder that come and go.
                while !stop.load(Ordering::Relaxed) {
                    let _ = fs::create_dir_all(vault.join("notes/going"));
                    let _ = fs::write(vault.join("notes/going/b.md"), "b");
                    let _ = fs::remove_dir_all(vault.join("notes/going"));
                }
            });
            for n in 0..40 {
                let made = make_copy(&vault, &root.join("copies"), 1_766_327_405 + n, 2);
                let copy = match made {
                    Ok(c) => c,
                    Err(e) => {
                        stop.store(true, Ordering::Relaxed);
                        panic!("{e}");
                    }
                };
                let has = names(&copy.path);
                assert!(has.contains(&"a.md".into()) && has.contains(&"mine.tmp".into()));
                assert!(
                    !has.iter()
                        .any(|n| n.contains("pending") || n.contains("01ABC"))
                );
            }
            stop.store(true, Ordering::Relaxed);
        });
    }

    #[test]
    fn only_the_newest_copies_are_kept() {
        let root = place("newest");
        let vault = root.join("v");
        fs::create_dir_all(&vault).expect("vault");
        fs::write(vault.join("a.md"), "a").expect("a");
        let into = root.join("copies");
        fs::create_dir_all(&into).expect("copies");
        fs::write(into.join("not a copy.zip"), "x").expect("other");
        for s in [100, 200, 300, 400, 400] {
            make_copy(&vault, &into, s, 3).expect("copy");
        }
        let kept: Vec<String> = list_copies(&into).into_iter().map(|c| c.made).collect();
        assert_eq!(
            kept,
            [
                "1970-01-01 at 00.06.40 (2)",
                "1970-01-01 at 00.06.40",
                "1970-01-01 at 00.05.00"
            ]
        );
        assert!(
            !fs::read_dir(&into)
                .expect("dir")
                .flatten()
                .any(|e| e.file_name().to_string_lossy().ends_with(".part"))
        );
        assert!(into.join("not a copy.zip").exists());
    }

    #[test]
    fn copies_made_at_once_each_land() {
        let root = place("at once");
        let vault = root.join("v");
        fs::create_dir_all(&vault).expect("vault");
        fs::write(vault.join("a.md"), "a".repeat(200_000)).expect("a");
        let into = root.join("copies");
        let made: Vec<_> = std::thread::scope(|s| {
            let jobs: Vec<_> = (0..4)
                .map(|_| s.spawn(|| make_copy(&vault, &into, 500, 10)))
                .collect();
            jobs.into_iter()
                .map(|j| j.join().expect("thread"))
                .collect()
        });
        assert!(made.iter().all(Result::is_ok), "{made:?}");
        assert_eq!(list_copies(&into).len(), 4);
    }

    #[test]
    fn copies_never_go_inside_the_vault_and_a_missing_vault_is_said() {
        let root = place("inside");
        let vault = root.join("v");
        fs::create_dir_all(&vault).expect("vault");
        let e = make_copy(&vault, &vault.join("copies"), 1, 3).expect_err("inside");
        assert!(e.to_string().contains("inside the vault"), "{e}");
        assert!(make_copy(&vault, &vault.join("a/b"), 1, 3).is_err());
        let e = make_copy(&root.join("gone"), &root.join("c"), 1, 3).expect_err("gone");
        assert!(e.to_string().contains("Can't find the vault"), "{e}");
    }
}
