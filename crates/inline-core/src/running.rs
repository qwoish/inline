//! What's using this PC's memory now, by app, and which app opened it: "Microsoft Incremental
//! Linker, opened by Claude" instead of forty lines in Task Manager.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// Programs that only stand between an app and what it opens.
const BETWEEN: [&str; 9] = [
    "cmd.exe",
    "conhost.exe",
    "openconsole.exe",
    "powershell.exe",
    "pwsh.exe",
    "bash.exe",
    "sh.exe",
    "node.exe",
    "windowsterminal.exe",
];
/// Windows opens everything through these, so they say nothing.
const ROOTS: [&str; 9] = [
    "explorer.exe",
    "services.exe",
    "svchost.exe",
    "wininit.exe",
    "winlogon.exe",
    "userinit.exe",
    "sihost.exe",
    "taskhostw.exe",
    "smss.exe",
];

/// One process.
#[derive(Debug, Clone, Default)]
struct Process {
    id: u32,
    parent: u32,
    /// `link.exe`, in small letters.
    exe: String,
    /// What it calls itself.
    name: String,
    started: u64,
    bytes: u64,
    /// Part of Windows.
    windows: bool,
}

/// An app and everything it runs under the same name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunningApp {
    pub name: String,
    pub bytes: u64,
    pub count: usize,
    /// The app that opened most of it, when that's another one.
    pub opened_by: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Running {
    pub used: u64,
    pub total: u64,
    /// The most first.
    pub apps: Vec<RunningApp>,
    /// Windows' own parts together.
    pub windows: u64,
}

fn grouped(all: Vec<Process>) -> (Vec<RunningApp>, u64) {
    let by_id: HashMap<u32, &Process> = all.iter().map(|p| (p.id, p)).collect();
    // The app at the top of what opened it. A number Windows used again belongs to a younger
    // process, which can't have opened this one.
    let top = |p: &Process| -> Option<String> {
        let (mut at, mut found) = (p, None);
        for _ in 0..32 {
            let Some(up) = by_id.get(&at.parent).copied() else {
                break;
            };
            if up.started > at.started || up.id == at.id || ROOTS.contains(&up.exe.as_str()) {
                break;
            }
            if !BETWEEN.contains(&up.exe.as_str()) {
                found = Some(up.name.clone());
            }
            at = up;
        }
        found.filter(|n| *n != p.name)
    };
    let mut windows = 0;
    let mut apps: Vec<RunningApp> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    let mut openers: Vec<HashMap<Option<String>, u64>> = Vec::new();
    for p in &all {
        let by = top(p);
        if p.windows && by.is_none() {
            windows += p.bytes;
            continue;
        }
        let i = *at.entry(&p.name).or_insert_with(|| {
            apps.push(RunningApp {
                name: p.name.clone(),
                bytes: 0,
                count: 0,
                opened_by: None,
            });
            openers.push(HashMap::new());
            apps.len() - 1
        });
        apps[i].bytes += p.bytes;
        apps[i].count += 1;
        *openers[i].entry(by).or_default() += p.bytes;
    }
    for (a, by) in apps.iter_mut().zip(openers) {
        a.opened_by = by
            .into_iter()
            .find(|(_, bytes)| *bytes > a.bytes / 2)
            .and_then(|(name, _)| name);
    }
    apps.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
    (apps, windows)
}

/// Remembers what each program calls itself, so looking again is quick.
#[derive(Debug, Default)]
pub struct Watcher {
    names: HashMap<PathBuf, (String, bool)>,
}

impl Watcher {
    /// Takes some tens of milliseconds: call it away from the window.
    pub fn look(&mut self) -> Running {
        let (used, total) = sys::memory();
        let (apps, windows) = grouped(sys::processes(self));
        Running {
            used,
            total,
            apps,
            windows,
        }
    }

    /// What a program calls itself, and whether it's part of Windows.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn name(&mut self, path: &Path, exe: &str) -> (String, bool) {
        if let Some(n) = self.names.get(path) {
            return n.clone();
        }
        let (says, maker) = crate::startup::sys::about(path);
        let plain = exe.trim_end_matches(".exe").to_string();
        let root = std::env::var("SystemRoot")
            .unwrap_or_else(|_| "C:\\Windows".into())
            .to_lowercase();
        let windows = maker.to_lowercase().starts_with("microsoft")
            && path.to_string_lossy().to_lowercase().starts_with(&root);
        // Some say a whole sentence, or only their site.
        let good = (2..=48).contains(&says.chars().count()) && !says.contains("://");
        let out = (if good { says } else { plain }, windows);
        self.names.insert(path.to_path_buf(), out.clone());
        out
    }
}

#[cfg(windows)]
mod sys {
    use std::path::PathBuf;

    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };

    use super::{Process, Watcher};

    /// Memory in use, and all there is.
    pub fn memory() -> (u64, u64) {
        // SAFETY: Plain numbers, with the size Windows checks set first.
        unsafe {
            let mut m: MEMORYSTATUSEX = std::mem::zeroed();
            m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut m) == 0 {
                return (0, 0);
            }
            (m.ullTotalPhys - m.ullAvailPhys, m.ullTotalPhys)
        }
    }

    pub fn processes(names: &mut Watcher) -> Vec<Process> {
        let mut out = Vec::new();
        // SAFETY: The snapshot is ours and closed at the end; the entry's size is set before
        // Windows fills it in.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snap, &mut e) != 0;
            while more {
                let end = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                let exe = String::from_utf16_lossy(&e.szExeFile[..end]);
                let mut p = Process {
                    id: e.th32ProcessID,
                    parent: e.th32ParentProcessID,
                    name: exe.trim_end_matches(".exe").to_string(),
                    exe: exe.to_lowercase(),
                    // One Windows won't let us ask about is its own.
                    windows: true,
                    ..Process::default()
                };
                fill(&mut p, &exe, names);
                if p.id != 0 {
                    out.push(p);
                }
                more = Process32NextW(snap, &mut e) != 0;
            }
            CloseHandle(snap);
        }
        out
    }

    fn fill(p: &mut Process, exe: &str, names: &mut Watcher) {
        // SAFETY: The handle is closed before returning, and each call writes into a local of
        // the size it's told.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, p.id);
            if h.is_null() {
                return;
            }
            let mut path = [0u16; 1024];
            let mut len = path.len() as u32;
            if QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut len) != 0 {
                let path = PathBuf::from(String::from_utf16_lossy(&path[..len as usize]));
                (p.name, p.windows) = names.name(&path, exe);
            }
            let zero = FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            };
            let (mut made, mut a, mut b, mut c) = (zero, zero, zero, zero);
            if GetProcessTimes(h, &mut made, &mut a, &mut b, &mut c) != 0 {
                p.started = u64::from(made.dwHighDateTime) << 32 | u64::from(made.dwLowDateTime);
            }
            let mut m: PROCESS_MEMORY_COUNTERS_EX2 = std::mem::zeroed();
            let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
            m.cb = size;
            if K32GetProcessMemoryInfo(h, (&raw mut m).cast(), size) != 0 {
                // What Task Manager shows: its own, without what it shares.
                p.bytes = m.PrivateWorkingSetSize as u64;
            }
            CloseHandle(h);
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use super::{Process, Watcher};
    pub fn memory() -> (u64, u64) {
        (0, 0)
    }
    pub fn processes(_: &mut Watcher) -> Vec<Process> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(id: u32, parent: u32, exe: &str, name: &str, started: u64, bytes: u64) -> Process {
        Process {
            id,
            parent,
            exe: exe.into(),
            name: name.into(),
            started,
            bytes,
            windows: false,
        }
    }

    #[test]
    fn it_says_which_app_opened_the_linker() {
        let mut host = p(9, 2, "conhost.exe", "Console Window Host", 9, 5);
        host.windows = true;
        let all = vec![
            p(1, 0, "explorer.exe", "Windows Explorer", 1, 0),
            p(2, 1, "claude.exe", "Claude", 2, 100),
            p(3, 2, "bash.exe", "bash", 3, 1),
            p(4, 3, "cargo.exe", "cargo", 4, 10),
            p(5, 4, "link.exe", "Microsoft Incremental Linker", 5, 900),
            p(6, 4, "link.exe", "Microsoft Incremental Linker", 6, 800),
            p(7, 1, "steam.exe", "Steam", 7, 50),
            host,
        ];
        let (apps, windows) = grouped(all);
        assert_eq!(apps[0].name, "Microsoft Incremental Linker");
        assert_eq!((apps[0].bytes, apps[0].count), (1700, 2));
        assert_eq!(apps[0].opened_by.as_deref(), Some("Claude"));
        assert_eq!(
            apps.iter().find(|a| a.name == "Steam").unwrap().opened_by,
            None
        );
        assert_eq!(windows, 0, "one an app opened is that app's");
    }

    #[test]
    fn a_number_used_again_is_no_parent() {
        let all = vec![
            p(2, 0, "young.exe", "Young", 50, 1),
            p(3, 2, "old.exe", "Old", 3, 1),
            // Its own parent, which must not go round for ever.
            p(4, 4, "self.exe", "Self", 4, 1),
        ];
        assert!(grouped(all).0.iter().all(|a| a.opened_by.is_none()));
    }

    #[cfg(windows)]
    #[test]
    fn this_pc_can_be_read() {
        let r = Watcher::default().look();
        assert!(r.total > r.used && r.used > 0);
        assert!(!r.apps.is_empty() && r.apps[0].bytes > 0);
    }
}
