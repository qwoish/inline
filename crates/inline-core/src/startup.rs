//! Everything that starts with this PC, in one list: the apps Windows' own list shows, and the
//! scheduled tasks and background services it leaves out. Reading changes nothing. Switching
//! one off never removes it: an app gets the mark Task Manager gives it, a task is disabled,
//! and a service starts only when something asks for it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::needed::{Known, needed};
use crate::util::one_line;
use crate::{Error, Result};

/// How something starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StartKind {
    App,
    Task,
    Service,
}

/// Where Windows keeps it, to switch it there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
enum Kept {
    /// A value of a `Run` key, or a file in a Startup folder: the key its mark is in, whether
    /// that's the whole PC's, and its name there.
    Marked {
        machine: bool,
        key: String,
        name: String,
    },
    /// An app from the Microsoft Store: only Windows' Settings changes it.
    Store,
    Task(String),
    Service {
        name: String,
        delayed: bool,
    },
}

/// One thing that starts with the PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StartItem {
    /// The same from day to day, also when an update puts a version in its name.
    pub id: String,
    pub kind: StartKind,
    pub name: String,
    /// What it calls itself, when that says more than its name.
    pub says: String,
    pub maker: String,
    pub command: String,
    pub file: Option<PathBuf>,
    pub on: bool,
    /// Windows' own list (Settings, Apps, Startup) shows it.
    pub in_windows: bool,
    /// Its program isn't there any more.
    pub gone: bool,
    /// The PC needs it. It's only in the list while it's off, to be switched on again.
    pub needed: bool,
    kept: Kept,
}

impl StartItem {
    pub fn from_microsoft(&self) -> bool {
        self.maker.to_lowercase().starts_with("microsoft")
    }

    /// When it starts, in words.
    pub fn when(&self) -> &'static str {
        match self.kind {
            StartKind::App => "Opens when you sign in",
            StartKind::Task => "A scheduled task",
            StartKind::Service => "A background service",
        }
    }

    /// Windows' Settings is the place to change it.
    pub fn from_store(&self) -> bool {
        self.kept == Kept::Store
    }

    /// For a page's test pictures.
    pub fn made_up(kind: StartKind, name: &str, says: &str, maker: &str, on: bool) -> Self {
        Self {
            id: item_id(kind, name),
            kind,
            name: name.into(),
            says: says.into(),
            maker: maker.into(),
            command: format!("\"C:\\Program Files\\{maker}\\{name}.exe\" --background"),
            file: Some(PathBuf::from(format!(
                "C:\\Program Files\\{maker}\\{name}.exe"
            ))),
            on,
            in_windows: kind == StartKind::App,
            gone: false,
            needed: false,
            kept: Kept::Store,
        }
    }
}

/// What reading them gave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Startup {
    pub items: Vec<StartItem>,
    /// What's part of Windows, and what else the PC needs (`needed.rs`). Only counted.
    pub part_of_windows: usize,
}

/// What Inline remembers about them on this PC: what it saw, and what you switched off.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartMemory {
    /// Whether it ever looked. What's there the first time isn't news.
    looked: bool,
    seen: BTreeSet<String>,
    /// What's new and hasn't been looked at on the page.
    pub fresh: BTreeSet<String>,
    /// What you switched off here.
    off: BTreeSet<String>,
    /// Services you switched off, by their own name, and whether each waited a little.
    services: BTreeMap<String, bool>,
}

impl StartMemory {
    /// None yet is an empty one. One that can't be read is an error: it knows which services
    /// you switched off, so it's never written over.
    pub fn read(file: &Path) -> Result<Self> {
        let bytes = match std::fs::read(file) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(Error::io(file.display(), e)),
        };
        serde_json::from_slice(&bytes).map_err(|e| {
            Error::Invalid(format!(
                "Inline can't read what you switched off, in {}: {e}",
                file.display()
            ))
        })
    }

    pub fn save(&self, file: &Path) -> Result<()> {
        let text = serde_json::to_vec_pretty(self)
            .map_err(|e| Error::Invalid(format!("Couldn't write what starts: {e}")))?;
        crate::util::atomic_write(file, &text)
    }

    /// Takes in what's there now. Gives what began to start since the last look, and what you
    /// switched off that's on again. Microsoft's own come and go with updates, so they're
    /// never news.
    pub fn look(&mut self, now: &[StartItem]) -> (Vec<StartItem>, Vec<StartItem>) {
        let first = !std::mem::replace(&mut self.looked, true);
        let (mut new, mut back) = (Vec::new(), Vec::new());
        for i in now.iter().filter(|i| i.on) {
            if self.off.remove(&i.id) {
                back.push(i.clone());
            } else if !self.seen.contains(&i.id) && !first && !i.from_microsoft() {
                new.push(i.clone());
            }
        }
        for i in new.iter().chain(&back) {
            self.fresh.insert(i.id.clone());
        }
        // One that's switched off is known too, but one that comes on for the first time is
        // still new.
        self.seen
            .extend(now.iter().filter(|i| i.on || first).map(|i| i.id.clone()));
        (new, back)
    }

    /// You switched it here.
    pub fn switched(&mut self, item: &StartItem, on: bool) {
        self.seen.insert(item.id.clone());
        self.fresh.remove(&item.id);
        if on {
            self.off.remove(&item.id);
        } else {
            self.off.insert(item.id.clone());
        }
        if let Kept::Service { name, delayed } = &item.kept {
            if on {
                self.services.remove(name);
            } else {
                self.services.insert(name.clone(), *delayed);
            }
        }
    }
}

/// What's needed to switch one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Switch {
    Done,
    /// Windows has to ask first. The program and what it's told.
    Ask(String, String),
}

fn item_id(kind: StartKind, name: &str) -> String {
    static CHANGES: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r"(?i)S-1-5-[\d-]+|\{[0-9a-f-]{36}\}|_?[0-9a-f]{16,}|[\d.]+").ok()
    });
    let name = name.to_lowercase();
    let name = CHANGES
        .as_ref()
        .map_or(name.clone(), |r| r.replace_all(&name, "").into_owned());
    let kind = match kind {
        StartKind::App => "app",
        StartKind::Task => "task",
        StartKind::Service => "service",
    };
    format!("{kind}:{}", name.trim_matches([' ', '-', '_']))
}

/// A name people read: without the numbers programs hang on it. The second value says that
/// it had some, so what the program calls itself is likely better.
fn plain_name(name: &str) -> (String, bool) {
    static TAIL: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r"(?i)[-_ ]?(S-1-5-[\d-]+|\{[0-9a-f-]{36}\}|[0-9a-f]{16,}|\d+(\.\d+){2,})$").ok()
    });
    let mut out = one_line(name.trim());
    let mut cut = false;
    for p in ["electron.app.", "com.squirrel."] {
        if let Some(rest) = out.to_lowercase().strip_prefix(p) {
            out = out[out.len() - rest.len()..].to_string();
        }
    }
    for e in [".lnk", ".exe", ".url", ".bat", ".cmd"] {
        if out.to_lowercase().ends_with(e) {
            out.truncate(out.len() - e.len());
        }
    }
    while let Some(m) = TAIL.as_ref().and_then(|r| r.find(&out)) {
        if m.start() == 0 {
            break;
        }
        out.truncate(m.start());
        cut = true;
    }
    (out, cut)
}

/// Whether a program isn't there. One Windows won't let anyone look at, or a Store app's
/// stand-in, is there.
fn is_gone(file: Option<&Path>) -> bool {
    file.is_some_and(|f| {
        f.is_absolute()
            && std::fs::symlink_metadata(f).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    })
}

/// The name to show and what else it's called: `RobloxPlayerBeta` calls itself Roblox Game
/// Client, which says more.
fn best_name(name: String, says: String, numbered: bool) -> (String, String) {
    let long = !name.contains(' ') && name.chars().count() > 12 && says.contains(' ');
    let good = (3..=48).contains(&says.chars().count());
    if (numbered || long) && good {
        (says, name)
    } else if says == name {
        (name, String::new())
    } else {
        (name, says)
    }
}

/// The program in a command line: what's quoted, or everything up to its `.exe`.
fn program(command: &str) -> Option<PathBuf> {
    let c = command.trim();
    if let Some(rest) = c.strip_prefix('"') {
        return rest.split('"').next().map(PathBuf::from);
    }
    let low = c.to_ascii_lowercase();
    let end = [".exe", ".com", ".bat", ".cmd"]
        .iter()
        .filter_map(|e| low.find(e).map(|i| i + e.len()))
        .min();
    match end {
        Some(end) => c.get(..end).map(PathBuf::from),
        None => c.split_whitespace().next().map(PathBuf::from),
    }
}

/// One of `schtasks /query /xml`'s tasks, when it starts with the PC.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Task {
    path: String,
    command: String,
    author: String,
    on: bool,
}

/// What's between a tag and its end, the first one there is.
fn inside<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let from = xml.find(&format!("<{tag}>"))? + tag.len() + 2;
    let to = xml[from..].find(&format!("</{tag}>"))?;
    Some(&xml[from..from + to])
}

fn unescaped(s: &str) -> String {
    s.trim()
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The tasks that run when you sign in or the PC starts.
fn read_tasks(xml: &str) -> Vec<Task> {
    let mut out = Vec::new();
    for part in xml.split("<!-- \\").skip(1) {
        let Some((path, body)) = part.split_once(" -->") else {
            continue;
        };
        let triggers = inside(body, "Triggers").unwrap_or_default();
        let starts = ["LogonTrigger", "BootTrigger"].iter().any(|t| {
            triggers.split(&format!("<{t}")).skip(1).any(|one| {
                let end = one.find(&format!("</{t}>"));
                // `<LogonTrigger />` has nothing inside it.
                let own = if one.trim_start().starts_with("/>") {
                    ""
                } else {
                    end.map_or("", |e| &one[..e])
                };
                inside(own, "Enabled") != Some("false")
            })
        });
        if !starts {
            continue;
        }
        let command = inside(body, "Exec").map(|e| {
            let run = unescaped(inside(e, "Command").unwrap_or_default());
            let run = run.trim_matches('"');
            let with = unescaped(inside(e, "Arguments").unwrap_or_default());
            format!("\"{run}\" {with}").trim().to_string()
        });
        // The one in Settings, not a trigger's own.
        let settings = inside(body, "Settings").unwrap_or_default();
        out.push(Task {
            path: format!("\\{}", unescaped(path)),
            command: command.unwrap_or_default(),
            author: unescaped(inside(body, "Author").unwrap_or_default()),
            on: inside(settings, "Enabled") != Some("false"),
        });
    }
    out
}

/// One argument for a program, quoted the way Windows reads it.
fn quoted(arg: &str) -> String {
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.push_str(&"\\".repeat(slashes));
    out.push('"');
    out
}

/// What Task Manager writes for an app that's on, or off since now.
fn mark(on: bool, filetime: u64) -> [u8; 12] {
    let mut out = [0u8; 12];
    out[0] = if on { 2 } else { 3 };
    if !on {
        out[4..].copy_from_slice(&filetime.to_le_bytes());
    }
    out
}

/// What has to run as administrator to switch this one, and what it's told.
fn as_admin(item: &StartItem, on: bool, now: u64) -> Option<(&'static str, String)> {
    match &item.kept {
        Kept::Marked { key, name, .. } => {
            let hex: String = mark(on, now).iter().map(|b| format!("{b:02X}")).collect();
            Some((
                "reg.exe",
                format!(
                    "add {} /v {} /t REG_BINARY /d {hex} /f",
                    quoted(&format!("HKLM\\{key}")),
                    quoted(name)
                ),
            ))
        }
        Kept::Task(path) => {
            let to = if on { "/enable" } else { "/disable" };
            Some(("schtasks.exe", format!("/change /tn {} {to}", quoted(path))))
        }
        Kept::Service { name, delayed } => {
            let start = match (on, delayed) {
                (false, _) => "demand",
                (true, true) => "delayed-auto",
                (true, false) => "auto",
            };
            Some(("sc.exe", format!("config {} start= {start}", quoted(name))))
        }
        Kept::Store => None,
    }
}

/// A name with these in it could be read as something else on a command line.
fn odd(name: &str) -> bool {
    name.contains(['"', '\n', '\r', '\0', '%'])
}

/// What a file says about itself: its description and its maker.
type About = (String, String);

/// Gathers the items, asking each program once what it is.
struct Gather {
    abouts: HashMap<PathBuf, About>,
    windows: PathBuf,
    out: Startup,
}

impl Gather {
    fn about(&mut self, file: &Path) -> About {
        if let Some(a) = self.abouts.get(file) {
            return a.clone();
        }
        let (says, mut maker) = sys::about(file);
        // What Microsoft's own driver kit fills in when nobody writes a name.
        if maker.starts_with("Windows (R)") {
            let at = file.to_string_lossy().to_lowercase();
            let own = at.contains("microsoft") || at.contains("xbox");
            maker = if own { "Microsoft" } else { "" }.to_string();
        }
        let says = says.trim_end_matches(" (x64)").trim_end_matches(" (x86)");
        let a = (says.to_string(), maker);
        self.abouts.insert(file.to_path_buf(), a.clone());
        a
    }

    fn in_windows_folder(&self, file: &Path) -> bool {
        let low = |p: &Path| p.to_string_lossy().to_lowercase();
        low(file).starts_with(&low(&self.windows))
    }

    /// What the PC needs isn't in the list, so it can't be stopped by accident. One that's off
    /// is: it can only be switched on.
    fn add(&mut self, mut i: StartItem) {
        i.needed = needed(&Known {
            kind: i.kind,
            own: match &i.kept {
                Kept::Marked { name, .. } | Kept::Service { name, .. } => name,
                Kept::Task(path) => path,
                Kept::Store => "",
            },
            name: &i.name,
            says: &i.says,
            maker: &i.maker,
            file: i.file.as_deref(),
        });
        match i.needed && i.on {
            true => self.out.part_of_windows += 1,
            false => self.out.items.push(i),
        }
    }

    fn app(&mut self, name: &str, command: &str, on: bool, kept: Kept) {
        let command = sys::expanded(command);
        let file = program(&command);
        let (says, maker) = file.as_deref().map(|f| self.about(f)).unwrap_or_default();
        let (plain, numbered) = plain_name(name);
        let (shown, says) = best_name(plain, says, numbered);
        self.add(StartItem {
            id: item_id(StartKind::App, name),
            kind: StartKind::App,
            says,
            name: shown,
            maker,
            gone: is_gone(file.as_deref()),
            command,
            file,
            on,
            in_windows: true,
            needed: false,
            kept,
        });
    }

    fn task(&mut self, t: Task) {
        let command = sys::expanded(&t.command);
        let file = program(&command).filter(|_| !t.command.is_empty());
        let (says, maker) = file.as_deref().map(|f| self.about(f)).unwrap_or_default();
        let inside = file
            .as_deref()
            .is_none_or(|f| self.in_windows_folder(f) || !f.is_absolute());
        let theirs = t.path.to_lowercase().starts_with("\\microsoft\\");
        if theirs && inside {
            self.out.part_of_windows += 1;
            return;
        }
        // One that has PowerShell run something isn't Microsoft's, and PowerShell says nothing
        // about it.
        let by_tool = inside && !theirs;
        let last = plain_name(t.path.rsplit('\\').next().unwrap_or(&t.path)).0;
        let says = if by_tool { String::new() } else { says };
        let (name, says) = best_name(last, says, false);
        self.add(StartItem {
            id: item_id(StartKind::Task, &t.path),
            kind: StartKind::Task,
            name,
            says,
            maker: if by_tool { one_line(&t.author) } else { maker },
            gone: is_gone(file.as_deref()),
            command,
            file,
            on: t.on,
            in_windows: false,
            needed: false,
            kept: Kept::Task(t.path),
        });
    }

    fn service(&mut self, s: sys::Service, on: bool, delayed: bool) {
        let command = sys::expanded(&sys::rooted(&s.command, &self.windows));
        let file = program(&command);
        let (says, maker) = file.as_deref().map(|f| self.about(f)).unwrap_or_default();
        let microsoft = maker.to_lowercase().starts_with("microsoft") || maker.is_empty();
        if microsoft && file.as_deref().is_none_or(|f| self.in_windows_folder(f)) {
            self.out.part_of_windows += 1;
            return;
        }
        let (name, says) = match s.shown.is_empty() {
            true => best_name(s.name.clone(), says, true),
            false => {
                // `Google Updater Service (GoogleUpdaterService160.0)`: said once is enough.
                let own = format!("({})", s.name);
                best_name(one_line(s.shown.replace(&own, "").trim()), says, false)
            }
        };
        self.add(StartItem {
            id: item_id(StartKind::Service, &s.name),
            kind: StartKind::Service,
            says,
            name,
            maker,
            gone: is_gone(file.as_deref()),
            command,
            file,
            on,
            in_windows: false,
            needed: false,
            kept: Kept::Service {
                name: s.name,
                delayed,
            },
        });
    }
}

/// Where the lists are, so a test can have its own.
#[derive(Debug, Clone)]
pub struct StartPlaces {
    /// Under `HKEY_CURRENT_USER`, where `Microsoft\Windows\…` is.
    user: String,
    /// The whole PC's lists, tasks and services too.
    all: bool,
}

impl Default for StartPlaces {
    fn default() -> Self {
        Self {
            user: "Software".into(),
            all: true,
        }
    }
}

const RUN: &str = "Microsoft\\Windows\\CurrentVersion\\Run";
const MARKS: &str = "Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved";

impl StartPlaces {
    /// Everything that starts, and what did until it was switched off. Takes about half a
    /// second, so call it away from the window.
    pub fn read(&self, memory: &StartMemory) -> Startup {
        let mut g = Gather {
            abouts: HashMap::new(),
            windows: std::env::var_os("SystemRoot").map_or("C:\\Windows".into(), PathBuf::from),
            out: Startup::default(),
        };
        let user = &self.user;
        let mut runs = vec![(
            false,
            format!("{user}\\{RUN}"),
            format!("{user}\\{MARKS}\\Run"),
        )];
        if self.all {
            runs.push((
                true,
                format!("Software\\{RUN}"),
                format!("Software\\{MARKS}\\Run"),
            ));
            runs.push((
                true,
                format!("Software\\WOW6432Node\\{RUN}"),
                format!("Software\\{MARKS}\\Run32"),
            ));
        }
        for (machine, run, key) in runs {
            for (name, command) in sys::strings(machine, &run) {
                // The nameless one is empty on every PC.
                if name.is_empty() || command.trim().is_empty() {
                    continue;
                }
                let on = sys::marked_on(machine, &key, &name);
                let key = key.clone();
                g.app(
                    &name,
                    &command,
                    on,
                    Kept::Marked {
                        machine,
                        key,
                        name: name.clone(),
                    },
                );
            }
        }
        if self.all {
            self.read_folders(&mut g);
            for (name, microsoft, on) in sys::store_apps() {
                g.app(&name, "", on, Kept::Store);
                if let Some(i) = g.out.items.last_mut().filter(|_| microsoft) {
                    i.maker = "Microsoft".into();
                }
            }
            for t in read_tasks(&sys::tasks_xml()) {
                g.task(t);
            }
            for s in sys::services() {
                let off = memory.services.get(&s.name).copied();
                match (s.start, off) {
                    (2, _) => {
                        let delayed = s.delayed;
                        g.service(s, true, delayed);
                    }
                    // Only one you switched off is worth showing among those that wait.
                    (3, Some(delayed)) => g.service(s, false, delayed),
                    _ => {}
                }
            }
        }
        let mut seen = BTreeSet::new();
        for i in &mut g.out.items {
            // Two that would share an id: the later ones get a number.
            let mut id = i.id.clone();
            let mut n = 2;
            while !seen.insert(id.clone()) {
                id = format!("{}#{n}", i.id);
                n += 1;
            }
            i.id = id;
        }
        g.out.items.sort_by_cached_key(|i| i.name.to_lowercase());
        g.out
    }

    /// Whether this one starts now, asked of Windows for it alone. None when it isn't there.
    pub fn is_on(&self, item: &StartItem) -> Option<bool> {
        match &item.kept {
            Kept::Marked { machine, key, name } => Some(sys::marked_on(*machine, key, name)),
            Kept::Task(path) => sys::task_on(path),
            Kept::Service { name, .. } => sys::service_start(name).map(|s| s == 2),
            Kept::Store => Some(item.on),
        }
    }

    fn read_folders(&self, g: &mut Gather) {
        const AT: &str = "Microsoft\\Windows\\Start Menu\\Programs\\Startup";
        for (machine, var) in [(false, "APPDATA"), (true, "ProgramData")] {
            let Some(dir) = std::env::var_os(var).map(|d| PathBuf::from(d).join(AT)) else {
                continue;
            };
            let key = format!("Software\\{MARKS}\\StartupFolder");
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.eq_ignore_ascii_case("desktop.ini") || !e.path().is_file() {
                    continue;
                }
                let on = sys::marked_on(machine, &key, &name);
                let command = format!("\"{}\"", e.path().display());
                g.app(
                    &name,
                    &command,
                    on,
                    Kept::Marked {
                        machine,
                        key: key.clone(),
                        name: name.clone(),
                    },
                );
            }
        }
    }

    /// Switches one, or says what Windows has to be asked for. Read them again after: that's
    /// what tells whether it worked.
    pub fn switch(&self, item: &StartItem, on: bool) -> Result<Switch> {
        if item.needed && !on {
            return Err(Error::Invalid(format!(
                "Your PC needs {}, so Inline leaves it on.",
                item.name
            )));
        }
        match &item.kept {
            Kept::Marked {
                machine: false,
                key,
                name,
            } => {
                sys::set_mark(key, name, &mark(on, sys::filetime()))?;
                return Ok(Switch::Done);
            }
            Kept::Task(path) if !odd(path) => {
                // Your own tasks need nobody's permission.
                if sys::change_task(path, on) {
                    return Ok(Switch::Done);
                }
            }
            Kept::Store => {
                return Err(Error::Invalid(format!(
                    "Windows only lets its own Settings change {}.",
                    item.name
                )));
            }
            _ => {}
        }
        let named = match &item.kept {
            Kept::Marked { name, .. } | Kept::Service { name, .. } => name,
            Kept::Task(path) => path,
            Kept::Store => "",
        };
        match as_admin(item, on, sys::filetime()) {
            Some((program, told)) if !odd(named) => Ok(Switch::Ask(program.into(), told)),
            _ => Err(Error::Invalid(format!(
                "{} has a name Inline can't safely hand to Windows.",
                item.name
            ))),
        }
    }
}

#[cfg(windows)]
pub(crate) mod sys {
    //! What Windows is asked, each in one small function.

    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_BINARY,
        REG_DWORD, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegCreateKeyExW, RegEnumKeyExW,
        RegEnumValueW, RegLoadMUIStringW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };

    use crate::{Error, Result};

    pub fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn text(w: &[u16]) -> String {
        let end = w.iter().position(|c| *c == 0).unwrap_or(w.len());
        String::from_utf16_lossy(&w[..end])
    }

    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: Closes the key this value opened, once.
            unsafe { RegCloseKey(self.0) };
        }
    }

    impl Key {
        fn open(machine: bool, path: &str) -> Option<Key> {
            let root = if machine {
                HKEY_LOCAL_MACHINE
            } else {
                HKEY_CURRENT_USER
            };
            Self::under(root, path)
        }

        fn under(root: HKEY, path: &str) -> Option<Key> {
            let path = wide(path);
            let mut key: HKEY = std::ptr::null_mut();
            // SAFETY: `path` ends in a zero and outlives the call; the key is written to a local.
            let r = unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, KEY_READ, &mut key) };
            (r == ERROR_SUCCESS).then_some(Key(key))
        }

        fn names(&self) -> Vec<String> {
            let mut out = Vec::new();
            for i in 0.. {
                let mut name = [0u16; 256];
                let mut len = name.len() as u32;
                // SAFETY: The buffer holds `len` characters; what isn't wanted is null.
                let r = unsafe {
                    RegEnumKeyExW(
                        self.0,
                        i,
                        name.as_mut_ptr(),
                        &mut len,
                        std::ptr::null(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    )
                };
                if r != ERROR_SUCCESS {
                    break;
                }
                out.push(String::from_utf16_lossy(&name[..len as usize]));
            }
            out
        }

        fn value_names(&self) -> Vec<String> {
            let mut out = Vec::new();
            // The longest name a value may have.
            let mut name = vec![0u16; 16_384];
            for i in 0.. {
                let mut len = name.len() as u32;
                // SAFETY: As in `names`.
                let r = unsafe {
                    RegEnumValueW(
                        self.0,
                        i,
                        name.as_mut_ptr(),
                        &mut len,
                        std::ptr::null(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    )
                };
                if r != ERROR_SUCCESS {
                    break;
                }
                out.push(String::from_utf16_lossy(&name[..len as usize]));
            }
            out
        }

        fn value(&self, name: &str) -> Option<(u32, Vec<u8>)> {
            let name = wide(name);
            let (mut kind, mut len) = (0u32, 0u32);
            // SAFETY: The first call asks for the size only; the second writes at most `len`
            // bytes into a buffer that big.
            unsafe {
                let ask = RegQueryValueExW(
                    self.0,
                    name.as_ptr(),
                    std::ptr::null(),
                    &mut kind,
                    std::ptr::null_mut(),
                    &mut len,
                );
                if ask != ERROR_SUCCESS || len > 1 << 20 {
                    return None;
                }
                let mut out = vec![0u8; len as usize];
                let r = RegQueryValueExW(
                    self.0,
                    name.as_ptr(),
                    std::ptr::null(),
                    &mut kind,
                    out.as_mut_ptr(),
                    &mut len,
                );
                out.truncate(len as usize);
                (r == ERROR_SUCCESS).then_some((kind, out))
            }
        }

        fn string(&self, name: &str) -> Option<String> {
            let (kind, bytes) = self.value(name)?;
            (kind == REG_SZ || kind == REG_EXPAND_SZ).then(|| {
                let w: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| u16::from_le_bytes(*b))
                    .collect();
                text(&w)
            })
        }

        fn number(&self, name: &str) -> Option<u32> {
            let (kind, b) = self.value(name)?;
            (kind == REG_DWORD && b.len() == 4)
                .then(|| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }

        /// One that may be written as `@file,-12`, in Windows' language.
        fn shown(&self, name: &str) -> Option<String> {
            let plain = self.string(name)?;
            if !plain.starts_with('@') {
                return Some(plain);
            }
            let name = wide(name);
            let mut out = [0u16; 512];
            // SAFETY: The buffer's size is given in bytes and it outlives the call.
            let r = unsafe {
                RegLoadMUIStringW(
                    self.0,
                    name.as_ptr(),
                    out.as_mut_ptr(),
                    std::mem::size_of_val(&out) as u32,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null(),
                )
            };
            (r == ERROR_SUCCESS).then(|| text(&out))
        }
    }

    /// The names and texts in a key.
    pub fn strings(machine: bool, path: &str) -> Vec<(String, String)> {
        let Some(key) = Key::open(machine, path) else {
            return Vec::new();
        };
        key.value_names()
            .into_iter()
            .filter_map(|n| key.string(&n).map(|v| (n, v)))
            .collect()
    }

    /// Whether Windows lets it start: one without a mark does.
    pub fn marked_on(machine: bool, path: &str, name: &str) -> bool {
        Key::open(machine, path)
            .and_then(|k| k.value(name))
            .and_then(|(_, b)| b.first().copied())
            .is_none_or(|b| b & 1 == 0)
    }

    pub fn set_mark(path: &str, name: &str, bytes: &[u8]) -> Result<()> {
        let (path, name) = (wide(path), wide(name));
        // SAFETY: Both names end in a zero, the bytes are given with their length, and the key
        // made here is closed when `key` goes.
        let r = unsafe {
            let mut key: HKEY = std::ptr::null_mut();
            let r = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            );
            if r == ERROR_SUCCESS {
                let key = Key(key);
                RegSetValueExW(
                    key.0,
                    name.as_ptr(),
                    0,
                    REG_BINARY,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                )
            } else {
                r
            }
        };
        if r == ERROR_SUCCESS {
            return Ok(());
        }
        let why = std::io::Error::from_raw_os_error(r as i32);
        Err(Error::Invalid(format!(
            "Windows didn't let Inline change that: {why}"
        )))
    }

    /// Store apps that may start when you sign in: the name, whether it's Microsoft's, and
    /// whether it does.
    pub fn store_apps() -> Vec<(String, bool, bool)> {
        const AT: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\SystemAppData";
        let mut out = Vec::new();
        for package in Key::open(false, AT).map(|k| k.names()).unwrap_or_default() {
            let Some(own) = Key::open(false, &format!("{AT}\\{package}")) else {
                continue;
            };
            for task in own.names() {
                let state = Key::under(own.0, &task).and_then(|k| k.number("State"));
                // 2 is on, 4 is on because a company says so.
                if let Some(state @ 0..=4) = state {
                    // `28017CharlesMilette.TranslucentTB_v826wp6bftszj` is TranslucentTB.
                    let name = package.split('_').next().unwrap_or(&package);
                    let name = name.rsplit('.').next().unwrap_or(name);
                    let name = match name {
                        "GamingApp" => "Xbox",
                        "WindowsTerminal" => "Windows Terminal",
                        n => n,
                    };
                    let microsoft = package.starts_with("Microsoft");
                    out.push((name.to_string(), microsoft, state == 2 || state == 4));
                }
            }
        }
        out.dedup();
        out
    }

    pub struct Service {
        pub name: String,
        pub shown: String,
        pub command: String,
        /// 2 starts with the PC, 3 when it's asked for.
        pub start: u32,
        pub delayed: bool,
    }

    /// The services that are programs of their own, not drivers, that start by themselves or
    /// may be asked to.
    pub fn services() -> Vec<Service> {
        const AT: &str = "SYSTEM\\CurrentControlSet\\Services";
        let Some(all) = Key::open(true, AT) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for name in all.names() {
            let Some(k) = Key::under(all.0, &name) else {
                continue;
            };
            let start = k.number("Start").unwrap_or(4);
            // 0x10 and 0x20 are programs; 0x40 is the pattern a user's own copy is made from.
            let program = k
                .number("Type")
                .is_some_and(|t| t & 0x30 != 0 && t & 0x40 == 0);
            if !program || !(start == 2 || start == 3) {
                continue;
            }
            out.push(Service {
                shown: k.shown("DisplayName").unwrap_or_default(),
                command: k.string("ImagePath").unwrap_or_default(),
                delayed: k.number("DelayedAutostart") == Some(1),
                start,
                name,
            });
        }
        out
    }

    /// Service paths may start at Windows' own folder, written three ways.
    pub fn rooted(command: &str, windows: &Path) -> String {
        let c = command.trim().trim_start_matches("\\??\\");
        let low = c.to_ascii_lowercase();
        for from in ["\\systemroot\\", "system32\\"] {
            if low.starts_with(from) {
                let rest = if from.starts_with('\\') {
                    &c[from.len()..]
                } else {
                    c
                };
                return format!("{}\\{rest}", windows.display());
            }
        }
        c.to_string()
    }

    pub fn expanded(s: &str) -> String {
        if !s.contains('%') {
            return s.to_string();
        }
        let from = wide(s);
        // SAFETY: The first call only measures; the second gets a buffer of that size.
        unsafe {
            let n = ExpandEnvironmentStringsW(from.as_ptr(), std::ptr::null_mut(), 0);
            let mut out = vec![0u16; n as usize];
            if n == 0 || ExpandEnvironmentStringsW(from.as_ptr(), out.as_mut_ptr(), n) == 0 {
                return s.to_string();
            }
            text(&out)
        }
    }

    /// What a program says it is, and who made it. Empty when it says nothing.
    pub fn about(file: &Path) -> (String, String) {
        let path = wide(&file.to_string_lossy());
        // SAFETY: The block is as big as Windows asked for. Every pointer it hands back is into
        // that block, with its length in characters, and is read before the block goes.
        unsafe {
            let size = GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut());
            if size == 0 {
                return Default::default();
            }
            let mut block = vec![0u8; size as usize];
            if GetFileVersionInfoW(path.as_ptr(), 0, size, block.as_mut_ptr().cast()) == 0 {
                return Default::default();
            }
            let ask = |what: &str| -> Option<(*const u16, u32)> {
                let what = wide(what);
                let (mut at, mut len) = (std::ptr::null_mut(), 0u32);
                let ok = VerQueryValueW(block.as_ptr().cast(), what.as_ptr(), &mut at, &mut len);
                (ok != 0 && !at.is_null() && len > 0).then_some((at as *const u16, len))
            };
            let mut languages: Vec<String> = Vec::new();
            if let Some((at, bytes)) = ask("\\VarFileInfo\\Translation") {
                for i in 0..(bytes as usize / 4) {
                    let (l, c) = (
                        at.add(i * 2).read_unaligned(),
                        at.add(i * 2 + 1).read_unaligned(),
                    );
                    languages.push(format!("{l:04x}{c:04x}"));
                }
            }
            languages.extend(["040904b0".into(), "040904e4".into()]);
            let say = |what: &str| {
                languages.iter().find_map(|l| {
                    let (at, len) = ask(&format!("\\StringFileInfo\\{l}\\{what}"))?;
                    let said = text(std::slice::from_raw_parts(at, len as usize));
                    Some(crate::util::one_line(said.trim())).filter(|s| !s.is_empty())
                })
            };
            (
                say("FileDescription").unwrap_or_default(),
                say("CompanyName").unwrap_or_default(),
            )
        }
    }

    fn system(program: &str) -> Command {
        let root = std::env::var_os("SystemRoot").map_or("C:\\Windows".into(), PathBuf::from);
        let mut c = Command::new(root.join("System32").join(program));
        crate::util::no_window(&mut c).stdin(Stdio::null());
        c
    }

    pub fn tasks_xml() -> String {
        system("schtasks.exe")
            .args(["/query", "/xml", "ONE"])
            .stderr(Stdio::null())
            .output()
            .map(|o| console_text(o.stdout))
            .unwrap_or_default()
    }

    /// One task, by its path: whether it's on.
    pub fn task_on(path: &str) -> Option<bool> {
        let o = system("schtasks.exe")
            .args(["/query", "/xml", "/tn", path])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let xml = console_text(o.stdout);
        let settings = super::inside(&xml, "Settings")?;
        Some(super::inside(settings, "Enabled") != Some("false"))
    }

    /// How a service starts: 2 with the PC, 3 when it's asked for.
    pub fn service_start(name: &str) -> Option<u32> {
        Key::open(
            true,
            &format!("SYSTEM\\CurrentControlSet\\Services\\{name}"),
        )?
        .number("Start")
    }

    /// What a Windows tool wrote. An accent comes in the console's own old alphabet, and a
    /// task's name has to be exact to switch it.
    fn console_text(bytes: Vec<u8>) -> String {
        let bytes = match String::from_utf8(bytes) {
            Ok(s) => return s,
            Err(e) => e.into_bytes(),
        };
        let Ok(len) = i32::try_from(bytes.len()) else {
            return String::new();
        };
        let mut out = vec![0u16; bytes.len()];
        // SAFETY: both buffers are as long as they're said to be; each byte makes at most one
        // UTF-16 unit.
        let n =
            unsafe { MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, out.as_mut_ptr(), len) };
        String::from_utf16_lossy(&out[..usize::try_from(n).unwrap_or(0)])
    }

    pub fn change_task(path: &str, on: bool) -> bool {
        let to = if on { "/enable" } else { "/disable" };
        system("schtasks.exe")
            .args(["/change", "/tn", path, to])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    /// Now, as Windows counts: tenths of a microsecond since 1601.
    pub fn filetime() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64 / 100 + 116_444_736_000_000_000)
    }
}

#[cfg(not(windows))]
pub(crate) mod sys {
    use std::path::Path;

    use crate::Result;

    pub struct Service {
        pub name: String,
        pub shown: String,
        pub command: String,
        pub start: u32,
        pub delayed: bool,
    }
    pub fn strings(_: bool, _: &str) -> Vec<(String, String)> {
        Vec::new()
    }
    pub fn marked_on(_: bool, _: &str, _: &str) -> bool {
        true
    }
    pub fn set_mark(_: &str, _: &str, _: &[u8]) -> Result<()> {
        Ok(())
    }
    pub fn store_apps() -> Vec<(String, bool, bool)> {
        Vec::new()
    }
    pub fn services() -> Vec<Service> {
        Vec::new()
    }
    pub fn rooted(c: &str, _: &Path) -> String {
        c.into()
    }
    pub fn expanded(s: &str) -> String {
        s.into()
    }
    pub fn about(_: &Path) -> (String, String) {
        Default::default()
    }
    pub fn tasks_xml() -> String {
        String::new()
    }
    pub fn task_on(_: &str) -> Option<bool> {
        None
    }
    pub fn service_start(_: &str) -> Option<u32> {
        None
    }
    pub fn change_task(_: &str, _: bool) -> bool {
        false
    }
    pub fn filetime() -> u64 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lose_what_programs_hang_on_them() {
        let p = |n: &str| plain_name(n).0;
        assert_eq!(p("electron.app.Grok Bot"), "Grok Bot");
        assert_eq!(p("ShareX.lnk"), "ShareX");
        assert_eq!(
            p("MicrosoftEdgeAutoLaunch_0123456789ABCDEF0123456789ABCDEF"),
            "MicrosoftEdgeAutoLaunch"
        );
        assert_eq!(
            p("OneDrive Startup Task-S-1-5-21-1111111111-2222222222-3333333333-1001"),
            "OneDrive Startup Task"
        );
        assert_eq!(
            p("Razer Game Manager Service 3"),
            "Razer Game Manager Service 3"
        );
    }

    #[test]
    fn an_update_keeps_its_id() {
        let id = |n: &str| item_id(StartKind::Service, n);
        assert_eq!(
            id("GoogleUpdaterService160.0.8193.0"),
            id("GoogleUpdaterService161.0.1.2")
        );
        assert_ne!(
            id("GoogleUpdaterService160.0"),
            id("GoogleUpdaterInternalService160.0")
        );
    }

    #[test]
    fn the_program_is_found_in_a_command() {
        let p = |c: &str| program(c).unwrap().to_string_lossy().into_owned();
        assert_eq!(p(r#""C:\A B\x.exe" -q "y""#), r"C:\A B\x.exe");
        assert_eq!(p(r"C:\Riot Games\R.exe --launch"), r"C:\Riot Games\R.exe");
        assert_eq!(p("tool --x"), "tool");
    }

    const XML: &str = r#"<Tasks>
<!-- \Tidy\Tidy Bar Service -->
<Task><RegistrationInfo><Author>Me &amp; co</Author></RegistrationInfo>
<Settings><Hidden>true</Hidden></Settings>
<Triggers><LogonTrigger /></Triggers>
<Actions><Exec><Command>"C:\S\tidy.exe"</Command><Arguments>--startup</Arguments></Exec></Actions></Task>
<!-- \Off one -->
<Task><Settings><Enabled>false</Enabled></Settings>
<Triggers><BootTrigger><Enabled>true</Enabled></BootTrigger></Triggers>
<Actions><Exec><Command>x.exe</Command></Exec></Actions></Task>
<!-- \Its trigger is off -->
<Task><Triggers><LogonTrigger><Enabled>false</Enabled></LogonTrigger></Triggers></Task>
<!-- \Daily -->
<Task><Triggers><CalendarTrigger><Enabled>true</Enabled></CalendarTrigger></Triggers></Task>
</Tasks>"#;

    #[test]
    fn only_tasks_that_start_with_the_pc_are_read() {
        let all = read_tasks(XML);
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(all[0].path, r"\Tidy\Tidy Bar Service");
        assert_eq!(all[0].command, r#""C:\S\tidy.exe" --startup"#);
        assert_eq!(all[0].author, "Me & co");
        assert!(all[0].on && !all[1].on);
    }

    fn item(name: &str, on: bool) -> StartItem {
        StartItem::made_up(StartKind::App, name, "", "Someone", on)
    }

    #[test]
    fn only_what_came_later_is_news() {
        let mut m = StartMemory::default();
        let there = [item("Steam", true), item("Discord", false)];
        assert_eq!(m.look(&there), (vec![], vec![]), "the first look");
        let mut ms = item("Edge", true);
        ms.maker = "Microsoft Corporation".into();
        let now = [
            item("Steam", true),
            item("Medal", true),
            ms,
            item("Quiet", false),
        ];
        let (new, back) = m.look(&now);
        assert_eq!((new.len(), back.len()), (1, 0));
        assert_eq!(new[0].name, "Medal");
        assert!(m.fresh.contains(&new[0].id));
        assert_eq!(m.look(&now), (vec![], vec![]), "said once");
        // Switched off here, and back by itself.
        m.switched(&now[1], false);
        assert_eq!(m.look(&[item("Medal", false)]), (vec![], vec![]));
        let (new, back) = m.look(&[item("Medal", true)]);
        assert_eq!((new.len(), back.len()), (0, 1));
        // You switching it on is no news.
        m.switched(&now[1], false);
        m.switched(&now[1], true);
        assert_eq!(m.look(&[item("Medal", true)]), (vec![], vec![]));
    }

    #[test]
    fn what_windows_is_asked_is_exact() {
        let mut i = item("x", true);
        i.kept = Kept::Service {
            name: "Razer Svc".into(),
            delayed: true,
        };
        let told = |i: &StartItem, on| as_admin(i, on, 1).unwrap();
        assert_eq!(
            told(&i, false),
            ("sc.exe", r#"config "Razer Svc" start= demand"#.into())
        );
        assert_eq!(
            told(&i, true).1,
            r#"config "Razer Svc" start= delayed-auto"#
        );
        i.kept = Kept::Marked {
            machine: true,
            key: "Software\\K".into(),
            name: "A b".into(),
        };
        assert_eq!(
            told(&i, false).1,
            r#"add "HKLM\Software\K" /v "A b" /t REG_BINARY /d 030000000100000000000000 /f"#
        );
        i.kept = Kept::Task(r"\a\".into());
        assert_eq!(told(&i, false).1, r#"/change /tn "\a\\" /disable"#);
        i.kept = Kept::Service {
            name: "a\" & del".into(),
            delayed: false,
        };
        assert!(StartPlaces::default().switch(&i, false).is_err());
        // What the PC needs can only be switched on.
        i.kept = Kept::Service {
            name: "NoSuchSvc".into(),
            delayed: false,
        };
        i.needed = true;
        assert!(StartPlaces::default().switch(&i, false).is_err());
        assert!(StartPlaces::default().switch(&i, true).is_ok());
    }

    /// In a key of its own, never in the real list.
    #[cfg(windows)]
    /// What each one says alone is what the whole list says. Only reads.
    #[test]
    #[ignore = "reads this PC"]
    fn one_alone_says_the_same() {
        let places = StartPlaces::default();
        let all = places.read(&StartMemory::default()).items;
        for i in &all {
            let t = std::time::Instant::now();
            let now = places.is_on(i);
            println!("{} {now:?} {:?}", i.id, t.elapsed());
            // Of two with one name, a task can't be asked for by it.
            assert_eq!(now, Some(i.on), "{}", i.id);
        }
        assert!(!all.is_empty());
    }

    /// How long this PC takes, by part. Only reads.
    #[test]
    #[ignore = "reads this PC"]
    fn how_long_a_look_takes() {
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let xml = sys::tasks_xml();
            println!("tasks {:?} ({} KB)", t.elapsed(), xml.len() / 1024);
            let t = std::time::Instant::now();
            println!("services {} {:?}", sys::services().len(), t.elapsed());
            let t = std::time::Instant::now();
            let n = StartPlaces::default()
                .read(&StartMemory::default())
                .items
                .len();
            println!("all of it, {n}: {:?}", t.elapsed());
        }
    }

    #[test]
    fn an_app_is_switched_off_and_on_as_task_manager_does() {
        let own = format!("Software\\InlineAuditTest\\startup-{}", std::process::id());
        let reg = |args: &[&str]| {
            let ok = crate::util::no_window(&mut std::process::Command::new("reg.exe"))
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            assert!(ok.unwrap().success(), "{args:?}");
        };
        let run = format!("HKCU\\{own}\\{RUN}");
        reg(&[
            "add",
            &run,
            "/v",
            "Zoë's app",
            "/d",
            "\"C:\\No\\z.exe\" -q",
            "/f",
        ]);
        let places = StartPlaces {
            user: own.clone(),
            all: false,
        };
        let one = || places.read(&StartMemory::default()).items.remove(0);
        let was = one();
        assert!(was.on && was.gone && was.name == "Zoë's app", "{was:?}");
        assert_eq!(places.switch(&was, false).unwrap(), Switch::Done);
        assert!(!one().on);
        assert_eq!(places.switch(&was, true).unwrap(), Switch::Done);
        assert!(one().on);
        reg(&["delete", &format!("HKCU\\{own}"), "/f"]);
    }
}
