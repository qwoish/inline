//! The text agents receive. Fixed section order, stable sorting, no timestamps:
//! the same vault always gives the same bytes, so prompt caching works.

use crate::notes::Note;
use crate::util::one_line;
use crate::vault::{Item, Level, Profile};
use crate::{Result, Vault};

/// Memory shows at most this many lines per profile, and references this many in full.
pub const LIST_CAP: usize = 12;
/// References beyond `LIST_CAP` are listed by name, so none is out of sight; past this many
/// search has the rest.
const NAMED_CAP: usize = 60;
/// The heading over the list of profiles in Main.
pub(crate) const PROFILES_PART: &str = "Profiles (load with load_profile)";

impl Vault {
    /// Renders a profile as agents receive it.
    pub fn render(&self, profile: &Profile) -> Result<String> {
        self.render_with_saved(profile, None)
    }

    /// Renders a profile reusing preloaded shared saved pictures when available.
    pub fn render_with_saved(&self, profile: &Profile, saved: Option<&[Note]>) -> Result<String> {
        let mut out = String::new();
        // A child profile's heading carries its parents: `# UI / Roblox`.
        let mut titles = Vec::new();
        let mut prefix = String::new();
        if let Some((parents, _)) = profile.name.rsplit_once('/') {
            for seg in parents.split('/') {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(seg);
                titles.push(match self.load_profile_header(&prefix) {
                    Ok(doc) => one_line(
                        &doc.get_str("title")
                            .unwrap_or_else(|| crate::vault::default_title(&prefix)),
                    ),
                    Err(_) => crate::vault::default_title(&prefix),
                });
            }
        }
        titles.push(one_line(&profile.title()));
        out.push_str(&format!("# {}\n", titles.join(" / ")));
        let when = profile.when();
        if !when.is_empty() {
            out.push_str(&format!("{}\n", one_line(&when)));
        }

        let sections = profile.sections();
        let body = |names: &[&str]| -> Option<String> {
            sections
                .iter()
                .find(|(h, _)| names.iter().any(|n| h.eq_ignore_ascii_case(n)))
                .map(|(_, c)| c.clone())
        };
        let known = [
            "How to work",
            "Skills",
            "Ask first",
            "Ask the user first",
            "Ask me first",
        ];

        // Text before the first heading, if someone wrote some.
        if let Some(intro) = body(&[""]) {
            out.push_str(&format!("\n{intro}\n"));
        }
        push_section(&mut out, "How to work", body(&["How to work"]));

        for level in Level::ORDER {
            let lines: Vec<String> = profile
                .rules
                .iter()
                .filter(|r| !r.is_proposed() && r.level() == Some(level))
                .map(rule_line)
                .collect();
            push_lines(&mut out, level.heading(), &lines);
        }

        push_section(&mut out, "Skills", body(&["Skills"]));
        let skills: Vec<String> = self.skill_lines(&profile.name);
        push_lines(
            &mut out,
            "Skills for this (when one clearly fits, read its file and follow it)",
            &skills.iter().map(|s| format!("- {s}")).collect::<Vec<_>>(),
        );
        push_section(
            &mut out,
            "Ask the user first",
            body(&["Ask first", "Ask the user first", "Ask me first"]),
        );
        for (h, c) in &sections {
            if !h.is_empty() && !known.iter().any(|k| h.eq_ignore_ascii_case(k)) {
                push_section(&mut out, h, Some(c.clone()));
            }
        }

        let refs: Vec<&Item> = profile
            .references
            .iter()
            // A rule's screenshot is reached from the rule's own line.
            .filter(|r| !r.is_proposed() && r.doc.get_str("rule").is_none())
            .collect();
        push_lines(
            &mut out,
            "References (fetch with get)",
            &reference_lines(&refs, &profile.name),
        );
        let mem: Vec<&Item> = profile.memory.iter().filter(|m| !m.is_proposed()).collect();
        push_lines(
            &mut out,
            "Memory",
            &capped(&mem, memory_line, &profile.name),
        );

        if profile.name == "main" && body(&["What to save"]).is_none() {
            push_lines(&mut out, "What to save", &[
                "- Save a useful discovery, a recurring fix, a stated preference, or a decision and its reason.".into(),
                "- Save useful references and project knowledge. Skip secrets, chatter and facts the repo already records.".into(),
                "- Save without asking in the chat: the user accepts or declines it in Inline. What they decline is gone; don't bring it up again.".into(),
            ]);
        }
        let workflows = self.profile_texts(&profile.name, crate::ProfileTextKind::Workflow)?;
        if !workflows.is_empty() {
            out.push_str("\n## Workflows\n");
            for workflow in workflows {
                out.push_str(&format!("\n### {}\n", one_line(&workflow.title)));
                if let Some(when) = workflow.when {
                    out.push_str(&format!("{}\n", one_line(&when)));
                }
                out.push_str(workflow.body.trim());
                out.push('\n');
            }
        }

        let children: Vec<String> = if profile.name == "main" {
            self.profile_names()?
                .into_iter()
                .filter(|n| n != "main" && !n.contains('/'))
                .collect()
        } else {
            profile.children.clone()
        };
        let mut links = Vec::new();
        for child in children {
            let Ok(doc) = self.load_profile_header(&child) else {
                continue;
            };
            let lock = doc.get_list("lock");
            if !lock.is_empty()
                && !lock
                    .iter()
                    .any(|f| crate::util::folder_contains(f, self.cwd()))
            {
                continue;
            }
            if child.contains('/') && !self.visible(&child) {
                continue;
            }
            let when = one_line(&doc.get_str("when").unwrap_or_default());
            links.push(if when.is_empty() {
                format!("- {child}")
            } else {
                format!("- {child}: {when}")
            });
        }
        push_lines(&mut out, PROFILES_PART, &links);
        if profile.name == "main" {
            push_lines(
                &mut out,
                "Plugins (load_plugin for how, run_plugin to run)",
                &self.plugin_lines_for_agents(),
            );
        }
        if let Some(line) = self.photos_agent_line_with_saved(profile, saved) {
            out.push('\n');
            out.push_str(&line);
            out.push('\n');
        }
        Ok(out)
    }
}

fn push_section(out: &mut String, heading: &str, content: Option<String>) {
    if let Some(c) = content
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
    {
        out.push_str(&format!("\n## {heading}\n{c}\n"));
    }
}

fn push_lines(out: &mut String, heading: &str, lines: &[String]) {
    if !lines.is_empty() {
        out.push_str(&format!("\n## {heading}\n"));
        for l in lines {
            out.push_str(l);
            out.push('\n');
        }
    }
}

fn rule_line(rule: &Item) -> String {
    let mut line = format!("- {}", one_line(&rule.text()));
    if let Some(shot) = rule.doc.get_str("screenshot") {
        line.push_str(&format!(" (screenshot: get {shot})"));
    }
    line
}

fn reference_line(r: &Item) -> String {
    let title = one_line(&r.title());
    let summary = one_line(&r.doc.get_str("summary").unwrap_or_default());
    let summary = if r.is_external() && !summary.is_empty() {
        format!("\"{summary}\" (external)")
    } else {
        summary
    };
    let mut line = format!("- {title}");
    if !summary.is_empty() {
        line.push_str(&format!(": {summary}"));
    }
    if let Some(said) = r.doc.get_str("user_said") {
        line.push_str(&format!(" The user: \"{}\"", one_line(&said)));
    }
    line.push_str(&format!(" (get {})", r.id));
    line
}

/// In full: the ones the user wrote about, then the newest, `LIST_CAP` in all. The others by
/// name under them. Both in creation order.
fn reference_lines(refs: &[&Item], profile: &str) -> Vec<String> {
    let mut first: Vec<usize> = (0..refs.len()).rev().collect();
    first.sort_by_key(|i| refs[*i].doc.get_str("user_said").is_none());
    first.truncate(LIST_CAP);
    let (full, named): (Vec<usize>, Vec<usize>) = (0..refs.len()).partition(|i| first.contains(i));
    let mut out: Vec<String> = full.iter().map(|i| reference_line(refs[*i])).collect();
    if named.is_empty() {
        return out;
    }
    out.push("- More in the library, by name:".into());
    let skip = named.len().saturating_sub(NAMED_CAP);
    out.extend(named[skip..].iter().map(|i| {
        let r = refs[*i];
        format!("  - {} (get {})", one_line(&r.title()), r.id)
    }));
    if skip > 0 {
        out.push(format!(
            "  - {skip} more: use search with profile={profile}"
        ));
    }
    out
}

fn memory_line(m: &Item) -> String {
    let title = one_line(&m.title());
    if m.doc.get_str("title").is_some() && !m.text().is_empty() {
        format!("- {title} (get {})", m.id)
    } else {
        format!("- {title}")
    }
}

/// The newest `LIST_CAP` items in creation order, then a pointer to search.
fn capped(items: &[&Item], line: fn(&Item) -> String, profile: &str) -> Vec<String> {
    let skip = items.len().saturating_sub(LIST_CAP);
    let mut out: Vec<String> = items[skip..].iter().map(|i| line(i)).collect();
    if skip > 0 {
        out.push(format!("- {skip} more: use search with profile={profile}"));
    }
    out
}

/// A rough token count (about 4 characters a token), for budgets.
pub fn estimate_tokens(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}
