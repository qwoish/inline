//! Updates from a folder the user picks.
//!
//! `scripts/build.py package` writes a folder holding `Inline-Setup-<version>.exe` and `latest.json`
//! (`{"version", "setup", "sha256"}`). Inline looks there, and when the version is newer it
//! copies the setup into its cache, checks the copy's SHA-256 and runs the copy with
//! `--update --wait <pid>`, then quits. Copying first means the file that was checked is the
//! file that runs, even if the folder is a USB stick that goes away. Nothing here goes online.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::install::is_newer;
use crate::{Error, Result};

pub const LATEST_FILE: &str = "latest.json";

/// A setup bigger than this is not Inline's.
const MAX_SETUP_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Deserialize)]
struct Latest {
    version: String,
    setup: String,
    sha256: String,
}

/// A newer Inline found in the update folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub setup: PathBuf,
    pub sha256: String,
}

/// What the update folder holds compared with this copy of Inline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// The folder's version is this one or older.
    UpToDate {
        latest: String,
    },
    Newer(Release),
}

/// Reads `latest.json` in `folder`. Errors say what's wrong in words a person can act on.
pub fn check_folder(folder: &Path, current: &str) -> Result<Check> {
    let file = folder.join(LATEST_FILE);
    let text = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(if folder.is_dir() {
                Error::NotFound(format!("{} has no {LATEST_FILE}.", folder.display()))
            } else {
                Error::NotFound(format!("Can't find the folder {}.", folder.display()))
            });
        }
        Err(e) => return Err(Error::io(file.display(), e)),
    };
    let latest: Latest = serde_json::from_str(&text)
        .map_err(|e| Error::Invalid(format!("{LATEST_FILE} can't be read: {e}.")))?;
    let name = latest.setup.trim();
    if name.is_empty()
        || name.contains(['/', '\\', ':'])
        || name.contains("..")
        || !name.to_ascii_lowercase().ends_with(".exe")
    {
        return Err(Error::Invalid(format!(
            "{LATEST_FILE} names \"{name}\", which isn't a setup file in that folder."
        )));
    }
    let sha = latest.sha256.trim().to_ascii_lowercase();
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(Error::Invalid(format!(
            "{LATEST_FILE} has no proper SHA-256 for {name}."
        )));
    }
    if !is_newer(&latest.version, current) {
        return Ok(Check::UpToDate {
            latest: latest.version.trim().to_string(),
        });
    }
    Ok(Check::Newer(Release {
        version: latest.version.trim().to_string(),
        setup: folder.join(name),
        sha256: sha,
    }))
}

/// The SHA-256 of `bytes` in lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Copies the release's setup into `cache` and checks the copy. Returns the copy to run.
pub fn fetch(release: &Release, cache: &Path) -> Result<PathBuf> {
    let size = fs::metadata(&release.setup)
        .map_err(|e| Error::io(release.setup.display(), e))?
        .len();
    if size > MAX_SETUP_BYTES {
        return Err(Error::Invalid(format!(
            "{} is too big to be Inline's setup.",
            release.setup.display()
        )));
    }
    let bytes = fs::read(&release.setup).map_err(|e| Error::io(release.setup.display(), e))?;
    if sha256_hex(&bytes) != release.sha256 {
        return Err(Error::Invalid(format!(
            "{} doesn't match the SHA-256 in {LATEST_FILE}. It may be damaged or half copied; nothing was changed.",
            release.setup.display()
        )));
    }
    fs::create_dir_all(cache).map_err(|e| Error::io(cache.display(), e))?;
    let copy = cache.join(format!("Inline-Setup-{}.exe", safe(&release.version)));
    fs::write(&copy, &bytes).map_err(|e| Error::io(copy.display(), e))?;
    Ok(copy)
}

/// Everything before Inline hands over to the setup: the checked setup in `cache`, then a
/// copy of the vault in `copies`. Returns both; if either fails nothing runs.
pub fn prepare(
    release: &Release,
    cache: &Path,
    vault: &Path,
    copies: &Path,
    now_secs: u64,
) -> Result<(PathBuf, crate::copies::Copy)> {
    let setup = fetch(release, cache)?;
    match crate::copies::make_copy(vault, copies, now_secs, crate::copies::KEEP_COPIES) {
        Ok(copy) => Ok((setup, copy)),
        Err(e) => {
            let _ = fs::remove_file(&setup);
            Err(e)
        }
    }
}

/// The arguments Inline passes to the setup copy when updating itself.
pub fn update_args(pid: u32) -> Vec<String> {
    vec!["--update".into(), "--wait".into(), pid.to_string()]
}

/// Removes setup copies left in `cache` by earlier updates.
pub fn tidy_cache(cache: &Path) {
    let Ok(list) = fs::read_dir(cache) else {
        return;
    };
    for e in list.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if n.starts_with("Inline-Setup-") && n.ends_with(".exe") {
            let _ = fs::remove_file(e.path());
        }
    }
}

fn safe(version: &str) -> String {
    version
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir()
            .join("inline-updates-test")
            .join(format!("{name} é {}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("folder");
        d
    }

    fn publish(dir: &Path, version: &str, setup: &[u8], sha: Option<&str>) {
        let name = format!("Inline-Setup-{version}.exe");
        fs::write(dir.join(&name), setup).expect("setup");
        let sha = sha.map(str::to_string).unwrap_or(sha256_hex(setup));
        let json = format!(r#"{{"version":"{version}","setup":"{name}","sha256":"{sha}"}}"#);
        fs::write(dir.join(LATEST_FILE), json).expect("latest");
    }

    #[test]
    fn a_newer_setup_is_found_copied_and_checked() {
        let dir = folder("newer");
        publish(&dir, "0.12.0", b"a setup", None);
        let Check::Newer(r) = check_folder(&dir, "0.11.0").expect("check") else {
            panic!("should be newer");
        };
        assert_eq!(r.version, "0.12.0");
        let cache = dir.join("cache");
        let copy = fetch(&r, &cache).expect("fetch");
        assert_eq!(fs::read(&copy).expect("copy"), b"a setup");
        assert_eq!(update_args(42), ["--update", "--wait", "42"]);
        tidy_cache(&cache);
        assert!(!copy.exists());
    }

    #[test]
    fn an_update_copies_the_vault_first_and_stops_if_it_cannot() {
        let dir = folder("prepare");
        publish(&dir, "0.12.0", b"setup", None);
        let Ok(Check::Newer(r)) = check_folder(&dir, "0.11.0") else {
            panic!("should be newer");
        };
        let vault = dir.join("vault");
        fs::create_dir_all(&vault).expect("vault");
        fs::write(vault.join("a.md"), "a").expect("a");
        let (setup, copy) =
            prepare(&r, &dir.join("cache"), &vault, &dir.join("copies"), 5).expect("ready");
        assert!(setup.exists() && copy.path.exists());
        let e = prepare(
            &r,
            &dir.join("cache2"),
            &dir.join("gone"),
            &dir.join("copies"),
            6,
        )
        .expect_err("no vault");
        assert!(e.to_string().contains("Can't find the vault"), "{e}");
        assert!(!dir.join("cache2").join("Inline-Setup-0.12.0.exe").exists());
    }

    #[test]
    fn the_same_or_an_older_version_is_up_to_date() {
        let dir = folder("same");
        publish(&dir, "0.11.0", b"x", None);
        assert_eq!(
            check_folder(&dir, "0.11.0").expect("check"),
            Check::UpToDate {
                latest: "0.11.0".into()
            }
        );
        publish(&dir, "0.9.2", b"x", None);
        assert!(matches!(
            check_folder(&dir, "0.11.0"),
            Ok(Check::UpToDate { .. })
        ));
    }

    #[test]
    fn a_damaged_setup_is_refused_and_nothing_is_copied() {
        let dir = folder("damaged");
        publish(&dir, "0.12.0", b"good", None);
        fs::write(dir.join("Inline-Setup-0.12.0.exe"), b"goo").expect("damage");
        let Ok(Check::Newer(r)) = check_folder(&dir, "0.11.0") else {
            panic!("should be newer");
        };
        let cache = dir.join("cache");
        let e = fetch(&r, &cache).expect_err("refused");
        assert!(e.to_string().contains("doesn't match"), "{e}");
        assert!(!cache.exists());
    }

    #[test]
    fn a_bad_latest_file_says_what_is_wrong() {
        let dir = folder("bad");
        let missing = check_folder(&dir, "0.11.0").expect_err("no file");
        assert!(
            missing.to_string().contains("has no latest.json"),
            "{missing}"
        );
        let gone = check_folder(&dir.join("nope"), "0.11.0").expect_err("no folder");
        assert!(gone.to_string().contains("Can't find the folder"), "{gone}");
        publish(&dir, "0.12.0", b"x", Some("abc"));
        assert!(check_folder(&dir, "0.11.0").is_err());
        fs::write(
            dir.join(LATEST_FILE),
            r#"{"version":"0.12.0","setup":"..\\evil.exe","sha256":"00"}"#,
        )
        .expect("write");
        let e = check_folder(&dir, "0.11.0").expect_err("outside");
        assert!(e.to_string().contains("isn't a setup file"), "{e}");
        fs::write(dir.join(LATEST_FILE), "not json").expect("write");
        assert!(check_folder(&dir, "0.11.0").is_err());
    }
}
