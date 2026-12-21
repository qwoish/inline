//! Knock: reads what the person's Knock tray app is doing, through its CLI,
//! and opens its tray to answer. Inline never answers for the person: Knock only takes
//! answers from its own window.
//!
//! `knock status` would start Knock's tray if it isn't running, so Inline asks only while
//! `KnockTray.exe` is already running. The person decides when Knock runs.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

const TIMEOUT: Duration = Duration::from_secs(5);
const OUTPUT_CAP: usize = 256 * 1024;

/// What Knock says, as much of it as Inline shows. Unknown fields are ignored, so a newer
/// Knock still reads.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnockStatus {
    /// Requests waiting for the person's answer.
    pub requests_pending: u32,
    pub jobs_running: u32,
    pub tasks_todo: u32,
    pub presence: KnockPresence,
    /// Agents checked in and working.
    pub agents: Vec<KnockAgent>,
    /// Agents waiting for the mouse and keyboard, in order.
    pub input_queue: Vec<KnockQueued>,
    pub lease: Option<KnockLease>,
    pub quiet_window: KnockQuiet,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnockPresence {
    /// `at_pc`, `away`, `busy` or `unknown`.
    pub state: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnockAgent {
    pub chat: String,
    pub title: String,
    pub status_text: String,
    pub started_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnockQueued {
    pub id: String,
    pub chat: String,
    pub lease_seconds: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnockLease {
    pub id: String,
    pub chat: String,
    /// Unix milliseconds.
    pub until: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnockQuiet {
    pub open: bool,
    pub chat: String,
    pub reason: String,
    pub until: i64,
}

/// A job an agent finished, from `knock inbox`, newest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnockDone {
    pub id: String,
    pub chat: String,
    pub summary: String,
    /// A report file's path, when the agent gave one.
    pub report: String,
    /// Unix milliseconds.
    pub created_at: i64,
    pub finished_at: i64,
    /// Put away in Knock's bar.
    pub archived: bool,
}

impl KnockStatus {
    /// The one line Inline's inbox shows, or `None` when nothing waits for the person.
    pub fn waiting_line(&self) -> Option<String> {
        match self.requests_pending {
            0 => None,
            1 => Some("1 request is waiting in Knock's bar.".into()),
            n => Some(format!("{n} requests are waiting in Knock's bar.")),
        }
    }
}

/// Where `knock.exe` is: the path set in Inline, else `knock` on PATH.
pub fn knock_exe(setting: Option<&str>) -> Option<PathBuf> {
    match setting.map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => Some(PathBuf::from(p)).filter(|p| p.is_file()),
        None => crate::plugin_run::find_on_path("knock"),
    }
}

/// Knock's status, or `None` when its tray isn't running.
pub fn knock_status(exe: &Path) -> Result<Option<KnockStatus>> {
    if !tray_running() {
        return Ok(None);
    }
    let out = run(exe, &["status"])?;
    parse_status(&out).map(Some)
}

/// The jobs agents finished, newest first, or `None` when Knock's tray isn't running.
pub fn knock_finished(exe: &Path) -> Result<Option<Vec<KnockDone>>> {
    if !tray_running() {
        return Ok(None);
    }
    let out = run(exe, &["inbox", "--limit", "50"])?;
    parse_inbox(&out).map(Some)
}

pub(crate) fn parse_inbox(json: &str) -> Result<Vec<KnockDone>> {
    #[derive(Deserialize)]
    struct Reply {
        #[serde(default)]
        ok: bool,
        #[serde(default)]
        error: Option<serde_json::Value>,
        #[serde(default)]
        inbox: Vec<KnockDone>,
    }
    let reply: Reply = serde_json::from_str(json.trim())
        .map_err(|e| Error::Invalid(format!("Knock answered in a way Inline can't read: {e}")))?;
    if !reply.ok {
        let why = reply
            .error
            .map(|e| e.as_str().map_or_else(|| e.to_string(), str::to_string))
            .unwrap_or_else(|| "no reason given".into());
        return Err(Error::Invalid(format!("Knock said no: {why}")));
    }
    Ok(reply.inbox)
}

/// Opens Knock's tray so the person can answer there.
///
/// Nothing is read back: the tray it starts may keep the output open for as long as it runs.
pub fn knock_open(exe: &Path) -> Result<()> {
    let mut child = command(exe, &["open"])
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| spawn_error(exe, e))?;
    let start = Instant::now();
    while start.elapsed() < TIMEOUT {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(_)) => return Err(Error::Invalid("Knock couldn't open its tray.".into())),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(Error::io("knock", e)),
        }
    }
    // Still running: it's the tray itself, or on its way.
    Ok(())
}

fn command(exe: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(exe);
    cmd.args(args).stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flashes when the app asks Knock.
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn spawn_error(exe: &Path, e: std::io::Error) -> Error {
    if e.kind() == std::io::ErrorKind::NotFound {
        Error::NotFound(format!(
            "Knock isn't at {}. Set where knock.exe is in Settings.",
            exe.display()
        ))
    } else {
        Error::io(exe.display(), e)
    }
}

pub(crate) fn parse_status(json: &str) -> Result<KnockStatus> {
    #[derive(Deserialize)]
    struct Reply {
        #[serde(default)]
        ok: bool,
        #[serde(default)]
        error: Option<serde_json::Value>,
        #[serde(flatten)]
        status: KnockStatus,
    }
    let reply: Reply = serde_json::from_str(json.trim())
        .map_err(|e| Error::Invalid(format!("Knock answered in a way Inline can't read: {e}")))?;
    if !reply.ok {
        let why = reply
            .error
            .map(|e| e.as_str().map_or_else(|| e.to_string(), str::to_string))
            .unwrap_or_else(|| "no reason given".into());
        return Err(Error::Invalid(format!("Knock said no: {why}")));
    }
    Ok(reply.status)
}

fn run(exe: &Path, args: &[&str]) -> Result<String> {
    let mut child = command(exe, args)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| spawn_error(exe, e))?;
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(s) = stdout.as_mut() {
            let _ = s.take(OUTPUT_CAP as u64).read_to_end(&mut buf);
        }
        buf
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Invalid(
                    "Knock didn't answer within 5 seconds.".into(),
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(Error::io("knock", e)),
        }
    }
    let bytes = reader.join().unwrap_or_default();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Whether Knock's tray is running, so asking it won't start it.
#[cfg(windows)]
pub fn tray_running() -> bool {
    if let Some(v) = std::env::var_os("INLINE_TEST_KNOCK_RUNNING") {
        return v == "1";
    }
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    // SAFETY: a process snapshot read with a correctly sized PROCESSENTRY32W, and the
    // snapshot handle is closed once.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        let mut more = Process32FirstW(snap, &mut entry) != 0;
        while more {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if name.eq_ignore_ascii_case("KnockTray.exe") {
                found = true;
                break;
            }
            more = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
        found
    }
}

#[cfg(not(windows))]
pub fn tray_running() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reads_and_says_what_waits() {
        let s = parse_status(
            r#"{"ok":true,"requests_pending":2,"jobs_running":1,"tasks_todo":3,"notes":4,
                "lease":{"id":"r1","chat":"UI-1","until":1792641900000},
                "presence":{"state":"at_pc","message":"","updated_at":0},
                "agents":[{"chat":"UI-1","title":"Screens","status_text":"125 percent","started_at":1,"updated_at":2}],
                "input_queue":[{"id":"r2","chat":"AUDIO-1","lease_seconds":300,"position":1}],
                "quiet_window":{"open":false,"waiting":0},"later_field":true}"#,
        )
        .unwrap();
        assert_eq!(s.requests_pending, 2);
        assert_eq!(s.agents[0].status_text, "125 percent");
        assert_eq!(s.input_queue[0].chat, "AUDIO-1");
        assert_eq!(s.lease.as_ref().map(|l| l.chat.as_str()), Some("UI-1"));
        assert_eq!(
            s.waiting_line().as_deref(),
            Some("2 requests are waiting in Knock's bar.")
        );
        assert_eq!(KnockStatus::default().waiting_line(), None);
        assert!(
            parse_status(r#"{"ok":false,"error":"busy"}"#)
                .unwrap_err()
                .to_string()
                .contains("Knock said no: busy")
        );
        assert!(parse_status("not json").is_err());
    }

    #[test]
    fn finished_jobs_read_with_their_summary() {
        let done = parse_inbox(
            r#"{"ok":true,"inbox":[{"id":"j1","chat":"FIX-3","status":"done","summary":"Tests pass.",
                "report":"C:\\r.md","created_at":1,"finished_at":2,"updated_at":2,"tasks_completed":[]},
                {"id":"j0","chat":"OLD-1","summary":"Put away.","archived":true}],"total":2,"next_offset":null}"#,
        )
        .unwrap();
        assert_eq!(done.len(), 2);
        assert_eq!(done[0].chat, "FIX-3");
        assert_eq!(done[0].summary, "Tests pass.");
        assert_eq!(done[0].report, "C:\\r.md");
        assert!(done[1].archived);
        assert!(parse_inbox(r#"{"ok":false,"error":"busy"}"#).is_err());
    }
}
