//! Search: a case-insensitive scan of titles and bodies, title matches first.

use serde::Serialize;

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
}
