//! Newer versions of Inline: from its releases on GitHub, or from a folder the user picks.
//!
//! `scripts/build.py package` writes `Inline-Setup-<version>.exe` and `latest.json`
//! (`{"version", "setup", "sha256"}`). When that version is newer, Inline gets the setup into its
//! cache, checks its SHA-256 there and runs it with `--update --wait <pid>`, then quits. The file
//! that was checked is the file that runs, even if a folder is on a stick that goes away.
//!
//! What comes from GitHub also has a `signature`, made with a key that is on neither GitHub nor
//! anyone's PC but the maker's, so whoever gets into the page of releases still can't have Inline run
//! something else. In a folder it may be left out, for a build of your own.

use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::install::is_newer;
use crate::online::{self, Download};
use crate::{Error, Result};

pub const LATEST_FILE: &str = "latest.json";

/// A setup bigger than this is not Inline's.
const MAX_SETUP_BYTES: u64 = 512 * 1024 * 1024;
const MAX_LATEST_BYTES: u64 = 64 * 1024;

/// Where Inline is made. Someone who releases an Inline of their own changes this and the key.
pub const HOME: &str = "https://github.com/qwoish/inline";
/// The page with the newest release, for a person to open.
pub const NEWEST_PAGE: &str = "https://github.com/qwoish/inline/releases/latest";
/// The public half of the key releases are signed with (ECDSA P-256).
const UPDATE_KEY: &str =
    "KiPoNcMj/13etAeBRHXFZyqmV3FXd68QSt+dqstXFVU7TTM+EW/8IVXPjAJWbqkYRpv0HPjtKnWQXAgcVDN7OQ==";
/// In a debug build, another address and key to try updates with: `http://127.0.0.1:8000 <key>`.
const TEST_HOME: &str = "INLINE_TEST_UPDATES";

#[derive(Debug, Deserialize)]
struct Latest {
    version: String,
    setup: String,
    sha256: String,
    signature: Option<String>,
}

/// Where a release's setup is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setup {
    File(PathBuf),
    Online(String),
}

/// A newer Inline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub setup: Setup,
    pub sha256: String,
}

/// The newest version there is, compared with this copy of Inline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// The newest there is this one or older.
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
    let (latest, signature) = read(&text)?;
    if let Some(signature) = signature {
        check_signature(&latest, &signature, UPDATE_KEY)?;
    }
    let setup = Setup::File(folder.join(&latest.setup));
    Ok(compared(latest, setup, current))
}

/// Asks GitHub which version is the newest. Only `latest.json` is fetched, and it counts only when
/// it's signed. [`Error::Io`] when GitHub couldn't be reached.
pub fn check_github(current: &str) -> Result<Check> {
    let (home, key) = home();
    check_online(&home, &key, current)
}

fn home() -> (String, String) {
    if cfg!(debug_assertions)
        && let Ok(test) = std::env::var(TEST_HOME)
        && let Some((home, key)) = test.split_once(' ')
    {
        return (home.to_string(), key.to_string());
    }
    (HOME.to_string(), UPDATE_KEY.to_string())
}

fn check_online(home: &str, key: &str, current: &str) -> Result<Check> {
    let url = format!("{home}/releases/latest/download/{LATEST_FILE}");
    let bytes = online::get(&url, MAX_LATEST_BYTES, &Download::default())?;
    let (latest, signature) = read(&String::from_utf8_lossy(&bytes))?;
    check_signature(&latest, &signature.unwrap_or_default(), key)?;
    let setup = Setup::Online(format!(
        "{home}/releases/download/v{}/{}",
        latest.version, latest.setup
    ));
    Ok(compared(latest, setup, current))
}

/// `latest.json`, with everything in it that ends up in a path or an address looked at, and its
/// signature.
fn read(text: &str) -> Result<(Latest, Option<String>)> {
    let mut latest: Latest = serde_json::from_str(text)
        .map_err(|e| Error::Invalid(format!("{LATEST_FILE} can't be read: {e}.")))?;
    let version = latest.version.trim();
    if version.is_empty()
        || !version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c))
    {
        return Err(Error::Invalid(format!(
            "{LATEST_FILE} has no proper version."
        )));
    }
    let name = latest.setup.trim();
    if !name.to_ascii_lowercase().ends_with(".exe")
        || name.contains("..")
        || name.contains(|c: char| "/\\:".contains(c) || c.is_control())
    {
        return Err(Error::Invalid(format!(
            "{LATEST_FILE} names \"{name}\", which isn't a setup file."
        )));
    }
    let sha = latest.sha256.trim().to_ascii_lowercase();
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(Error::Invalid(format!(
            "{LATEST_FILE} has no proper SHA-256 for {name}."
        )));
    }
    let signature = latest.signature.take();
    let (version, setup) = (version.to_string(), name.to_string());
    Ok((
        Latest {
            version,
            setup,
            sha256: sha,
            signature: None,
        },
        signature,
    ))
}

fn compared(latest: Latest, setup: Setup, current: &str) -> Check {
    if is_newer(&latest.version, current) {
        Check::Newer(Release {
            version: latest.version,
            setup,
            sha256: latest.sha256,
        })
    } else {
        Check::UpToDate {
            latest: latest.version,
        }
    }
}

/// What a release's signature is over.
fn signed_text(latest: &Latest) -> String {
    format!(
        "Inline update\n{}\n{}\n{}\n",
        latest.version, latest.setup, latest.sha256
    )
}

fn check_signature(latest: &Latest, signature: &str, key: &str) -> Result<()> {
    let bytes = |s: &str| {
        let bytes = base64::engine::general_purpose::STANDARD.decode(s.trim());
        bytes.ok().and_then(|b| <[u8; 64]>::try_from(b).ok())
    };
    let hash: [u8; 32] = Sha256::digest(signed_text(latest)).into();
    match (bytes(signature), bytes(key)) {
        (Some(signature), Some(key)) if signature_holds(&hash, &signature, &key) => Ok(()),
        _ => Err(Error::Invalid(format!(
            "Version {} isn't signed by the makers of Inline, so it's left alone.",
            latest.version
        ))),
    }
}

/// Whether `signature` (r and s) over `hash` was made with the other half of `key` (x and y).
#[cfg(windows)]
fn signature_holds(hash: &[u8; 32], signature: &[u8; 64], key: &[u8; 64]) -> bool {
    use windows_sys::Win32::Security::Cryptography::*;
    // How Windows wants a public key: which curve, how long a number is, then x and y.
    let mut blob = Vec::with_capacity(72);
    blob.extend_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob.extend_from_slice(&32u32.to_le_bytes());
    blob.extend_from_slice(key);
    let mut handle: BCRYPT_KEY_HANDLE = std::ptr::null_mut();
    // SAFETY: `blob` is readable for the length given and `handle` is written only on success. The
    // algorithm is one of Windows' own standing handles, which nobody closes.
    let made = unsafe {
        BCryptImportKeyPair(
            BCRYPT_ECDSA_P256_ALG_HANDLE,
            std::ptr::null_mut(),
            BCRYPT_ECCPUBLIC_BLOB,
            &mut handle,
            blob.as_ptr(),
            blob.len() as u32,
            0,
        )
    };
    if made != 0 {
        return false;
    }
    // SAFETY: the key was made above, both buffers are readable for the lengths given, and the key is
    // let go once, after its last use.
    unsafe {
        let said = BCryptVerifySignature(
            handle,
            std::ptr::null(),
            hash.as_ptr(),
            hash.len() as u32,
            signature.as_ptr(),
            signature.len() as u32,
            0,
        );
        BCryptDestroyKey(handle);
        said == 0
    }
}

#[cfg(not(windows))]
fn signature_holds(_: &[u8; 32], _: &[u8; 64], _: &[u8; 64]) -> bool {
    false
}

/// The SHA-256 of `bytes` in lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Gets the release's setup into `cache`, once it's the one the release is about. Returns the copy
/// to run.
pub fn fetch(release: &Release, cache: &Path, download: &Download) -> Result<PathBuf> {
    let (from, bytes) = match &release.setup {
        Setup::Online(url) => (
            "The download".to_string(),
            online::get(url, MAX_SETUP_BYTES, download)?,
        ),
        Setup::File(file) => {
            let size = fs::metadata(file)
                .map_err(|e| Error::io(file.display(), e))?
                .len();
            if size > MAX_SETUP_BYTES {
                return Err(Error::Invalid(format!(
                    "{} is too big to be Inline's setup.",
                    file.display()
                )));
            }
            let bytes = fs::read(file).map_err(|e| Error::io(file.display(), e))?;
            (file.display().to_string(), bytes)
        }
    };
    if sha256_hex(&bytes) != release.sha256 {
        return Err(Error::Invalid(format!(
            "{from} doesn't match the SHA-256 in {LATEST_FILE}. It may be damaged or half copied; nothing was changed."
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
    download: &Download,
) -> Result<(PathBuf, crate::copies::Copy)> {
    let setup = fetch(release, cache, download)?;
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

    /// A key pair for these tests, and what it signed: version 0.12.0 with `a setup` as its setup.
    const TEST_KEY: &str =
        "VKrEwqdCmRw1qxN3nXgO87hhxQFvI3b0I2Ow83elVioNiNqNiIDSSkL3Vvn8dWdRj3s0iIVRxBlEcdHVsCm57g==";
    const TEST_SIGNATURE: &str =
        "03+C5K7mD1CND4JQGkN5UQ3T9Xyx3yD4obflIGEcV/ML28Uvp74fD/xh3M7XXZNxmW9+5NlE2YEwSWj3K6L3Jw==";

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
        let copy = fetch(&r, &cache, &Download::default()).expect("fetch");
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
        let (setup, copy) = prepare(
            &r,
            &dir.join("cache"),
            &vault,
            &dir.join("copies"),
            5,
            &Download::default(),
        )
        .expect("ready");
        assert!(setup.exists() && copy.path.exists());
        let e = prepare(
            &r,
            &dir.join("cache2"),
            &dir.join("gone"),
            &dir.join("copies"),
            6,
            &Download::default(),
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
        let e = fetch(&r, &cache, &Download::default()).expect_err("refused");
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

    fn latest(version: &str, setup: &[u8], signature: &str) -> Vec<u8> {
        let sha = sha256_hex(setup);
        format!(
            r#"{{"version":"{version}","setup":"Inline-Setup-0.12.0.exe","sha256":"{sha}","signature":"{signature}"}}"#
        )
        .into_bytes()
    }

    fn github(latest: Vec<u8>, setup: &[u8]) -> String {
        crate::online::tests::serve(vec![
            ("/releases/latest/download/latest.json".into(), latest),
            (
                "/releases/download/v0.12.0/Inline-Setup-0.12.0.exe".into(),
                setup.to_vec(),
            ),
        ])
        .0
    }

    #[cfg(windows)]
    #[test]
    fn a_signed_release_online_is_found_fetched_and_checked() {
        let dir = folder("online");
        let home = github(latest("0.12.0", b"a setup", TEST_SIGNATURE), b"a setup");
        let Ok(Check::Newer(r)) = check_online(&home, TEST_KEY, "0.11.0") else {
            panic!("should be newer");
        };
        let download = Download::default();
        let copy = fetch(&r, &dir, &download).expect("fetch");
        assert_eq!(fs::read(copy).expect("copy"), b"a setup");
        assert_eq!(download.percent(), Some(100));
        assert!(matches!(
            check_online(&home, TEST_KEY, "0.12.0"),
            Ok(Check::UpToDate { .. })
        ));
        // Another setup put in its place, with the page left as it was.
        let home = github(latest("0.12.0", b"a setup", TEST_SIGNATURE), b"b setup");
        let Ok(Check::Newer(r)) = check_online(&home, TEST_KEY, "0.11.0") else {
            panic!("should be newer");
        };
        let e = fetch(&r, &dir.join("cache"), &Download::default()).expect_err("refused");
        assert!(e.to_string().contains("doesn't match"), "{e}");
        assert!(!dir.join("cache").exists());
    }

    #[cfg(windows)]
    #[test]
    fn what_someone_else_puts_online_is_left_alone() {
        let refused = |page: Vec<u8>, key: &str| {
            let e = check_online(&github(page, b"a setup"), key, "0.11.0").expect_err("refused");
            assert!(e.to_string().contains("isn't signed"), "{e}");
        };
        // Another setup, another version, no signature, half of one, and one made with another key.
        refused(latest("0.12.0", b"evil", TEST_SIGNATURE), TEST_KEY);
        refused(latest("0.13.0", b"a setup", TEST_SIGNATURE), TEST_KEY);
        refused(latest("0.12.0", b"a setup", ""), TEST_KEY);
        refused(
            latest("0.12.0", b"a setup", &TEST_SIGNATURE[..40]),
            TEST_KEY,
        );
        refused(latest("0.12.0", b"a setup", TEST_SIGNATURE), UPDATE_KEY);
        let all_zero = base64::engine::general_purpose::STANDARD.encode([0u8; 64]);
        refused(latest("0.12.0", b"a setup", &all_zero), TEST_KEY);
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_may_leave_the_signature_out_but_not_get_it_wrong() {
        let dir = folder("signed");
        fs::write(
            dir.join(LATEST_FILE),
            latest("0.12.0", b"a setup", TEST_SIGNATURE),
        )
        .expect("write");
        let e = check_folder(&dir, "0.11.0").expect_err("another key");
        assert!(e.to_string().contains("isn't signed"), "{e}");
    }

    /// Before a release goes out: `INLINE_DIST` names the folder it's in.
    #[test]
    #[ignore = "needs a release"]
    fn the_release_in_a_folder_is_signed() {
        let dist = PathBuf::from(std::env::var_os("INLINE_DIST").expect("INLINE_DIST"));
        let text = fs::read_to_string(dist.join(LATEST_FILE)).expect("latest.json");
        let (latest, signature) = read(&text).expect("readable");
        check_signature(&latest, &signature.expect("a signature"), UPDATE_KEY).expect("signed");
    }

    /// After a release went out: what GitHub gives is whole, and signed.
    #[test]
    #[ignore = "goes online"]
    fn the_newest_release_on_github_is_whole_and_signed() {
        let dir = folder("github");
        let page = format!("{HOME}/releases/latest/download/{LATEST_FILE}");
        let page = online::get(&page, MAX_LATEST_BYTES, &Download::default()).expect("the page");
        let (latest, signature) = read(&String::from_utf8_lossy(&page)).expect("readable");
        let release = Release {
            setup: Setup::Online(format!(
                "{HOME}/releases/download/v{}/{}",
                latest.version, latest.setup
            )),
            version: latest.version.clone(),
            sha256: latest.sha256.clone(),
        };
        let setup = fetch(&release, &dir, &Download::default()).expect("the setup, whole");
        println!("{} is whole", latest.version);
        fs::remove_file(setup).expect("tidy");
        let signature = signature.expect("a signature");
        check_signature(&latest, &signature, UPDATE_KEY).expect("signed");
    }
}
