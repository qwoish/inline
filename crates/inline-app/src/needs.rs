//! View models for Needs you, projects and requests for review,
//! built only through `inline_core::Vault`.

use std::path::PathBuf;

use inline_core::account::RemoteUrl;
use inline_core::{
    AccountCheck, CheckState, Flag, Item, Profile, Project, Review, ReviewKind, ReviewStatus,
    Vault, estimate_tokens,
};

use crate::components::{count_word, sentence_case};
use crate::model::{format_age, now_unix_secs, review_items, waiting_phrase};

/// What an item in Needs you leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NeedTarget {
    /// A request for review, by id.
    Request(String),
    /// A project whose account check failed, by name.
    Account(String),
    /// A profile with rules waiting, by name.
    Rules(String),
    /// A letter an agent wrote, or a note whose reminder has come, by id.
    Note(String),
}

#[derive(Debug, Clone)]
pub struct NeedItem {
    /// `request:<id>`, `account:<project>` or `rules:<profile>`.
    pub key: String,
    pub target: NeedTarget,
    /// The side heading: `Plan`, `Account`, or the profile's title.
    pub heading: String,
    /// The sentence in the sheet.
    pub sentence: String,
    /// The same thing as one sentence on its own, for the one-item strip.
    pub strip_sentence: String,
    pub detail: Option<String>,
    /// The first action: `Review the plan`, `Show the fix`, `Review them`.
    pub action: String,
    /// For a mismatch: the commands that fix it, and `Open Current`; for a reminder, `Done`.
    pub commands: Vec<String>,
    pub open_label: Option<String>,
}

/// Needs you, newest requests first, then mismatches, letters, rules and reminders
///. `today` is the local day and time, `YYYY-MM-DD HH:MM`.
pub fn build_needs(
    vault: &Vault,
    profiles: &[Profile],
    projects: &[Project],
    today: &str,
) -> (Vec<NeedItem>, Vec<inline_core::Note>) {
    let mut out = Vec::new();

    let mut reviews: Vec<Review> = vault
        .reviews()
        .into_iter()
        .filter(|r| r.status() == ReviewStatus::Pending)
        .collect();
    reviews.sort_by_key(|r| std::cmp::Reverse(r.created().unwrap_or_default()));
    for r in &reviews {
        out.push(request_need(vault, r, projects));
    }

    for p in projects {
        if let Some(check) = vault.check_project(p)
            && check.state == CheckState::Mismatch
        {
            out.push(account_need(p, &check));
        }
    }

    let notes = vault.home_notes(today);
    out.extend(letter_needs(vault, notes.proposed_letters));

    for p in profiles {
        let items = review_items(p);
        if items.is_empty() {
            continue;
        }
        let title = p.title();
        let phrase = waiting_phrase(&items);
        out.push(NeedItem {
            key: format!("rules:{}", p.name),
            target: NeedTarget::Rules(p.name.clone()),
            heading: title.clone(),
            sentence: format!("{phrase}."),
            strip_sentence: format!("{phrase} in {title}."),
            detail: rules_detail(&items),
            action: "Review them".into(),
            commands: Vec::new(),
            open_label: None,
        });
    }

    out.extend(
        notes
            .reminders
            .into_iter()
            .map(|note| reminder_need(note, today)),
    );
    (out, notes.saved)
}

/// Refreshes note-derived items without loading profile items or review requests again.
pub fn refresh_note_needs(
    vault: &Vault,
    today: &str,
    needs: &mut Vec<NeedItem>,
) -> Vec<inline_core::Note> {
    let notes = vault.home_notes(today);
    needs.retain(|n| !matches!(n.target, NeedTarget::Note(_)));
    let insert_at = needs
        .iter()
        .position(|n| matches!(n.target, NeedTarget::Rules(_)))
        .unwrap_or(needs.len());
    needs.splice(
        insert_at..insert_at,
        letter_needs(vault, notes.proposed_letters),
    );
    needs.extend(
        notes
            .reminders
            .into_iter()
            .map(|note| reminder_need(note, today)),
    );
    notes.saved
}

fn letter_needs(vault: &Vault, notes: Vec<inline_core::Note>) -> impl Iterator<Item = NeedItem> {
    notes.into_iter().map(|note| {
        let by = note
            .by()
            .filter(|by| !by.is_empty())
            .unwrap_or_else(|| "An agent".into());
        let to = match note.about() {
            Some(inline_core::Target::Project(p)) => vault
                .project(&p)
                .map(|p| format!(" to agents in {}", p.title()))
                .unwrap_or_default(),
            Some(inline_core::Target::Profile(p)) => {
                format!(" to agents in {}", vault.profile_title(&p))
            }
            _ => String::new(),
        };
        let sentence = format!("{by} wrote a letter{to}: \u{201c}{}\u{201d}.", note.title());
        NeedItem {
            key: format!("letter:{}", note.id),
            target: NeedTarget::Note(note.id),
            heading: "Letter".into(),
            strip_sentence: sentence.clone(),
            sentence,
            detail: Some("Agents won't see it until you send it.".into()),
            action: "Read it".into(),
            commands: Vec::new(),
            open_label: None,
        }
    })
}

/// Updates due reminders for a new local date while preserving other inbox entries.
pub fn refresh_reminder_needs(vault: &Vault, today: &str, out: &mut Vec<NeedItem>) {
    out.retain(|n| !n.key.starts_with("remind:"));
    out.extend(
        vault
            .notes_due_on(today)
            .into_iter()
            .map(|note| reminder_need(note, today)),
    );
}

fn reminder_need(note: inline_core::NoteSummary, today: &str) -> NeedItem {
    let at = |t: &Option<String>| t.as_ref().map(|t| format!(" at {t}"));
    let when = match note.remind.as_deref() {
        Some(d) if d < today.get(..10).unwrap_or(today) => format!(
            " on {}{}",
            crate::notes_model::remind_label(d),
            at(&note.remind_at).unwrap_or_default()
        ),
        _ => at(&note.remind_at).unwrap_or(" today".into()),
    };
    let sentence = format!(
        "You asked to come back to \u{201c}{}\u{201d}{when}.",
        note.title
    );
    NeedItem {
        key: format!("remind:{}", note.id),
        target: NeedTarget::Note(note.id),
        heading: "Reminder".into(),
        strip_sentence: sentence.clone(),
        sentence,
        detail: None,
        action: "Open".into(),
        commands: Vec::new(),
        open_label: Some("Done".into()),
    }
}

/// Refreshes ONLY the `account:*` entries in `needs` (used on window activation when
/// vault files have not changed, so git/gh account fixes appear immediately without
/// rescanning thousands of vault files).
pub fn refresh_account_needs(vault: &Vault, projects: &[Project], needs: &mut Vec<NeedItem>) {
    let mut fresh_accounts = Vec::new();
    for p in projects {
        if let Some(check) = vault.check_project(p)
            && check.state == CheckState::Mismatch
        {
            fresh_accounts.push(account_need(p, &check));
        }
    }
    needs.retain(|n| !matches!(n.target, NeedTarget::Account(_)));
    let insert_at = needs
        .iter()
        .position(|n| !matches!(n.target, NeedTarget::Request(_)))
        .unwrap_or(needs.len());
    needs.splice(insert_at..insert_at, fresh_accounts);
}

fn request_need(vault: &Vault, r: &Review, projects: &[Project]) -> NeedItem {
    let by = r.by();
    let title = r.title();
    let kind = r.kind();
    let place = request_place(vault, r, projects)
        .map(|p| format!(" in {p}"))
        .unwrap_or_default();
    let (heading, sent, action) = match kind {
        ReviewKind::Plan => ("Plan", "its plan", "Review the plan"),
        ReviewKind::Evidence => ("Finished work", "finished work", "Review the work"),
        ReviewKind::Plugin => ("Plugin idea", "a plugin idea", "Review the idea"),
    };
    let detail = match kind {
        ReviewKind::Plan => Some(flags_sentence(&r.flags())),
        _ => {
            let n = r.attachments().len();
            first_line(r.body()).or_else(|| {
                (n > 0).then(|| sentence_case(&format!("{} attached {}.", count_word(n), files(n))))
            })
        }
    };
    NeedItem {
        key: format!("request:{}", r.id),
        target: NeedTarget::Request(r.id.clone()),
        heading: heading.into(),
        sentence: format!(
            "{by} sent {sent} \u{201c}{title}\u{201d}{place}, and is waiting for you."
        ),
        strip_sentence: format!("{by} sent {sent} \u{201c}{title}\u{201d}{place}."),
        detail,
        action: action.into(),
        commands: Vec::new(),
        open_label: None,
    }
}

fn files(n: usize) -> &'static str {
    if n == 1 { "file" } else { "files" }
}

/// The project a request came from: its own `project:` key, else the project whose folders
/// hold the folder it was sent from.
fn request_place(vault: &Vault, r: &Review, projects: &[Project]) -> Option<String> {
    if let Some(name) = r.project()
        && let Some(p) = projects.iter().find(|p| p.name == name)
    {
        return Some(p.title());
    }
    let folder = r.folder()?;
    vault
        .match_project(std::path::Path::new(&folder))
        .map(|m| m.project.title())
}

/// The first thing the account check says, with the project's name in it.
pub fn account_sentence(title: &str, first: &str) -> String {
    match first.strip_prefix("This repo ") {
        Some(rest) => format!("{title} {rest}"),
        None => format!("{title}: {}", lower_first(first)),
    }
}

fn account_need(p: &Project, check: &AccountCheck) -> NeedItem {
    let title = p.title();
    let first = check
        .sentences
        .first()
        .cloned()
        .unwrap_or_else(|| "The account check failed.".into());
    let sentence = account_sentence(&title, &first);
    NeedItem {
        key: format!("account:{}", p.name),
        target: NeedTarget::Account(p.name.clone()),
        heading: "Account".into(),
        sentence: sentence.clone(),
        strip_sentence: sentence,
        detail: Some(
            "Agents starting there are told not to commit or push until you fix it.".into(),
        ),
        action: "Show the fix".into(),
        commands: check.commands.clone(),
        open_label: Some(format!("Open {title}")),
    }
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// "“Those buttons look like a mobile ad,” and one more." from the newest rule: the user's
/// own words when there are any, else the rule's text.
fn rules_detail(items: &[&Item]) -> Option<String> {
    let first = items
        .iter()
        .max_by_key(|i| i.doc.get_str("created").unwrap_or_default())?;
    let text = first
        .doc
        .get_str("user_said")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| first.text());
    let text = text.trim().trim_end_matches('.').to_string();
    if text.is_empty() {
        return None;
    }
    let rest = items.len() - 1;
    Some(match rest {
        0 => format!("\u{201c}{text}.\u{201d}"),
        n => format!("\u{201c}{text},\u{201d} and {} more.", count_word(n)),
    })
}

/// "Two lines break Main: a time estimate, and a new crate nobody asked you about."
pub fn flags_sentence(flags: &[Flag]) -> String {
    if flags.is_empty() {
        return "Inline's plan check found nothing that breaks Main.".into();
    }
    let phrases: Vec<String> = flags.iter().map(flag_phrase).collect();
    let list = match phrases.as_slice() {
        [one] => one.clone(),
        [a, b] => format!("{a}, and {b}"),
        [init @ .., last] => format!("{}, and {last}", init.join(", ")),
        [] => String::new(),
    };
    let n = flags.len();
    let things = if n == 1 {
        "thing breaks"
    } else {
        "things break"
    };
    sentence_case(&format!("{} {things} Main: {list}.", count_word(n)))
}

fn flag_phrase(f: &Flag) -> String {
    match f.check.as_str() {
        "estimate" => "a time estimate".into(),
        "dependency" => format!(
            "{} nobody asked you about",
            lower_first(&f.label).replace("new ", "a new ")
        ),
        "tests" => "no step that runs the tests".into(),
        "mock" => "UI work with no mock".into(),
        "stages" => "too many stages".into(),
        "done_when" => "no \u{201c}done when\u{201d}".into(),
        _ => lower_first(&f.label),
    }
}

fn first_line(body: &str) -> Option<String> {
    body.lines()
        .map(|l| l.trim().trim_start_matches('#').trim())
        .find(|l| !l.is_empty())
        .map(|l| l.to_string())
}

/// A profile a project lists: its name, title and "when". One that was deleted isn't listed:
/// agents aren't given it either, and it's back when the profile is.
#[derive(Debug, Clone)]
pub struct ProjectProfile {
    pub name: String,
    pub title: String,
    pub when: String,
}

/// The project page.
#[derive(Debug, Clone)]
pub struct ProjectModel {
    pub name: String,
    pub title: String,
    pub purpose: Option<String>,
    pub path: PathBuf,
    pub folders: Vec<String>,
    pub repositories: Vec<inline_core::ProjectRepository>,
    /// `github.com/owner/repo`, one per remote the project names.
    pub remotes: Vec<String>,
    pub account: Option<String>,
    pub commit_name: Option<String>,
    pub commit_email: Option<String>,
    pub profiles: Vec<ProjectProfile>,
    pub tests: Option<String>,
    pub data: Option<String>,
    pub notes: String,
    /// The agent that leads it.
    pub lead: Option<inline_core::LeadDesk>,
    pub check: Option<AccountCheck>,
    /// Exactly what `start` adds after Main in this project.
    pub agent_text: String,
    pub tokens: usize,
}

impl ProjectModel {
    pub fn load(vault: &Vault, name: &str) -> Result<Self, String> {
        let p = vault.project(name).map_err(|e| e.to_string())?;
        let check = vault.check_project(&p);
        let mut agent_text = vault.project_text(&p);
        if let Some(c) = &check {
            agent_text.push_str(&c.agent_text());
        }
        let profiles = p
            .profiles()
            .into_iter()
            .filter_map(|n| {
                let prof = vault.load(&n).ok()?;
                Some(ProjectProfile {
                    title: prof.title(),
                    when: prof.when(),
                    name: n,
                })
            })
            .collect();
        let remotes = p
            .remotes()
            .iter()
            .map(|u| match RemoteUrl::parse(u) {
                Some(r) => format!("{}/{}", r.host, r.path),
                None => u.clone(),
            })
            .collect();
        Ok(Self {
            name: p.name.clone(),
            title: p.title(),
            purpose: p.purpose(),
            path: vault.root().join(&p.rel),
            folders: p.folders(),
            repositories: vault.project_repositories(&p),
            remotes,
            account: p.account(),
            commit_name: p.commit_name(),
            commit_email: p.commit_email(),
            profiles,
            tests: p.tests(),
            data: p.data(),
            notes: p.notes().trim().to_string(),
            lead: vault.lead_desk(&p),
            tokens: estimate_tokens(&agent_text),
            check,
            agent_text,
        })
    }

    /// Lines the Agent view shows in `danger`: the check's sentences on a mismatch.
    pub fn danger_lines(&self) -> Vec<String> {
        match &self.check {
            Some(c) if c.state == CheckState::Mismatch => c.sentences.clone(),
            _ => Vec::new(),
        }
    }
}

/// One line of a request's text.
#[derive(Debug, Clone)]
pub struct PlanLine {
    pub text: String,
    pub heading: bool,
    pub flagged: bool,
}

/// The request page.
#[derive(Debug, Clone)]
pub struct RequestModel {
    pub id: String,
    pub title: String,
    pub kind: ReviewKind,
    pub status: ReviewStatus,
    pub by: String,
    pub sentence: String,
    pub flags: Vec<Flag>,
    /// For each flag, the index of its line in `lines`.
    pub flag_lines: Vec<Option<usize>>,
    pub lines: Vec<PlanLine>,
    pub attachments: Vec<(String, PathBuf)>,
    pub notes: Option<String>,
    pub path: PathBuf,
}

impl RequestModel {
    pub fn load(vault: &Vault, id: &str) -> Result<Self, String> {
        let r = vault.review(id).map_err(|e| e.to_string())?;
        let flags = if r.kind() == ReviewKind::Plan {
            r.flags()
        } else {
            Vec::new()
        };
        let raw: Vec<&str> = r.body().lines().collect();
        let flag_lines: Vec<Option<usize>> = flags
            .iter()
            .map(|f| {
                if f.line == 0 {
                    return None;
                }
                let hit = |l: &&str| !f.quote.is_empty() && l.contains(f.quote.as_str());
                match raw.get(f.line - 1) {
                    Some(l) if hit(l) => Some(f.line - 1),
                    _ => raw.iter().position(hit),
                }
            })
            .collect();
        let lines = raw
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let t = l.trim_end();
                let heading = t.trim_start().starts_with('#');
                PlanLine {
                    text: if heading {
                        t.trim_start().trim_start_matches('#').trim().to_string()
                    } else {
                        t.to_string()
                    },
                    heading,
                    flagged: flag_lines.contains(&Some(i)),
                }
            })
            .collect();
        let by = r.by();
        let now = now_unix_secs();
        let age = |ts: Option<String>| {
            ts.and_then(|t| format_age(&t, now))
                .unwrap_or_else(|| "a while ago".into())
        };
        let projects = vault.projects().0;
        let from = request_place(vault, &r, &projects)
            .map(|p| format!(" from {p}"))
            .unwrap_or_default();
        let sentence = match r.status() {
            ReviewStatus::Pending => format!(
                "{by} sent this{from} {}. It's waiting for your answer.",
                age(r.created())
            ),
            ReviewStatus::Approved => format!("You approved this {}.", age(r.answered())),
            ReviewStatus::SentBack => format!("You sent this back {}.", age(r.answered())),
            ReviewStatus::Dismissed => format!("You dismissed this {}.", age(r.answered())),
        };
        let attachments = r
            .attachments()
            .into_iter()
            .map(|rel| {
                let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
                (name, vault.root().join(&rel))
            })
            .collect();
        Ok(Self {
            id: r.id.clone(),
            title: r.title(),
            kind: r.kind(),
            status: r.status(),
            sentence,
            flags,
            flag_lines,
            lines,
            attachments,
            notes: r.notes(),
            path: vault.root().join(&r.rel),
            by,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A vault with one project over a scratch repo that pushes as the wrong account, in
    /// its own git and gh setup (never this machine's).
    #[test]
    fn date_change_refreshes_due_reminders_without_vault_changes() {
        let scratch = tempfile::tempdir().unwrap();
        let vault = Vault::open(scratch.path()).unwrap();
        let note = vault
            .add_note(inline_core::NewNote {
                title: Some("For the next day".into()),
                remind: Some("2030-01-02".into()),
                ..Default::default()
            })
            .unwrap();
        let mut needs = Vec::new();
        refresh_reminder_needs(&vault, "2030-01-01", &mut needs);
        assert!(needs.is_empty());
        refresh_reminder_needs(&vault, "2030-01-02", &mut needs);
        assert_eq!(needs.len(), 1);
        assert_eq!(needs[0].target, NeedTarget::Note(note.id));
        assert!(needs[0].sentence.ends_with("today."));
        refresh_reminder_needs(&vault, "2030-01-04", &mut needs);
        assert_eq!(needs.len(), 1);
        assert!(!needs[0].sentence.ends_with("today."));
    }

    #[test]
    fn project_page_matches_start_and_home_needs_the_fix() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let repo = root.join("repos").join("current");
        let w = |p: PathBuf, s: &str| {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, s).unwrap();
        };
        w(repo.join(".git").join("HEAD"), "ref: refs/heads/main\n");
        w(
            repo.join(".git").join("config"),
            "[remote \"origin\"]\n\turl = https://github.com/octo-dev/current.git\n[user]\n\tname = work-lab\n\temail = work-lab@users.noreply.github.com\n",
        );
        w(
            root.join("home").join(".gitconfig"),
            "[credential \"https://github.com\"]\n\thelper =\n\thelper = !gh auth git-credential\n",
        );
        w(
            root.join("gh").join("hosts.yml"),
            "github.com:\n    users:\n        work-lab:\n        octo-dev:\n    user: work-lab\n",
        );
        w(
            root.join("vault").join("projects").join("current.md"),
            &format!(
                "---\ntitle: Current\npurpose: The editor app.\nfolders:\n  - {}\nprofiles: [ui]\naccount: octo-dev\n---\nAsk before changing anything under engine/.\n",
                repo.display()
            ),
        );
        let env = inline_core::GitEnv {
            home: Some(root.join("home")),
            git_config_nosystem: true,
            gh_config_dir: Some(root.join("gh")),
            ..inline_core::GitEnv::default()
        };
        let vault = Vault::open(root.join("vault")).unwrap().with_git_env(env);

        let m = ProjectModel::load(&vault, "current").unwrap();
        let main = vault.render(&vault.load("main").unwrap()).unwrap();
        let started = vault.clone().with_cwd(&repo).start().unwrap();
        assert_eq!(format!("{main}\n{}", m.agent_text), started.text);
        assert_eq!(
            m.danger_lines(),
            vec!["This repo would push as work-lab, but the project says octo-dev.".to_string()]
        );

        let profiles: Vec<Profile> = vault
            .profile_names()
            .unwrap()
            .iter()
            .filter_map(|n| vault.load(n).ok())
            .collect();
        let (needs, _) = build_needs(&vault, &profiles, &vault.projects().0, "2026-12-12");
        assert_eq!(needs.len(), 1);
        assert_eq!(needs[0].key, "account:current");
        assert_eq!(
            needs[0].strip_sentence,
            "Current would push as work-lab, but the project says octo-dev."
        );
        assert_eq!(
            needs[0].commands,
            vec!["gh auth switch --hostname github.com --user octo-dev".to_string()]
        );
    }

    fn flag(check: &str, label: &str) -> Flag {
        Flag {
            check: check.into(),
            label: label.into(),
            line: 1,
            quote: String::new(),
            rule: String::new(),
        }
    }

    #[test]
    fn flags_read_as_a_sentence() {
        assert_eq!(
            flags_sentence(&[
                flag("estimate", "Estimate"),
                flag("dependency", "New crate")
            ]),
            "Two things break Main: a time estimate, and a new crate nobody asked you about."
        );
        assert_eq!(
            flags_sentence(&[flag("tests", "No tests")]),
            "One thing breaks Main: no step that runs the tests."
        );
        assert_eq!(
            flags_sentence(&[]),
            "Inline's plan check found nothing that breaks Main."
        );
    }
}
