//! Installing Inline for one user, without admin rights.
//!
//! `Inline-Setup.exe` is a small program with Inline's files appended to it (the payload).
//! It copies them into `%LOCALAPPDATA%\Programs\Inline`, keeps a copy of itself without the
//! payload as the uninstaller, puts the folder on the user's PATH so `inl` works in any
//! terminal, adds a Start menu entry and an entry in Windows' Installed apps. What touches
//! Windows itself (the registry and the shortcut) goes through [`System`], so all of this can
//! be tested with throwaway folders and a stand-in. The vault and settings are never touched.

use std::fs;
use std::path::{Path, PathBuf};

use crate::{Error, Result};

pub const APP_EXE: &str = "Inline.exe";
pub const INL_EXE: &str = "inl.exe";
pub const UNINSTALL_EXE: &str = "Uninstall Inline.exe";
pub const VERSION_FILE: &str = "version.txt";
pub const SHORTCUT: &str = "Inline.lnk";

/// The end of a setup program: the payload's length, then this.
const MAGIC: &[u8; 8] = b"INLPAY01";

/// What Setup carries: Inline's version and its files by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    pub version: String,
    pub files: Vec<(String, Vec<u8>)>,
}

impl Payload {
    /// The payload as it's appended to the setup program, with the length and mark after it.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut entry = |name: &str, data: &[u8]| {
            out.extend_from_slice(&(name.len() as u32).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&(data.len() as u64).to_le_bytes());
            out.extend_from_slice(data);
        };
        entry(VERSION_FILE, self.version.as_bytes());
        for (name, data) in &self.files {
            entry(name, data);
        }
        let len = out.len() as u64;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(MAGIC);
        out
    }
}

/// Splits a setup program into the program alone and its payload. A program without one is
/// an uninstaller (or a build with nothing appended yet).
pub fn split_setup(exe: &[u8]) -> Result<(&[u8], Option<Payload>)> {
    let bad = || Error::Invalid("This setup file is damaged. Download it again.".into());
    let Some(tail) = exe.len().checked_sub(16).map(|n| &exe[n..]) else {
        return Ok((exe, None));
    };
    if &tail[8..] != MAGIC {
        return Ok((exe, None));
    }
    let len = u64::from_le_bytes(tail[..8].try_into().map_err(|_| bad())?) as usize;
    let start = exe
        .len()
        .checked_sub(16)
        .and_then(|n| n.checked_sub(len))
        .ok_or_else(bad)?;
    let body = &exe[start..exe.len() - 16];
    fn take<'a>(body: &'a [u8], at: &mut usize, n: usize) -> Option<&'a [u8]> {
        let end = at.checked_add(n).filter(|e| *e <= body.len())?;
        let out = &body[*at..end];
        *at = end;
        Some(out)
    }
    let mut at = 0usize;
    let mut entries = Vec::new();
    while at < body.len() {
        let mut next = |n: usize| take(body, &mut at, n).ok_or_else(bad);
        let n = u32::from_le_bytes(next(4)?.try_into().map_err(|_| bad())?) as usize;
        let name = String::from_utf8(next(n)?.to_vec()).map_err(|_| bad())?;
        let n = u64::from_le_bytes(next(8)?.try_into().map_err(|_| bad())?) as usize;
        let data = next(n)?.to_vec();
        // Only plain file names: nothing may land outside the install folder.
        if name.is_empty() || name.contains(['/', '\\', ':']) || name == ".." {
            return Err(bad());
        }
        entries.push((name, data));
    }
    let mut version = None;
    let mut files = Vec::new();
    for (name, data) in entries {
        if name == VERSION_FILE {
            version = Some(String::from_utf8(data).map_err(|_| bad())?);
        } else {
            files.push((name, data));
        }
    }
    let version = version.ok_or_else(bad)?;
    Ok((&exe[..start], Some(Payload { version, files })))
}

/// Whether version `a` is newer than `b`, comparing numbers part by part (`0.12.0` > `0.9.3`).
pub fn is_newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        v.trim()
            .trim_start_matches('v')
            .split(['.', '-', '+'])
            .map_while(|p| p.parse().ok())
            .collect()
    };
    let (a, b) = (parts(a), parts(b));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (
            a.get(i).copied().unwrap_or(0),
            b.get(i).copied().unwrap_or(0),
        );
        if x != y {
            return x > y;
        }
    }
    false
}

/// Where Inline goes for this user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub dir: PathBuf,
    /// The Start menu's Programs folder.
    pub start_menu: PathBuf,
}

impl Target {
    /// `%LOCALAPPDATA%\Programs\Inline`, and the user's Start menu.
    pub fn for_this_user() -> Result<Target> {
        let var = |n: &str| {
            std::env::var_os(n)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .ok_or_else(|| Error::Invalid(format!("Windows didn't say where {n} is.")))
        };
        Ok(Target {
            dir: var("LOCALAPPDATA")?.join("Programs").join("Inline"),
            start_menu: var("APPDATA")?
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        })
    }

    pub fn app(&self) -> PathBuf {
        self.dir.join(APP_EXE)
    }

    pub fn uninstaller(&self) -> PathBuf {
        self.dir.join(UNINSTALL_EXE)
    }

    pub fn shortcut(&self) -> PathBuf {
        self.start_menu.join(SHORTCUT)
    }

    /// The version installed here, if any.
    pub fn installed_version(&self) -> Option<String> {
        fs::read_to_string(self.dir.join(VERSION_FILE))
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }
}

/// Inline's entry in Windows' Installed apps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallEntry {
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub location: PathBuf,
    pub uninstall: String,
    pub icon: PathBuf,
    pub size_kb: u32,
}

/// What Setup changes in Windows besides files in the install folder.
pub trait System {
    /// The user's own PATH, as stored (it may hold `%VARIABLES%`).
    fn user_path(&self) -> Result<String>;
    fn set_user_path(&mut self, path: &str) -> Result<()>;
    fn set_uninstall_entry(&mut self, entry: &UninstallEntry) -> Result<()>;
    fn remove_uninstall_entry(&mut self) -> Result<()>;
    fn make_shortcut(&mut self, lnk: &Path, target: &Path) -> Result<()>;
    /// Takes away "start at login" (Inline writes it from Settings) if it starts this app.
    fn forget_start_at_login(&mut self, app: &Path) -> Result<()>;
}

/// Whether a "start at login" command line starts this program.
pub fn starts_app(command: &str, app: &Path) -> bool {
    let command = command.trim();
    let exe = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest),
        None => command.split(" --").next().unwrap_or(command),
    };
    exe.trim().to_lowercase() == app.to_string_lossy().to_lowercase()
}

fn same_dir(a: &str, b: &Path) -> bool {
    let norm = |s: &str| s.trim().trim_end_matches(['\\', '/']).to_lowercase();
    norm(a) == norm(&b.to_string_lossy())
}

/// The user's PATH with `dir` added at the end, or `None` when it's there already.
pub fn path_with(path: &str, dir: &Path) -> Option<String> {
    if path.split(';').any(|p| same_dir(p, dir)) {
        return None;
    }
    let mut out = path.trim_end_matches(';').to_string();
    if !out.is_empty() {
        out.push(';');
    }
    out.push_str(&dir.to_string_lossy());
    Some(out)
}

/// The user's PATH without `dir`, or `None` when it wasn't there.
pub fn path_without(path: &str, dir: &Path) -> Option<String> {
    let kept: Vec<&str> = path
        .split(';')
        .filter(|p| !p.is_empty() && !same_dir(p, dir))
        .collect();
    let had = path.split(';').filter(|p| !p.is_empty()).count();
    (kept.len() != had).then(|| kept.join(";"))
}

/// The window message (`RegisterWindowMessageW`) that asks a running Inline to save what's open
/// and quit. Setup sends it to the windows marked with [`MAIN_MARK`].
pub const ASK_QUIT: &str = "InlineQuit";
/// The window property that marks Inline's main window.
pub const MAIN_MARK: &str = "InlineMainWindow";

/// What installing did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The version that was there before, if any.
    pub previous: Option<String>,
    pub version: String,
}

/// Writes a file by writing beside it and renaming it into place, so a stopped Setup never
/// leaves half a program. A program that's running (an agent's `inl mcp`, say) can't be
/// written over but can be renamed, so the old one moves aside first and keeps running;
/// [`tidy`] removes it later.
fn put(path: &Path, data: &[u8]) -> Result<()> {
    let new = path.with_extension("new");
    fs::write(&new, data).map_err(|e| Error::io(new.display(), e))?;
    if path.exists() {
        let mut aside = None;
        for n in 0..100 {
            let old = path.with_extension(format!("old{n}"));
            if !old.exists() || fs::remove_file(&old).is_ok() {
                aside = Some(old);
                break;
            }
        }
        let moved = aside.is_some_and(|old| fs::rename(path, old).is_ok());
        if !moved && fs::remove_file(path).is_err() {
            let _ = fs::remove_file(&new);
            return Err(Error::Busy(format!(
                "{} is in use. Quit Inline from the tray, then try again.",
                path.display()
            )));
        }
    }
    fs::rename(&new, path).map_err(|e| Error::io(path.display(), e))
}

/// Removes programs an earlier install moved aside, where nothing runs them any more.
pub fn tidy(dir: &Path) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if moved_aside(&e.path()) {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// A file [`put`] moved aside: `name.old<N>`.
fn moved_aside(p: &Path) -> bool {
    p.extension()
        .map(|x| x.to_string_lossy().to_lowercase())
        .and_then(|x| x.strip_prefix("old").map(str::to_string))
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Installs `payload` into `target`, with `stub` (Setup without its payload) as the
/// uninstaller. An older version than the one there is refused unless `allow_older`.
pub fn install(
    target: &Target,
    payload: &Payload,
    stub: &[u8],
    allow_older: bool,
    sys: &mut dyn System,
) -> Result<Installed> {
    let previous = target.installed_version();
    if let Some(prev) = &previous
        && !allow_older
        && is_newer(prev, &payload.version)
    {
        return Err(Error::Invalid(format!(
            "Inline {prev} is installed, which is newer than {}. Nothing was changed.",
            payload.version
        )));
    }
    fs::create_dir_all(&target.dir).map_err(|e| Error::io(target.dir.display(), e))?;
    tidy(&target.dir);
    for (name, data) in &payload.files {
        put(&target.dir.join(name), data)?;
    }
    put(&target.uninstaller(), stub)?;
    put(&target.dir.join(VERSION_FILE), payload.version.as_bytes())?;
    // What was moved aside and isn't running goes now; what is running goes next time.
    tidy(&target.dir);

    if let Some(path) = path_with(&sys.user_path()?, &target.dir) {
        sys.set_user_path(&path)?;
    }
    fs::create_dir_all(&target.start_menu)
        .map_err(|e| Error::io(target.start_menu.display(), e))?;
    sys.make_shortcut(&target.shortcut(), &target.app())?;
    let size: u64 = payload
        .files
        .iter()
        .map(|(_, d)| d.len() as u64)
        .sum::<u64>()
        + stub.len() as u64;
    sys.set_uninstall_entry(&UninstallEntry {
        name: "Inline".into(),
        version: payload.version.clone(),
        publisher: "Inline".into(),
        location: target.dir.clone(),
        uninstall: format!("\"{}\" --uninstall", target.uninstaller().display()),
        icon: target.app(),
        size_kb: (size / 1024).min(u64::from(u32::MAX)) as u32,
    })?;
    Ok(Installed {
        previous,
        version: payload.version.clone(),
    })
}

/// Takes away what Setup added: Inline's own files, then the shortcut, PATH and the
/// Installed apps entry. The vault, settings and caches stay. Returns what's left for after
/// the running uninstaller exits: itself, programs still running (an open Inline, an agent's
/// `inl mcp`), moved aside since Windows can't delete a running program but can rename it,
/// and the folder. The files go first, so if one can't be moved nothing else has changed and
/// Uninstall can run again.
pub fn uninstall(target: &Target, sys: &mut dyn System) -> Result<Vec<PathBuf>> {
    let me = target.uninstaller();
    let files: Vec<PathBuf> = fs::read_dir(&target.dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    // Every file is moved aside first: a running program can be renamed, and if one can't,
    // the ones already moved go back, so nothing has changed.
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut gone = Vec::new();
    for p in files {
        if p == me {
            continue;
        }
        if moved_aside(&p) {
            gone.push(p);
            continue;
        }
        let aside = (0..100)
            .map(|n| p.with_extension(format!("old{n}")))
            .find(|a| !a.exists());
        match aside.map(|a| fs::rename(&p, &a).map(|()| a)) {
            Some(Ok(a)) => {
                moved.push((p, a.clone()));
                gone.push(a);
            }
            failed => {
                for (orig, a) in moved.iter().rev() {
                    let _ = fs::rename(a, orig);
                }
                let why = match failed {
                    Some(Err(e)) => e.to_string(),
                    _ => "no free name to move it to".into(),
                };
                return Err(Error::Busy(format!(
                    "{} is in use ({why}). Quit Inline from the tray and close AI tools using Inline, then try again. Nothing was changed.",
                    p.display()
                )));
            }
        }
    }
    // What still runs stays until it stops; the uninstaller's cleanup keeps trying.
    let mut left: Vec<PathBuf> = gone
        .into_iter()
        .filter(|a| fs::remove_file(a).is_err())
        .collect();
    let lnk = target.shortcut();
    if lnk.exists() {
        fs::remove_file(&lnk).map_err(|e| Error::io(lnk.display(), e))?;
    }
    if let Some(path) = path_without(&sys.user_path()?, &target.dir) {
        sys.set_user_path(&path)?;
    }
    sys.forget_start_at_login(&target.app())?;
    sys.remove_uninstall_entry()?;
    if me.exists() {
        left.push(me);
    }
    left.push(target.dir.clone());
    Ok(left)
}

/// Whether some of what's left is a program that's still running, not only the uninstaller.
pub fn still_running(left: &[PathBuf]) -> bool {
    left.iter().any(|p| moved_aside(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        path: String,
        entry: Option<UninstallEntry>,
        shortcuts: Vec<(PathBuf, PathBuf)>,
        login: Option<String>,
    }

    impl System for Fake {
        fn user_path(&self) -> Result<String> {
            Ok(self.path.clone())
        }
        fn set_user_path(&mut self, path: &str) -> Result<()> {
            self.path = path.to_string();
            Ok(())
        }
        fn set_uninstall_entry(&mut self, entry: &UninstallEntry) -> Result<()> {
            self.entry = Some(entry.clone());
            Ok(())
        }
        fn remove_uninstall_entry(&mut self) -> Result<()> {
            self.entry = None;
            Ok(())
        }
        fn make_shortcut(&mut self, lnk: &Path, target: &Path) -> Result<()> {
            fs::write(lnk, b"lnk").unwrap();
            self.shortcuts
                .push((lnk.to_path_buf(), target.to_path_buf()));
            Ok(())
        }
        fn forget_start_at_login(&mut self, app: &Path) -> Result<()> {
            self.login = self.login.take().filter(|c| !starts_app(c, app));
            Ok(())
        }
    }

    fn payload(version: &str) -> Payload {
        Payload {
            version: version.into(),
            files: vec![
                (APP_EXE.into(), format!("app {version}").into_bytes()),
                (INL_EXE.into(), b"inl".to_vec()),
            ],
        }
    }

    #[test]
    fn a_setup_carries_its_payload_and_its_stub_is_the_uninstaller() {
        let mut exe = b"MZ the program".to_vec();
        let p = payload("0.11.0");
        exe.extend(p.to_bytes());
        let (stub, got) = split_setup(&exe).unwrap();
        assert_eq!(stub, b"MZ the program");
        assert_eq!(got.unwrap(), p);
        // The stub alone has nothing appended.
        assert_eq!(split_setup(stub).unwrap().1, None);
        // Cut short, it says it's damaged rather than reading past the end.
        let mut cut = exe.clone();
        cut.drain(20..40);
        assert!(split_setup(&cut).is_err());
        // Two stray bytes before the end are damage too.
        let mut extra = b"MZ".to_vec();
        let mut bytes = p.to_bytes();
        let len = u64::from_le_bytes(bytes[bytes.len() - 16..bytes.len() - 8].try_into().unwrap());
        bytes.splice(bytes.len() - 16..bytes.len() - 16, [0u8, 0u8]);
        let n = bytes.len();
        bytes[n - 16..n - 8].copy_from_slice(&(len + 2).to_le_bytes());
        extra.extend(bytes);
        assert!(split_setup(&extra).is_err());
        // A name that would leave the folder is refused.
        let bad = Payload {
            version: "1".into(),
            files: vec![("..\\evil.exe".into(), vec![1])],
        };
        let mut exe = b"MZ".to_vec();
        exe.extend(bad.to_bytes());
        assert!(split_setup(&exe).is_err());
    }

    #[test]
    fn start_at_login_goes_only_when_it_starts_this_copy() {
        let app = Path::new(r"C:\Users\Ana María\AppData\Local\Programs\Inline\Inline.exe");
        let ours = format!("\"{}\" --minimized", app.display());
        assert!(starts_app(&ours, app));
        assert!(starts_app(
            &ours.to_uppercase().replace("--MINIMIZED", "--minimized"),
            app
        ));
        assert!(starts_app(&format!("{} --minimized", app.display()), app));
        assert!(!starts_app(
            r#""D:\Portable\Inline\Inline.exe" --minimized"#,
            app
        ));
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("0.12.0", "0.9.3"));
        assert!(is_newer("1.0", "0.99.99"));
        assert!(is_newer("v0.11.1", "0.11"));
        assert!(!is_newer("0.11.0", "0.11"));
        assert!(!is_newer("0.10.9", "0.11.0"));
    }

    #[test]
    fn path_gains_the_folder_once_and_loses_only_it() {
        let dir = Path::new(r"C:\Users\Ana María\AppData\Local\Programs\Inline");
        let p = path_with(r"C:\tools;%USERPROFILE%\bin;", dir).unwrap();
        assert_eq!(p, format!(r"C:\tools;%USERPROFILE%\bin;{}", dir.display()));
        assert_eq!(path_with(&p.to_uppercase(), dir), None);
        assert_eq!(path_with(&format!("{}\\", dir.display()), dir), None);
        assert_eq!(path_with("", dir).unwrap(), dir.display().to_string());
        assert_eq!(
            path_without(&p, dir).unwrap(),
            r"C:\tools;%USERPROFILE%\bin"
        );
        assert_eq!(path_without(r"C:\tools", dir), None);
    }

    #[test]
    fn install_update_and_uninstall_leave_the_vault_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("Ana María Löwe-Øster with a long name");
        let target = Target {
            dir: home.join("AppData\\Local\\Programs\\Inline"),
            start_menu: home.join("Start Menu\\Programs"),
        };
        let vault = home.join("Inline");
        fs::create_dir_all(&vault).unwrap();
        fs::write(vault.join("note.md"), "mine").unwrap();
        let mut sys = Fake {
            path: r"C:\tools".into(),
            ..Default::default()
        };

        let first = install(&target, &payload("0.11.0"), b"stub", false, &mut sys).unwrap();
        assert_eq!(first.previous, None);
        assert_eq!(fs::read(target.app()).unwrap(), b"app 0.11.0");
        assert_eq!(fs::read(target.uninstaller()).unwrap(), b"stub");
        assert_eq!(target.installed_version().as_deref(), Some("0.11.0"));
        assert!(sys.path.ends_with(&*target.dir.to_string_lossy()));
        assert_eq!(sys.shortcuts, [(target.shortcut(), target.app())]);
        let e = sys.entry.clone().unwrap();
        assert_eq!(e.version, "0.11.0");
        assert!(e.uninstall.contains("--uninstall"));

        // An update replaces the program even while the old one runs: it moves aside, and
        // is removed straight after when nothing runs it (else by the next install).
        fs::write(target.dir.join("inl.old7"), b"left from before").unwrap();
        let path_before = sys.path.clone();
        let up = install(&target, &payload("0.12.0"), b"stub", false, &mut sys).unwrap();
        assert_eq!(up.previous.as_deref(), Some("0.11.0"));
        assert_eq!(fs::read(target.app()).unwrap(), b"app 0.12.0");
        assert_eq!(sys.path, path_before);
        assert!(!target.dir.join("inl.old7").exists());
        assert!(!target.dir.join("Inline.old0").exists());

        // An older one is refused and changes nothing.
        let err = install(&target, &payload("0.11.0"), b"stub", false, &mut sys).unwrap_err();
        assert!(err.to_string().contains("newer than 0.11.0"), "{err}");
        assert_eq!(fs::read(target.app()).unwrap(), b"app 0.12.0");

        // A file that can't even be moved stops Uninstall before anything else changes.
        {
            use std::os::windows::fs::OpenOptionsExt;
            let held = fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(target.dir.join(INL_EXE))
                .unwrap();
            let e = uninstall(&target, &mut sys).unwrap_err();
            assert!(e.to_string().contains("Nothing was changed"), "{e}");
            assert!(sys.entry.is_some() && target.shortcut().exists());
            assert!(target.app().exists() && target.uninstaller().exists());
            assert!(sys.path.ends_with(&*target.dir.to_string_lossy()));
            drop(held);
        }
        // Uninstall takes every file of Inline's, also ones a later version added.
        fs::write(target.dir.join("FONTS-later.txt"), b"x").unwrap();
        let left = uninstall(&target, &mut sys).unwrap();
        assert_eq!(left, [target.uninstaller(), target.dir.clone()]);
        let rest: Vec<_> = fs::read_dir(&target.dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        assert_eq!(rest, [target.uninstaller()]);
        assert!(!target.app().exists() && !target.shortcut().exists());
        assert_eq!(sys.entry, None);
        assert_eq!(sys.path, r"C:\tools");
        assert_eq!(fs::read_to_string(vault.join("note.md")).unwrap(), "mine");
    }
}
