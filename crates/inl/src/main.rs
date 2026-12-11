//! `inl`: Inline for agents and for you. Human-readable output by default, `--json` for agents.
//! Exit codes: 0 ok, 2 not found, 5 refused because of a secret, 1 anything else.

mod mcp;

use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use inline_core::setup::{self, ClaudePaths};
use inline_core::{AddRule, Error, ImageInput, Level, Vault};
use serde::Serialize;

#[derive(Parser)]
#[command(
    name = "inl",
    version,
    about = "Inline: one set of guidance that every AI tool you use follows."
)]
struct Cli {
    /// The vault folder. Default: INLINE_VAULT, else %USERPROFILE%\Inline.
    #[arg(long, global = true)]
    vault: Option<PathBuf>,
    /// Print JSON for agents.
    #[arg(long, global = true)]
    json: bool,
    /// Who is calling, for the log and the "added by" line. Default: INLINE_AGENT, else cli.
    #[arg(long, global = true)]
    agent: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Main, plus the profiles linked to this folder. Run it first, every task.
    Start {
        /// Format for a Claude Code SessionStart hook (reads the hook's JSON on stdin).
        #[arg(long)]
        hook: bool,
        /// The project folder, if not the current one.
        #[arg(long)]
        folder: Option<PathBuf>,
    },
    /// A profile, rendered as agents receive it.
    Load { profile: String },
    /// Search rules, references and memory.
    Search {
        query: String,
        #[arg(long)]
        profile: Option<String>,
    },
    /// A reference, rule or memory by id (a 6+ character prefix works).
    Get { id: String },
    /// Rules.
    Rule {
        #[command(subcommand)]
        cmd: RuleCmd,
    },
    /// Save a memory or a reference.
    Save {
        kind: SaveKind,
        #[arg(long)]
        profile: String,
        #[arg(long)]
        title: String,
        /// The body text, or - to read it from stdin.
        #[arg(long)]
        body: Option<String>,
        /// Reference: the one line agents see. Default: the body's first line.
        #[arg(long)]
        summary: Option<String>,
        /// Reference: an image file.
        #[arg(long)]
        file: Option<PathBuf>,
        /// Reference: the URL it came from. Marks it as external content.
        #[arg(long)]
        source: Option<String>,
    },
    /// Profiles.
    Profile {
        #[command(subcommand)]
        cmd: ProfileCmd,
    },
    /// Link a project folder to profiles that `start` loads there automatically.
    Link {
        folder: PathBuf,
        /// Comma-separated profile names.
        #[arg(long, value_delimiter = ',', required = true)]
        profiles: Vec<String>,
    },
    /// Remove a folder's link.
    Unlink { folder: PathBuf },
    /// Restore the previous version of an item, or undo the last change.
    Undo { id: Option<String> },
    /// Recent loads and writes.
    Log {
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: usize,
    },
    /// The MCP server over stdio: what AI clients launch.
    Mcp,
    /// Connect an AI tool. Shows the exact change; --yes applies it with backups.
    Setup {
        #[command(subcommand)]
        cmd: SetupCmd,
    },
}

#[derive(Subcommand)]
enum RuleCmd {
    /// Add a rule. With --user-said it is live at once; without, it waits for review.
    Add {
        text: String,
        #[arg(long)]
        profile: String,
        #[arg(long)]
        level: LevelArg,
        #[arg(long)]
        why: Option<String>,
        #[arg(long = "user-said")]
        user_said: Option<String>,
        /// An image file of the specific part.
        #[arg(long)]
        screenshot: Option<PathBuf>,
    },
    /// Approve a proposed rule, so agents see it.
    Keep { id: String },
    /// Drop a proposed rule and its screenshot. `inl undo` can bring it back.
    Discard { id: String },
}

#[derive(Subcommand)]
enum ProfileCmd {
    /// Create a profile. `ui/roblox` makes a child of ui.
    New {
        name: String,
        /// When agents should load it. Becomes its line in the parent's Profiles list.
        #[arg(long)]
        when: String,
        #[arg(long)]
        title: Option<String>,
        /// Show it only to agents working inside this folder. Repeat for more.
        #[arg(long)]
        lock: Vec<PathBuf>,
    },
    /// List profiles with their size.
    Ls,
}

#[derive(Subcommand)]
enum SetupCmd {
    /// Register `inl mcp` and a SessionStart hook in Claude Code, and remove the stopgap copy of Main.
    ClaudeCode {
        #[arg(long)]
        yes: bool,
        /// Only the hook and CLAUDE.md, not the MCP server.
        #[arg(long)]
        no_mcp: bool,
        /// Claude Code's folder, if not ~/.claude (for testing).
        #[arg(long, hide = true)]
        claude_dir: Option<PathBuf>,
    },
    /// Print the MCP config block for any other MCP tool.
    McpSnippet,
    /// Write the short "run inl start first" block into <folder>/AGENTS.md.
    AgentsMd {
        folder: Option<PathBuf>,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum SaveKind {
    Memory,
    Reference,
}

#[derive(Clone, Copy, ValueEnum)]
enum LevelArg {
    Never,
    Always,
    Avoid,
    Prefer,
}

impl From<LevelArg> for Level {
    fn from(l: LevelArg) -> Level {
        match l {
            LevelArg::Never => Level::Never,
            LevelArg::Always => Level::Always,
            LevelArg::Avoid => Level::Avoid,
            LevelArg::Prefer => Level::Prefer,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let json = cli.json;
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({"error": e.to_string(), "code": e.exit_code()})
                );
            }
            eprintln!("inl: {e}");
            ExitCode::from(e.exit_code() as u8)
        }
    }
}

fn print_json<T: Serialize>(v: &T) -> Result<(), Error> {
    let s = serde_json::to_string_pretty(v).map_err(|e| Error::Invalid(e.to_string()))?;
    println!("{s}");
    Ok(())
}

fn warn(problems: &[String]) {
    for p in problems {
        eprintln!("inl: skipped {p}");
    }
}

/// The cwd a Claude Code hook sends on stdin, if any. Waits briefly so a
/// stdin that never closes can't hang the session start.
fn hook_cwd() -> Option<PathBuf> {
    if std::io::stdin().is_terminal() {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::stdin().read_to_string(&mut s);
        let _ = tx.send(s);
    });
    let input = rx.recv_timeout(Duration::from_millis(300)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&input).ok()?;
    v.get("cwd")?.as_str().map(PathBuf::from)
}

fn exe() -> Result<PathBuf, Error> {
    std::env::current_exe().map_err(|e| Error::Io(format!("can't find inl's own path: {e}")))
}

fn show_plan(plan: &setup::Plan, yes: bool) -> Result<(), Error> {
    print!("{}", plan.describe());
    if plan.is_empty() {
        return Ok(());
    }
    if yes {
        for line in plan.apply()? {
            println!("{line}");
        }
    } else {
        println!("\nNothing written yet. Run again with --yes to apply. Backups are kept.");
    }
    Ok(())
}

fn run(cli: Cli) -> Result<(), Error> {
    let root = cli.vault.clone().unwrap_or_else(Vault::default_root);
    let agent = cli
        .agent
        .clone()
        .or_else(|| std::env::var("INLINE_AGENT").ok())
        .unwrap_or_else(|| "cli".into());
    let json = cli.json;
    let open = || Vault::open(&root).map(|v| v.with_agent(agent.clone()));

    match cli.cmd {
        Cmd::Start { hook, folder } => {
            let mut v = open()?;
            if let Some(f) = folder.or_else(|| if hook { hook_cwd() } else { None }) {
                v = v.with_cwd(f);
            }
            let r = v.start()?;
            warn(&r.problems);
            if json {
                print_json(&r)?;
            } else if hook {
                print!("{}", inline_core::hook_text(&r));
            } else {
                print!("{}", r.text);
            }
        }
        Cmd::Load { profile } => {
            let text = open()?.load_profile(&profile)?;
            if json {
                print_json(&serde_json::json!({"profile": profile, "text": text}))?;
            } else {
                print!("{text}");
            }
        }
        Cmd::Search { query, profile } => {
            let hits = open()?.search(&query, profile.as_deref())?;
            if json {
                print_json(&hits)?;
            } else if hits.is_empty() {
                println!("No matches.");
            } else {
                for h in hits {
                    match h.id {
                        Some(id) => {
                            println!("{}\n    {} / {} / {id}", h.text, h.profile, h.section)
                        }
                        None => println!("{}\n    {} / {}", h.text, h.profile, h.section),
                    }
                }
            }
        }
        Cmd::Get { id } => {
            let r = open()?.get(&id)?;
            if json {
                print_json(&r)?;
            } else {
                println!("{}", r.text);
                if let Some(p) = r.image_path {
                    println!("Image: {p}");
                }
            }
        }
        Cmd::Rule {
            cmd:
                RuleCmd::Add {
                    text,
                    profile,
                    level,
                    why,
                    user_said,
                    screenshot,
                },
        } => {
            let saved = open()?.add_rule(AddRule {
                profile,
                level: level.into(),
                text,
                why,
                user_said,
                screenshot: screenshot.map(ImageInput::Path),
            })?;
            if json {
                print_json(&saved)?;
            } else {
                println!(
                    "{} Id {}. Undo with: inl undo {}",
                    saved.message, saved.id, saved.id
                );
            }
        }
        Cmd::Rule {
            cmd: RuleCmd::Keep { id },
        } => {
            let r = open()?.keep(&id)?;
            if json {
                print_json(&r)?;
            } else {
                println!("{} {}", r.message, r.id);
            }
        }
        Cmd::Rule {
            cmd: RuleCmd::Discard { id },
        } => {
            let r = open()?.discard(&id)?;
            if json {
                print_json(&r)?;
            } else {
                println!("{} {}. Undo with: inl undo {}", r.message, r.id, r.id);
            }
        }
        Cmd::Save {
            kind,
            profile,
            title,
            body,
            summary,
            file,
            source,
        } => {
            let body = match body.as_deref() {
                Some("-") => {
                    let mut s = String::new();
                    std::io::stdin()
                        .read_to_string(&mut s)
                        .map_err(|e| Error::Io(format!("stdin: {e}")))?;
                    Some(s)
                }
                _ => body,
            };
            let v = open()?;
            let saved = match kind {
                SaveKind::Memory => v.save_memory(&profile, &title, body.as_deref())?,
                SaveKind::Reference => v.save_reference(
                    &profile,
                    &title,
                    summary.as_deref(),
                    body.as_deref(),
                    file.map(ImageInput::Path),
                    source.as_deref(),
                )?,
            };
            if json {
                print_json(&saved)?;
            } else {
                println!("{} Id {}.", saved.message, saved.id);
            }
        }
        Cmd::Profile {
            cmd:
                ProfileCmd::New {
                    name,
                    when,
                    title,
                    lock,
                },
        } => {
            let saved = open()?.new_profile(&name, &when, title.as_deref(), &lock)?;
            if json {
                print_json(&saved)?;
            } else {
                println!("{} {}", saved.message, saved.path);
            }
        }
        Cmd::Profile {
            cmd: ProfileCmd::Ls,
        } => {
            let list = open()?.profile_list()?;
            if json {
                print_json(&list)?;
            } else {
                for p in list {
                    let size = match p.budget {
                        Some(b) => format!("{} of {b} tokens", p.tokens),
                        None => format!("{} tokens", p.tokens),
                    };
                    let mut extra = String::new();
                    if p.proposed > 0 {
                        extra.push_str(&format!(", {} proposed", p.proposed));
                    }
                    if !p.lock.is_empty() {
                        extra.push_str(&format!(", locked to {}", p.lock.join("; ")));
                    }
                    println!("{}  {}{extra}\n    {}", p.name, size, p.when);
                }
            }
        }
        Cmd::Link { folder, profiles } => {
            let r = open()?.link(&folder, &profiles)?;
            if json {
                print_json(&r)?;
            } else {
                println!("Linked {} to {}.", r.folder, r.profiles.join(", "));
            }
        }
        Cmd::Unlink { folder } => {
            let r = open()?.unlink(&folder)?;
            if json {
                print_json(&r)?;
            } else {
                println!("Unlinked {}.", r.folder);
            }
        }
        Cmd::Undo { id } => {
            let r = open()?.undo(id.as_deref())?;
            if json {
                print_json(&r)?;
            } else {
                println!(
                    "Undid {} ({}). Redo with: inl undo {}",
                    r.undone_action,
                    r.files.join(", "),
                    r.op
                );
            }
        }
        Cmd::Log { limit } => {
            let entries = open()?.log_entries()?;
            let skip = entries.len().saturating_sub(limit);
            let recent = &entries[skip..];
            if json {
                print_json(&recent)?;
            } else {
                for e in recent {
                    let what = [
                        e.profiles.join(","),
                        e.items.join(","),
                        e.query.clone().unwrap_or_default(),
                    ]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("  ");
                    println!("{}  {:<12} {:<14} {what}", e.time, e.agent, e.action);
                }
            }
        }
        Cmd::Mcp => {
            // Build the vault on first use before serving, so a seed error is visible.
            Vault::open(&root)?;
            mcp::serve(root).map_err(|e| Error::Io(format!("MCP server: {e}")))?;
        }
        Cmd::Setup { cmd } => match cmd {
            SetupCmd::ClaudeCode {
                yes,
                no_mcp,
                claude_dir,
            } => {
                let paths = match claude_dir {
                    Some(dir) => ClaudePaths {
                        json: dir.with_extension("json"),
                        dir,
                    },
                    None => ClaudePaths::default_paths(),
                };
                // The vault must exist before the hook starts calling it.
                open()?;
                let plan = setup::claude_code(&paths, &exe()?, !no_mcp)?;
                show_plan(&plan, yes)?;
            }
            SetupCmd::McpSnippet => {
                println!("{}", setup::mcp_snippet(&exe()?));
                println!(
                    "\nPaste this into the tool's MCP settings. The server tells the agent to call start first."
                );
            }
            SetupCmd::AgentsMd { folder, yes } => {
                let folder = folder.unwrap_or_else(|| PathBuf::from("."));
                let plan = setup::agents_md(Path::new(&folder), &exe()?)?;
                show_plan(&plan, yes)?;
            }
        },
    }
    Ok(())
}
