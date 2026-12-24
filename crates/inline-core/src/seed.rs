//! First run: builds the vault from SEED.md (embedded at compile time).

use std::sync::LazyLock;

use regex::Regex;

use crate::frontmatter::Doc;
use crate::ops::{Names, item_doc};
use crate::store::{Change, WriteLock};
use crate::util::{new_id, now_rfc3339, one_line, slug};
use crate::vault::{Level, PROFILE_FILE};
use crate::{Result, Vault};

pub const SEED: &str = include_str!("../../../SEED.md");

static ANNOTATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*\*\([^)]*\)\*").unwrap_or_else(|e| panic!("{e}")));
static YOU_SAID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\s*\*\*You said\*\*\s*"(.*)"\s*$"#).unwrap_or_else(|e| panic!("{e}"))
});

#[derive(Debug, Default, PartialEq)]
pub(crate) struct SeedProfile {
    pub name: String,
    pub title: String,
    pub when: String,
    /// Body sections (How to work, Skills, Ask first) with their bullet lines.
    pub sections: Vec<(String, Vec<String>)>,
    /// (level, text, user_said)
    pub rules: Vec<(Level, String, Option<String>)>,
    /// (title, summary)
    pub references: Vec<(String, String)>,
}

/// Splits a bullet into its text and the user's quoted words, dropping
/// `*(screenshot: ...)*` notes: there are no screenshots yet.
fn split_bullet(line: &str) -> (String, Option<String>) {
    let line = ANNOTATION.replace_all(line, "").trim().to_string();
    match YOU_SAID.captures(&line) {
        Some(c) => {
            let quote = c.get(1).map(|m| m.as_str().to_string());
            let text = line[..c.get(0).map(|m| m.start()).unwrap_or(line.len())]
                .trim()
                .to_string();
            (text, quote)
        }
        None => (line, None),
    }
}

pub(crate) fn parse(seed: &str) -> Vec<SeedProfile> {
    let mut out: Vec<SeedProfile> = Vec::new();
    let mut section = String::new();
    for raw in seed.lines() {
        let line = raw.trim_end();
        if let Some(h) = line.strip_prefix("## ") {
            let title = h.trim().to_string();
            out.push(SeedProfile {
                name: title.to_ascii_lowercase(),
                title,
                ..SeedProfile::default()
            });
            section.clear();
            continue;
        }
        let Some(p) = out.last_mut() else { continue };
        if let Some(when) = line.strip_prefix("**When:**") {
            p.when = when.trim().to_string();
        } else if let Some(h) = line.strip_prefix("### ") {
            // "Skills (Claude Code)" -> "Skills"
            section = h.split(" (").next().unwrap_or(h).trim().to_string();
        } else if let Some(bullet) = line.strip_prefix("- ") {
            let (text, said) = split_bullet(bullet);
            if text.is_empty() {
                continue;
            }
            match section.as_str() {
                "Dislikes" | "Likes" | "Never" | "Always" => {
                    let level = match section.as_str() {
                        "Dislikes" => Level::Avoid,
                        "Likes" => Level::Prefer,
                        "Never" => Level::Never,
                        _ => Level::Always,
                    };
                    p.rules.push((level, text, said));
                }
                "References" => {
                    let (title, summary) = text
                        .split_once(": ")
                        .map(|(t, s)| (t.trim().to_string(), s.trim().to_string()))
                        .unwrap_or_else(|| (text.clone(), text.clone()));
                    p.references.push((title, summary));
                }
                "Profiles" | "" => {}
                other => {
                    let name = other.to_string();
                    match p.sections.iter_mut().find(|(h, _)| *h == name) {
                        Some((_, lines)) => lines.push(text),
                        None => p.sections.push((name, vec![text])),
                    }
                }
            }
        }
    }
    out.retain(|p| !p.when.is_empty());
    out
}

/// The files one seeded profile is made of: profile.md, rules and references.
fn profile_changes(
    p: &SeedProfile,
    names: &mut Names,
    now: &str,
    items: &mut Vec<String>,
) -> Result<Vec<Change>> {
    let mut changes = Vec::new();
    let dir = Vault::profile_rel(&p.name);
    let mut doc = Doc::default();
    doc.set("title", p.title.clone());
    doc.set("when", p.when.clone());
    doc.set(
        "budget",
        match p.name.as_str() {
            "main" => 700u64,
            "me" => 500u64,
            _ => 900u64,
        },
    );
    let mut body = String::new();
    for (heading, lines) in &p.sections {
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str(&format!("## {heading}\n"));
        for l in lines {
            body.push_str(&format!("- {l}\n"));
        }
    }
    doc.body = body;
    changes.push(Change::write(
        format!("{dir}/{PROFILE_FILE}"),
        doc.to_text()?,
    ));

    for (level, text, said) in &p.rules {
        let id = new_id();
        let mut doc = item_doc(&id);
        doc.set("level", level.as_str());
        doc.set_opt("user_said", said.as_deref());
        doc.set("created", now.to_string());
        doc.set("by", "seed");
        doc.body = format!("{}\n", one_line(text));
        let rel = names.free(&format!("{dir}/rules"), &slug(text), &["md"]);
        changes.push(Change::write(format!("{rel}.md"), doc.to_text()?));
        items.push(id);
    }
    for (title, summary) in &p.references {
        let id = new_id();
        let mut doc = item_doc(&id);
        doc.set("title", title.clone());
        doc.set("summary", summary.clone());
        doc.set("created", now.to_string());
        doc.set("by", "seed");
        doc.body = format!("{summary}\n");
        let rel = names.free(&format!("{dir}/references"), &slug(title), &["md"]);
        changes.push(Change::write(format!("{rel}.md"), doc.to_text()?));
        items.push(id);
    }
    if p.name == "ui" {
        let mut workflow = Doc::default();
        let id = new_id();
        workflow.set("id", id.clone());
        workflow.set("title", "References, sketch, approval");
        workflow.set("when", "When designing a user interface.");
        workflow.set("user_said", "When doing UI: first references, then a sketch, and never go fully into the full design without approval.");
        workflow.body = crate::profile_text::UI_WORKFLOW.into();
        items.push(id);
        changes.push(Change::write(
            format!("{dir}/workflows/references-sketch-approval.md"),
            workflow.to_text()?,
        ));
    }
    Ok(changes)
}

/// Writes the seeded profiles as one operation.
pub(crate) fn build(vault: &Vault, lock: &WriteLock) -> Result<()> {
    let vault = vault.clone().with_agent("seed");
    let now = now_rfc3339();
    let mut changes = Vec::new();
    let mut items = Vec::new();
    let mut names = Names::new(&vault);
    let profiles = parse(SEED);
    for p in &profiles {
        let profile = vault.profile_file_path(&p.name)?;
        if profile
            .try_exists()
            .map_err(|e| crate::Error::io(profile.display(), e))?
        {
            return Err(crate::Error::Conflict(format!(
                "Can't complete initialisation while {} already exists. Preserve that file and review the vault before retrying.",
                profile.display()
            )));
        }
        changes.extend(profile_changes(p, &mut names, &now, &mut items)?);
    }
    vault.commit_locked(
        lock,
        "seed",
        profiles.iter().map(|p| p.name.clone()).collect(),
        items,
        changes,
        None,
    )?;
    Ok(())
}

/// A seeded profile an older vault doesn't have yet, as the files it would add.
#[derive(Debug, Clone, serde::Serialize)]
pub struct SeedAddition {
    pub profile: String,
    /// (vault-relative path, text) for every file it would write.
    pub files: Vec<(String, String)>,
}

impl Vault {
    /// What adding a seeded profile (such as `me`) would write. Writes nothing.
    pub fn seed_preview(&self, name: &str) -> Result<SeedAddition> {
        let (p, changes) = self.seed_changes(name)?;
        Ok(SeedAddition {
            profile: p.name,
            files: changes
                .into_iter()
                .filter_map(|c| {
                    let text = String::from_utf8(c.bytes?).ok()?;
                    Some((c.rel, text))
                })
                .collect(),
        })
    }

    /// Adds a seeded profile that this vault doesn't have, as one operation.
    pub fn add_seed_profile(&self, name: &str) -> Result<crate::Saved> {
        let lock = self.write_lock()?;
        let (p, changes) = self.seed_changes(name)?;
        let rel = format!("{}/{PROFILE_FILE}", Vault::profile_rel(&p.name));
        let mut items = vec![p.name.clone()];
        items.extend(
            changes
                .iter()
                .filter(|c| c.rel != rel)
                .map(|c| c.rel.clone()),
        );
        let op = self.commit_locked(
            &lock,
            "seed_profile",
            vec![p.name.clone()],
            items,
            changes,
            None,
        )?;
        Ok(crate::Saved {
            kind: "profile".into(),
            id: p.name.clone(),
            message: format!("Added the {} profile from SEED.md.", p.title),
            profile: p.name,
            path: self.path(&rel).to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op: Some(op),
        })
    }

    fn seed_changes(&self, name: &str) -> Result<(SeedProfile, Vec<Change>)> {
        let name = crate::vault::check_profile_name(name)?;
        let p = parse(SEED)
            .into_iter()
            .find(|p| p.name == name)
            .ok_or_else(|| crate::Error::NotFound(format!("SEED.md has no profile \"{name}\".")))?;
        if self.profile_exists(&name) {
            return Err(crate::Error::Invalid(format!(
                "This vault already has a {} profile.",
                p.title
            )));
        }
        let vault = self.clone().with_agent("seed");
        let mut names = Names::new(&vault);
        let mut items = Vec::new();
        let changes = profile_changes(&p, &mut names, &now_rfc3339(), &mut items)?;
        Ok((p, changes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_real_seed() {
        let ps = parse(SEED);
        let names: Vec<_> = ps.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["main", "ui", "me"]);
        let me = &ps[2];
        let headings: Vec<_> = me.sections.iter().map(|(h, _)| h.as_str()).collect();
        assert_eq!(headings, ["How I work", "How to talk to me"]);
        assert!(me.rules.is_empty());
        let main = &ps[0];
        assert_eq!(main.when, "Every agent reads this first, every session.");
        let headings: Vec<_> = main.sections.iter().map(|(h, _)| h.as_str()).collect();
        assert_eq!(headings, ["How to work", "Ask first"]);
        assert!(main.rules[0].1.starts_with("Inflate plans"));
        // It's for anyone, so it quotes nobody and names nobody's folders.
        let quoted = ps.iter().flat_map(|p| &p.rules).any(|r| r.2.is_some());
        assert!(!quoted && !SEED.contains("Users\\"));
    }

    /// The parts a seed can have, in one of a test's own.
    #[test]
    fn quotes_and_references_are_read() {
        let ps = parse(
            "## UI\n\n**When:** Screens.\n\n### Dislikes\n- Layouts like a notes app. **You said** \"too much like a notes app\" \
             *(screenshot: the first mock)*\n\n### References\n- Approved mock: https://example.com/mock (source in `mock/`)\n",
        );
        let ui = &ps[0];
        // The screenshot notes are dropped: there are no screenshots yet.
        assert!(ui.rules.iter().all(|(_, t, _)| !t.contains("screenshot")));
        let notes = ui
            .rules
            .iter()
            .find(|(_, t, _)| t.contains("notes app"))
            .unwrap();
        assert_eq!(notes.2.as_deref(), Some("too much like a notes app"));
        assert_eq!(ui.references.len(), 1);
        assert_eq!(ui.references[0].0, "Approved mock");
    }
}
