//! Declarative plugin UI.
//!
//! A plugin describes what to show as pure data: one sentence for its row on Home, and a tab
//! with a title, a sentence, modes, items and buttons that declare the CLI command they run.
//! Inline draws all of it with its own components, so plugin code
//! never runs inside the app.

#[derive(Debug, Clone)]
pub struct PluginActionSpec {
    pub id: String,
    pub label: String,
    pub command: String,
    /// The main button: only on the one item waiting for you, and the tab's header action.
    pub main: bool,
}

#[derive(Debug, Clone)]
pub struct PluginItemSpec {
    /// Shown as the item's side heading, e.g. `FIX-4`.
    pub label: String,
    pub title: String,
    pub detail: Option<String>,
    /// The one thing waiting for you.
    pub waiting: bool,
    pub actions: Vec<PluginActionSpec>,
}

#[derive(Debug, Clone)]
pub struct PluginViewSpec {
    pub label: String,
    pub items: Vec<PluginItemSpec>,
    /// Said instead of the sheet when there are no items.
    pub empty: String,
}

#[derive(Debug, Clone)]
pub struct PluginTabSpec {
    pub label: String,
    pub subtitle: String,
    pub primary_action: Option<PluginActionSpec>,
    pub views: Vec<PluginViewSpec>,
}

#[derive(Debug, Clone)]
pub struct PluginUiSpec {
    pub id: String,
    pub name: String,
    pub is_sample: bool,
    /// One sentence for the plugin's row on Home.
    pub home_line: String,
    pub tab: Option<PluginTabSpec>,
}

/// The sample **Knock** plugin (only with `--sample-plugins`). `accepted_ids` records sample
/// handoffs taken during the session so the buttons feel live.
pub fn sample_knock_plugin(accepted_ids: &[String]) -> PluginUiSpec {
    let fix_taken = accepted_ids.iter().any(|id| id == "knock-fix-4");

    let fix = PluginItemSpec {
        label: "FIX-4".to_string(),
        title: "Wants the mouse for a UI check in C:\\Work\\shop.".to_string(),
        detail: Some(if fix_taken {
            "You handed it over a moment ago.".to_string()
        } else {
            "Asked by claude-code two minutes ago. About three minutes.".to_string()
        }),
        waiting: !fix_taken,
        actions: if fix_taken {
            Vec::new()
        } else {
            vec![
                PluginActionSpec {
                    id: "knock-fix-4".to_string(),
                    label: "Hand it over".to_string(),
                    command: "knock accept FIX-4".to_string(),
                    main: true,
                },
                PluginActionSpec {
                    id: "knock-fix-4-later".to_string(),
                    label: "Not now".to_string(),
                    command: "knock snooze FIX-4".to_string(),
                    main: false,
                },
            ]
        },
    };
    let ui2 = PluginItemSpec {
        label: "UI-2".to_string(),
        title: "Running visual tests.".to_string(),
        detail: Some("Antigravity, about two thirds done.".to_string()),
        waiting: false,
        actions: Vec::new(),
    };
    let doc1 = PluginItemSpec {
        label: "DOC-1".to_string(),
        title: "Report ready: REPORT.md.".to_string(),
        detail: Some("Finished fourteen minutes ago.".to_string()),
        waiting: false,
        actions: vec![PluginActionSpec {
            id: "knock-doc-1-open".to_string(),
            label: "Open".to_string(),
            command: "knock open DOC-1".to_string(),
            main: false,
        }],
    };

    let recent = vec![
        PluginItemSpec {
            label: "LINT-7".to_string(),
            title: "Ran clippy and the snapshot suite on inline-core.".to_string(),
            detail: Some("codex, eighteen minutes ago.".to_string()),
            waiting: false,
            actions: Vec::new(),
        },
        PluginItemSpec {
            label: "FONT-2".to_string(),
            title: "Removed the serif title font and updated DESIGN.md.".to_string(),
            detail: Some("antigravity, forty minutes ago.".to_string()),
            waiting: false,
            actions: Vec::new(),
        },
    ];

    let commands = [
        (
            "knock send",
            "Hand a task to another running agent, with its context.",
        ),
        (
            "knock accept",
            "Take a waiting handoff and load what it needs.",
        ),
        (
            "knock status",
            "List queued, running and finished handoffs.",
        ),
    ]
    .into_iter()
    .map(|(cmd, what)| PluginItemSpec {
        label: cmd.to_string(),
        title: what.to_string(),
        detail: None,
        waiting: false,
        actions: Vec::new(),
    })
    .collect();

    let home_line = if fix_taken {
        "UI-2 is running visual tests. Nothing is waiting for you.".to_string()
    } else {
        "FIX-4 is waiting for the mouse. It needs about three minutes.".to_string()
    };

    PluginUiSpec {
        id: "knock".to_string(),
        name: "Knock".to_string(),
        is_sample: true,
        home_line,
        tab: Some(PluginTabSpec {
            label: "Knock".to_string(),
            subtitle: "Agents hand work to you, and you hand it back.".to_string(),
            primary_action: Some(PluginActionSpec {
                id: "knock-send".to_string(),
                label: "New handoff".to_string(),
                command: "knock send".to_string(),
                main: true,
            }),
            views: vec![
                PluginViewSpec {
                    label: "Queue".to_string(),
                    items: vec![fix, ui2, doc1],
                    empty: "Nothing queued.".to_string(),
                },
                PluginViewSpec {
                    label: "Recent".to_string(),
                    items: recent,
                    empty: "Nothing finished yet.".to_string(),
                },
                PluginViewSpec {
                    label: "Commands".to_string(),
                    items: commands,
                    empty: String::new(),
                },
            ],
        }),
    }
}
