//! Search: a case-insensitive scan of titles and bodies, title matches first.
//! Agents' search also finds shared notes and letters, never private notes.

use serde::Serialize;

use crate::links::Target;
use crate::util::{one_line, truncate};
use crate::vault::check_profile_name;
use crate::{Result, Vault};

const MAX_HITS: usize = 20;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Hit {
    pub profile: String,
    /// Where it lives: `Dislikes`, `References`, `How to work`, `Profile`...
    pub section: String,
    /// Present for rules, references and memory: pass it to `get`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub text: String,
}

struct Candidate {
    hit: Hit,
    title: String,
    body: String,
}

struct SnapshotEntry {
    order: usize,
    hit: Hit,
    title_low: String,
    body_low: String,
    author_low: String,
}

/// Reusable in-memory search snapshot of all profiles for interactive desktop search.
/// Invalidate and rebuild on vault reload so keystrokes never re-read the filesystem.
pub struct SearchSnapshot {
    entries: Vec<SnapshotEntry>,
}

impl SearchSnapshot {
    /// Runs an interactive query supporting `in:<profile>`, `is:<kind>`, and `by:<agent>`
    /// filters with identical ranking and ordering to [`Vault::search_filtered`].
    pub fn query(&self, raw_query: &str) -> Vec<Hit> {
        let mut in_filter: Option<String> = None;
        let mut is_filter: Option<String> = None;
        let mut by_filter: Option<String> = None;
        let mut terms: Vec<String> = Vec::new();

        for word in raw_query.split_whitespace() {
            let low = word.to_lowercase();
            if let Some(v) = low.strip_prefix("in:").filter(|v| !v.is_empty()) {
                in_filter = Some(v.to_string());
            } else if let Some(v) = low.strip_prefix("is:").filter(|v| !v.is_empty()) {
                is_filter = Some(v.to_string());
            } else if let Some(v) = low.strip_prefix("by:").filter(|v| !v.is_empty()) {
                by_filter = Some(v.to_string());
            } else {
                terms.push(low);
            }
        }

        let mut scored: Vec<(u32, usize, usize, Hit)> = Vec::new();
        for e in &self.entries {
            if let Some(scope) = &in_filter
                && e.hit.profile != *scope
                && !e.hit.profile.starts_with(&format!("{scope}/"))
            {
                continue;
            }
            if let Some(want_by) = &by_filter {
                let norm_author = if e.author_low == "seed" {
                    "you"
                } else {
                    e.author_low.as_str()
                };
                if !norm_author.contains(want_by.as_str())
                    && !e.author_low.contains(want_by.as_str())
                {
                    continue;
                }
            }
            if let Some(want_is) = &is_filter
                && !matches_is_filter(&e.hit.section, want_is)
            {
                continue;
            }
            if !terms
                .iter()
                .all(|w| e.title_low.contains(w) || e.body_low.contains(w))
            {
                continue;
            }
            let in_title = terms
                .iter()
                .filter(|w| e.title_low.contains(w.as_str()))
                .count() as u32;
            let count: usize = terms
                .iter()
                .map(|w| {
                    e.title_low.matches(w.as_str()).count() + e.body_low.matches(w.as_str()).count()
                })
                .sum();
            scored.push((in_title, count, e.order, e.hit.clone()));
        }
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(b.1.cmp(&a.1))
                .then(a.2.cmp(&b.2))
                .then_with(|| a.3.id.cmp(&b.3.id))
        });
        scored.into_iter().take(MAX_HITS).map(|s| s.3).collect()
    }
}

fn profile_snapshot_entries(order: usize, name: &str, p: &crate::Profile) -> Vec<SnapshotEntry> {
    let p_by = p.doc.get_str("by").unwrap_or_default().to_ascii_lowercase();
    let mut out = Vec::new();
    let mut push = |hit: Hit, title: String, body: String, author_low: String| {
        out.push(SnapshotEntry {
            order,
            hit,
            title_low: title.to_lowercase(),
            body_low: body.to_lowercase(),
            author_low,
        });
    };
    push(
        Hit {
            profile: name.to_string(),
            section: "Profile".into(),
            id: None,
            text: format!("{}: {}", p.title(), one_line(&p.when())),
        },
        format!("{} {}", p.title(), name),
        p.when(),
        p_by.clone(),
    );
    for (heading, content) in p.sections() {
        for line in content.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let text = line.trim_start_matches(['-', '*', ' ']).to_string();
            let sec = if heading.is_empty() {
                "Profile".to_string()
            } else {
                heading.clone()
            };
            push(
                Hit {
                    profile: name.to_string(),
                    section: sec,
                    id: None,
                    text: text.clone(),
                },
                String::new(),
                text,
                p_by.clone(),
            );
        }
    }
    for r in &p.rules {
        let text = r.text();
        let extra = [r.doc.get_str("why"), r.doc.get_str("user_said")]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let by = r.doc.get_str("by").unwrap_or_default().to_ascii_lowercase();
        push(
            Hit {
                profile: name.to_string(),
                section: r.level().map(|l| l.heading()).unwrap_or("Rules").into(),
                id: Some(r.id.clone()),
                text: truncate(&text, 160),
            },
            text,
            extra,
            by,
        );
    }
    for (section, items) in [("References", &p.references), ("Memory", &p.memory)] {
        for i in items {
            if i.doc.get_str("rule").is_some() {
                continue;
            }
            let title = i.title();
            let summary = i.doc.get_str("summary").unwrap_or_default();
            let by = i.doc.get_str("by").unwrap_or_default().to_ascii_lowercase();
            push(
                Hit {
                    profile: name.to_string(),
                    section: section.into(),
                    id: Some(i.id.clone()),
                    text: if summary.is_empty() {
                        truncate(&title, 160)
                    } else {
                        truncate(&format!("{title}: {summary}"), 160)
                    },
                },
                title,
                format!("{summary} {}", i.text()),
                by,
            );
        }
    }
    out
}

impl Vault {
    /// Builds an in-memory search snapshot from all profiles (reusable across keystrokes).
    pub fn search_snapshot(&self) -> Result<SearchSnapshot> {
        let names = self.profile_names()?;
        let mut entries = Vec::new();
        for (order, (name, p)) in names.iter().zip(self.load_many(&names)).enumerate() {
            let Ok(p) = p else { continue };
            entries.extend(profile_snapshot_entries(order, name, &p));
        }
        Ok(SearchSnapshot { entries })
    }

    /// Builds an in-memory search snapshot from already-loaded profiles in tree order.
    pub fn search_snapshot_from_profiles(profiles: &[crate::Profile]) -> SearchSnapshot {
        let mut entries = Vec::new();
        for (order, p) in profiles.iter().enumerate() {
            entries.extend(profile_snapshot_entries(order, &p.name, p));
        }
        SearchSnapshot { entries }
    }
    /// Builds the personal desktop search snapshot for live notes, letters and Saved.
    pub fn local_note_search_snapshot(&self) -> SearchSnapshot {
        let entries = self
            .notes()
            .0
            .into_iter()
            .rev()
            .enumerate()
            .filter(|(_, note)| !note.is_archived())
            .map(|(order, note)| {
                let title = note.title();
                let section = match (note.saved_kind(), note.is_letter()) {
                    (Some(crate::SavedKind::Website), _) => "Website",
                    (Some(crate::SavedKind::Picture), _) => "Saved picture",
                    (None, true) => "Letter",
                    _ => "Note",
                };
                let profile = match note.about() {
                    Some(Target::Profile(name)) => name,
                    Some(Target::Project(name)) => format!("project:{name}"),
                    _ => "loose".to_string(),
                };
                SnapshotEntry {
                    order,
                    title_low: title.to_lowercase(),
                    body_low: format!("{}\n{}", note.saved_url().unwrap_or_default(), note.body())
                        .to_lowercase(),
                    author_low: note.by().unwrap_or_default().to_lowercase(),
                    hit: Hit {
                        profile,
                        section: section.into(),
                        id: Some(note.id),
                        text: truncate(&title, 160),
                    },
                }
            })
            .collect();
        SearchSnapshot { entries }
    }

    /// Searches visible profiles. `profile` limits it to that profile and its children.
    pub fn search(&self, query: &str, profile: Option<&str>) -> Result<Vec<Hit>> {
        let scope = profile.map(check_profile_name).transpose()?;
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut scored: Vec<(u32, usize, usize, Hit)> = Vec::new();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let wanted: Vec<(usize, String)> = self
            .profile_names()?
            .into_iter()
            .enumerate()
            .filter(|(_, name)| {
                scope
                    .as_ref()
                    .is_none_or(|s| name == s || name.starts_with(&format!("{s}/")))
                    && self.visible(name)
            })
            .collect();
        let loaded = self.load_many(&wanted.iter().map(|(_, n)| n).collect::<Vec<_>>());
        for ((order, name), p) in wanted.into_iter().zip(loaded) {
            let Ok(p) = p else { continue };
            let mut cands = vec![Candidate {
                hit: Hit {
                    profile: name.clone(),
                    section: "Profile".into(),
                    id: None,
                    text: format!("{}: {}", p.title(), one_line(&p.when())),
                },
                title: format!("{} {}", p.title(), name),
                body: p.when(),
            }];
            for (heading, content) in p.sections() {
                for line in content.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    let text = line.trim_start_matches(['-', '*', ' ']).to_string();
                    cands.push(Candidate {
                        hit: Hit {
                            profile: name.clone(),
                            section: if heading.is_empty() {
                                "Profile".into()
                            } else {
                                heading.clone()
                            },
                            id: None,
                            text: text.clone(),
                        },
                        title: String::new(),
                        body: text,
                    });
                }
            }
            for r in p.rules.iter().filter(|r| !r.is_proposed()) {
                let text = r.text();
                let extra = [r.doc.get_str("why"), r.doc.get_str("user_said")]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" ");
                cands.push(Candidate {
                    hit: Hit {
                        profile: name.clone(),
                        section: r.level().map(|l| l.heading()).unwrap_or("Rules").into(),
                        id: Some(r.id.clone()),
                        text: truncate(&text, 160),
                    },
                    title: text,
                    body: extra,
                });
            }
            for (section, items) in [("References", &p.references), ("Memory", &p.memory)] {
                for i in items.iter().filter(|i| !i.is_proposed()) {
                    let title = i.title();
                    let summary = i.doc.get_str("summary").unwrap_or_default();
                    cands.push(Candidate {
                        hit: Hit {
                            profile: name.clone(),
                            section: section.into(),
                            id: Some(i.id.clone()),
                            text: if summary.is_empty() {
                                truncate(&title, 160)
                            } else {
                                truncate(&format!("{title}: {summary}"), 160)
                            },
                        },
                        title,
                        body: format!("{summary} {}", i.text()),
                    });
                }
            }
            for c in cands {
                let t = c.title.to_lowercase();
                let b = c.body.to_lowercase();
                if !terms.iter().all(|w| t.contains(w) || b.contains(w)) {
                    continue;
                }
                let in_title = terms.iter().filter(|w| t.contains(w.as_str())).count() as u32;
                let count: usize = terms
                    .iter()
                    .map(|w| t.matches(w.as_str()).count() + b.matches(w.as_str()).count())
                    .sum();
                scored.push((in_title, count, order, c.hit));
            }
        }
        // Words belong to no profile, so a search in one leaves them out.
        for s in self.spells().unwrap_or_default() {
            if scope.is_some() || !s.matches(query) {
                continue;
            }
            let title = s.word.to_lowercase();
            let in_title = terms.iter().filter(|w| title.contains(w.as_str())).count() as u32;
            let hit = Hit {
                profile: "loose".into(),
                section: "Spellbook".into(),
                id: Some(s.id),
                text: truncate(&format!("{}: {}", s.word, s.means), 160),
            };
            scored.push((in_title, 1, usize::MAX, hit));
        }
        // Shared notes and letters. Private notes never reach agents.
        let order = usize::MAX;
        for n in self.agent_notes() {
            let about = n.about();
            if let Some(s) = &scope {
                let Some(Target::Profile(p)) = &about else {
                    continue;
                };
                if p != s && !p.starts_with(&format!("{s}/")) {
                    continue;
                }
            }
            let title = n.title();
            let profile = match &about {
                Some(Target::Project(p)) => format!("project:{p}"),
                Some(Target::Profile(p)) => format!("profile:{p}"),
                Some(t @ Target::Id(_)) => {
                    if self.agent_about_label(t).is_some() {
                        t.to_string()
                    } else {
                        "note".into()
                    }
                }
                _ => "loose".into(),
            };
            let c = Candidate {
                hit: Hit {
                    profile,
                    section: if let Some(kind) = n.saved_kind() {
                        match kind {
                            crate::SavedKind::Website => "Website",
                            crate::SavedKind::Picture => "Saved picture",
                        }
                    } else if n.is_letter() {
                        "Letter"
                    } else {
                        "Note"
                    }
                    .into(),
                    id: Some(n.id.clone()),
                    text: truncate(&title, 160),
                },
                title,
                body: format!("{}\n{}", n.saved_url().unwrap_or_default(), n.body()),
            };
            let t = c.title.to_lowercase();
            let b = c.body.to_lowercase();
            if !terms.iter().all(|w| t.contains(w) || b.contains(w)) {
                continue;
            }
            let in_title = terms.iter().filter(|w| t.contains(w.as_str())).count() as u32;
            let count: usize = terms
                .iter()
                .map(|w| t.matches(w.as_str()).count() + b.matches(w.as_str()).count())
                .sum();
            scored.push((in_title, count, order, c.hit));
        }
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(b.1.cmp(&a.1))
                .then(a.2.cmp(&b.2))
                .then_with(|| a.3.id.cmp(&b.3.id))
        });
        let hits: Vec<Hit> = scored.into_iter().take(MAX_HITS).map(|s| s.3).collect();
        self.log_read(
            "search",
            scope.into_iter().collect(),
            Vec::new(),
            Some(query.to_string()),
        );
        Ok(hits)
    }

    /// Interactive app search supporting `in:<profile>`, `is:<kind>`, and `by:<agent>` filters
    ///. Does not write to the read log on every keystroke.
    pub fn search_filtered(&self, raw_query: &str) -> Result<Vec<Hit>> {
        let mut in_filter: Option<String> = None;
        let mut is_filter: Option<String> = None;
        let mut by_filter: Option<String> = None;
        let mut terms: Vec<String> = Vec::new();

        for word in raw_query.split_whitespace() {
            let low = word.to_lowercase();
            if let Some(v) = low.strip_prefix("in:").filter(|v| !v.is_empty()) {
                in_filter = Some(v.to_string());
            } else if let Some(v) = low.strip_prefix("is:").filter(|v| !v.is_empty()) {
                is_filter = Some(v.to_string());
            } else if let Some(v) = low.strip_prefix("by:").filter(|v| !v.is_empty()) {
                by_filter = Some(v.to_string());
            } else {
                terms.push(low);
            }
        }

        let mut scored: Vec<(u32, usize, usize, Hit)> = Vec::new();
        let wanted: Vec<(usize, String)> = self
            .profile_names()?
            .into_iter()
            .enumerate()
            .filter(|(_, name)| {
                in_filter
                    .as_ref()
                    .is_none_or(|scope| name == scope || name.starts_with(&format!("{scope}/")))
            })
            .collect();
        let loaded = self.load_many(&wanted.iter().map(|(_, n)| n).collect::<Vec<_>>());
        for ((order, name), p) in wanted.into_iter().zip(loaded) {
            let Ok(p) = p else { continue };
            let p_by = p.doc.get_str("by").unwrap_or_default().to_ascii_lowercase();
            let mut cands: Vec<(Candidate, String)> = vec![(
                Candidate {
                    hit: Hit {
                        profile: name.clone(),
                        section: "Profile".into(),
                        id: None,
                        text: format!("{}: {}", p.title(), one_line(&p.when())),
                    },
                    title: format!("{} {}", p.title(), name),
                    body: p.when(),
                },
                p_by.clone(),
            )];
            for (heading, content) in p.sections() {
                for line in content.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    let text = line.trim_start_matches(['-', '*', ' ']).to_string();
                    let sec = if heading.is_empty() {
                        "Profile".to_string()
                    } else {
                        heading.clone()
                    };
                    cands.push((
                        Candidate {
                            hit: Hit {
                                profile: name.clone(),
                                section: sec,
                                id: None,
                                text: text.clone(),
                            },
                            title: String::new(),
                            body: text,
                        },
                        p_by.clone(),
                    ));
                }
            }
            for r in &p.rules {
                let text = r.text();
                let extra = [r.doc.get_str("why"), r.doc.get_str("user_said")]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" ");
                let by = r.doc.get_str("by").unwrap_or_default().to_ascii_lowercase();
                cands.push((
                    Candidate {
                        hit: Hit {
                            profile: name.clone(),
                            section: r.level().map(|l| l.heading()).unwrap_or("Rules").into(),
                            id: Some(r.id.clone()),
                            text: truncate(&text, 160),
                        },
                        title: text,
                        body: extra,
                    },
                    by,
                ));
            }
            for (section, items) in [("References", &p.references), ("Memory", &p.memory)] {
                for i in items {
                    if i.doc.get_str("rule").is_some() {
                        continue;
                    }
                    let title = i.title();
                    let summary = i.doc.get_str("summary").unwrap_or_default();
                    let by = i.doc.get_str("by").unwrap_or_default().to_ascii_lowercase();
                    cands.push((
                        Candidate {
                            hit: Hit {
                                profile: name.clone(),
                                section: section.into(),
                                id: Some(i.id.clone()),
                                text: if summary.is_empty() {
                                    truncate(&title, 160)
                                } else {
                                    truncate(&format!("{title}: {summary}"), 160)
                                },
                            },
                            title,
                            body: format!("{summary} {}", i.text()),
                        },
                        by,
                    ));
                }
            }

            for (c, author) in cands {
                if let Some(want_by) = &by_filter {
                    let norm_author = if author == "seed" {
                        "you"
                    } else {
                        author.as_str()
                    };
                    if !norm_author.contains(want_by.as_str()) && !author.contains(want_by.as_str())
                    {
                        continue;
                    }
                }
                if let Some(want_is) = &is_filter
                    && !matches_is_filter(&c.hit.section, want_is)
                {
                    continue;
                }
                let t = c.title.to_lowercase();
                let b = c.body.to_lowercase();
                if !terms.iter().all(|w| t.contains(w) || b.contains(w)) {
                    continue;
                }
                let in_title = terms.iter().filter(|w| t.contains(w.as_str())).count() as u32;
                let count: usize = terms
                    .iter()
                    .map(|w| t.matches(w.as_str()).count() + b.matches(w.as_str()).count())
                    .sum();
                scored.push((in_title, count, order, c.hit));
            }
        }
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(b.1.cmp(&a.1))
                .then(a.2.cmp(&b.2))
                .then_with(|| a.3.id.cmp(&b.3.id))
        });
        Ok(scored.into_iter().take(MAX_HITS).map(|s| s.3).collect())
    }
}

fn matches_is_filter(section: &str, filter: &str) -> bool {
    let sec = section.to_ascii_lowercase();
    match filter {
        "dislike" | "dislikes" | "avoid" => sec == "dislikes",
        "like" | "likes" | "prefer" => sec == "likes",
        "never" => sec == "never",
        "always" => sec == "always",
        "rule" | "rules" => matches!(sec.as_str(), "dislikes" | "likes" | "never" | "always"),
        "ref" | "reference" | "references" => sec == "references",
        "mem" | "memory" => sec == "memory",
        "skill" | "skills" => sec == "skills",
        "profile" | "profiles" => sec == "profile",
        "saved" => matches!(sec.as_str(), "website" | "saved picture"),
        "picture" | "image" => sec == "saved picture",
        other => sec.contains(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AddRule, Level};

    #[test]
    fn search_snapshot_matches_search_filtered_exactly() {
        let tmp = tempfile::tempdir().unwrap();
        let v = Vault::open(tmp.path()).unwrap().with_agent("tester");
        v.add_rule(AddRule {
            profile: "ui".into(),
            level: Level::Avoid,
            text: "Avoid crowded pill clusters.".into(),
            why: Some("They look noisy.".into()),
            user_said: Some("no crowded pills".into()),
            screenshot: None,
        })
        .unwrap();
        v.save_memory("main", "Typography scale", Some("Use 4 sizes only."))
            .unwrap();
        let snap = v.search_snapshot().unwrap();
        for q in [
            "pill",
            "in:ui pill",
            "is:dislike noisy",
            "by:tester typography",
            "by:you",
            "is:memory scale",
            "nonexistent-term",
        ] {
            assert_eq!(
                snap.query(q),
                v.search_filtered(q).unwrap(),
                "mismatch for query: {q}"
            );
        }
    }
}
