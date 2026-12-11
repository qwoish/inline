//! Declarative plugin UI schema.
//!
//! A plugin describes what to show as pure data (a top-bar tab, an optional section on Home,
//! rows, status text, and buttons declaring the CLI command they run). Inline renders all of it
//! with its own design tokens and components, so plugin code never runs inside the app.

use crate::components::ActionTone;

#[derive(Debug, Clone)]
pub struct PluginActionSpec {
    pub id: String,
    pub label: String,
    pub command: String,
    pub tone: ActionTone,
}

#[derive(Debug, Clone)]
pub struct PluginRowSpec {
    pub id: String,
    pub lead_code: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub status: Option<String>,
    pub attention: bool,
    pub actions: Vec<PluginActionSpec>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginSectionStyle {
    /// Tactile ruled `raised` surface for interactive queues and actionable items.
    RuledSurface,
    /// Calm reading rows directly on `bg` for history and command reference.
    PlainRows,
}

#[derive(Debug, Clone)]
pub struct PluginSectionSpec {
    pub heading: String,
    pub style: PluginSectionStyle,
    pub rows: Vec<PluginRowSpec>,
}

#[derive(Debug, Clone)]
pub struct PluginTabSpec {
    pub label: String,
    pub subtitle: String,
    pub primary_action: Option<PluginActionSpec>,
    pub notice_sentence: Option<String>,
    pub notice_action: Option<PluginActionSpec>,
    pub sections: Vec<PluginSectionSpec>,
}

#[derive(Debug, Clone)]
pub struct PluginUiSpec {
    pub id: String,
    pub name: String,
    pub command: String,
    pub is_sample: bool,
    pub tab: Option<PluginTabSpec>,
    pub home_section: Option<PluginSectionSpec>,
}

impl PluginUiSpec {
    pub fn has_attention(&self) -> bool {
        let home_attn = self
            .home_section
            .as_ref()
            .is_some_and(|s| s.rows.iter().any(|r| r.attention));
        let tab_attn = self.tab.as_ref().is_some_and(|t| {
            t.notice_sentence.is_some()
                || t.sections
                    .iter()
                    .any(|s| s.rows.iter().any(|r| r.attention))
        });
        home_attn || tab_attn
    }
}

/// Builds the sample **Knock** plugin UI spec (enabled only behind `--sample-plugins`).
/// `accepted_ids` tracks sample handoffs accepted during the session so buttons feel live.
pub fn sample_knock_plugin(accepted_ids: &[String]) -> PluginUiSpec {
    let job1_accepted = accepted_ids.iter().any(|id| id == "knock-job-1");
    let job2_accepted = accepted_ids.iter().any(|id| id == "knock-job-2");

    let job1_row = PluginRowSpec {
        id: "knock-job-1".to_string(),
        lead_code: None,
        title: "Verify top-bar drag and hotkey toggle on Windows".to_string(),
        detail: Some("claude-code → antigravity · 4m ago".to_string()),
        status: Some(if job1_accepted {
            "Accepted".to_string()
        } else {
            "Waiting".to_string()
        }),
        attention: !job1_accepted,
        actions: if job1_accepted {
            Vec::new()
        } else {
            vec![PluginActionSpec {
                id: "knock-job-1".to_string(),
                label: "Accept".to_string(),
                command: "knock accept 01J9K4M2".to_string(),
                tone: ActionTone::Accent,
            }]
        },
    };

    let job2_row = PluginRowSpec {
        id: "knock-job-2".to_string(),
        lead_code: None,
        title: "Check 150% and 200% scaling across Settings and Search".to_string(),
        detail: Some("codex → ui · queued 11m ago".to_string()),
        status: Some(if job2_accepted {
            "Accepted".to_string()
        } else {
            "Queued".to_string()
        }),
        attention: false,
        actions: if job2_accepted {
            Vec::new()
        } else {
            vec![PluginActionSpec {
                id: "knock-job-2".to_string(),
                label: "Accept".to_string(),
                command: "knock accept 01J9K3R8".to_string(),
                tone: ActionTone::Muted,
            }]
        },
    };

    let done_row = PluginRowSpec {
        id: "knock-done-1".to_string(),
        lead_code: None,
        title: "Run clippy and snapshot suite on inline-core".to_string(),
        detail: Some("codex · 18m ago".to_string()),
        status: Some("Done".to_string()),
        attention: false,
        actions: Vec::new(),
    };

    let done_row_2 = PluginRowSpec {
        id: "knock-done-2".to_string(),
        lead_code: None,
        title: "Remove serif font token and update DESIGN.md".to_string(),
        detail: Some("antigravity · 42m ago".to_string()),
        status: Some("Done".to_string()),
        attention: false,
        actions: Vec::new(),
    };

    let home_section = PluginSectionSpec {
        heading: "Knock".to_string(),
        style: PluginSectionStyle::RuledSurface,
        rows: vec![job1_row.clone(), done_row.clone()],
    };

    let tab = PluginTabSpec {
        label: "Knock".to_string(),
        subtitle: "Jobs, queues and handoffs between running agents.".to_string(),
        primary_action: Some(PluginActionSpec {
            id: "knock-send".to_string(),
            label: "New handoff".to_string(),
            command: "knock send".to_string(),
            tone: ActionTone::Muted,
        }),
        notice_sentence: (!job1_accepted)
            .then(|| "claude-code handed off 1 job 4m ago.".to_string()),
        notice_action: (!job1_accepted).then(|| PluginActionSpec {
            id: "knock-job-1".to_string(),
            label: "Accept".to_string(),
            command: "knock accept 01J9K4M2".to_string(),
            tone: ActionTone::Accent,
        }),
        sections: vec![
            PluginSectionSpec {
                heading: "Queue".to_string(),
                style: PluginSectionStyle::RuledSurface,
                rows: vec![job1_row, job2_row],
            },
            PluginSectionSpec {
                heading: "Recent".to_string(),
                style: PluginSectionStyle::PlainRows,
                rows: vec![done_row, done_row_2],
            },
            PluginSectionSpec {
                heading: "Commands".to_string(),
                style: PluginSectionStyle::PlainRows,
                rows: vec![
                    PluginRowSpec {
                        id: "cmd-send".to_string(),
                        lead_code: Some("knock send".to_string()),
                        title: "Hand a task off to another running agent with context.".to_string(),
                        detail: None,
                        status: None,
                        attention: false,
                        actions: Vec::new(),
                    },
                    PluginRowSpec {
                        id: "cmd-accept".to_string(),
                        lead_code: Some("knock accept".to_string()),
                        title: "Claim a waiting handoff and load its acceptance criteria."
                            .to_string(),
                        detail: None,
                        status: None,
                        attention: false,
                        actions: Vec::new(),
                    },
                    PluginRowSpec {
                        id: "cmd-status".to_string(),
                        lead_code: Some("knock status".to_string()),
                        title: "List queued, running, and completed agent handoffs.".to_string(),
                        detail: None,
                        status: None,
                        attention: false,
                        actions: Vec::new(),
                    },
                ],
            },
        ],
    };

    PluginUiSpec {
        id: "knock".to_string(),
        name: "Knock".to_string(),
        command: "knock".to_string(),
        is_sample: true,
        tab: Some(tab),
        home_section: Some(home_section),
    }
}
