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

impl Vault {
    /// Searches visible profiles. `profile` limits it to that profile and its children.
    pub fn search(&self, query: &str, profile: Option<&str>) -> Result<Vec<Hit>> {
        let scope = profile.map(check_profile_name).transpose()?;
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut scored: Vec<(u32, usize, usize, Hit)> = Vec::new();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        for (order, name) in self.profile_names()?.into_iter().enumerate() {
            if let Some(s) = &scope
                && name != *s
                && !name.starts_with(&format!("{s}/"))
            {
                continue;
            }
            if !self.visible(&name) {
                continue;
            }
            let Ok(p) = self.load(&name) else { continue };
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
                    section: if n.is_letter() { "Letter" } else { "Note" }.into(),
                    id: Some(n.id.clone()),
                    text: truncate(&title, 160),
                },
                title,
                body: n.body().to_string(),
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
            let low = word.to_ascii_lowercase();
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
        for (order, name) in self.profile_names()?.into_iter().enumerate() {
            if let Some(scope) = &in_filter
                && name != *scope
                && !name.starts_with(&format!("{scope}/"))
            {
                continue;
            }
            let Ok(p) = self.load(&name) else { continue };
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
        other => sec.contains(other),
    }
}
