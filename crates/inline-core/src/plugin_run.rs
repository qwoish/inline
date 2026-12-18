//! Running a Tier 1 plugin's action: fill its fields into the program's arguments and
//! environment, run it with no window and a time limit, and read back its result.
//!
//! Programs run from an argument list, never a shell string, so a value can't turn into
//! extra arguments. Everything a run starts is stopped when it ends (a Windows job object).

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::plugins::{FieldKind, PLUGIN_DATA_DIR, PluginState, ResultKind};
use crate::{Error, Result, Vault};

const STDOUT_CAP: usize = 1 << 20;
const STDERR_CAP: usize = 64 << 10;
/// Longer values reach the program only through the `INLINE_FIELDS` file.
pub const MAX_ENV_CHARS: usize = 30_000;
/// Run folders older than this are removed when the plugin runs again.
const KEEP_RUNS: Duration = Duration::from_secs(24 * 3600);

/// Scripts Inline knows how to start, so `run: [convert.ps1]` is enough.
fn interpreter(script: &str) -> Option<(&'static str, &'static [&'static str])> {
    let ext = Path::new(script)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    match ext.as_str() {
        "ps1" => Some((
            "powershell.exe",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ],
        )),
        "py" => Some(("python", &[])),
        "js" | "mjs" => Some(("node", &[])),
        _ => None,
    }
}

pub(crate) enum Located {
    Found(PathBuf),
    /// A file in the plugin's folder that isn't there.
    MissingScript(String),
    /// A program that isn't on PATH.
    NotOnPath(String),
}

fn has_separator(s: &str) -> bool {
    s.contains(['/', '\\'])
}

fn inside(dir: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    if p.is_absolute() {
        return Some(p.to_path_buf());
    }
    if p.components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(dir.join(p))
}

/// Finds a program on PATH, trying PATHEXT when the name has no extension.
pub(crate) fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let has_ext = Path::new(name).extension().is_some();
    let exts: Vec<String> = if has_ext {
        vec![String::new()]
    } else {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|e| !e.is_empty())
            .map(|e| e.to_ascii_lowercase())
            .chain(std::iter::once(String::new()))
            .collect()
    };
    for dir in std::env::split_paths(&path) {
        for ext in &exts {
            let candidate = dir.join(format!("{name}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub(crate) fn locate_program(dir: &Path, run: &[String]) -> Located {
    let Some(first) = run.first() else {
        return Located::MissingScript(String::new());
    };
    if let Some((host, _)) = interpreter(first) {
        let Some(script) = inside(dir, first) else {
            return Located::MissingScript(first.clone());
        };
        if !script.is_file() {
            return Located::MissingScript(first.clone());
        }
        if find_on_path(host).is_none() {
            return Located::NotOnPath(host.to_string());
        }
        return Located::Found(script);
    }
    if has_separator(first) || Path::new(first).is_absolute() || dir.join(first).is_file() {
        return match inside(dir, first) {
            Some(p) if p.is_file() => Located::Found(p),
            _ => Located::MissingScript(first.clone()),
        };
    }
    match find_on_path(first) {
        Some(p) => Located::Found(p),
        None => Located::NotOnPath(first.clone()),
    }
}

/// How the inbox names what an action runs: `powershell.exe (convert.ps1)`, `ffmpeg`.
pub(crate) fn describe_program(dir: &Path, run: &[String]) -> Option<String> {
    let first = run.first()?;
    if let Some((host, _)) = interpreter(first) {
        return Some(format!("{host} ({first})"));
    }
    let elsewhere = Path::new(first).is_absolute();
    if elsewhere || (!has_separator(first) && !dir.join(first).is_file()) {
        return Some(first.clone());
    }
    Some(format!("{first} from its folder"))
}

/// The `{name}` placeholders in one argument. `{{` and `}}` are literal braces.
pub(crate) fn placeholders(arg: &str) -> std::result::Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut chars = arg.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
            }
            '{' => {
                let mut name = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(c) => name.push(c),
                        None => {
                            return Err(format!(
                                "\"{arg}\" opens {{ without closing it. Write {{{{ for a brace."
                            ));
                        }
                    }
                }
                out.push(name.trim().to_string());
            }
            '}' => {
                return Err(format!(
                    "\"{arg}\" has a }} without {{. Write }}}} for a brace."
                ));
            }
            _ => {}
        }
    }
    Ok(out)
}

fn fill(arg: &str, values: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let mut chars = arg.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push('}');
            }
            '{' => {
                let mut name = String::new();
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                    name.push(c);
                }
                out.push_str(values.get(name.trim()).map_or("", String::as_str));
            }
            c => out.push(c),
        }
    }
    out
}

/// Checks `value` against a field's kind, and returns it as the program gets it: a choice
/// in its declared spelling (matched in any case), a toggle as `true` or `false`.
/// Errors finish "the default …".
pub(crate) fn normalize_value(
    kind: FieldKind,
    options: &[String],
    range: (Option<f64>, Option<f64>),
    value: &str,
) -> std::result::Result<String, String> {
    match kind {
        FieldKind::Number => {
            let n = value
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or_else(|| format!("\"{value}\" isn't a number."))?;
            match range {
                (Some(min), _) if n < min => Err(format!("{value} is below {min}.")),
                (_, Some(max)) if n > max => Err(format!("{value} is above {max}.")),
                _ => Ok(value.trim().to_string()),
            }
        }
        FieldKind::Choice => options
            .iter()
            .find(|o| o.eq_ignore_ascii_case(value.trim()))
            .cloned()
            .ok_or_else(|| {
                format!(
                    "\"{value}\" isn't one of the options: {}.",
                    options.join(", ")
                )
            }),
        FieldKind::Toggle => match value.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" => Ok("true".into()),
            "false" | "no" | "off" => Ok("false".into()),
            _ => Err(format!("\"{value}\" isn't true or false.")),
        },
        FieldKind::Range => parse_range(value)
            .map(|(a, b)| format!("{}-{}", secs_text(a), secs_text(b)))
            .ok_or_else(|| {
                format!("\"{value}\" isn't a part of a video, such as 4-10 or 0:04-0:10.")
            }),
        FieldKind::Colour if value.trim().is_empty() => Err("is empty.".into()),
        FieldKind::Colour => Ok(value.trim().to_string()),
        _ => Ok(value.to_string()),
    }
}

/// `4-10`, `4.5-10` or `0:04-0:10` as seconds.
pub fn parse_range(value: &str) -> Option<(f64, f64)> {
    let (a, b) = value.trim().split_once('-')?;
    let secs = |t: &str| -> Option<f64> {
        let t = t.trim();
        let n = match t.split_once(':') {
            Some((m, s)) => m.trim().parse::<f64>().ok()? * 60.0 + s.trim().parse::<f64>().ok()?,
            None => t.parse::<f64>().ok()?,
        };
        (n.is_finite() && n >= 0.0).then_some(n)
    };
    let (a, b) = (secs(a)?, secs(b)?);
    (b > a).then_some((a, b))
}

/// Seconds without trailing zeros: `4`, `4.5`.
fn secs_text(n: f64) -> String {
    let s = format!("{n:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// `INLINE_CACHE`, else `%LOCALAPPDATA%\Inline`. Caches only: safe to delete.
pub fn cache_root() -> PathBuf {
    if let Some(v) = std::env::var_os("INLINE_CACHE").filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    match std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        Some(base) => PathBuf::from(base).join("Inline"),
        None => std::env::temp_dir().join("Inline"),
    }
}

#[derive(Debug, Clone, Default)]
pub struct RunPlugin {
    pub plugin: String,
    pub action: String,
    /// Field values by field id. Missing fields take their default.
    pub fields: BTreeMap<String, String>,
    /// Asked by an agent through MCP: only live plugins and actions for agents.
    pub by_agent: bool,
    /// Runs the action's `preview` line instead, with a short time limit.
    pub preview: bool,
}

/// The longest a preview may take.
const PREVIEW_LIMIT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Serialize)]
pub struct PluginOutput {
    pub result: ResultKind,
    /// What the program printed (without the file path line, for file results).
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mime: Option<&'static str>,
    pub millis: u64,
    /// Said when the plugin ran without being live, during development.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Vault {
    /// Runs one action of a plugin. Agents (MCP) may run only live plugins' agent actions;
    /// `inl plugin run` and the app's tool screens may also try a plugin before it's kept.
    pub fn run_plugin(&self, req: RunPlugin) -> Result<PluginOutput> {
        let p = self.plugin(&req.plugin)?;
        if p.tier != 1 {
            return Err(Error::Invalid(format!(
                "{} is a Tier 2 plugin: it runs inside Inline, not as a program.",
                p.id
            )));
        }
        if !p.problems.is_empty() {
            return Err(Error::Invalid(format!(
                "{} can't run until it's fixed: {} (`inl plugin check {}` says more.)",
                p.id,
                p.problems.join(" "),
                p.id
            )));
        }
        let note = match p.state {
            PluginState::Live => None,
            other if req.by_agent => {
                return Err(Error::Invalid(format!(
                    "{} isn't live for agents: it's {}.",
                    p.id,
                    other.words()
                )));
            }
            other => Some(format!(
                "{} isn't kept yet ({}): agents and Inline can't run it until the person keeps it.",
                p.id,
                other.words()
            )),
        };
        let mut action = p.action(&req.action)?.clone();
        if req.preview {
            if action.preview.is_empty() {
                return Err(Error::Invalid(format!(
                    "{}'s {} has no preview.",
                    p.id, action.id
                )));
            }
            action.run = action.preview.clone();
            action.result = ResultKind::Text;
            action.timeout = action.timeout.min(PREVIEW_LIMIT);
        }
        let action = &action;
        if req.by_agent && !action.for_agents() {
            return Err(Error::Invalid(format!(
                "{}'s {} is only for the user, in Inline.",
                p.id, action.id
            )));
        }

        // Field values: given, else default; checked against their kind.
        for k in req.fields.keys() {
            if !action.fields.iter().any(|f| &f.id == k) {
                let ids: Vec<&str> = action.fields.iter().map(|f| f.id.as_str()).collect();
                return Err(Error::Invalid(if ids.is_empty() {
                    format!("{} {} takes no fields, but got \"{k}\".", p.id, action.id)
                } else {
                    format!(
                        "{} {} has no field \"{k}\". It has: {}.",
                        p.id,
                        action.id,
                        ids.join(", ")
                    )
                }));
            }
        }
        let mut values = BTreeMap::new();
        for f in &action.fields {
            let given = req
                .fields
                .get(&f.id)
                .filter(|v| !v.trim().is_empty())
                .cloned()
                .or_else(|| f.default.clone());
            let Some(mut v) = given else {
                if f.optional {
                    values.insert(f.id.clone(), String::new());
                    continue;
                }
                return Err(Error::Invalid(format!(
                    "{} needs {} ({}).",
                    action.label, f.id, f.label
                )));
            };
            v = normalize_value(f.kind, &f.options, (f.min, f.max), &v)
                .map_err(|e| Error::Invalid(format!("{}: {e}", f.label)))?;
            match f.kind {
                FieldKind::File | FieldKind::Folder => {
                    let path = crate::util::absolute(&self.cwd().join(v.trim()));
                    let ok = if f.kind == FieldKind::File {
                        path.is_file()
                    } else {
                        path.is_dir()
                    };
                    if !ok {
                        return Err(Error::Invalid(format!(
                            "{}: there's no {} at {}.",
                            f.label,
                            if f.kind == FieldKind::File {
                                "file"
                            } else {
                                "folder"
                            },
                            path.display()
                        )));
                    }
                    v = path.to_string_lossy().into_owned();
                }
                _ => {}
            }
            values.insert(f.id.clone(), v);
        }

        // Folders the program may use.
        let data = p.dir.join(PLUGIN_DATA_DIR);
        let cache = self.plugin_cache_dir(&p.id);
        let runs = cache.join("runs");
        prune_runs(&runs);
        let run_dir = runs.join(crate::util::new_id());
        let out_dir = run_dir.join("out");
        fs::create_dir_all(&data).map_err(|e| Error::io(data.display(), e))?;
        fs::create_dir_all(&out_dir).map_err(|e| Error::io(out_dir.display(), e))?;
        let mut builtins = values.clone();
        // A range also gives its start, end and length on their own.
        let mut extra = BTreeMap::new();
        for f in action.fields.iter().filter(|f| f.kind == FieldKind::Range) {
            if let Some((a, b)) = values.get(&f.id).and_then(|v| parse_range(v)) {
                for (part, n) in [("from", a), ("to", b), ("length", b - a)] {
                    extra.insert(format!("{}.{part}", f.id), secs_text(n));
                }
            }
        }
        builtins.extend(extra.clone());
        builtins.insert("output".into(), out_dir.to_string_lossy().into_owned());
        builtins.insert("data".into(), data.to_string_lossy().into_owned());
        builtins.insert("cache".into(), cache.to_string_lossy().into_owned());
        builtins.insert("plugin".into(), p.dir.to_string_lossy().into_owned());

        // The program and its arguments.
        let program = match locate_program(&p.dir, &action.run) {
            Located::Found(path) => path,
            Located::NotOnPath(name) => {
                return Err(Error::Invalid(format!(
                    "This needs {name}, which isn't on this PC. Install it, then try again."
                )));
            }
            Located::MissingScript(name) => {
                return Err(Error::Invalid(format!(
                    "{} runs {name}, which isn't in its folder.",
                    p.id
                )));
            }
        };
        let first = action.run.first().map(String::as_str).unwrap_or_default();
        let mut cmd = match interpreter(first) {
            Some((host, flags)) => {
                let mut c = Command::new(host);
                c.args(flags).arg(&program);
                c
            }
            None => Command::new(&program),
        };
        for arg in action.run.iter().skip(1) {
            let names = placeholders(arg).unwrap_or_default();
            let filled = fill(arg, &builtins);
            // An argument that is only an empty optional field is left out.
            if filled.is_empty() && names.len() == 1 && arg.trim() == format!("{{{}}}", names[0]) {
                continue;
            }
            cmd.arg(filled);
        }
        cmd.current_dir(&p.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("INLINE_VAULT", self.root())
            .env("INLINE_PLUGIN_DIR", &p.dir)
            .env("INLINE_PLUGIN_DATA", &data)
            .env("INLINE_PLUGIN_CACHE", &cache)
            .env("INLINE_OUTPUT_DIR", &out_dir)
            .env(
                "INLINE_CALLER",
                if req.by_agent { self.agent() } else { "you" },
            )
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUTF8", "1");
        // Every value is in a JSON file too: Windows caps one variable near 32,000 characters.
        let fields_file = run_dir.join("fields.json");
        let mut all = values.clone();
        all.extend(extra.clone());
        let json = serde_json::to_vec_pretty(&all)
            .map_err(|e| Error::Invalid(format!("can't write the fields: {e}")))?;
        fs::write(&fields_file, json).map_err(|e| Error::io(fields_file.display(), e))?;
        cmd.env("INLINE_FIELDS", &fields_file);
        for (k, v) in values.iter().chain(&extra) {
            if v.chars().count() > MAX_ENV_CHARS {
                continue;
            }
            cmd.env(env_name(&k.replace('.', "_")), v);
        }
        let started = Instant::now();
        let ran = run_with_limit(cmd, action.timeout).map_err(|e| match e {
            Ran::Spawn(e) => Error::Invalid(format!("Couldn't start {}: {e}", program.display())),
            Ran::TimedOut => Error::Invalid(format!(
                "{} took longer than {} s, so Inline stopped it.",
                action.label,
                action.timeout.as_secs()
            )),
        })?;
        let millis = started.elapsed().as_millis() as u64;
        let stdout = decode(&ran.stdout);
        let stderr = decode(&ran.stderr);
        if !ran.success {
            let said = if stderr.trim().is_empty() {
                stdout.trim()
            } else {
                stderr.trim()
            };
            let said = crate::util::truncate(&last_lines(said, 12), 1200);
            return Err(Error::Invalid(if said.is_empty() {
                format!("{} stopped with an error and said nothing.", action.label)
            } else {
                format!("{} stopped with an error: {said}", action.label)
            }));
        }
        let mut out = PluginOutput {
            result: action.result,
            text: stdout.trim().to_string(),
            file: None,
            mime: None,
            millis,
            note,
        };
        if action.result != ResultKind::Text {
            let (file, rest) = find_file(&stdout, &out_dir, &p.dir);
            match (file, action.result) {
                (Some(f), _) => {
                    out.file = Some(f);
                    out.text = rest;
                }
                (None, ResultKind::Saved) => {}
                (None, _) => {
                    return Err(Error::Invalid(format!(
                        "{} finished but left no file. Write it to INLINE_OUTPUT_DIR, or print its path as the last line.",
                        action.label
                    )));
                }
            }
            if action.result == ResultKind::Image
                && let Some(f) = &out.file
            {
                let head = read_head(f);
                match crate::util::image_ext(&head) {
                    Some((_, mime)) => out.mime = Some(mime),
                    None => {
                        return Err(Error::Invalid(format!(
                            "{} made {}, which isn't a picture Inline can show (PNG, JPEG, GIF or WebP).",
                            action.label,
                            f.display()
                        )));
                    }
                }
            }
        }
        // Leave no empty run folders behind.
        let _ = fs::remove_file(&fields_file);
        let _ = fs::remove_dir(&out_dir);
        let _ = fs::remove_dir(&run_dir);
        Ok(out)
    }
}

/// `INLINE_FIELD_` plus the field id in capitals, `-` as `_`.
pub fn env_name(field: &str) -> String {
    format!(
        "INLINE_FIELD_{}",
        field.to_ascii_uppercase().replace('-', "_")
    )
}

fn decode(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.strip_prefix('\u{feff}')
        .unwrap_or(&text)
        .replace("\r\n", "\n")
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

fn read_head(path: &Path) -> Vec<u8> {
    let mut buf = vec![0u8; 64];
    match fs::File::open(path).and_then(|mut f| f.read(&mut buf)) {
        Ok(n) => {
            buf.truncate(n);
            buf
        }
        Err(_) => Vec::new(),
    }
}

/// The result file: the last printed line if it names a file, else the one file in the
/// run's output folder. Returns it and the rest of what was printed.
fn find_file(stdout: &str, out_dir: &Path, plugin_dir: &Path) -> (Option<PathBuf>, String) {
    let lines: Vec<&str> = stdout.lines().collect();
    if let Some(pos) = lines.iter().rposition(|l| !l.trim().is_empty()) {
        let last = lines[pos].trim().trim_matches('"');
        let candidates = [
            PathBuf::from(last),
            out_dir.join(last),
            plugin_dir.join(last),
        ];
        if let Some(f) = candidates
            .into_iter()
            .find(|c| c.is_absolute() && c.is_file())
        {
            let rest = lines[..pos].join("\n").trim().to_string();
            return (Some(f), rest);
        }
    }
    let files: Vec<PathBuf> = fs::read_dir(out_dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .collect()
        })
        .unwrap_or_default();
    if files.len() == 1 {
        return (files.into_iter().next(), stdout.trim().to_string());
    }
    (None, stdout.trim().to_string())
}

fn prune_runs(runs: &Path) {
    let Ok(rd) = fs::read_dir(runs) else { return };
    let now = SystemTime::now();
    for e in rd.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age > KEEP_RUNS);
        if old {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

pub(crate) struct Finished {
    pub(crate) success: bool,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

pub(crate) enum Ran {
    Spawn(std::io::Error),
    TimedOut,
}

fn read_capped<R: Read + Send + 'static>(mut r: R, cap: usize) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                // Keep reading past the cap so the program never blocks on a full pipe.
                Ok(n) if out.len() < cap => {
                    let take = n.min(cap - out.len());
                    out.extend_from_slice(&buf[..take]);
                }
                Ok(_) => {}
            }
        }
        out
    })
}

pub(crate) fn run_with_limit(
    mut cmd: Command,
    limit: Duration,
) -> std::result::Result<Finished, Ran> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: a console program run from the app must not flash a window.
        cmd.creation_flags(0x0800_0000);
    }
    let job = job::Job::new();
    let mut child = cmd.spawn().map_err(Ran::Spawn)?;
    if let Some(j) = &job {
        j.assign(&child);
    }
    let stdout = child.stdout.take().map(|s| read_capped(s, STDOUT_CAP));
    let stderr = child.stderr.take().map(|s| read_capped(s, STDERR_CAP));
    let started = Instant::now();
    let mut nap = Duration::from_millis(2);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => break None,
        }
        if started.elapsed() > limit {
            if let Some(j) = &job {
                j.kill();
            }
            let _ = child.kill();
            let _ = child.wait();
            drop(job);
            let _ = stdout.map(|h| h.join());
            let _ = stderr.map(|h| h.join());
            return Err(Ran::TimedOut);
        }
        thread::sleep(nap);
        nap = (nap * 2).min(Duration::from_millis(25));
    };
    // Closing the job stops anything the program left running, which also closes the pipes.
    drop(job);
    let stdout = stdout.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr = stderr.and_then(|h| h.join().ok()).unwrap_or_default();
    Ok(Finished {
        success: status.is_some_and(|s| s.success()),
        stdout,
        stderr,
    })
}

#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };

    /// A job object that ends every process in it when it's dropped.
    pub struct Job(HANDLE);

    impl Job {
        pub fn new() -> Option<Job> {
            // SAFETY: CreateJobObjectW takes optional (null) attributes and name. The info
            // struct is plain data, zeroed then given one flag, and passed with its own size.
            // The handle is owned by Job and closed exactly once in Drop.
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(h);
                    return None;
                }
                Some(Job(h))
            }
        }

        pub fn assign(&self, child: &std::process::Child) {
            // SAFETY: both handles are valid for the call: ours until Drop, the child's
            // while `child` is borrowed.
            unsafe {
                AssignProcessToJobObject(self.0, child.as_raw_handle() as HANDLE);
            }
        }

        pub fn kill(&self) {
            // SAFETY: the handle is valid until Drop.
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: closing the handle we own, once. KILL_ON_JOB_CLOSE ends what's left.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(not(windows))]
mod job {
    pub struct Job;
    impl Job {
        pub fn new() -> Option<Job> {
            None
        }
        pub fn assign(&self, _: &std::process::Child) {}
        pub fn kill(&self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_and_braces() {
        assert_eq!(placeholders("{a}-{ b }").unwrap(), vec!["a", "b"]);
        assert_eq!(placeholders("{{x}}").unwrap(), Vec::<String>::new());
        assert!(placeholders("{oops").is_err());
        assert!(placeholders("x}").is_err());
        let mut v = BTreeMap::new();
        v.insert("w".to_string(), "640".to_string());
        assert_eq!(fill("scale={w}:-1 {{w}}", &v), "scale=640:-1 {w}");
    }

    #[test]
    fn values_are_checked_by_kind() {
        let any = (None, None);
        assert!(normalize_value(FieldKind::Number, &[], any, "12.5").is_ok());
        assert!(normalize_value(FieldKind::Number, &[], any, "twelve").is_err());
        assert!(normalize_value(FieldKind::Number, &[], (Some(1.0), Some(9.0)), "0").is_err());
        assert!(normalize_value(FieldKind::Number, &[], (Some(1.0), Some(9.0)), "10").is_err());
        assert!(normalize_value(FieldKind::Number, &[], (Some(1.0), Some(9.0)), "9").is_ok());
        let opts = vec!["PNG".to_string(), "JPEG".to_string()];
        assert_eq!(
            normalize_value(FieldKind::Choice, &opts, any, "png").unwrap(),
            "PNG"
        );
        assert!(normalize_value(FieldKind::Choice, &opts, any, "GIF").is_err());
        assert!(normalize_value(FieldKind::Toggle, &[], any, "maybe").is_err());
        assert_eq!(
            normalize_value(FieldKind::Toggle, &[], any, "Yes").unwrap(),
            "true"
        );
        assert_eq!(env_name("long-side"), "INLINE_FIELD_LONG_SIDE");
    }
}
