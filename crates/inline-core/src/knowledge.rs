//! A project's own knowledge files: `knowledge/PURPOSE.md`, `STATUS.md`, `DECISIONS.md` and
//! `LOOK.md`, or the `HANDOFF.md` a project kept before. `start` says which to read, and
//! which have grown too long or fallen behind. Their text is never read out here.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::gitconfig::Repo;
use crate::util::absolute;

/// The files of a `knowledge` folder: how long each is meant to be, in characters, and what to
/// do with one that's a good bit longer. The first two are read at the start of a chat.
const FILES: [(&str, u64, &str); 4] = [
    (
        "PURPOSE.md",
        3_000,
        "keep what it is, who it's for and what done looks like",
    ),
    (
        "STATUS.md",
        6_000,
        "rewrite it to one page of what's true now; what's finished goes",
    ),
    (
        "DECISIONS.md",
        12_000,
        "drop what a later decision replaced, and keep one short entry for each",
    ),
    (
        "LOOK.md",
        6_000,
        "keep the chosen look, exact values and references; tried and dropped ones go",
    ),
];

/// What some projects kept before there was a `knowledge` folder.
const OLD: (&str, u64, &str) = (
    "HANDOFF.md",
    10_000,
    "keep what's true now and what comes next; what's finished goes",
);

/// After this many commits without a change, a status file is worth checking.
const BEHIND: usize = 6;

/// How far up from the folder it's looked for when there's no repo.
const UP: usize = 5;

/// A project's knowledge files, as `start` tells of them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Knowledge {
    /// The files to read first.
    pub read: Vec<PathBuf>,
    /// What else is there, by name.
    pub more: Vec<String>,
    /// What needs tidying, one line each.
    pub tidy: Vec<String>,
}

impl Knowledge {
    /// What's kept for the project `folder` is in, or `None` when it keeps nothing.
    pub fn find(folder: &Path) -> Option<Knowledge> {
        let repo = Repo::find(folder);
        let here = absolute(folder);
        let top = repo.as_ref().map(|r| r.top.clone());
        let dirs: Vec<&Path> = here
            .ancestors()
            .take(if top.is_some() { usize::MAX } else { UP })
            .take_while(|d| top.as_deref().is_none_or(|t| d.starts_with(t)))
            .collect();
        for dir in &dirs {
            let kept = dir.join("knowledge");
            if FILES[..2].iter().any(|(n, ..)| kept.join(n).is_file()) {
                let mut k = Knowledge::default();
                for (i, file) in FILES.iter().enumerate() {
                    if k.look(&kept, file, repo.as_ref().filter(|_| i == 1)) {
                        match i {
                            0 | 1 => k.read.push(kept.join(file.0)),
                            _ => k.more.push(file.0.trim_end_matches(".md").to_string()),
                        }
                    }
                }
                return Some(k);
            }
        }
        dirs.iter().find(|d| d.join(OLD.0).is_file()).map(|dir| {
            let mut k = Knowledge::default();
            k.look(dir, &OLD, repo.as_ref());
            k.read.push(dir.join(OLD.0));
            k
        })
    }

    /// Whether the file is there. Says so when it's too long, or behind on `repo`.
    fn look(&mut self, dir: &Path, file: &(&str, u64, &str), repo: Option<&Repo>) -> bool {
        let (name, most, how) = *file;
        let Ok(meta) = fs::metadata(dir.join(name)) else {
            return false;
        };
        // A little over is fine: a file asked for again a day after it was cut is a nuisance.
        if meta.len() > most + most / 6 {
            self.tidy.push(format!(
                "{name} is about {} characters. {}. Bring it down to about {} in one go, so it has room to grow.",
                meta.len(),
                capital(how),
                (most - most / 6) / 100 * 100
            ));
        }
        let changed = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        if let (Some(repo), Some(changed)) = (repo, changed) {
            let n = commits_since(repo, changed);
            if n >= BEHIND {
                self.tidy.push(format!(
                    "{name} hasn't changed in the last {n} commits. Check it against the work and bring it up to date."
                ));
            }
        }
        true
    }

    fn names(&self) -> String {
        self.read
            .iter()
            .map(|p| format!("`{}`", p.display()))
            .collect::<Vec<_>>()
            .join(" and ")
    }

    /// The lines after the project's own in `start`.
    pub fn text(&self) -> String {
        let mut out = format!(
            "# What this project knows\nRead {} before you start, and again whenever this chat was compacted or goes on from a summary.",
            self.names()
        );
        if !self.more.is_empty() {
            out.push_str(&format!(
                " {} beside them only when the work needs it.",
                self.more.join(" and ")
            ));
        }
        out.push('\n');
        if !self.tidy.is_empty() {
            out.push_str("Tidy at your next natural stop, without asking:\n");
            for t in &self.tidy {
                out.push_str(&format!("- {t}\n"));
            }
        }
        out
    }

    /// What an agent hears right after its chat was compacted.
    pub(crate) fn after_compaction(found: Option<&Knowledge>) -> String {
        let read = match found {
            Some(k) => format!("read {} again", k.names()),
            None => "look at the project's own notes and its latest changes again".into(),
        };
        format!(
            "This chat was just compacted: what you have of it now is a summary, and details are missing. Before your next step, {read}, and load the profile for the work again. Where they and the summary differ, what the user said last comes first, then the files. Then go on where you were, without asking the user to repeat anything.\n\n"
        )
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// How many commits were made here after `since`, from Git's own log of this working tree.
fn commits_since(repo: &Repo, since: u64) -> usize {
    let log = fs::read_to_string(repo.git_dir.join("logs").join("HEAD")).unwrap_or_default();
    log.lines()
        .rev()
        .filter_map(|l| l.split_once('\t'))
        .map_while(|(who, what)| {
            // `<old> <new> <name> <email> <seconds> <zone>`
            let at: u64 = who.rsplit(' ').nth(1)?.parse().ok()?;
            (at > since).then_some(what)
        })
        .filter(|what| what.starts_with("commit") && !what.starts_with("commit (amend)"))
        .count()
}
