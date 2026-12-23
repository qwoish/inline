//! A project's orchestrator: the agent you talk the whole project through with, under a name
//! you or it picked. The name is kept with the project, so the next chat goes on as the same
//! one. Its own rules live in a page in the project's folder, which Inline shows and never
//! writes.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::store::{Change, sha256_hex};
use crate::util::{absolute, one_line};
use crate::{AgentSession, Error, Project, Result, Vault};

/// Where its page is looked for in the project's folders, when the project doesn't say.
const PAGES: [&str; 3] = ["knowledge/LEAD.md", "docs/LEAD.md", "LEAD.md"];
/// The project's own files it most likely looks after, besides those beside its page.
const KEPT: [&str; 6] = [
    "HANDOFF.md",
    "DECISIONS.md",
    "knowledge/PURPOSE.md",
    "knowledge/STATUS.md",
    "knowledge/DECISIONS.md",
    "knowledge/LOOK.md",
];
/// The most files shown, the ones changed last first.
const FILES: usize = 8;
const NAME_CHARS: usize = 24;

/// A file an orchestrator keeps true.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptFile {
    pub path: PathBuf,
    /// As it's read: `STATUS`, `docs/VISION`.
    pub name: String,
    /// When it changed last, in milliseconds since 1970.
    pub changed_ms: u64,
}

/// What there is to know about a project's orchestrator.
#[derive(Debug, Clone, Default)]
pub struct LeadDesk {
    pub name: String,
    /// Its own page, when there is one.
    pub page: Option<PathBuf>,
    /// The rules it wrote down there, one line each: its lists, without their marks.
    pub rules: Vec<String>,
    pub files: Vec<KeptFile>,
    /// What it said it's on, or did last.
    pub session: Option<AgentSession>,
}

impl Project {
    /// The name of the agent that leads it.
    pub fn lead(&self) -> Option<String> {
        self.doc
            .get_str("lead")
            .map(|n| one_line(&n))
            .filter(|n| !n.is_empty())
    }

    /// Its page, there or not: the one the project names, else the first there is.
    pub fn lead_page(&self) -> Option<PathBuf> {
        if let Some(p) = self.doc.get_str("lead_page") {
            let p = PathBuf::from(one_line(&p));
            return p.is_file().then_some(p);
        }
        let folders = self.folders();
        let all = folders
            .iter()
            .flat_map(|f| PAGES.iter().map(move |p| inside(f, p)));
        all.into_iter().find(|p| p.is_file())
    }

    /// What `start` says about it, so whoever the user talks to knows whether it's them.
    pub(crate) fn lead_text(&self) -> String {
        let Some(name) = self.lead() else {
            return String::new();
        };
        let page = match self.lead_page() {
            Some(p) => format!("read `{}` and go by it", p.display()),
            None => {
                "write your page, `knowledge/LEAD.md`: how you work here, the rules you keep, the files you look after".into()
            }
        };
        format!(
            "Orchestrator: {name}. You are {name} when the user calls you that, or talks the whole project through with you: take the name with `inl agent start {name}`, {page}, keep the project's files true, and say what you think. {name} builds too when asked. Given one part to do? Then you aren't {name}: do it and report back.\n"
        )
    }
}

/// `knowledge/LEAD.md` in a folder, with Windows' own separators.
fn inside(folder: &str, rel: &str) -> PathBuf {
    rel.split('/').fold(PathBuf::from(folder), |p, s| p.join(s))
}

fn changed_ms(path: &Path) -> Option<u64> {
    let at = fs::metadata(path).ok()?.modified().ok()?;
    Some(at.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

/// The lines of its lists, as plain sentences: those under a heading about rules, when it has
/// one, else all of them.
fn rules_in(text: &str) -> Vec<String> {
    let is_rules = |l: &str| l.starts_with('#') && l.to_lowercase().contains("rules");
    let some = text.lines().any(is_rules);
    let mut out = Vec::new();
    let plain = |s: &str| one_line(&s.replace("**", "").replace('`', ""));
    let (mut code, mut here, mut going) = (false, !some, false);
    for line in text.lines() {
        if some && !code && line.starts_with('#') {
            here = is_rules(line);
        }
        if !here && !line.trim_start().starts_with("```") {
            continue;
        }
        if line.trim_start().starts_with("```") {
            code = !code;
            continue;
        }
        let t = line.trim_start();
        if code || t.is_empty() {
            going = false;
            continue;
        }
        // A rule goes on over the next lines; a list inside it is left out.
        if line.len() - t.len() > 1 {
            going &= !["- ", "* "].iter().any(|m| t.starts_with(m));
            if let (true, Some(last)) = (going, out.last_mut()) {
                *last = one_line(&format!("{last} {}", plain(t)));
            }
            continue;
        }
        let number = t.trim_start_matches(|c: char| c.is_ascii_digit());
        let said = t
            .strip_prefix("- ")
            .or_else(|| t.strip_prefix("* "))
            .or_else(|| (number.len() < t.len()).then(|| number.strip_prefix(". "))?);
        if let Some(s) = said {
            let s = plain(s);
            going = !s.is_empty();
            if going {
                out.push(s);
            }
        } else {
            going = false;
        }
    }
    out
}

impl Vault {
    /// Names the agent that leads a project, or nobody with an empty name. `page` is where its
    /// rules are, when that's somewhere of its own. Returns what `undo` takes.
    pub fn set_lead(&self, project: &str, name: &str, page: Option<&Path>) -> Result<String> {
        let name = one_line(name.trim().trim_matches('"'));
        let bad = |c: char| !(c.is_alphanumeric() || c == ' ' || c == '-' || c == '\'');
        if name.chars().count() > NAME_CHARS || name.contains(bad) {
            return Err(Error::Invalid(format!(
                "A name is letters and numbers, at most {NAME_CHARS}."
            )));
        }
        if name.eq_ignore_ascii_case(crate::YOU) || name.eq_ignore_ascii_case("anyone") {
            return Err(Error::Invalid(format!(
                "{name} stands for someone else in messages. Take another name."
            )));
        }
        let page = match page {
            Some(p) => {
                let p = absolute(&self.cwd().join(p));
                if !p.is_file() {
                    return Err(Error::NotFound(format!("No file at {}.", p.display())));
                }
                Some(p.to_string_lossy().into_owned())
            }
            None => None,
        };
        let lock = self.write_lock()?;
        let p = self.project(project)?;
        let raw = self.current_doc_bytes(&p.rel, &p.doc)?;
        let mut doc = p.doc.clone();
        if name.is_empty() {
            doc.remove("lead");
            doc.remove("lead_page");
        } else {
            doc.set("lead", name.clone());
            if let Some(page) = page {
                doc.set("lead_page", page);
            }
        }
        self.commit_locked(
            &lock,
            "edit_project",
            vec![],
            vec![p.name.clone()],
            vec![
                Change::write(&p.rel, doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(raw.as_bytes()))),
            ],
            None,
        )
    }

    /// The name a project's orchestrator goes by, when `word` is it: here first, else in any
    /// project.
    pub(crate) fn lead_called(&self, word: &str) -> Option<String> {
        let word = word.trim();
        let is = |p: &Project| p.lead().filter(|n| n.eq_ignore_ascii_case(word));
        let here = self.match_project(self.cwd()).and_then(|m| is(&m.project));
        here.or_else(|| self.projects().0.iter().find_map(is))
    }

    /// Everything about a project's orchestrator, read from its files. `None` when it has none.
    pub fn lead_desk(&self, project: &Project) -> Option<LeadDesk> {
        let name = project.lead()?;
        let page = project.lead_page();
        let text = page.as_ref().and_then(|p| fs::read_to_string(p).ok());
        let mut files: Vec<KeptFile> = Vec::new();
        let mut add = |path: PathBuf, name: String| {
            let seen = files.iter().any(|f: &KeptFile| f.path == path);
            if let (false, Some(changed_ms)) = (seen, changed_ms(&path)) {
                files.push(KeptFile {
                    path,
                    name,
                    changed_ms,
                });
            }
        };
        for folder in project.folders() {
            for f in KEPT {
                let name = f.trim_end_matches(".md").trim_start_matches("knowledge/");
                add(inside(&folder, f), name.to_string());
            }
        }
        // What stands beside a page kept with others like it, as in a folder of notes.
        if let Some(dir) = page.as_ref().and_then(|p| p.parent()) {
            let top = |d: &Path| project.folders().iter().any(|f| Path::new(f) == d);
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = e.path();
                let md = path
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("md"));
                if !top(dir) && md && Some(&path) != page.as_ref() {
                    let stem = path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    add(path, stem);
                }
            }
        }
        files.sort_by_key(|f| std::cmp::Reverse(f.changed_ms));
        files.truncate(FILES);
        Some(LeadDesk {
            rules: text.as_deref().map(rules_in).unwrap_or_default(),
            session: self.agent_session(&name).ok(),
            name,
            page,
            files,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProjectEdit;

    #[test]
    fn a_project_keeps_its_orchestrator_from_chat_to_chat() {
        let dir = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let app = Vault::open(dir.path()).unwrap().with_agent("app");
        let draft = app.inspect_project_folder(work.path()).unwrap();
        let edit = ProjectEdit {
            title: "Lantern".into(),
            folders: vec![work.path().to_path_buf()],
            ..draft.defaults.clone()
        };
        let made = app.create_project(&draft, edit).unwrap();
        assert!(app.lead_desk(&app.project(&made.id).unwrap()).is_none());

        let op = app.set_lead(&made.id, "Jev", None).unwrap();
        fs::create_dir_all(work.path().join("knowledge")).unwrap();
        fs::write(
            work.path().join("knowledge/LEAD.md"),
            "# Jev\n\nI lead.\n\n- **Say** what you think.\n  - inside\n1. Keep `STATUS` true.\n",
        )
        .unwrap();
        fs::write(work.path().join("knowledge/STATUS.md"), "now").unwrap();
        assert_eq!(rules_in("- a\n## My rules\n- b\n## Files\n- c"), ["b"]);
        let wrapped = "- One that\n  goes on.\n  - inside\n    of it\n- Two\n\n  apart";
        assert_eq!(rules_in(wrapped), ["One that goes on.", "Two"]);
        let p = app.project(&made.id).unwrap();
        let desk = app.lead_desk(&p).unwrap();
        assert_eq!(desk.name, "Jev");
        assert_eq!(desk.rules, ["Say what you think.", "Keep STATUS true."]);
        assert_eq!(desk.files[0].name, "STATUS");
        assert!(desk.session.is_none());
        assert!(app.project_text(&p).contains("Orchestrator: Jev."));

        // It takes its own name, without a number, and the next chat is the same one.
        let agent = app.clone().with_agent("claude-code").with_cwd(work.path());
        let a = agent.start_agent("jev", "leading").unwrap();
        assert_eq!(a.name, "Jev");
        let named = agent.clone().with_agent("Jev");
        named.finish_agent("Planned it.", None).unwrap();
        let again = agent.start_agent("Jev", "the next part").unwrap();
        assert!(!again.finished());
        assert_eq!(app.agent_sessions().len(), 1);
        assert_eq!(
            app.lead_desk(&p).unwrap().session.unwrap().doing,
            "the next part"
        );
        // Another word still gets a number.
        assert_eq!(agent.start_agent("fix", "").unwrap().name, "FIX-1");

        assert!(app.set_lead(&made.id, "you", None).is_err());
        assert!(app.set_lead(&made.id, "../x", None).is_err());
        app.undo(Some(&op)).unwrap();
        assert!(app.project(&made.id).unwrap().lead().is_none());
    }
}
