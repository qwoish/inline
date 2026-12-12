//! The plan check: plain text rules run when a plan arrives for review. No AI.
//! Each flag quotes its line and names the Main rule it breaks.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flag {
    /// estimate, dependency, tests, mock, stages or done_when.
    pub check: String,
    /// The side heading: "Estimate", "New crate".
    pub label: String,
    /// 1-based line in the plan; 0 when the flag is about the whole plan.
    pub line: usize,
    /// The line as written, without its list marker.
    pub quote: String,
    /// The Main rule, in one sentence, and what's missing.
    pub rule: String,
}

fn re(p: &str) -> Regex {
    Regex::new(p).unwrap_or_else(|e| panic!("{e}"))
}

const NUM: &str = r"(?:\d+(?:\.\d+)?|an?|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|a few|a couple(?: of)?|several|half an?|a half)";

static ESTIMATE: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r"(?i)(?P<pre>\b\w+\s+)?\b{NUM}(?:\s*(?:-|–|to|or)\s*{NUM})?[\s-]*(?:more\s+)?(?:hours?|hrs?|days?|weeks?|months?|sprints?)\b(?P<post>\s+(?:ago|old))?"
    ))
});
static SCHEDULE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)^\W*(?:day|week|month|sprint)\s+\d+\b|\bETA\b|\bman-?(?:hours|days|weeks|months)\b")
});
/// Words before a number of days that make it a frequency or an age, not an estimate.
const NOT_ESTIMATE: [&str; 9] = [
    "per", "every", "each", "once", "twice", "for", "after", "than", "last",
];

static DEP_TOOL: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:cargo add|npm (?:i|install)|pnpm add|yarn add|pip install|go get|dotnet add package|winget install|choco install)\b",
    )
});
static DEP_PHRASE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:new|add|adds|adding|introduce|introduces|use|uses|using|with|pull in|bring in|adopt|switch to|depend on)\b[^.;]{0,48}?\b(?P<what>crates?|dependency|dependencies|package|library|framework|service|daemon|database|server process)\b",
    )
});
static DATABASE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:sqlite|postgres(?:ql)?|mysql|mariadb|redis|mongo(?:db)?|elasticsearch|kafka|rabbitmq|dynamodb|supabase|firebase)\b",
    )
});
static NEGATED: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)\b(?:no|not|without|never|don't|do not|avoid|instead of|rather than|nor|zero)\b")
});
static ASKED: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\bask(?:ed|ing)?\b(?:\s+\w+){0,3}\s+(?:first|before)\b|\bask(?:ed|ing)? (?:the user|you|me)\b|\bwith your (?:ok|okay|yes|approval)\b|\bif you (?:agree|approve|say yes)\b|\b(?:user|your)(?:'s)? (?:approval|ok|go-ahead)\b|\bapproved by\b",
    )
});
static TESTS: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)\btest(?:s|ing|ed)?\b|\bclippy\b|\bpytest\b|\bjest\b|\bvitest\b|\bplaywright\b")
});
static UI: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b(?:ui|user interface|screens?|pages?|windows?|buttons?|layouts?|css|html|components?|dialogs?|panels?|front-?end|styling|restyle|redesign|visual)\b",
    )
});
static MOCK: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\bmock(?:s|ed|ing|up|ups|-up|-ups)?\b|\bprototype\b|\bwireframes?\b|\bsketch(?:es)?\b|\bcomp\b",
    )
});
static STAGE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)^\s{0,3}(?:#{1,6}\s*|\*\*\s*)?(?:stage|phase|milestone|part)\s+[\w.]+\b")
});
static DONE_WHEN: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\bdone when\b|\bdone:|\bfinished when\b|\bexit criteria\b|\bacceptance criteria\b|\bdefinition of done\b|\bcomplete when\b",
    )
});
static LIST_MARKER: LazyLock<Regex> =
    LazyLock::new(|| re(r"^\s*(?:[-*+]|\d+[.)])\s+(?:\[[ xX]\]\s+)?"));

/// A line as quoted in a flag: no list marker, no heading marks, trimmed.
fn quoted(line: &str) -> String {
    let l = LIST_MARKER.replace(line, "");
    l.trim()
        .trim_start_matches('#')
        .trim()
        .trim_matches('*')
        .trim()
        .to_string()
}

const RULE_ESTIMATE: &str = "Main: never give time estimates in hours, days, weeks or months.";
const RULE_ASK: &str = "Main: ask first before adding a new service, database or major dependency. Nothing in the plan says it asked.";
const RULE_TESTS: &str =
    "Main: run it, or its tests, before saying it's done. No step in the plan runs the tests.";
const RULE_MOCK: &str =
    "Main: for anything visual, make a quick HTML mock and get a yes first. No step makes a mock.";
const RULE_DONE: &str = "Main: plan in short stages that each end in something usable. This one doesn't say when it's done.";

/// Runs every check on a plan's text.
pub fn check_plan(text: &str) -> Vec<Flag> {
    // Lines with their numbers, outside fenced code.
    let mut lines: Vec<(usize, &str)> = Vec::new();
    let mut fenced = false;
    for (i, l) in text.lines().enumerate() {
        let t = l.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if !fenced && !t.is_empty() {
            lines.push((i + 1, l));
        }
    }
    let mut flags = Vec::new();
    let flag = |check: &str, label: &str, line: usize, raw: &str, rule: String| Flag {
        check: check.into(),
        label: label.into(),
        line,
        quote: quoted(raw),
        rule,
    };

    // Time estimates.
    for (n, l) in &lines {
        let estimate = ESTIMATE.captures_iter(l).any(|c| {
            let pre = c
                .name("pre")
                .map(|m| m.as_str().trim().to_ascii_lowercase())
                .unwrap_or_default();
            c.name("post").is_none() && !NOT_ESTIMATE.contains(&pre.as_str())
        });
        if estimate || SCHEDULE.is_match(l) {
            flags.push(flag("estimate", "Estimate", *n, l, RULE_ESTIMATE.into()));
        }
    }

    // A new dependency, service or database with no ask-first nearby.
    for (idx, (n, l)) in lines.iter().enumerate() {
        let what = if DEP_TOOL.is_match(l) {
            Some("dependency".to_string())
        } else if let Some(c) = DEP_PHRASE.captures(l) {
            c.name("what").map(|m| m.as_str().to_ascii_lowercase())
        } else if DATABASE.is_match(l) {
            Some("database".to_string())
        } else {
            None
        };
        let Some(what) = what else { continue };
        if NEGATED.is_match(l) {
            continue;
        }
        let next = lines.get(idx + 1).map(|(_, l)| *l).unwrap_or("");
        if ASKED.is_match(l) || ASKED.is_match(next) {
            continue;
        }
        let label = match what.as_str() {
            "crate" | "crates" => "New crate",
            "database" => "New database",
            "service" | "daemon" | "server process" => "New service",
            _ => "New dependency",
        };
        flags.push(flag("dependency", label, *n, l, RULE_ASK.into()));
    }

    // No step runs the tests.
    if !lines.is_empty() && !lines.iter().any(|(_, l)| TESTS.is_match(l)) {
        let (n, l) = lines
            .iter()
            .rev()
            .find(|(_, l)| LIST_MARKER.is_match(l))
            .or(lines.last())
            .copied()
            .unwrap_or((0, ""));
        flags.push(flag("tests", "No tests", n, l, RULE_TESTS.into()));
    }

    // UI work with no mock step.
    if !lines.iter().any(|(_, l)| MOCK.is_match(l))
        && let Some((n, l)) = lines.iter().find(|(_, l)| UI.is_match(l))
    {
        flags.push(flag("mock", "No mock", *n, l, RULE_MOCK.into()));
    }

    // Stages: more than five, or one with no "done when".
    let stages: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, (_, l))| STAGE.is_match(l))
        .map(|(i, _)| i)
        .collect();
    if stages.len() > 5 {
        let (n, l) = lines[stages[5]];
        flags.push(flag(
            "stages",
            "Too many stages",
            n,
            l,
            format!(
                "Main: plan in short stages, and don't inflate plans. This plan has {}; five is the most.",
                stages.len()
            ),
        ));
    }
    if stages.is_empty() {
        if !lines.is_empty() && !lines.iter().any(|(_, l)| DONE_WHEN.is_match(l)) {
            let (n, l) = lines[0];
            flags.push(flag("done_when", "No done when", n, l, RULE_DONE.into()));
        }
    } else {
        for (k, &start) in stages.iter().enumerate() {
            let end = stages.get(k + 1).copied().unwrap_or(lines.len());
            if !lines[start..end].iter().any(|(_, l)| DONE_WHEN.is_match(l)) {
                let (n, l) = lines[start];
                flags.push(flag("done_when", "No done when", n, l, RULE_DONE.into()));
            }
        }
    }
    flags.sort_by_key(|f| (f.line == 0, f.line));
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checks(text: &str) -> Vec<(String, String)> {
        check_plan(text)
            .into_iter()
            .map(|f| (f.check, f.quote))
            .collect()
    }

    const GOOD: &str = "# Stage 3: projects and the account check\n\n1. Read projects/*.md; match a session by folder, then by the repo's remote URL.\n2. Parse .git/config and ~/.gitconfig by hand, with no new crate.\n3. Add the account check to inl start, after Main and the project lines.\n4. Make an HTML mock of the project page and get a yes before building it.\n5. Build the project page and Needs you on Home from the approved mock.\n6. Run cargo fmt, clippy and the tests; screenshots in Day and Night.\n\nDone when a wrong-account repo warns at session start with the fix commands.\n";

    #[test]
    fn a_good_plan_has_no_flags() {
        assert_eq!(checks(GOOD), []);
    }

    #[test]
    fn the_mock_plan_gets_its_two_flags() {
        let bad = "# Stage 3: projects and the account check\n1. Read projects/*.md; match a session by folder, then by the repo's remote URL.\n2. Parse .git/config and ~/.gitconfig with the gix-config crate.\n3. Add the account check to inl start, after Main and the project lines.\n4. The project page and Needs you on Home, from the approved mock.\n5. Run fmt, clippy and the tests; screenshots in Day and Night.\n6. This should take about two days.\n\nDone when a wrong-account repo warns at session start with the fix commands.\n";
        let f = check_plan(bad);
        assert_eq!(
            f.iter()
                .map(|f| (f.label.as_str(), f.line))
                .collect::<Vec<_>>(),
            [("New crate", 3), ("Estimate", 7)]
        );
        assert_eq!(f[1].quote, "This should take about two days.");
        assert!(f[1].rule.starts_with("Main: never give time estimates"));
    }

    #[test]
    fn estimates() {
        for line in [
            "It will take 3-4 weeks.",
            "Roughly a couple of days for the UI.",
            "Week 1: the core.",
            "ETA: Friday",
            "Phase two takes a month or two.",
            "About 6 hours of work.",
        ] {
            let found = checks(&format!("{line}\nRun the tests.\nDone when it works.\n"));
            assert!(found.iter().any(|(c, _)| c == "estimate"), "missed: {line}");
        }
        for line in [
            "Logs are kept for 30 days.",
            "Cancel after 30 seconds.",
            "Rotate the cache every two weeks.",
            "A snapshot from 3 days ago.",
            "Show reminders once a day.",
        ] {
            let found = checks(&format!("{line}\nRun the tests.\nDone when it works.\n"));
            assert!(
                !found.iter().any(|(c, _)| c == "estimate"),
                "false flag: {line}"
            );
        }
    }

    #[test]
    fn dependencies_need_an_ask_first() {
        let flagged = |line: &str| {
            checks(&format!("{line}\nRun the tests.\nDone when it works.\n"))
                .iter()
                .any(|(c, _)| c == "dependency")
        };
        assert!(flagged("Store reviews in SQLite."));
        assert!(flagged("Run cargo add gix-config."));
        assert!(flagged("Add a background service that watches the vault."));
        assert!(flagged("Use the notify-rust library for toasts."));
        assert!(!flagged("No database: files are the only storage."));
        assert!(!flagged("Add the toml crate, if you agree."));
        assert!(!flagged("Without a new crate, parse it by hand."));
        assert!(!checks("Add the regex crate.\nI'll ask you first before adding it.\nRun the tests.\nDone when ok.\n")
            .iter()
            .any(|(c, _)| c == "dependency"));
    }

    #[test]
    fn missing_tests_mock_and_done_when() {
        let f = checks("Restyle the settings page with a new layout.\n- Ship it.\n");
        let kinds: Vec<&str> = f.iter().map(|(c, _)| c.as_str()).collect();
        assert_eq!(kinds, ["mock", "done_when", "tests"]);
        assert_eq!(f[2].1, "Ship it.");
    }

    #[test]
    fn stages() {
        let mut plan = String::new();
        for i in 1..=7 {
            plan.push_str(&format!(
                "## Stage {i}\n- Build part {i} and run the tests.\n"
            ));
            if i != 3 {
                plan.push_str("Done when it works.\n");
            }
        }
        let f = check_plan(&plan);
        assert!(
            f.iter()
                .any(|f| f.check == "stages" && f.quote == "Stage 6")
        );
        let no_done: Vec<&str> = f
            .iter()
            .filter(|f| f.check == "done_when")
            .map(|f| f.quote.as_str())
            .collect();
        assert_eq!(no_done, ["Stage 3"]);
    }

    #[test]
    fn code_fences_are_skipped() {
        let f =
            checks("Run the tests.\n```\nsleep for 2 days\ncargo add serde\n```\nDone when ok.\n");
        assert_eq!(f, []);
    }
}
