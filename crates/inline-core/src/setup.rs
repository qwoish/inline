//! `inl setup`: connecting AI tools. Every option first builds a [`Plan`] that
//! shows the exact change; applying it keeps a backup of every file it touches.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::util::{atomic_write, now_rfc3339, simple_diff};
use crate::{Error, Result};

const STOPGAP_START: &str = "<!-- inline:stopgap start";
const STOPGAP_END: &str = "<!-- inline:stopgap end -->";
const BLOCK_START: &str = "<!-- inline:start -->";
const BLOCK_END: &str = "<!-- inline:end -->";

#[derive(Debug, Clone)]
pub enum Step {
    /// Replace a file's text (or create it).
    File {
        path: PathBuf,
        old: Option<String>,
        new: String,
        why: String,
    },
    /// Run a program; `backup` is copied first because the program changes it.
    Run {
        program: String,
        args: Vec<String>,
        backup: Option<PathBuf>,
        why: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub steps: Vec<Step>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The exact change, for people to read before saying yes.
    pub fn describe(&self) -> String {
        if self.steps.is_empty() {
            return "Nothing to change: already set up.\n".into();
        }
        let mut out = String::new();
        for (i, step) in self.steps.iter().enumerate() {
            match step {
                Step::File {
                    path,
                    old,
                    new,
                    why,
                } => {
                    out.push_str(&format!("{}. {why}\n   {}\n", i + 1, path.display()));
                    match old {
                        Some(old) => out.push_str(&indent(&simple_diff(old, new))),
                        None => {
                            out.push_str("   (new file)\n");
                            for l in new.lines() {
                                out.push_str(&format!("     + {l}\n"));
                            }
                        }
                    }
                }
                Step::Run {
                    program,
                    args,
                    backup,
                    why,
                } => {
                    out.push_str(&format!(
                        "{}. {why}\n   runs: {program} {}\n",
                        i + 1,
                        args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ")
                    ));
                    if let Some(b) = backup {
                        out.push_str(&format!("   which changes {}\n", b.display()));
                    }
                }
            }
        }
        out
    }

    /// Applies every step, keeping a backup of each existing file first.
    /// Returns one line per step saying what was done.
    pub fn apply(&self) -> Result<Vec<String>> {
        // Every program a step runs is looked for first, so a missing one changes nothing
        // rather than half of it.
        for step in &self.steps {
            if let Step::Run { program, .. } = step
                && find_program(program).is_none()
            {
                return Err(Error::NotFound(format!(
                    "The {program} command isn't on PATH, so nothing was changed. Install {}'s command-line tool, check that `{program}` runs in a new terminal, then try again.",
                    if program == "claude" {
                        "Claude Code"
                    } else {
                        program.as_str()
                    }
                )));
            }
        }
        let stamp = now_rfc3339().replace([':', '-'], "");
        let mut done = Vec::new();
        for step in &self.steps {
            match step {
                Step::File { path, new, .. } => {
                    let note = match backup(path, &stamp)? {
                        Some(b) => format!("Updated {} (backup: {})", path.display(), b.display()),
                        None => format!("Created {}", path.display()),
                    };
                    if new.trim().is_empty() && path.ends_with("AGENTS.md") && path.is_file() {
                        // Only Inline's words were in it; they're in the backup.
                        fs::remove_file(path).map_err(|e| Error::io(path.display(), e))?;
                        done.push(note.replacen("Updated", "Removed", 1));
                        continue;
                    }
                    atomic_write(path, new.as_bytes())?;
                    done.push(note);
                }
                Step::Run {
                    program,
                    args,
                    backup: file,
                    ..
                } => {
                    let saved = match file {
                        Some(f) => backup(f, &stamp)?,
                        None => None,
                    };
                    let exe = find_program(program).unwrap_or_else(|| PathBuf::from(program));
                    let out = crate::util::no_window(&mut Command::new(&exe))
                        .args(args)
                        .output()
                        .map_err(|e| Error::io(program, e))?;
                    if !out.status.success() {
                        return Err(Error::Invalid(format!(
                            "{program} {} failed: {}{}",
                            args.join(" "),
                            String::from_utf8_lossy(&out.stdout).trim(),
                            String::from_utf8_lossy(&out.stderr).trim()
                        )));
                    }
                    done.push(match saved {
                        Some(b) => {
                            format!("Ran {program} {} (backup: {})", args.join(" "), b.display())
                        }
                        None => format!("Ran {program} {}", args.join(" ")),
                    });
                }
            }
        }
        Ok(done)
    }
}

/// Where a command is on PATH, as a terminal would find it: with Windows' program endings
/// (npm puts `claude.cmd` there, which `Command::new("claude")` alone doesn't find).
pub fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let ends = ["exe", "cmd", "bat", "com"];
    std::env::split_paths(&path).find_map(|dir| {
        let bare = dir.join(name);
        if Path::new(name).extension().is_some() && bare.is_file() {
            return Some(bare);
        }
        ends.iter()
            .map(|e| dir.join(format!("{name}.{e}")))
            .find(|p| p.is_file())
    })
}

fn indent(s: &str) -> String {
    s.lines().map(|l| format!(" {l}\n")).collect()
}

fn quote(a: &str) -> String {
    if a.contains(' ') || a.is_empty() {
        format!("\"{a}\"")
    } else {
        a.to_string()
    }
}

fn backup(path: &Path, stamp: &str) -> Result<Option<PathBuf>> {
    if !path.is_file() {
        return Ok(None);
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let b = path.with_file_name(format!("{name}.inline-backup-{stamp}"));
    fs::copy(path, &b).map_err(|e| Error::io(path.display(), e))?;
    Ok(Some(b))
}

fn read_opt(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        // Some editors put a mark before the text that says which encoding it's in.
        Ok(t) => Ok(Some(
            t.strip_prefix('\u{feff}').map(Into::into).unwrap_or(t),
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io(path.display(), e)),
    }
}

/// A settings file as an object to change; an empty or missing one is `{}`.
fn read_json(path: &Path, text: Option<&str>) -> Result<Value> {
    let Some(t) = text.filter(|t| !t.trim().is_empty()) else {
        return Ok(json!({}));
    };
    let v: Value = serde_json::from_str(t).map_err(|e| {
        let comments = t
            .lines()
            .any(|l| l.trim_start().starts_with("//") || l.contains("/*"));
        Error::Invalid(if comments {
            format!(
                "{} has comments in it, and Inline can't change the file without losing them. Take them out and try again, or add Inline by hand (inl setup mcp-snippet).",
                path.display()
            )
        } else {
            format!(
                "{} isn't JSON Inline can read ({e}). Fix it or add Inline by hand (inl setup mcp-snippet).",
                path.display()
            )
        })
    })?;
    if !v.is_object() {
        return Err(Error::Invalid(format!(
            "{} isn't a JSON object. Fix it or add Inline by hand.",
            path.display()
        )));
    }
    Ok(v)
}

/// The changed file, indented and with line ends as the old one has them.
fn json_text(v: &Value, old: Option<&str>) -> Result<String> {
    use serde::Serialize;
    let old = old.unwrap_or_default();
    let indent: String = old
        .lines()
        .skip(1)
        .find(|l| !l.trim().is_empty())
        .map(|l| l.chars().take_while(|c| matches!(c, ' ' | '\t')).collect())
        .filter(|i: &String| !i.is_empty())
        .unwrap_or_else(|| "  ".into());
    let mut out = Vec::new();
    let how = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    v.serialize(&mut serde_json::Serializer::with_formatter(&mut out, how))
        .map_err(|e| Error::Invalid(e.to_string()))?;
    let mut text = String::from_utf8(out).map_err(|e| Error::Invalid(e.to_string()))?;
    text.push('\n');
    Ok(if old.contains("\r\n") {
        text.replace('\n', "\r\n")
    } else {
        text
    })
}

/// How agents should call `inl`: the bare name when it is on PATH and is this
/// program, else the full path with forward slashes (works in cmd, PowerShell and bash).
pub fn inl_command(exe: &Path) -> String {
    let on_path = std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p).any(|dir| {
                let candidate = dir.join(exe.file_name().unwrap_or_default());
                candidate.is_file()
                    && fs::canonicalize(&candidate).ok() == fs::canonicalize(exe).ok()
            })
        })
        .unwrap_or(false);
    // Setup puts its folder on the user's PATH, but a program it starts still has the old
    // PATH: an inl in Setup's folder is `inl` in every terminal opened from now on.
    let installed = crate::install::Target::for_this_user()
        .ok()
        .is_some_and(|t| exe.parent().is_some_and(|d| same_folder(d, &t.dir)));
    if on_path || installed {
        "inl".into()
    } else {
        exe.to_string_lossy().replace('\\', "/")
    }
}

/// Whether two paths are one folder, however they are written.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// `inl` as a command in prose for agents: a path with a space is quoted (and PowerShell
/// needs `&` before a quoted command, which the block says).
fn spoken(inl: &str) -> String {
    if inl.contains(' ') {
        format!("\"{inl}\"")
    } else {
        inl.to_string()
    }
}

/// Where Claude Code keeps things, overridable for tests.
pub struct ClaudePaths {
    /// `~/.claude`: settings.json and the global CLAUDE.md.
    pub dir: PathBuf,
    /// `~/.claude.json`: user-scope MCP servers.
    pub json: PathBuf,
}

impl ClaudePaths {
    pub fn default_paths() -> ClaudePaths {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_default();
        ClaudePaths {
            dir: home.join(".claude"),
            json: home.join(".claude.json"),
        }
    }
}

fn is_our_hook(h: &Value) -> bool {
    let cmd = h.get("command").and_then(Value::as_str).unwrap_or("");
    let file = cmd
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim_matches('"')
        .to_ascii_lowercase();
    let is_inl = file == "inl" || file == "inl.exe" || cmd.starts_with("inl ");
    let args = h
        .get("args")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    is_inl && (args.contains("--hook") || cmd.contains("--hook"))
}

/// Returns the `inl` executable path configured in an existing Inline `SessionStart` hook
/// inside `<claude_dir>/settings.json`, if present.
pub fn claude_code_hook_exe(paths: &ClaudePaths) -> Option<PathBuf> {
    let text = read_opt(&paths.dir.join("settings.json")).ok().flatten()?;
    let settings: Value = serde_json::from_str(&text).ok()?;
    let list = settings
        .get("hooks")
        .and_then(|h| h.get("SessionStart"))
        .and_then(Value::as_array)?;
    for group in list {
        let Some(hooks) = group.get("hooks").and_then(Value::as_array) else {
            continue;
        };
        for hook in hooks {
            if is_our_hook(hook)
                && let Some(cmd) = hook.get("command").and_then(Value::as_str)
            {
                let trimmed = cmd.trim().trim_matches('"');
                if !trimmed.is_empty() {
                    return Some(PathBuf::from(trimmed));
                }
            }
        }
    }
    None
}

/// True when `path` points inside a Cargo build output directory (`target/debug` or
/// `target/release`, including target-triple subdirectories), which should never be written
/// into a user's AI-tool config because `cargo clean` or a rebuild would break it.
pub fn is_cargo_target_path(path: &Path) -> bool {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    for (i, part) in parts.iter().enumerate() {
        if part == "target" {
            for offset in 1..=2 {
                if let Some(next) = parts.get(i + offset)
                    && (next == "debug" || next == "release")
                {
                    return true;
                }
            }
        }
    }
    false
}

/// One of Inline's commands in a Claude Code hook.
struct OurHook {
    args: &'static [&'static str],
    /// It runs beside the chat, and wakes it when it says so.
    wakes: bool,
}

/// How long Claude Code lets a listener run, in seconds: a week. The next step starts another.
const LISTENS_SECS: u32 = 7 * 24 * 60 * 60;
/// Runs beside a chat until a message for its agent comes.
const LISTEN: OurHook = OurHook {
    args: &["msg", "listen", "--hook", "--agent", "claude-code"],
    wakes: true,
};
/// What an `inl` from before there were parts knows.
const START_WHOLE: [OurHook; 1] = [OurHook {
    args: &["start", "--hook", "--agent", "claude-code"],
    wakes: false,
}];

/// Inline's hooks in Claude Code: the event, what `inl` is called with, and what it does. The
/// start comes in two, as Claude Code takes only so much from each. The listener starts after a
/// step, so it's there from the beginning of the work, and at the end of a turn in case the
/// agent only talked.
const OUR_HOOKS: [(&str, &[OurHook], &str); 3] = [
    (
        "SessionStart",
        &[
            OurHook {
                args: &[
                    "start",
                    "--hook",
                    "--part",
                    "main",
                    "--agent",
                    "claude-code",
                ],
                wakes: false,
            },
            OurHook {
                args: &[
                    "start",
                    "--hook",
                    "--part",
                    "rest",
                    "--agent",
                    "claude-code",
                ],
                wakes: false,
            },
        ],
        "puts Main into every new Claude Code session",
    ),
    (
        "PostToolBatch",
        &[LISTEN],
        "lets messages reach an agent by themselves",
    ),
    ("Stop", &[LISTEN], "keeps that up after its turn has ended"),
];

fn hook_group(exe: &str, hooks: &[OurHook]) -> Value {
    let hooks: Vec<Value> = hooks
        .iter()
        .map(|h| {
            let mut v = json!({
                "type": "command",
                "command": exe,
                "args": h.args,
                "timeout": if h.wakes { LISTENS_SECS } else { 10 }
            });
            if h.wakes {
                v["asyncRewake"] = json!(true);
            }
            v
        })
        .collect();
    json!({ "hooks": hooks })
}

/// Whether this `inl` has the command the step hook calls. An older one would end with an
/// error after every step, and Claude Code stops an agent for that. One that can't be run at
/// all does no harm.
fn knows_listening(exe: &Path) -> bool {
    let beside_us = std::env::current_exe()
        .ok()
        .is_some_and(|me| me.parent().is_some() && me.parent() == exe.parent());
    if beside_us || !exe.is_file() {
        return true;
    }
    let mut c = std::process::Command::new(exe);
    c.args(["msg", "listen", "--help"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::util::no_window(&mut c)
        .status()
        .is_ok_and(|s| s.success())
}

/// Main in context at every session start, new messages after an agent's steps, `inl mcp`
/// registered at user scope,
/// and the temporary copy of Main removed from the global CLAUDE.md.
pub fn claude_code(paths: &ClaudePaths, exe: &Path, register_mcp: bool) -> Result<Plan> {
    let mut plan = Plan::default();
    let exe_s = exe.to_string_lossy().into_owned();

    // 1. The hooks in ~/.claude/settings.json.
    let settings_path = paths.dir.join("settings.json");
    let old = read_opt(&settings_path)?;
    let mut settings = read_json(&settings_path, old.as_deref())?;
    let root = settings
        .as_object_mut()
        .ok_or_else(|| Error::Invalid("settings.json isn't a JSON object".into()))?;
    let hooks = root.entry("hooks").or_insert_with(|| json!({}));
    let hooks = hooks
        .as_object_mut()
        .ok_or_else(|| Error::Invalid("settings.json \"hooks\" isn't an object".into()))?;
    let mut added = Vec::new();
    let knows = knows_listening(exe);
    for (event, ours, does) in OUR_HOOKS {
        let ours = match (knows, event) {
            (true, _) => hook_group(&exe_s, ours),
            (false, "SessionStart") => hook_group(&exe_s, &START_WHOLE),
            (false, _) => continue,
        };
        let there = hooks
            .get(event)
            .and_then(Value::as_array)
            .is_some_and(|l| l.contains(&ours));
        if there {
            continue;
        }
        let list = hooks.entry(event).or_insert_with(|| json!([]));
        let list = list
            .as_array_mut()
            .ok_or_else(|| Error::Invalid(format!("settings.json \"{event}\" isn't a list")))?;
        list.retain(|g| {
            !g.get("hooks")
                .and_then(Value::as_array)
                .is_some_and(|hs| hs.iter().any(is_our_hook))
        });
        list.push(ours);
        added.push(format!("a {event} hook that {does}"));
    }
    if !added.is_empty() {
        let new = json_text(&settings, old.as_deref())?;
        plan.steps.push(Step::File {
            path: settings_path,
            old,
            new,
            why: format!("Add {}.", added.join(", and ")),
        });
    }

    // 2. The MCP server, through Claude Code's own CLI.
    if register_mcp {
        let current = read_opt(&paths.json)?
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.get("mcpServers").and_then(|m| m.get("inline")).cloned());
        let same = current.as_ref().is_some_and(|c| {
            c.get("command").and_then(Value::as_str) == Some(exe_s.as_str())
                && c.get("args") == Some(&json!(["mcp"]))
        });
        if !same {
            if current.is_some() {
                plan.steps.push(Step::Run {
                    program: "claude".into(),
                    args: vec![
                        "mcp".into(),
                        "remove".into(),
                        "--scope".into(),
                        "user".into(),
                        "inline".into(),
                    ],
                    backup: Some(paths.json.clone()),
                    why: "Remove the old inline MCP server entry.".into(),
                });
            }
            plan.steps.push(Step::Run {
                program: "claude".into(),
                args: vec![
                    "mcp".into(),
                    "add".into(),
                    "--scope".into(),
                    "user".into(),
                    "inline".into(),
                    "--".into(),
                    exe_s.clone(),
                    "mcp".into(),
                ],
                backup: Some(paths.json.clone()),
                why: "Register `inl mcp` as the user-scope MCP server \"inline\".".into(),
            });
        }
    }

    // 3. Remove the stopgap copy of Main from the global CLAUDE.md.
    let claude_md = paths.dir.join("CLAUDE.md");
    if let Some(old) = read_opt(&claude_md)?
        && let Some(new) = remove_stopgap(&old)
    {
        plan.steps.push(Step::File {
            path: claude_md,
            old: Some(old),
            new,
            why: "Remove the temporary copy of Main, so Main isn't loaded twice.".into(),
        });
    }
    Ok(plan)
}

/// The text without the stopgap block, or None when there is no block.
pub fn remove_stopgap(text: &str) -> Option<String> {
    let start = text.find(STOPGAP_START)?;
    let end_marker = start + text[start..].find(STOPGAP_END)?;
    let mut end = end_marker + STOPGAP_END.len();
    // The rest of the end marker's line, and one blank line after the block.
    for _ in 0..2 {
        if text[end..].starts_with("\r\n") {
            end += 2;
        } else if text[end..].starts_with('\n') {
            end += 1;
        } else {
            break;
        }
    }
    Some(format!("{}{}", &text[..start], &text[end..]))
}

/// The block to paste into any MCP tool's settings.
pub fn mcp_snippet(exe: &Path) -> String {
    // The full path: a tool that's already open keeps its old PATH.
    let cmd = exe.to_string_lossy().into_owned();
    let v = json!({ "mcpServers": { "inline": { "command": cmd, "args": ["mcp"] } } });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// The short "run inl start first" block for AGENTS.md.
pub fn agents_block(inl: &str) -> String {
    let quoted = inl.contains(' ');
    let inl = spoken(inl);
    let ps = if quoted {
        "\nIn PowerShell, put `& ` before those commands, since the path is in quotes."
    } else {
        ""
    };
    format!(
        "{BLOCK_START}
## Inline
At the start of a chat, run `{inl} start` once and follow what it prints; skip it when its text is already in the chat. After your chat was compacted, or when it goes on from a summary, run it again and read the project's knowledge files it names. Before work in an area it lists under Profiles, run `{inl} load <profile>`.
When the user says they like or dislike something for good, run `{inl} rule add --profile <profile> --level avoid|prefer|never|always \"<a reusable rule>\" --user-said \"<their words>\"`. For a rule you came up with yourself, leave out --user-said.
Save without asking in the chat: the user accepts or declines each one in Inline. What they decline is gone; carry on as if it never happened. Never save secrets, credentials or personal data.{ps}
{BLOCK_END}
"
    )
}

/// Writes or replaces the Inline block in `<folder>/AGENTS.md`.
pub fn agents_md(folder: &Path, exe: &Path) -> Result<Plan> {
    let path = folder.join("AGENTS.md");
    let old = read_opt(&path)?;
    let block = agents_block(&inl_command(exe));
    let new = match &old {
        None => block,
        Some(text) => match (text.find(BLOCK_START), text.find(BLOCK_END)) {
            (Some(s), Some(e)) if e > s => {
                let mut end = e + BLOCK_END.len();
                if text[end..].starts_with("\r\n") {
                    end += 2;
                } else if text[end..].starts_with('\n') {
                    end += 1;
                }
                format!("{}{block}{}", &text[..s], &text[end..])
            }
            _ => {
                let sep = if text.is_empty() || text.ends_with("\n\n") {
                    ""
                } else if text.ends_with('\n') {
                    "\n"
                } else {
                    "\n\n"
                };
                format!("{text}{sep}{block}")
            }
        },
    };
    let mut plan = Plan::default();
    if old.as_deref() != Some(new.as_str()) {
        plan.steps.push(Step::File {
            path,
            old,
            new,
            why: "Tell agents that read AGENTS.md to run inl start first.".into(),
        });
    }
    Ok(plan)
}

/// The AI tools Inline can connect from the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    ClaudeCode,
    Codex,
    Cursor,
}

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::ClaudeCode, Tool::Codex, Tool::Cursor];

    pub fn name(self) -> &'static str {
        match self {
            Tool::ClaudeCode => "Claude Code",
            Tool::Codex => "Codex",
            Tool::Cursor => "Cursor",
        }
    }

    /// Whether the tool looks installed for this user: its folder in the home folder.
    pub fn found(self, home: &Path) -> bool {
        let dir = match self {
            Tool::ClaudeCode => ".claude",
            Tool::Codex => ".codex",
            Tool::Cursor => ".cursor",
        };
        home.join(dir).is_dir()
    }
}

/// Codex: Inline's MCP server in `~/.codex/config.toml`, and the "run inl start first"
/// block in `~/.codex/AGENTS.md`, which Codex reads before every task.
pub fn codex(codex_dir: &Path, exe: &Path) -> Result<Plan> {
    let mut plan = Plan::default();
    let config = codex_dir.join("config.toml");
    let old = read_opt(&config)?;
    let text = old.clone().unwrap_or_default();
    let unreadable = || {
        Error::Invalid(format!(
            "{} isn't TOML Inline can read. Fix it, or add Inline's server by hand (inl setup mcp-snippet).",
            config.display()
        ))
    };
    let parsed: toml::Table = if text.trim().is_empty() {
        toml::Table::new()
    } else {
        text.parse().map_err(|_| unreadable())?
    };
    // The full path: a tool that's already open keeps its old PATH.
    let cmd = exe.to_string_lossy().into_owned();
    let quoted = format!("\"{}\"", cmd.replace('\\', "\\\\").replace('"', "\\\""));
    let block = format!("[mcp_servers.inline]\ncommand = {quoted}\nargs = [\"mcp\"]\n");
    let current = parsed.get("mcp_servers").and_then(|m| m.get("inline"));
    let right = current.is_some_and(|v| {
        v.get("command").and_then(toml::Value::as_str) == Some(cmd.as_str())
            && v.get("args")
                .and_then(toml::Value::as_array)
                .is_some_and(|a| a.len() == 1 && a[0].as_str() == Some("mcp"))
    });
    let new = match current {
        _ if right => None,
        None => {
            let sep = if text.is_empty() || text.ends_with("\n\n") {
                ""
            } else if text.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            Some(format!("{text}{sep}{block}"))
        }
        // An older Inline's entry, such as a cargo build's path: its section is replaced
        // and everything else in the file kept.
        Some(_) => {
            let lines: Vec<&str> = text.split_inclusive('\n').collect();
            let start = lines
                .iter()
                .position(|l| l.trim() == "[mcp_servers.inline]")
                .ok_or_else(|| {
                    Error::Invalid(format!(
                        "{} names Inline's server in a way Inline can't change. Set its command to {cmd} by hand.",
                        config.display()
                    ))
                })?;
            let end = lines[start + 1..]
                .iter()
                .position(|l| l.trim_start().starts_with('['))
                .map_or(lines.len(), |i| start + 1 + i);
            let mut out: String = lines[..start].concat();
            out.push_str(&block);
            if end < lines.len() {
                out.push('\n');
                out.push_str(&lines[end..].concat());
            }
            Some(out)
        }
    };
    if let Some(new) = new {
        if new.parse::<toml::Table>().is_err() {
            return Err(unreadable());
        }
        plan.steps.push(Step::File {
            path: config,
            old,
            new,
            why: "Give Codex Inline's tools.".into(),
        });
    }
    let agents = agents_md(codex_dir, exe)?;
    plan.steps.extend(agents.steps.into_iter().map(|s| match s {
        Step::File { path, old, new, .. } => Step::File {
            path,
            old,
            new,
            why: "Tell Codex to run inl start at the beginning of a chat.".into(),
        },
        other => other,
    }));
    Ok(plan)
}

/// Cursor: Inline's MCP server in `~/.cursor/mcp.json`. Its instructions tell Cursor's agent
/// to call `start` first.
pub fn cursor(cursor_dir: &Path, exe: &Path) -> Result<Plan> {
    let path = cursor_dir.join("mcp.json");
    let old = read_opt(&path)?;
    let mut v = read_json(&path, old.as_deref())?;
    // The full path: a tool that's already open keeps its old PATH.
    let cmd = exe.to_string_lossy().into_owned();
    let want = json!({ "command": cmd, "args": ["mcp"] });
    let Some(root) = v.as_object_mut() else {
        return Err(Error::Invalid(format!(
            "{} isn't a JSON object. Fix it or add Inline by hand.",
            path.display()
        )));
    };
    let servers = root.entry("mcpServers").or_insert_with(|| json!({}));
    let Some(servers) = servers.as_object_mut() else {
        return Err(Error::Invalid(format!(
            "mcpServers in {} isn't a JSON object.",
            path.display()
        )));
    };
    let mut plan = Plan::default();
    if servers.get("inline") != Some(&want) {
        servers.insert("inline".into(), want);
        let new = json_text(&v, old.as_deref())?;
        plan.steps.push(Step::File {
            path,
            old,
            new,
            why: "Give Cursor Inline's tools.".into(),
        });
    }
    Ok(plan)
}

// ---- taking Inline out again -----------------------------------------------------------

/// The text without Inline's block, or None when it isn't there.
fn without_block(text: &str) -> Option<String> {
    let start = text.find(BLOCK_START)?;
    let mut end = start + text[start..].find(BLOCK_END)? + BLOCK_END.len();
    for _ in 0..2 {
        if text[end..].starts_with("\r\n") {
            end += 2;
        } else if text[end..].starts_with('\n') {
            end += 1;
        }
    }
    // The empty line put before it goes too.
    let before = text[..start].trim_end_matches(['\r', '\n']);
    let after = &text[end..];
    Some(match (before.is_empty(), after.is_empty()) {
        (true, _) => after.to_string(),
        (false, true) => format!("{before}\n"),
        (false, false) => format!("{}{after}", &text[..start]),
    })
}

/// Takes Inline's block out of `<folder>/AGENTS.md`.
pub fn agents_md_remove(folder: &Path) -> Result<Plan> {
    let path = folder.join("AGENTS.md");
    let mut plan = Plan::default();
    if let Some(old) = read_opt(&path)?
        && let Some(new) = without_block(&old)
    {
        plan.steps.push(Step::File {
            path,
            old: Some(old),
            new,
            why: "Take Inline's block out of AGENTS.md.".into(),
        });
    }
    Ok(plan)
}

/// Takes `mcpServers.inline` out of a JSON settings file.
fn json_server_remove(path: &Path, name: &str) -> Result<Option<Step>> {
    let old = read_opt(path)?;
    let mut v = read_json(path, old.as_deref())?;
    let gone = v
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .and_then(|s| s.shift_remove("inline"));
    if gone.is_none() {
        return Ok(None);
    }
    Ok(Some(Step::File {
        new: json_text(&v, old.as_deref())?,
        path: path.to_path_buf(),
        old,
        why: format!("Take Inline's tools out of {name}."),
    }))
}

/// Takes Inline out of Claude Code: its hooks, and its MCP server.
pub fn claude_code_remove(paths: &ClaudePaths) -> Result<Plan> {
    let mut plan = Plan::default();
    let path = paths.dir.join("settings.json");
    let old = read_opt(&path)?;
    let mut settings = read_json(&path, old.as_deref())?;
    let mut any = false;
    if let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) {
        for (event, ..) in OUR_HOOKS {
            let Some(list) = hooks.get_mut(event).and_then(Value::as_array_mut) else {
                continue;
            };
            let mut here = false;
            for group in list.iter_mut() {
                if let Some(hs) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                    let before = hs.len();
                    hs.retain(|h| !is_our_hook(h));
                    here |= hs.len() != before;
                }
            }
            if here {
                any = true;
                list.retain(|g| {
                    g.get("hooks")
                        .and_then(Value::as_array)
                        .is_none_or(|h| !h.is_empty())
                });
                if list.is_empty() {
                    hooks.shift_remove(event);
                }
            }
        }
        if any && hooks.is_empty() {
            settings.as_object_mut().map(|o| o.shift_remove("hooks"));
        }
    }
    if any {
        plan.steps.push(Step::File {
            new: json_text(&settings, old.as_deref())?,
            path,
            old,
            why: "Take out Inline's hooks: Main in every new Claude Code session, and messages that reach an agent by themselves.".into(),
        });
    }
    let there = read_opt(&paths.json)?
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .is_some_and(|v| {
            v.get("mcpServers")
                .is_some_and(|m| m.get("inline").is_some())
        });
    if there {
        // Its own command does it, or the file is changed when Claude Code is gone.
        if find_program("claude").is_some() {
            plan.steps.push(Step::Run {
                program: "claude".into(),
                args: ["mcp", "remove", "--scope", "user", "inline"]
                    .map(String::from)
                    .to_vec(),
                backup: Some(paths.json.clone()),
                why: "Take Inline's tools out of Claude Code.".into(),
            });
        } else {
            plan.steps
                .extend(json_server_remove(&paths.json, "Claude Code")?);
        }
    }
    Ok(plan)
}

/// Takes Inline out of Codex: its server in `config.toml` and its block in `AGENTS.md`.
pub fn codex_remove(codex_dir: &Path) -> Result<Plan> {
    let mut plan = Plan::default();
    let path = codex_dir.join("config.toml");
    if let Some(old) = read_opt(&path)? {
        let ours = |l: &str| {
            let l = l.trim();
            l == "[mcp_servers.inline]" || l.starts_with("[mcp_servers.inline.")
        };
        let mut new = String::new();
        let mut inside = false;
        for line in old.split_inclusive('\n') {
            if line.trim_start().starts_with('[') {
                inside = ours(line);
            }
            if !inside {
                new.push_str(line);
            }
        }
        if new != old {
            let end = new.trim_end().len();
            new.truncate(end);
            if !new.is_empty() {
                new.push('\n');
            }
            if new.parse::<toml::Table>().is_err() {
                return Err(Error::Invalid(format!(
                    "{} isn't TOML Inline can read. Take [mcp_servers.inline] out by hand.",
                    path.display()
                )));
            }
            plan.steps.push(Step::File {
                path,
                old: Some(old),
                new,
                why: "Take Inline's tools out of Codex.".into(),
            });
        }
    }
    plan.steps.extend(agents_md_remove(codex_dir)?.steps);
    Ok(plan)
}

/// Takes Inline out of Cursor's `mcp.json`.
pub fn cursor_remove(cursor_dir: &Path) -> Result<Plan> {
    Ok(Plan {
        steps: json_server_remove(&cursor_dir.join("mcp.json"), "Cursor")?
            .into_iter()
            .collect(),
    })
}

impl Tool {
    /// What taking Inline out of this tool would change; nothing when it isn't in it.
    pub fn remove(self, home: &Path) -> Result<Plan> {
        match self {
            Tool::ClaudeCode => claude_code_remove(&ClaudePaths {
                dir: home.join(".claude"),
                json: home.join(".claude.json"),
            }),
            Tool::Codex => codex_remove(&home.join(".codex")),
            Tool::Cursor => cursor_remove(&home.join(".cursor")),
        }
    }

    /// The `inl` this tool starts, if Inline is in it.
    fn starts(self, home: &Path) -> Option<PathBuf> {
        let server = |v: Value| Some(v.get("mcpServers")?.get("inline")?.get("command")?.clone());
        let json = |path: PathBuf| {
            let v = serde_json::from_str(&read_opt(&path).ok()??).ok()?;
            Some(PathBuf::from(server(v)?.as_str()?))
        };
        match self {
            Tool::ClaudeCode => json(home.join(".claude.json")).or_else(|| {
                claude_code_hook_exe(&ClaudePaths {
                    dir: home.join(".claude"),
                    json: PathBuf::new(),
                })
            }),
            Tool::Codex => {
                let text = read_opt(&home.join(".codex/config.toml")).ok()??;
                let v: toml::Table = text.parse().ok()?;
                let c = v.get("mcp_servers")?.get("inline")?.get("command")?;
                Some(PathBuf::from(c.as_str()?))
            }
            Tool::Cursor => json(home.join(".cursor/mcp.json")),
        }
    }

    pub fn connected(self, home: &Path) -> bool {
        self.starts(home).is_some()
    }

    /// The tools that start an `inl` from this folder: they'd call a program that's gone once
    /// the folder is.
    pub fn that_start_from(dir: &Path, home: &Path) -> Vec<Tool> {
        Tool::ALL
            .into_iter()
            .filter(|t| {
                t.starts(home)
                    .and_then(|exe| exe.parent().map(|d| same_folder(d, dir)))
                    .unwrap_or(false)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopgap_block_is_removed_and_nothing_else() {
        let text = "Before\n<!-- inline:stopgap start. note -->\n# Main\n- rule\n<!-- inline:stopgap end -->\n\nAfter\n";
        assert_eq!(remove_stopgap(text).unwrap(), "Before\nAfter\n");
        assert_eq!(remove_stopgap("no block\n"), None);
    }

    #[test]
    fn claude_code_plan_applies_and_is_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".claude");
        fs::create_dir_all(&dir).unwrap();
        let settings = r#"{
  "model": "opus",
  "hooks": {
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "\"C:\\other\\hook.bat\" stop",
            "timeout": 5
          }
        ]
      }
    ]
  },
  "theme": "dark"
}
"#;
        fs::write(dir.join("settings.json"), settings).unwrap();
        fs::write(
            dir.join("CLAUDE.md"),
            "<!-- inline:stopgap start. x -->\n# Main\n<!-- inline:stopgap end -->\n",
        )
        .unwrap();
        let paths = ClaudePaths {
            dir: dir.clone(),
            json: tmp.path().join(".claude.json"),
        };
        let exe = Path::new(r"C:\tools\inl.exe");
        let plan = claude_code(&paths, exe, false).unwrap();
        assert_eq!(plan.steps.len(), 2);
        let shown = plan.describe();
        assert!(shown.contains("SessionStart"), "{shown}");
        assert!(shown.contains("- # Main"), "{shown}");
        let done = plan.apply().unwrap();
        assert!(done[0].contains("backup"));

        let v: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
        assert_eq!(v["model"], "opus");
        assert_eq!(v["theme"], "dark");
        // The user's own hook for the same moment stays, and comes first.
        assert_eq!(v["hooks"]["Stop"][0]["hooks"][0]["timeout"], 5);
        assert_eq!(v["hooks"]["Stop"][1]["hooks"][0]["asyncRewake"], true);
        let hook = &v["hooks"]["SessionStart"][0]["hooks"][0];
        assert_eq!(hook["command"], r"C:\tools\inl.exe");
        assert_eq!(
            hook["args"],
            json!([
                "start",
                "--hook",
                "--part",
                "main",
                "--agent",
                "claude-code"
            ])
        );
        assert_eq!(hook["timeout"], 10);
        assert!(hook.get("asyncRewake").is_none());
        assert_eq!(v["hooks"]["SessionStart"][0]["hooks"][1]["args"][3], "rest");
        // Keys stay in their order: the new hook goes after the existing ones.
        let keys: Vec<_> = v["hooks"].as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["Stop", "SessionStart", "PostToolBatch"]);
        let step = &v["hooks"]["PostToolBatch"][0]["hooks"][0];
        assert_eq!(
            step["args"],
            json!(["msg", "listen", "--hook", "--agent", "claude-code"])
        );
        // Without this Claude Code would wait for it, after every step.
        assert_eq!(step["asyncRewake"], true);
        assert_eq!(step["timeout"], 604_800);
        assert_eq!(fs::read_to_string(dir.join("CLAUDE.md")).unwrap(), "");
        let backups = fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains("inline-backup")
            })
            .count();
        assert_eq!(backups, 2);

        assert!(claude_code(&paths, exe, false).unwrap().is_empty());
        // A new exe path replaces our hook rather than adding a second one.
        let plan = claude_code(&paths, Path::new(r"D:\inl.exe"), false).unwrap();
        plan.apply().unwrap();
        let v: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
        assert_eq!(v["hooks"]["SessionStart"].as_array().unwrap().len(), 1);
        assert_eq!(v["hooks"]["PostToolBatch"].as_array().unwrap().len(), 1);

        assert_eq!(v["hooks"]["Stop"].as_array().unwrap().len(), 2);

        // Connected by a version that handed messages over after a step: that one goes.
        let mut older = v.clone();
        older["hooks"]["PostToolBatch"] = json!([{"hooks": [{
            "type": "command",
            "command": r"D:\inl.exe",
            "args": ["msg", "new", "--hook", "--agent", "claude-code"],
            "timeout": 10
        }]}]);
        fs::write(dir.join("settings.json"), older.to_string()).unwrap();
        let plan = claude_code(&paths, Path::new(r"D:\inl.exe"), false).unwrap();
        assert_eq!(plan.steps.len(), 1);
        assert!(!plan.describe().contains("SessionStart hook"));
        plan.apply().unwrap();
        let text = fs::read_to_string(dir.join("settings.json")).unwrap();
        assert!(!text.contains("\"new\"") && text.matches("\"listen\"").count() == 2);
        assert!(
            claude_code(&paths, Path::new(r"D:\inl.exe"), false)
                .unwrap()
                .is_empty()
        );

        // Taken out, all of them go and what was there before stays.
        claude_code_remove(&paths).unwrap().apply().unwrap();
        let v: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
        let keys: Vec<_> = v["hooks"].as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["Stop"]);
        assert_eq!(v["hooks"]["Stop"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn an_older_inl_gets_the_hook_it_knows() {
        // Any program that doesn't know the command stands in for one.
        let tmp = tempfile::tempdir().unwrap();
        let paths = ClaudePaths {
            dir: tmp.path().join(".claude"),
            json: tmp.path().join(".claude.json"),
        };
        let old = if cfg!(windows) {
            PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\where.exe")
        } else {
            PathBuf::from("/bin/false")
        };
        claude_code(&paths, &old, false).unwrap().apply().unwrap();
        let text = fs::read_to_string(paths.dir.join("settings.json")).unwrap();
        assert!(text.contains("SessionStart") && !text.contains("PostToolBatch"));
        assert!(!text.contains("--part") && !text.contains("\"Stop\""));
    }

    #[test]
    fn agents_md_appends_then_replaces_its_block() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("AGENTS.md"), "# Project\nOwn text.\n").unwrap();
        let exe = Path::new(r"C:\nowhere\inl.exe");
        agents_md(tmp.path(), exe).unwrap().apply().unwrap();
        let text = fs::read_to_string(tmp.path().join("AGENTS.md")).unwrap();
        assert!(text.starts_with("# Project\nOwn text.\n\n<!-- inline:start -->"));
        assert!(text.contains("C:/nowhere/inl.exe start"));
        assert!(agents_md(tmp.path(), exe).unwrap().is_empty());
        agents_md(tmp.path(), Path::new(r"C:\other\inl.exe"))
            .unwrap()
            .apply()
            .unwrap();
        let text = fs::read_to_string(tmp.path().join("AGENTS.md")).unwrap();
        assert_eq!(text.matches("inline:start").count(), 1);
        assert!(text.contains("C:/other/inl.exe"));
    }

    #[test]
    fn hook_exe_lookup_and_cargo_target_filter() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".claude");
        fs::create_dir_all(&dir).unwrap();
        let paths = ClaudePaths {
            dir: dir.clone(),
            json: tmp.path().join(".claude.json"),
        };
        assert_eq!(claude_code_hook_exe(&paths), None);

        let installed = Path::new(r"C:\Users\Sam\.cargo\bin\inl.exe");
        claude_code(&paths, installed, false)
            .unwrap()
            .apply()
            .unwrap();
        let found = claude_code_hook_exe(&paths).unwrap();
        assert_eq!(found, installed);
        // Checking status against the existing hook's executable reports already set up.
        assert!(claude_code(&paths, &found, false).unwrap().is_empty());

        assert!(is_cargo_target_path(Path::new(
            r"C:\Work\app\target\debug\inl.exe"
        )));
        assert!(is_cargo_target_path(Path::new(
            r"C:\Work\app\target\release\inl.exe"
        )));
        assert!(is_cargo_target_path(Path::new(
            r"C:\Work\app\target\x86_64-pc-windows-msvc\release\inl.exe"
        )));
        assert!(!is_cargo_target_path(installed));
    }

    #[test]
    fn codex_gets_the_server_and_the_start_block_once() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Zoë Long Name/.codex");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.toml"), "model = \"x\"\n").unwrap();
        let exe = tmp.path().join("Programs/Inline/inl.exe");
        let plan = codex(&dir, &exe).unwrap();
        assert_eq!(plan.steps.len(), 2, "{}", plan.describe());
        plan.apply().unwrap();
        let config = fs::read_to_string(dir.join("config.toml")).unwrap();
        assert!(
            config.starts_with("model = \"x\"\n\n[mcp_servers.inline]\n"),
            "{config}"
        );
        let parsed: toml::Value = toml::from_str(&config).unwrap();
        let server = &parsed["mcp_servers"]["inline"];
        assert_eq!(server["command"].as_str(), Some(&*exe.to_string_lossy()));
        assert!(
            fs::read_to_string(dir.join("AGENTS.md"))
                .unwrap()
                .contains("start")
        );
        assert!(codex(&dir, &exe).unwrap().is_empty());
        assert!(fs::read_dir(&dir).unwrap().flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("config.toml.inline-backup-")
        }));
    }

    #[test]
    fn codex_with_an_old_inl_gets_this_one_and_keeps_the_rest() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".codex");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("config.toml"),
            "model = \"x\"\n\n[mcp_servers.inline]\ncommand = \"C:\\\\old\\\\inl.exe\"\nargs = [\"mcp\"]\n\n[mcp_servers.other]\ncommand = \"y\"\n",
        )
        .unwrap();
        let exe = tmp.path().join("Programs/Inline/inl.exe");
        let plan = codex(&dir, &exe).unwrap();
        plan.apply().unwrap();
        let config = fs::read_to_string(dir.join("config.toml")).unwrap();
        let parsed: toml::Value = toml::from_str(&config).unwrap();
        assert_eq!(
            parsed["mcp_servers"]["inline"]["command"].as_str(),
            Some(&*exe.to_string_lossy())
        );
        assert_eq!(
            parsed["mcp_servers"]["other"]["command"].as_str(),
            Some("y")
        );
        assert_eq!(parsed["model"].as_str(), Some("x"));
        assert!(codex(&dir, &exe).unwrap().is_empty());
    }

    #[test]
    fn a_missing_command_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("settings.json");
        let plan = Plan {
            steps: vec![
                Step::File {
                    path: file.clone(),
                    old: None,
                    new: "{}".into(),
                    why: "x".into(),
                },
                Step::Run {
                    program: "no-such-program-inline-test".into(),
                    args: Vec::new(),
                    backup: None,
                    why: "y".into(),
                },
            ],
        };
        let e = plan.apply().unwrap_err();
        assert!(e.to_string().contains("nothing was changed"), "{e}");
        assert!(!file.exists());
    }

    #[test]
    fn a_path_with_a_space_is_quoted_for_agents() {
        let block = agents_block("C:/My Programs/inl.exe");
        assert!(
            block.contains("`\"C:/My Programs/inl.exe\" start`"),
            "{block}"
        );
        assert!(block.contains("PowerShell"));
        assert!(!agents_block("inl").contains("PowerShell"));
    }

    #[test]
    fn cursor_gets_the_server_and_keeps_the_others() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".cursor");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("mcp.json"),
            r#"{"mcpServers":{"other":{"command":"x"}}}"#,
        )
        .unwrap();
        let exe = tmp.path().join("inl.exe");
        cursor(&dir, &exe).unwrap().apply().unwrap();
        let v: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("mcp.json")).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["mcpServers"]["inline"]["args"][0], "mcp");
        assert!(cursor(&dir, &exe).unwrap().is_empty());
        fs::write(dir.join("mcp.json"), "{ broken").unwrap();
        let e = cursor(&dir, &exe).unwrap_err();
        assert!(e.to_string().contains("isn't JSON"), "{e}");
        assert!(Tool::Cursor.found(tmp.path()) && !Tool::Codex.found(tmp.path()));
    }

    #[test]
    fn a_mark_before_the_text_and_the_files_own_layout_are_kept_in_mind() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = Path::new("C:/apps/inl.exe");
        let file = tmp.path().join("mcp.json");
        fs::write(
            &file,
            "\u{feff}{\r\n\t\"mcpServers\": {\r\n\t\t\"other\": {}\r\n\t}\r\n}\r\n",
        )
        .unwrap();
        cursor(tmp.path(), exe).unwrap().apply().unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("{\r\n\t\"mcpServers\": {\r\n\t\t\"other\": {}"));
        assert!(cursor(tmp.path(), exe).unwrap().is_empty());

        fs::write(&file, "{\n  // mine\n  \"mcpServers\": {}\n}\n").unwrap();
        let e = cursor(tmp.path(), exe).unwrap_err().to_string();
        assert!(e.contains("has comments in it"), "{e}");
    }

    #[test]
    fn what_connecting_put_in_comes_out_again() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let exe = home.join("apps/inl.exe");
        let (codex_dir, cursor_dir) = (home.join(".codex"), home.join(".cursor"));
        for d in [
            &codex_dir,
            &cursor_dir,
            &home.join(".claude"),
            &home.join("apps"),
        ] {
            fs::create_dir_all(d).unwrap();
        }
        let before = [
            (codex_dir.join("config.toml"), "model = \"x\"\n"),
            (codex_dir.join("AGENTS.md"), "# Mine\n\nBe kind.\n"),
            (
                cursor_dir.join("mcp.json"),
                "{\n  \"mcpServers\": {\n    \"other\": {}\n  }\n}\n",
            ),
            (
                home.join(".claude/settings.json"),
                "{\n  \"model\": \"x\",\n  \"theme\": \"dark\"\n}\n",
            ),
        ];
        for (path, text) in &before {
            fs::write(path, text).unwrap();
        }
        let claude = ClaudePaths {
            dir: home.join(".claude"),
            json: home.join(".claude.json"),
        };
        codex(&codex_dir, &exe).unwrap().apply().unwrap();
        cursor(&cursor_dir, &exe).unwrap().apply().unwrap();
        claude_code(&claude, &exe, false).unwrap().apply().unwrap();
        assert_eq!(Tool::that_start_from(&home.join("apps"), home), Tool::ALL);
        assert!(Tool::that_start_from(&home.join("elsewhere"), home).is_empty());

        for t in Tool::ALL {
            assert!(t.connected(home), "{}", t.name());
            t.remove(home).unwrap().apply().unwrap();
            assert!(!t.connected(home) && t.remove(home).unwrap().is_empty());
        }
        for (path, text) in &before {
            assert_eq!(
                &fs::read_to_string(path).unwrap(),
                text,
                "{}",
                path.display()
            );
        }
        // A file that only had Inline's words goes away.
        fs::remove_file(codex_dir.join("AGENTS.md")).unwrap();
        codex(&codex_dir, &exe).unwrap().apply().unwrap();
        Tool::Codex.remove(home).unwrap().apply().unwrap();
        assert!(!codex_dir.join("AGENTS.md").exists());
    }
}
