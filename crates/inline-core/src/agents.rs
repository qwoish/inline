//! Agents by name (Knock): an agent starting work picks one word for what
//! it's doing, and Inline gives it a name no other agent has had, such as `FIX-3`. It uses
//! that name in Inline (`--agent FIX-3`) and in Knock's bar (`--chat FIX-3`), says in one
//! line what it's working on, and leaves a summary when it's done.
//!
//! One file per agent, `activity/agents/<name>.md`, with what it's doing in the
//! frontmatter and its summary in the body. Activity, like messages: ordinary loading never
//! reads it.

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::frontmatter::Doc;
use crate::messages::who;
use crate::store::Change;
use crate::util::{now_rfc3339, one_line, slug};
use crate::{Error, Result, Vault};

pub const AGENTS_DIR: &str = "activity/agents";
/// The longest word a name is made from.
const WORD_CHARS: usize = 16;
/// The longest line about what an agent is doing.
const DOING_CHARS: usize = 200;
/// The longest summary an agent leaves.
const SUMMARY_CHARS: usize = 8_000;

#[derive(Debug, Clone, Serialize)]
pub struct AgentSession {
    /// `FIX-3`.
    pub name: String,
    /// The tool it runs in, such as `claude-code`, as it was called when it started.
    pub tool: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// What it's working on, in its own words.
    pub doing: String,
    /// Milliseconds since 1970.
    pub started_ms: u64,
    pub updated_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_ms: Option<u64>,
    /// What it did, when it's finished.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// A report file it pointed to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
}

impl AgentSession {
    pub fn finished(&self) -> bool {
        self.finished_ms.is_some()
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The word a name starts with: letters and digits of its first word, in capitals.
fn name_word(word: &str) -> Result<String> {
    let w: String = word
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(WORD_CHARS)
        .collect::<String>()
        .to_ascii_uppercase();
    if w.is_empty() || w.chars().all(|c| c.is_ascii_digit()) {
        return Err(Error::Invalid(
            "Give one word for what you're doing, such as fix or textures.".into(),
        ));
    }
    Ok(w)
}

/// `FIX-3` as (`FIX`, 3).
fn split_name(name: &str) -> Option<(&str, u32)> {
    let (w, n) = name.rsplit_once('-')?;
    Some((w, n.parse().ok()?))
}

fn rel_of(name: &str) -> String {
    format!("{AGENTS_DIR}/{}.md", slug(name))
}

fn read(doc: &Doc) -> Option<AgentSession> {
    let s = |k: &str| doc.get_str(k).filter(|v| !v.trim().is_empty());
    Some(AgentSession {
        name: s("name")?,
        tool: s("tool").unwrap_or_default(),
        project: s("project"),
        doing: s("doing").unwrap_or_default(),
        started_ms: doc.get_u64("started_ms").unwrap_or(0),
        updated_ms: doc.get_u64("updated_ms").unwrap_or(0),
        finished_ms: doc.get_u64("finished_ms"),
        summary: doc.body.trim().to_string(),
        report: s("report"),
    })
}

fn write_doc(a: &AgentSession) -> Doc {
    let mut doc = Doc::default();
    doc.set("name", a.name.clone());
    doc.set("tool", a.tool.clone());
    doc.set_opt("project", a.project.as_deref());
    doc.set("doing", a.doing.clone());
    doc.set("started_ms", a.started_ms);
    doc.set("updated_ms", a.updated_ms);
    if let Some(f) = a.finished_ms {
        doc.set("finished_ms", f);
    }
    doc.set_opt("report", a.report.as_deref());
    doc.set("at", now_rfc3339());
    doc.body = if a.summary.is_empty() {
        String::new()
    } else {
        format!("{}\n", a.summary)
    };
    doc
}

fn doing_line(text: &str) -> Result<String> {
    let t = one_line(text.trim());
    if t.chars().count() > DOING_CHARS {
        return Err(Error::Invalid(format!(
            "Say what you're doing in one line, at most {DOING_CHARS} characters."
        )));
    }
    Ok(t)
}

impl Vault {
    /// Every agent that took a name, newest first.
    pub fn agent_sessions(&self) -> Vec<AgentSession> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir(self.path(AGENTS_DIR)) else {
            return out;
        };
        for entry in entries.flatten() {
            if entry.path().extension().is_none_or(|e| e != "md") {
                continue;
            }
            let Ok(text) = fs::read_to_string(entry.path()) else {
                continue;
            };
            if let Some(a) = Doc::parse(&text).ok().as_ref().and_then(read) {
                out.push(a);
            }
        }
        out.sort_by(|a, b| b.started_ms.cmp(&a.started_ms));
        out
    }

    /// One agent, by its name in any case.
    pub fn agent_session(&self, name: &str) -> Result<AgentSession> {
        let want = name.trim();
        self.agent_sessions()
            .into_iter()
            .find(|a| a.name.eq_ignore_ascii_case(want))
            .ok_or_else(|| Error::NotFound(format!("No agent is called {want}.")))
    }

    /// Starts work under a new name made from `word`, such as `FIX-3`: the word in capitals
    /// and the next number no agent has had with it. An agent that already has a name (it's
    /// calling as one) keeps it, and only what it's doing changes.
    pub fn start_agent(&self, word: &str, doing: &str) -> Result<AgentSession> {
        let me = self.me();
        if me == crate::messages::YOU {
            return Err(Error::Invalid(
                "Names are for agents. Run it as one, with --agent and the tool's name.".into(),
            ));
        }
        if self.agent_session(&me).is_ok() {
            return self.agent_doing(doing);
        }
        let word = name_word(word)?;
        let doing = doing_line(doing)?;
        let project = self.match_project(self.cwd()).map(|m| m.project.name);
        let lock = self.write_lock()?;
        // Under the lock, so two agents starting at once get different numbers.
        let next = self
            .agent_sessions()
            .iter()
            .filter_map(|a| split_name(&a.name))
            .filter(|(w, _)| w.eq_ignore_ascii_case(&word))
            .map(|(_, n)| n)
            .max()
            .unwrap_or(0)
            + 1;
        let now = now_ms();
        let a = AgentSession {
            name: format!("{word}-{next}"),
            tool: who(self.agent()),
            project,
            doing,
            started_ms: now,
            updated_ms: now,
            finished_ms: None,
            summary: String::new(),
            report: None,
        };
        self.commit_locked(
            &lock,
            "start_agent",
            Vec::new(),
            vec![a.name.clone()],
            vec![Change::write(rel_of(&a.name), write_doc(&a).to_text()?).if_unchanged(None)],
            None,
        )?;
        Ok(a)
    }

    /// The caller, by the name it was given.
    fn my_session(&self) -> Result<AgentSession> {
        let me = self.me();
        self.agent_session(&me).map_err(|_| {
            Error::NotFound(format!(
                "{me} has no name yet. Start with `inl agent start <word> \"what you're doing\"`, then call as --agent with the name it gives."
            ))
        })
    }

    fn rewrite_agent(&self, a: &AgentSession, action: &str) -> Result<()> {
        let lock = self.write_lock()?;
        self.commit_locked(
            &lock,
            action,
            Vec::new(),
            vec![a.name.clone()],
            vec![Change::write(rel_of(&a.name), write_doc(a).to_text()?)],
            None,
        )?;
        Ok(())
    }

    /// Says what the caller is working on now. A finished agent that says so is working again.
    pub fn agent_doing(&self, doing: &str) -> Result<AgentSession> {
        let mut a = self.my_session()?;
        let doing = doing_line(doing)?;
        if !doing.is_empty() {
            a.doing = doing;
        }
        a.updated_ms = now_ms();
        a.finished_ms = None;
        self.rewrite_agent(&a, "agent_doing")?;
        Ok(a)
    }

    /// The caller is done: what it did, and a report file if it wrote one.
    pub fn finish_agent(&self, summary: &str, report: Option<&str>) -> Result<AgentSession> {
        let mut a = self.my_session()?;
        let summary = summary.trim();
        if summary.is_empty() {
            return Err(Error::Invalid("Say in a few words what you did.".into()));
        }
        if summary.chars().count() > SUMMARY_CHARS {
            return Err(Error::Invalid(format!(
                "A summary holds at most {SUMMARY_CHARS} characters. Put more in a report file and give its path."
            )));
        }
        let report = match report.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => {
                let p = crate::util::absolute(&self.cwd().join(r));
                if !p.is_file() {
                    return Err(Error::NotFound(format!("No file at {}.", p.display())));
                }
                Some(p.to_string_lossy().into_owned())
            }
            None => None,
        };
        let now = now_ms();
        a.summary = summary.to_string();
        a.report = report;
        a.updated_ms = now;
        a.finished_ms = Some(now);
        self.rewrite_agent(&a, "finish_agent")?;
        Ok(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_word_in_capitals() {
        assert_eq!(name_word("fix the tests").unwrap(), "FIX");
        assert_eq!(name_word("UI-pass").unwrap(), "UIPASS");
        assert!(name_word("  ").is_err());
        assert!(name_word("42").is_err());
        assert_eq!(split_name("FIX-12"), Some(("FIX", 12)));
        assert_eq!(split_name("codex"), None);
    }
}
