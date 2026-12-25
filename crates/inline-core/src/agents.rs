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
    /// The animal it's drawn as.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub figure: Option<String>,
}

impl AgentSession {
    pub fn finished(&self) -> bool {
        self.finished_ms.is_some()
    }
}

pub(crate) fn now_ms() -> u64 {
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
        figure: s("figure").filter(|f| crate::FIGURES.contains(&f.as_str())),
    })
}

fn write_doc(a: &AgentSession) -> Doc {
    let mut doc = Doc::default();
    fill_doc(&mut doc, a);
    doc
}

/// Puts what Inline knows of an agent into its file's frontmatter and body, keeping any
/// other key the file has.
fn fill_doc(doc: &mut Doc, a: &AgentSession) {
    doc.set("name", a.name.clone());
    doc.set("tool", a.tool.clone());
    doc.set_opt("project", a.project.as_deref());
    doc.set("doing", a.doing.clone());
    doc.set("started_ms", a.started_ms);
    doc.set("updated_ms", a.updated_ms);
    match a.finished_ms {
        Some(f) => doc.set("finished_ms", f),
        None => doc.remove("finished_ms"),
    }
    match a.report.as_deref() {
        Some(r) => doc.set("report", r.to_string()),
        None => doc.remove("report"),
    }
    if let Some(f) = &a.figure {
        doc.set("figure", f.clone());
    }
    doc.set("at", now_rfc3339());
    doc.body = if a.summary.is_empty() {
        String::new()
    } else {
        format!("{}\n", a.summary)
    };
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
        out.sort_by_key(|a| std::cmp::Reverse(a.started_ms));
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
        // A project's orchestrator keeps its name from chat to chat, as it is.
        let lead = self.lead_called(word);
        if let Some(name) = &lead
            && self.agent_session(name).is_ok()
        {
            let same = self.clone().with_agent(name.as_str());
            return same.agent_doing(doing);
        }
        let word = name_word(word)?;
        let doing = doing_line(doing)?;
        // It may have gone to another folder since its chat started.
        let project = self
            .match_project(self.cwd())
            .map(|m| m.project.name)
            .or_else(|| self.my_chats_project());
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
        let name = lead.unwrap_or_else(|| format!("{word}-{next}"));
        let figure = Some(self.figure_of_new(&name));
        let a = AgentSession {
            name,
            tool: who(self.agent()),
            project,
            doing,
            started_ms: now,
            updated_ms: now,
            finished_ms: None,
            summary: String::new(),
            report: None,
            figure,
        };
        self.commit_locked(
            &lock,
            "start_agent",
            Vec::new(),
            vec![a.name.clone()],
            vec![Change::write(rel_of(&a.name), write_doc(&a).to_text()?).if_unchanged(None)],
            None,
        )?;
        // Who's here is only for looking at: it never stops an agent from starting.
        let _ = self.check_in(Some(&a.name), false);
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

    /// Reads the caller's file under the write lock, changes it and writes it back, so two
    /// changes at once can't lose either. Keys Inline doesn't know stay.
    fn change_my_session(
        &self,
        action: &str,
        change: impl FnOnce(&mut AgentSession),
    ) -> Result<AgentSession> {
        let me = self.my_session()?;
        let rel = rel_of(&me.name);
        let lock = self.write_lock()?;
        let text = fs::read_to_string(self.path(&rel)).map_err(|e| Error::io(&rel, e))?;
        let mut doc = Doc::parse(&text)?;
        let mut a = read(&doc)
            .ok_or_else(|| Error::NotFound(format!("No agent is called {}.", me.name)))?;
        change(&mut a);
        fill_doc(&mut doc, &a);
        self.commit_locked(
            &lock,
            action,
            Vec::new(),
            vec![a.name.clone()],
            vec![Change::write(rel, doc.to_text()?)],
            None,
        )?;
        Ok(a)
    }

    /// Says what the caller is working on now. A finished agent that says so is working again.
    pub fn agent_doing(&self, doing: &str) -> Result<AgentSession> {
        let doing = doing_line(doing)?;
        let _ = self.check_in(Some(&self.me()), false);
        self.change_my_session("agent_doing", |a| {
            if !doing.is_empty() {
                a.doing = doing;
            }
            a.updated_ms = now_ms();
            a.finished_ms = None;
        })
    }

    /// Gives an agent another animal.
    pub fn set_agent_figure(&self, name: &str, figure: &str) -> Result<AgentSession> {
        let figure = figure.trim().to_ascii_lowercase();
        if !crate::FIGURES.contains(&figure.as_str()) {
            return Err(Error::Invalid(format!(
                "There's no {figure}. Pick one of: {}.",
                crate::FIGURES.join(", ")
            )));
        }
        self.clone()
            .with_agent(name.trim())
            .change_my_session("agent_figure", |a| a.figure = Some(figure))
    }

    /// The caller is done: what it did, and a report file if it wrote one.
    pub fn finish_agent(&self, summary: &str, report: Option<&str>) -> Result<AgentSession> {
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
        self.change_my_session("finish_agent", |a| {
            a.summary = summary.to_string();
            a.report = report;
            a.updated_ms = now;
            a.finished_ms = Some(now);
        })
    }
}

/// How many others an agent is told of when it takes its name.
const OTHERS: usize = 6;

impl Vault {
    /// What an agent hears with its name: how to be woken by a message instead of looking for
    /// one again and again, and who else is working, whatever tool or account they're in.
    pub fn agent_hello(&self, a: &AgentSession, mcp: bool) -> String {
        let me = &a.name;
        let wakes = self.woken_by_itself();
        let mut out = if wakes {
            "Messages from the user and other agents come to you by themselves, while you work and after your turn has ended: nothing to start or keep running for it.\n".to_string()
        } else {
            format!(
                "Hear from the user and other agents: if your tool runs commands in the background, start `inl msg wait --agent {me}` there now, and end your turn when there's nothing left to do. It ends by itself when a message for you comes, which wakes you: answer, then start it again, and again if your tool stops it. No timers and no looking every minute.\n"
            )
        };
        if mcp && !wakes {
            out.push_str(
                "No commands? Use the message tool's wait at natural stops: it can't wake you.\n",
            );
        }
        let now = now_ms();
        let waiting: Vec<String> = self.listening().into_iter().map(|l| l.agent).collect();
        let hears = |o: &AgentSession| waiting.iter().any(|w| w.eq_ignore_ascii_case(&o.name));
        let mut others: Vec<AgentSession> = self
            .agent_sessions()
            .into_iter()
            .filter(|o| o.name != *me)
            .filter(|o| {
                hears(o) || (!o.finished() && now.saturating_sub(o.updated_ms) < QUIET_AFTER_MS)
            })
            .collect();
        others.sort_by_key(|o| (!hears(o), std::cmp::Reverse(o.updated_ms)));
        if others.is_empty() {
            out.push_str(&format!(
                "No other agent is working now. `inl agent list` shows them when they are, and `inl msg send --agent {me} --to <name> \"…\"` writes to one.",
            ));
            return out;
        }
        out.push_str("Others working now:\n");
        for o in others.iter().take(OTHERS) {
            let hears = if hears(o) { ", hears you at once" } else { "" };
            out.push_str(&format!("- {} ({}{hears}): {}\n", o.name, o.tool, o.doing));
        }
        out.push_str(&format!(
            "Write to one with `inl msg send --agent {me} --to {} \"…\"`. `inl agent list` shows them all.",
            others[0].name
        ));
        out
    }
}

/// How long an agent that took a name and stopped saying anything still counts as working.
pub const QUIET_AFTER_MS: u64 = 6 * 60 * 60 * 1000;

/// What an agent waits for from the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Wait {
    /// It asked in a message: its id and words.
    Message { id: String, text: String },
    /// It asked for a review.
    Review { id: String, title: String },
    /// It's waiting in Knock's bar for the mouse and keyboard, for this long.
    Input { seconds: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum AgentState {
    Working,
    /// Finished, at this time (ms).
    Finished(u64),
    /// Didn't finish, and hasn't been heard from since (ms).
    Quiet(u64),
}

/// One agent on the Knock page, from everything Inline and Knock's bar know of it.
#[derive(Debug, Clone, Serialize)]
pub struct AgentRow {
    pub name: String,
    /// The tool it runs in, when it took a name.
    pub tool: String,
    pub project: Option<String>,
    pub doing: String,
    pub started_ms: u64,
    /// The last time anything was heard from it.
    pub last_ms: u64,
    pub state: AgentState,
    /// Oldest first.
    pub waits: Vec<(u64, Wait)>,
    /// It has the mouse and keyboard in Knock's bar until then (ms).
    pub has_input_until: Option<i64>,
    pub summary: String,
    pub report: Option<String>,
    /// The animal it's drawn as. Two working at once have the same one only by choice, or
    /// when there are more agents than animals.
    pub figure: String,
    /// It waits for a message, and one wakes it.
    pub listening: bool,
}

impl AgentRow {
    pub fn working(&self) -> bool {
        self.state == AgentState::Working
    }
    pub fn waiting(&self) -> bool {
        !self.waits.is_empty()
    }
}

/// The Knock page: agents working now (those waiting for the user first), then earlier ones,
/// last heard first.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AgentsOverview {
    pub working: Vec<AgentRow>,
    pub earlier: Vec<AgentRow>,
    /// Here, but without a name yet.
    pub arrived: Vec<crate::Here>,
    /// Requests in Knock's bar Inline can't put with an agent: questions asked there.
    pub other_requests: u32,
}

fn ulid_ms(id: &str) -> u64 {
    ulid::Ulid::from_string(id)
        .map(|u| u.timestamp_ms())
        .unwrap_or(0)
}

fn key(name: &str) -> String {
    name.trim().to_ascii_lowercase()
}

/// Puts what Inline and Knock's bar know into one list of agents.
#[allow(clippy::too_many_arguments)] // each is a list Inline already has.
pub fn agents_overview(
    sessions: &[AgentSession],
    chats: &crate::Chats,
    listening: &[String],
    convs: &[crate::Conversation],
    reviews: &[crate::Review],
    knock: Option<&crate::KnockStatus>,
    done: &[crate::KnockDone],
    now_ms: u64,
    quiet_after_ms: u64,
) -> AgentsOverview {
    use std::collections::HashMap;
    let you = crate::messages::YOU;
    let anyone = crate::messages::ANYONE;
    let mut rows: Vec<AgentRow> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut row = |name: &str, rows: &mut Vec<AgentRow>| -> usize {
        let k = key(name);
        if let Some(&i) = at.get(&k) {
            return i;
        }
        at.insert(k, rows.len());
        rows.push(AgentRow {
            name: name.trim().to_string(),
            tool: String::new(),
            project: None,
            doing: String::new(),
            started_ms: 0,
            last_ms: 0,
            state: AgentState::Working,
            waits: Vec::new(),
            has_input_until: None,
            summary: String::new(),
            report: None,
            figure: String::new(),
            listening: listening
                .iter()
                .any(|l| l.eq_ignore_ascii_case(name.trim())),
        });
        rows.len() - 1
    };
    // Named sessions are known best.
    let mut finished: HashMap<usize, u64> = HashMap::new();
    let mut named_open: Vec<usize> = Vec::new();
    for a in sessions {
        let i = row(&a.name, &mut rows);
        let r = &mut rows[i];
        r.tool = a.tool.clone();
        r.project = a.project.clone();
        r.doing = a.doing.clone();
        r.started_ms = a.started_ms;
        r.last_ms = r.last_ms.max(a.updated_ms);
        r.summary = a.summary.clone();
        r.report = a.report.clone();
        r.figure = a.figure.clone().unwrap_or_default();
        match a.finished_ms {
            Some(f) => {
                finished.insert(i, f);
            }
            None => named_open.push(i),
        }
    }
    // Everyone who wrote or was written to, oldest first, so an agent's project is where it
    // first wrote from.
    let mut all: Vec<&crate::Message> = convs.iter().flat_map(|c| c.messages.iter()).collect();
    all.sort_by(|a, b| a.id.cmp(&b.id));
    for m in &all {
        {
            let ms = m.millis();
            for n in [&m.from, &m.to] {
                if n == you || n == anyone {
                    continue;
                }
                let i = row(n, &mut rows);
                let r = &mut rows[i];
                if r.started_ms == 0 || ms < r.started_ms {
                    r.started_ms = ms;
                }
            }
            if m.from != you && m.project.is_some() {
                let i = row(&m.from, &mut rows);
                if rows[i].project.is_none() {
                    rows[i].project = m.project.clone();
                }
            }
            if m.from != you {
                let i = row(&m.from, &mut rows);
                rows[i].last_ms = rows[i].last_ms.max(ms);
                if m.to == you && m.is_open() {
                    rows[i].waits.push((
                        ms,
                        Wait::Message {
                            id: m.id.clone(),
                            text: m.text.clone(),
                        },
                    ));
                }
            }
        }
    }
    for rv in reviews {
        if rv.status() != crate::ReviewStatus::Pending {
            continue;
        }
        let ms = ulid_ms(&rv.id);
        let i = row(&rv.by(), &mut rows);
        let r = &mut rows[i];
        r.last_ms = r.last_ms.max(ms);
        if r.project.is_none() {
            r.project = rv.project();
        }
        r.waits.push((
            ms,
            Wait::Review {
                id: rv.id.clone(),
                title: rv.title(),
            },
        ));
    }
    // Knock's bar: who's checked in there, who waits for the mouse and keyboard, who has it.
    let mut in_knock: Vec<usize> = Vec::new();
    let mut other_requests = 0;
    if let Some(k) = knock {
        for a in &k.agents {
            let i = row(&a.chat, &mut rows);
            let r = &mut rows[i];
            if r.doing.is_empty() {
                r.doing = if a.status_text.trim().is_empty() {
                    a.title.clone()
                } else {
                    a.status_text.clone()
                };
            }
            if r.started_ms == 0 {
                r.started_ms = a.started_at.max(0) as u64;
            }
            r.last_ms = r.last_ms.max(a.updated_at.max(0) as u64);
            in_knock.push(i);
        }
        for q in &k.input_queue {
            let i = row(&q.chat, &mut rows);
            rows[i].waits.push((
                now_ms,
                Wait::Input {
                    seconds: q.lease_seconds,
                },
            ));
            in_knock.push(i);
        }
        if let Some(l) = &k.lease {
            let i = row(&l.chat, &mut rows);
            rows[i].has_input_until = Some(l.until);
            in_knock.push(i);
        }
        other_requests = k
            .requests_pending
            .saturating_sub(k.input_queue.len() as u32);
    }
    // Jobs finished in Knock's bar, newest first: the latest one per agent.
    for d in done.iter().filter(|d| !d.archived) {
        let i = row(&d.chat, &mut rows);
        let f = d.finished_at.max(0) as u64;
        if finished.get(&i).is_none_or(|&had| f > had) {
            finished.insert(i, f);
            let r = &mut rows[i];
            if !d.summary.trim().is_empty() {
                r.summary = d.summary.trim().to_string();
            }
            if !d.report.trim().is_empty() {
                r.report = Some(d.report.clone());
            }
        }
        rows[i].last_ms = rows[i].last_ms.max(f);
    }
    for (i, r) in rows.iter_mut().enumerate() {
        r.waits.sort_by_key(|(ms, _)| *ms);
        let checked_in = in_knock.contains(&i);
        let fin = finished.get(&i).copied();
        r.state = if !r.waits.is_empty() || checked_in {
            AgentState::Working
        } else if let Some(f) = fin {
            AgentState::Finished(f)
        } else if named_open.contains(&i)
            && !chats.closed.iter().any(|n| n.eq_ignore_ascii_case(&r.name))
            && now_ms.saturating_sub(r.last_ms) < quiet_after_ms
        {
            AgentState::Working
        } else {
            AgentState::Quiet(r.last_ms)
        };
        if r.started_ms == 0 {
            r.started_ms = r.last_ms;
        }
    }
    let (mut working, mut earlier): (Vec<AgentRow>, Vec<AgentRow>) =
        rows.into_iter().partition(AgentRow::working);
    // Waiting for the user first, the longest waiting first; then the newest started.
    working.sort_by(|a, b| match (a.waits.first(), b.waits.first()) {
        (Some(x), Some(y)) => x.0.cmp(&y.0),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => b.started_ms.cmp(&a.started_ms),
    });
    earlier.sort_by_key(|a| std::cmp::Reverse(a.last_ms));
    // Those in the chats without a name yet, unless the name is known: then it's in the lists.
    let arrived: Vec<crate::Here> = chats
        .open
        .iter()
        .filter(|h| h.name.is_none() && now_ms.saturating_sub(h.seen_ms) < quiet_after_ms)
        .cloned()
        .collect();
    // An animal for those that never got one, such as agents from before there were any.
    // Those without a name don't count: they come and go, and nobody's animal should change
    // with them.
    let mut taken: Vec<String> = working.iter().map(|r| r.figure.clone()).collect();
    for r in working.iter_mut().filter(|r| r.figure.is_empty()) {
        r.figure = crate::figure_for(&r.name, &taken);
        taken.push(r.figure.clone());
    }
    for r in earlier.iter_mut().filter(|r| r.figure.is_empty()) {
        r.figure = crate::figure_for(&r.name, &[]);
    }
    AgentsOverview {
        working,
        earlier,
        arrived,
        other_requests,
    }
}

/// What writing to an agent answers: what it asked you and is still open, else the last thing
/// it wrote you, else the last thing you wrote it. None starts a new conversation. `msgs` is
/// oldest first.
pub fn agent_reply_target(msgs: &[crate::Message], name: &str) -> Option<String> {
    let you = crate::messages::YOU;
    let from_it = |m: &&crate::Message| m.from.eq_ignore_ascii_case(name) && m.to == you;
    msgs.iter()
        .rev()
        .find(|m| from_it(m) && m.is_open())
        .or_else(|| msgs.iter().rev().find(from_it))
        .or_else(|| {
            msgs.iter()
                .rev()
                .find(|m| m.from == you && m.to.eq_ignore_ascii_case(name))
        })
        .map(|m| m.id.clone())
}

/// The first sentence of a summary, for one line.
pub fn first_sentence(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let end = line
        .char_indices()
        .find(|&(i, c)| matches!(c, '.' | '!' | '?') && line[i + c.len_utf8()..].starts_with(' '))
        .map_or(line.len(), |(i, c)| i + c.len_utf8());
    Some(line[..end].to_string())
}

impl Vault {
    /// The Knock page's agents, with what Knock's bar says when it's running.
    pub fn agents_overview(
        &self,
        knock: Option<&crate::KnockStatus>,
        done: &[crate::KnockDone],
    ) -> AgentsOverview {
        agents_overview(
            &self.agent_sessions(),
            &self.chats(),
            &self.asleep().collect::<Vec<_>>(),
            &self.conversations(),
            &self.reviews(),
            knock,
            done,
            now_ms(),
            QUIET_AFTER_MS,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_earlier_agent_shows_the_first_sentence_of_what_it_did() {
        assert_eq!(
            first_sentence("All 48 tests pass. Two were failing.").as_deref(),
            Some("All 48 tests pass.")
        );
        assert_eq!(
            first_sentence("\n v1.2 is out\n").as_deref(),
            Some("v1.2 is out")
        );
        assert_eq!(first_sentence("  "), None);
    }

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
