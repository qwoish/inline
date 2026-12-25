//! Every agent that starts on this PC checks in by itself, before it has a name (Knock).
//! Claude Code does through its start hook, the others when they call `start`. A file per
//! chat, `activity/here/<chat>.json`, says which tool, where, and the process it runs in, so
//! Inline can tell when it's gone without asking anyone. Taking a name writes it in the same
//! file: the chat's own name is known again after it was compacted or opened once more.
//!
//! It also gives each agent its figure, the little animal it's drawn as.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::agents::now_ms;
use crate::util::{atomic_write, slug};
use crate::{Result, Vault};

pub const HERE_DIR: &str = "activity/here";
/// Without a process to look at, an agent that checked in counts as here this long.
const UNSEEN_MS: u64 = 60 * 60 * 1000;
/// A chat that ended is forgotten after this long; until then it gets its name back when it's
/// opened again.
const KEPT_MS: u64 = 14 * 24 * 60 * 60 * 1000;

/// The animals agents are drawn as, in the order one follows another.
pub const FIGURES: [&str; 12] = [
    "owl", "frog", "rabbit", "bear", "penguin", "mouse", "duck", "cat", "fox", "panda", "pig",
    "koala",
];

/// Where `name` starts looking for its animal: the same every time.
fn first_figure(name: &str) -> usize {
    let sum = name.trim().bytes().fold(7u32, |h, b| {
        h.wrapping_mul(31)
            .wrapping_add(u32::from(b.to_ascii_lowercase()))
    });
    sum as usize % FIGURES.len()
}

/// The animal for `name`, one that isn't in `taken` while there are any left.
pub fn figure_for(name: &str, taken: &[String]) -> String {
    let from = first_figure(name);
    (0..FIGURES.len())
        .map(|i| FIGURES[(from + i) % FIGURES.len()])
        .find(|f| !taken.iter().any(|t| t == f))
        .unwrap_or(FIGURES[from])
        .to_string()
}

/// The animal after this one.
pub fn next_figure(figure: &str) -> String {
    let at = FIGURES.iter().position(|f| *f == figure);
    FIGURES[at.map_or(0, |i| (i + 1) % FIGURES.len())].to_string()
}

/// Who is calling: the chat, when its tool says so, and the process the agent runs in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Caller {
    pub chat: Option<String>,
    /// Its number, and when it started: Windows gives numbers out again.
    pub process: Option<(u32, u64)>,
}

impl Caller {
    /// Whoever runs this process: `inl` for an agent, by hand or as its MCP server.
    pub fn of_this_process() -> Self {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let named = var("CLAUDE_PID")
            .and_then(|p| p.parse().ok())
            .and_then(|p| Some((p, sys::started(p)?)));
        Self {
            chat: var("CLAUDE_CODE_SESSION_ID").or_else(|| var("CODEX_THREAD_ID")),
            process: named.or_else(sys::opened_by),
        }
    }
}

impl Caller {
    /// A chat in the process with this number.
    pub fn of_process(chat: Option<&str>, pid: u32) -> Self {
        Self {
            chat: chat.map(str::to_string),
            process: sys::started(pid).map(|s| (pid, s)),
        }
    }
}

/// An agent's chat that's open now, or was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Here {
    /// The file's name.
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
    /// `claude-code`.
    pub tool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub folder: String,
    /// Milliseconds since 1970.
    pub since_ms: u64,
    pub seen_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<(u32, u64)>,
    /// The name it took.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub figure: String,
    /// Its tool looks for messages after each of its steps, so one written now reaches it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hears: bool,
    /// Messages it was handed and hasn't answered yet, so none comes twice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub given: Vec<String>,
    /// Its tool wakes it when a message comes, without the agent doing anything for that.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wakes: bool,
    /// The agent ended its turn, for a chat that `wakes`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resting: bool,
    /// When other agents' messages woke it, the last hour.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub woken: Vec<u64>,
    /// Inline hears when this chat is compacted or cleared, so `read` is right.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeps_track: bool,
    /// What it was given since it last started over, each with a mark of its text.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub read: BTreeMap<String, String>,
}

impl Here {
    /// Whether its process still runs. Without one, whether it was heard from in the last hour.
    pub fn open(&self, now: u64) -> bool {
        match self.process {
            Some((pid, started)) => sys::started(pid) == Some(started),
            None => now.saturating_sub(self.seen_ms) < UNSEEN_MS,
        }
    }
}

/// Who's here, for the Knock page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chats {
    pub open: Vec<Here>,
    /// Names of agents whose chat was closed.
    pub closed: Vec<String>,
}

/// A tool by the name people know: "Claude Code" for `claude-code`.
pub fn tool_name(tool: &str) -> String {
    let t = tool.trim();
    match t.to_ascii_lowercase().as_str() {
        "claude-ai" | "claude-desktop" => return "Claude Desktop".into(),
        "codex-mcp-client" => return "Codex".into(),
        "mcp" | "agent" | "" => return "An agent".into(),
        _ => {}
    }
    t.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map_or(String::new(), |f| {
                f.to_uppercase().collect::<String>() + c.as_str()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl Vault {
    fn here_file(&self, key: &str) -> PathBuf {
        self.path(&format!("{HERE_DIR}/{key}.json"))
    }

    pub(crate) fn here_by_key(&self, key: &str) -> Option<Here> {
        serde_json::from_slice(&fs::read(self.here_file(key)).ok()?).ok()
    }

    /// Every chat that checked in and isn't forgotten yet, the first one first.
    fn all_here(&self) -> Vec<Here> {
        let Ok(entries) = fs::read_dir(self.path(HERE_DIR)) else {
            return Vec::new();
        };
        let mut out: Vec<Here> = entries
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| serde_json::from_slice(&fs::read(e.path()).ok()?).ok())
            .collect();
        out.sort_by(|a, b| (a.since_ms, &a.key).cmp(&(b.since_ms, &b.key)));
        out
    }

    /// The chats open now.
    pub fn here(&self) -> Vec<Here> {
        let now = now_ms();
        self.all_here()
            .into_iter()
            .filter(|h| h.open(now))
            .collect()
    }

    /// The chats open now, and the names of agents whose chat was closed.
    pub fn chats(&self) -> Chats {
        let now = now_ms();
        let (open, gone): (Vec<Here>, Vec<Here>) =
            self.all_here().into_iter().partition(|h| h.open(now));
        let closed = gone
            .into_iter()
            .filter_map(|h| h.name)
            .filter(|n| !open.iter().any(|h| h.name.as_ref() == Some(n)))
            .collect();
        Chats { open, closed }
    }

    /// The caller's chat, if it checked in before.
    fn my_chat(&self, all: &[Here]) -> Option<Here> {
        let c = self.caller();
        if let Some(chat) = &c.chat
            && let Some(h) = all.iter().find(|h| h.chat.as_ref() == Some(chat))
        {
            return Some(h.clone());
        }
        // One process can hold several chats, each in its own project.
        let p = c.process?;
        let project = self.match_project(self.cwd()).map(|m| m.project.name);
        let mine: Vec<&Here> = all
            .iter()
            .filter(|h| h.process == Some(p) && (h.chat.is_none() || c.chat.is_none()))
            .collect();
        mine.iter()
            .find(|h| h.project == project)
            .or(mine
                .first()
                .filter(|_| mine.len() == 1 && project.is_none()))
            .map(|h| (*h).clone())
    }

    /// The caller's chat, read from its own file when its tool says which one it is.
    pub(crate) fn this_chat(&self) -> Option<Here> {
        let by_id = self.caller().chat.as_ref().and_then(|chat| {
            let h: Here =
                serde_json::from_slice(&fs::read(self.here_file(&slug(chat))).ok()?).ok()?;
            (h.chat.as_ref() == Some(chat)).then_some(h)
        });
        by_id.or_else(|| self.my_chat(&self.all_here()))
    }

    /// The name this chat took, when it's still working under it.
    pub fn my_chats_name(&self) -> Option<String> {
        let name = self.my_chat(&self.all_here())?.name?;
        self.agent_session(&name).ok().map(|a| a.name)
    }

    pub(crate) fn my_chats_project(&self) -> Option<String> {
        self.my_chat(&self.all_here())?.project
    }

    /// Puts the caller on the Knock page. Nothing happens for the user, or when Inline can't
    /// tell who calls. `name` is the one it took; `alone` says the tool runs one chat in a
    /// process, so an earlier chat in the same one is over.
    pub fn check_in(&self, name: Option<&str>, alone: bool) -> Result<Option<Here>> {
        let me = self.me();
        let caller = self.caller().clone();
        if me == crate::YOU || (caller.chat.is_none() && caller.process.is_none()) {
            return Ok(None);
        }
        let now = now_ms();
        let all = self.all_here();
        let before = self.my_chat(&all);
        for h in &all {
            let same = before.as_ref().is_some_and(|b| b.key == h.key);
            let over = alone && caller.process.is_some() && h.process == caller.process;
            if same || !(over || !h.open(now)) {
                continue;
            }
            if h.name.is_none() || now.saturating_sub(h.seen_ms) > KEPT_MS {
                let _ = fs::remove_file(self.here_file(&h.key));
                let _ = fs::remove_file(self.here_file(&h.key).with_extension("lock"));
            } else if over {
                let gone = Here {
                    process: Some((0, 0)),
                    ..h.clone()
                };
                self.write_here(&gone)?;
            }
        }
        let project = self.match_project(self.cwd()).map(|m| m.project.name);
        let named = name.and_then(|n| self.agent_session(n).ok());
        let h = match before {
            Some(b) => Here {
                since_ms: if b.open(now) { b.since_ms } else { now },
                seen_ms: now,
                process: caller.process.or(b.process),
                chat: caller.chat.or(b.chat),
                project: project.or(b.project),
                name: named.as_ref().map(|a| a.name.clone()).or(b.name),
                figure: named.and_then(|a| a.figure).unwrap_or(b.figure),
                ..b
            },
            None => {
                let key = match (&caller.chat, caller.process) {
                    (Some(c), _) => slug(c),
                    (None, Some((pid, _))) => {
                        format!("p{pid}-{}", slug(project.as_deref().unwrap_or("any")))
                    }
                    (None, None) => return Ok(None),
                };
                let figure = named
                    .as_ref()
                    .and_then(|a| a.figure.clone())
                    .unwrap_or_else(|| figure_for(&key, &self.figures_taken(None)));
                Here {
                    key,
                    chat: caller.chat,
                    tool: named.as_ref().map_or(me, |a| a.tool.clone()),
                    project,
                    folder: self.cwd().to_string_lossy().into_owned(),
                    since_ms: now,
                    seen_ms: now,
                    process: caller.process,
                    name: named.map(|a| a.name),
                    figure,
                    hears: false,
                    given: Vec::new(),
                    wakes: false,
                    resting: false,
                    woken: Vec::new(),
                    keeps_track: false,
                    read: BTreeMap::new(),
                }
            }
        };
        Ok(Some(self.write_checked_in(&h)?))
    }

    pub(crate) fn write_here(&self, h: &Here) -> Result<()> {
        let bytes = serde_json::to_vec(h)
            .map_err(|e| crate::Error::Invalid(format!("can't write who's here: {e}")))?;
        atomic_write(&self.here_file(&h.key), &bytes)
    }

    /// The animals of the chats open now, but `but`'s.
    pub(crate) fn figures_taken(&self, but: Option<&str>) -> Vec<String> {
        self.here()
            .into_iter()
            .filter(|h| but.is_none_or(|b| h.key != b))
            .map(|h| h.figure)
            .collect()
    }

    /// The animal for an agent taking the name `name`: the one its chat came in with, else one
    /// nobody here has.
    pub(crate) fn figure_of_new(&self, name: &str) -> String {
        match self.my_chat(&self.all_here()) {
            Some(h) if h.name.is_none() => h.figure,
            h => figure_for(name, &self.figures_taken(h.map(|h| h.key).as_deref())),
        }
    }
}

#[cfg(windows)]
mod sys {
    use std::collections::HashMap;

    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    /// Programs an agent's command goes through on its way here.
    const SHELLS: [&str; 9] = [
        "inl.exe",
        "cmd.exe",
        "conhost.exe",
        "openconsole.exe",
        "powershell.exe",
        "pwsh.exe",
        "bash.exe",
        "sh.exe",
        "env.exe",
    ];
    /// Reaching one of these means nobody but the user opened it.
    const USERS: [&str; 5] = [
        "explorer.exe",
        "windowsterminal.exe",
        "svchost.exe",
        "services.exe",
        "winlogon.exe",
    ];

    /// When a running process started. None when it isn't running.
    pub fn started(pid: u32) -> Option<u64> {
        /// What GetExitCodeProcess says of a process that hasn't ended.
        const STILL_ACTIVE: u32 = 259;
        if pid == 0 {
            return None;
        }
        // SAFETY: a handle opened for querying only, read and closed once; a null handle is
        // never used, and every pointer is to a local that outlives the call.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let none = FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            };
            let (mut from, mut to, mut a, mut b) = (none, none, none, none);
            let mut code = 0u32;
            let ok = GetProcessTimes(h, &mut from, &mut to, &mut a, &mut b) != 0
                && GetExitCodeProcess(h, &mut code) != 0;
            CloseHandle(h);
            (ok && code == STILL_ACTIVE)
                .then(|| (u64::from(from.dwHighDateTime) << 32) | u64::from(from.dwLowDateTime))
        }
    }

    /// The program that called this one, past any shells. None when the user did.
    pub fn opened_by() -> Option<(u32, u64)> {
        let all = processes();
        let mut at = std::process::id();
        let mut young = started(at)?;
        for _ in 0..16 {
            let up = all.get(&at)?.0;
            let exe = &all.get(&up)?.1;
            let since = started(up)?;
            // A number used again belongs to a younger process, which can't have opened this.
            if since > young || USERS.contains(&exe.as_str()) {
                return None;
            }
            if !SHELLS.contains(&exe.as_str()) {
                return Some((up, since));
            }
            (at, young) = (up, since);
        }
        None
    }

    /// Every process: who opened it, and its file name in small letters.
    fn processes() -> HashMap<u32, (u32, String)> {
        let mut out = HashMap::new();
        // SAFETY: the snapshot is checked, walked with an entry of the size it says it is,
        // and closed once.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snap, &mut e) != 0;
            while more {
                let end = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                let exe = String::from_utf16_lossy(&e.szExeFile[..end]).to_lowercase();
                out.insert(e.th32ProcessID, (e.th32ParentProcessID, exe));
                more = Process32NextW(snap, &mut e) != 0;
            }
            CloseHandle(snap);
        }
        out
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn started(_pid: u32) -> Option<u64> {
        None
    }
    pub fn opened_by() -> Option<(u32, u64)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_is_the_same_each_time_and_free_while_there_are_any() {
        let one = figure_for("FIX-3", &[]);
        assert_eq!(one, figure_for("fix-3 ", &[]));
        let two = figure_for("FIX-3", std::slice::from_ref(&one));
        assert_ne!(one, two);
        assert_eq!(two, next_figure(&one));
        let all: Vec<String> = FIGURES.iter().map(|f| f.to_string()).collect();
        assert_eq!(figure_for("FIX-3", &all), one);
        assert_eq!(next_figure("koala"), "owl");
        assert_eq!(next_figure("a dragon"), "owl");
    }

    #[cfg(windows)]
    #[test]
    fn a_process_that_runs_has_a_start_and_one_that_ended_has_none() {
        let me = std::process::id();
        assert!(sys::started(me).is_some());
        assert_eq!(sys::started(0), None);
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "exit"])
            .spawn()
            .unwrap();
        child.wait().unwrap();
        assert_eq!(sys::started(child.id()), None);
    }
}
