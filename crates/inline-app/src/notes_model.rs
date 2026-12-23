//! Notes and letters for the app, built only through
//! `inline_core::Vault`. Dates are shown in local time; the files keep UTC.

use std::collections::HashMap;
use std::path::PathBuf;

use inline_core::{LinkList, NoteFilter, NoteSummary, Target, Vault};

use crate::model::{now_unix_secs, parse_rfc3339_secs};
use crate::platform::{self, LocalTime};

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// One row of a title list: what it opens, and its title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleRow {
    /// A note's id.
    pub id: String,
    pub title: String,
}

/// A heading above a title list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleGroup {
    pub heading: String,
    pub rows: Vec<TitleRow>,
}

/// The Notes tab: notes grouped by what they're about, letters by Waiting and Read.
#[derive(Debug, Clone, Default)]
pub struct NotesModel {
    pub notes: Vec<TitleGroup>,
    pub letters: Vec<TitleGroup>,
}

impl NotesModel {
    pub fn load(vault: &Vault) -> Self {
        let mut all = vault.note_list(NoteFilter::All);
        all.reverse(); // newest first
        let titles = Titles::load(vault);

        let mut projects: HashMap<String, Vec<TitleRow>> = HashMap::new();
        let mut profiles: HashMap<String, Vec<TitleRow>> = HashMap::new();
        let mut other = Vec::new();
        let mut waiting = Vec::new();
        let mut read = Vec::new();
        for s in &all {
            let row = TitleRow {
                id: s.id.clone(),
                title: s.title.clone(),
            };
            if s.letter {
                if s.acked_by.is_some() && !s.proposed {
                    read.push(row);
                } else {
                    waiting.push(row);
                }
            } else {
                match &s.home {
                    Some(Target::Project(p)) => projects.entry(p.clone()).or_default().push(row),
                    Some(Target::Profile(p)) => profiles.entry(p.clone()).or_default().push(row),
                    _ => other.push(row),
                }
            }
        }

        let mut notes = Vec::new();
        let mut projects: Vec<(String, Vec<TitleRow>)> = projects.into_iter().collect();
        let mut profiles: Vec<(String, Vec<TitleRow>)> = profiles.into_iter().collect();
        projects.sort_by_key(|(p, _)| titles.project(p).to_lowercase());
        // Profile names sort into tree order: a parent comes just before its children.
        profiles.sort_by(|a, b| profile_order(&a.0, &b.0));
        for (p, rows) in projects {
            notes.push(TitleGroup {
                heading: titles.project(&p),
                rows,
            });
        }
        for (p, rows) in profiles {
            notes.push(TitleGroup {
                heading: titles.profile(&p),
                rows,
            });
        }
        if !other.is_empty() {
            notes.push(TitleGroup {
                heading: "Other".into(),
                rows: other,
            });
        }

        let mut letters = Vec::new();
        for (heading, rows) in [("Waiting", waiting), ("Read", read)] {
            if !rows.is_empty() {
                letters.push(TitleGroup {
                    heading: heading.into(),
                    rows,
                });
            }
        }
        NotesModel { notes, letters }
    }
}

/// A project or profile a note can be about or a letter can go to, for Quick capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub label: String,
    /// `project:<name>` or `profile:<name>`.
    pub about: String,
    pub depth: usize,
}

/// Projects by title, then profiles in tree order.
pub fn places(vault: &Vault) -> Vec<Place> {
    let mut projects: Vec<Place> = vault
        .projects()
        .0
        .into_iter()
        .map(|p| Place {
            label: p.title(),
            about: format!("project:{}", p.name),
            depth: 0,
        })
        .collect();
    projects.sort_by_key(|p| p.label.to_lowercase());
    let mut profiles = vault.profile_names().unwrap_or_default();
    profiles.sort_by(|a, b| profile_order(a, b));
    projects.extend(profiles.into_iter().map(|n| {
        let title = vault.profile_title(&n);
        Place {
            label: title,
            about: format!("profile:{n}"),
            depth: n.matches('/').count(),
        }
    }));
    projects
}

/// How many notes `Add to a note` shows at rest (typing searches every note).
pub const RECENT_NOTES: usize = 8;

/// Every non-letter note, newest first, for `Add to a note`.
pub fn all_notes(vault: &Vault) -> Vec<TitleRow> {
    let mut all = vault.note_list(NoteFilter::All);
    all.reverse();
    all.into_iter()
        .filter(|s| !s.letter)
        .map(|s| TitleRow {
            id: s.id,
            title: s.title,
        })
        .collect()
}

/// Filters notes for `Add to a note`: empty query returns the `limit` newest notes;
/// typing searches every note case-insensitively.
pub fn filter_notes(all: &[TitleRow], query: &str, limit: usize) -> Vec<TitleRow> {
    let q = query.trim().to_lowercase();
    all.iter()
        .filter(|n| q.is_empty() || n.title.to_lowercase().contains(&q))
        .take(limit)
        .cloned()
        .collect()
}

/// `main` first, then by name, which puts each parent before its children.
fn profile_order(a: &str, b: &str) -> std::cmp::Ordering {
    (a != "main", a).cmp(&(b != "main", b))
}

/// Project and profile titles by name, read once.
struct Titles {
    projects: HashMap<String, String>,
    profiles: HashMap<String, String>,
}

impl Titles {
    fn load(vault: &Vault) -> Self {
        let projects = vault
            .projects()
            .0
            .into_iter()
            .map(|p| (p.name.clone(), p.title()))
            .collect();
        let profiles = vault
            .profile_names()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|n| vault.load(&n).ok().map(|p| (n, p.title())))
            .collect();
        Titles { projects, profiles }
    }
    fn project(&self, name: &str) -> String {
        self.projects
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string())
    }
    fn profile(&self, name: &str) -> String {
        self.profiles
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string())
    }
}

/// What a link row opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkOpen {
    /// A note, a rule, a reference or a memory, by id.
    Id(String),
    Profile(String),
    Project(String),
    Url(String),
    File(PathBuf),
    /// Missing: nothing to open.
    Nothing,
}

/// One row under Linked: a link of this thing's own, or something linking to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRow {
    /// The target as typed (`url:…`), unique on the page.
    pub target: String,
    pub title: String,
    pub open: LinkOpen,
    /// A file that isn't where it was.
    pub missing: bool,
    /// For a missing file: the same name found in the project, to relink to.
    pub relink: Option<String>,
    /// Its own link, which `Remove` takes away. Things linking here can't be removed here.
    pub own: bool,
}

impl LinkRow {
    /// The thing's own links, then what links to it, each by its own words.
    pub fn rows(vault: &Vault, list: &LinkList) -> Vec<LinkRow> {
        let mut out: Vec<LinkRow> = list
            .links
            .iter()
            .map(|l| {
                let (title, open) = match &l.to {
                    Target::Id(id) => (label_words(&l.what), LinkOpen::Id(id.clone())),
                    Target::Profile(p) => (vault.profile_title(p), LinkOpen::Profile(p.clone())),
                    Target::Project(p) => (label_words(&l.what), LinkOpen::Project(p.clone())),
                    Target::Url(u) => (url_title(u), LinkOpen::Url(u.clone())),
                    Target::File(_) | Target::ProjectFile { .. } => {
                        let name = file_name(&l.what);
                        if l.missing {
                            (format!("{name} has moved."), LinkOpen::Nothing)
                        } else {
                            (name, LinkOpen::File(PathBuf::from(&l.what)))
                        }
                    }
                };
                LinkRow {
                    target: l.to.to_string(),
                    title,
                    open: if l.missing { LinkOpen::Nothing } else { open },
                    missing: l.missing,
                    relink: l
                        .suggestions
                        .first()
                        .filter(|_| l.to.is_file())
                        .map(|t| t.to_string()),
                    own: true,
                }
            })
            .collect();
        for b in &list.backlinks {
            let open = match &b.from {
                Target::Id(id) => LinkOpen::Id(id.clone()),
                Target::Profile(p) => LinkOpen::Profile(p.clone()),
                Target::Project(p) => LinkOpen::Project(p.clone()),
                _ => LinkOpen::Nothing,
            };
            let target = b.from.to_string();
            if out.iter().any(|r| r.target == target) {
                continue;
            }
            out.push(LinkRow {
                target,
                title: label_words(&b.what),
                open,
                missing: false,
                relink: None,
                own: false,
            });
        }
        out
    }
}

/// The thing's own words from a core label: "Rule in ui: Avoid pills" → "Avoid pills",
/// "Project Inline" → "Inline", "Profile UI" → "UI".
pub fn label_words(label: &str) -> String {
    for prefix in ["Project ", "Profile "] {
        if let Some(rest) = label.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    match label.split_once(": ") {
        Some((_, rest)) => rest.to_string(),
        None => label.to_string(),
    }
}

/// A web address as `host › last part`.
pub fn url_title(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let host = parts.next().unwrap_or(rest);
    let host = host.strip_prefix("www.").unwrap_or(host);
    let parts: Vec<&str> = parts.collect();
    match parts.as_slice() {
        [] => host.to_string(),
        // A bare number (an issue, a pull request) reads better with what it numbers.
        [.., before, last] if last.chars().all(|c| c.is_ascii_digit()) => {
            format!("{host} \u{203a} {before} {last}")
        }
        [.., last] => format!("{host} \u{203a} {last}"),
    }
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .find(|p| !p.is_empty())
        .unwrap_or(path)
        .to_string()
}

/// One part of a note as shown: its local date (none for the text at the top).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartView {
    pub date: Option<String>,
    pub edit_key: inline_core::NotePartKey,
    pub text: String,
    pub images: Vec<PathBuf>,
    /// Voice memos: their label, such as `Voice memo 1:15`, and file.
    pub sounds: Vec<(String, PathBuf)>,
}

/// A note or letter page.
#[derive(Debug, Clone)]
pub struct NotePage {
    pub id: String,
    pub title: String,
    pub letter: bool,
    /// A letter an agent wrote, waiting for you to send it.
    pub proposed: bool,
    pub shared: bool,
    /// A letter some agent has read.
    pub read: bool,
    /// `YYYY-MM-DD`.
    pub remind: Option<String>,
    /// The project or profile it's about: its name, and where it is.
    pub place: Option<(String, Target)>,
    /// The one line under the title, after the place.
    pub line: String,
    pub parts: Vec<PartView>,
    /// The note's whole text, as the page writes it.
    pub body: String,
    pub linked: Vec<LinkRow>,
    /// A letter as agents get it at start.
    pub agent_text: Option<String>,
    pub path: PathBuf,
}

impl NotePage {
    /// Nothing is written in it yet.
    pub fn is_blank(&self) -> bool {
        self.parts.len() <= 1
            && self
                .parts
                .iter()
                .all(|p| p.text.trim().is_empty() && p.images.is_empty() && p.sounds.is_empty())
    }

    pub fn load(vault: &Vault, id: &str) -> Result<Self, String> {
        let _batch = vault.read_batch();
        let note = vault
            .find_note(&format!("id:{id}"))
            .map_err(|e| e.to_string())?;
        let summary = vault
            .summaries(std::slice::from_ref(&note))
            .pop()
            .ok_or_else(|| "That note isn't there any more.".to_string())?;
        let now = local_now();
        let parts = vault
            .note_parts(&note)
            .into_iter()
            .map(|p| PartView {
                date: p
                    .at
                    .as_deref()
                    .and_then(parse_rfc3339_secs)
                    .and_then(platform::local_time)
                    .map(|t| day_and_time(t, now)),
                edit_key: p.edit_key(),
                text: p.text,
                images: p.images,
                sounds: p.sounds.into_iter().map(|s| (s.label, s.path)).collect(),
            })
            .collect();
        let linked = vault
            .link_list(&format!("id:{}", note.id))
            .map(|l| LinkRow::rows(vault, &l))
            .unwrap_or_default();
        let agent_text = summary
            .letter
            // As any agent gets it, not with the app's own name in its ack line.
            .then(|| {
                vault
                    .clone()
                    .with_agent("cli")
                    .letter_agent_text(&format!("id:{}", note.id))
                    .ok()
            })
            .flatten();
        let line = if summary.letter {
            letter_line(vault, &summary, note.by().as_deref(), now)
        } else {
            note_line(vault, &summary)
        };
        let place = (!summary.letter)
            .then(|| about_name(vault, &summary).zip(summary.about.clone()))
            .flatten();
        Ok(NotePage {
            id: summary.id.clone(),
            title: summary.title.clone(),
            letter: summary.letter,
            proposed: summary.proposed,
            shared: summary.shared,
            read: summary.acked_by.is_some(),
            remind: summary.reminds(),
            place,
            line,
            parts,
            body: note.body().to_string(),
            linked,
            agent_text,
            path: PathBuf::from(&summary.path),
        })
    }
}

/// The about's name: a project's or profile's title.
fn about_name(vault: &Vault, s: &NoteSummary) -> Option<String> {
    match s.about.as_ref()? {
        Target::Project(p) => Some(vault.project(p).map(|p| p.title()).unwrap_or(p.clone())),
        Target::Profile(p) => Some(vault.load(p).map(|p| p.title()).unwrap_or(p.clone())),
        _ => None,
    }
}

/// "Only you can see it." beside its place / "About a rule in UI. Agents can find it." /
/// "A loose note. Only you can see it."
fn note_line(vault: &Vault, s: &NoteSummary) -> String {
    let who = if s.shared {
        "Agents can find it."
    } else {
        "Only you can see it."
    };
    let what = match (&s.about, about_name(vault, s)) {
        (None, _) => "A loose note.".to_string(),
        (_, Some(_)) => return who.to_string(),
        (Some(_), None) => {
            let label = s.about_label.clone().unwrap_or_default();
            let kind = ["Rule", "Reference", "Memory", "Note", "Letter"]
                .into_iter()
                .find(|k| label.starts_with(k))
                .unwrap_or("Note")
                .to_lowercase();
            match &s.home {
                Some(Target::Profile(p)) => {
                    let title = vault.load(p).map(|p| p.title()).unwrap_or(p.clone());
                    format!("About a {kind} in {title}.")
                }
                _ => format!("About a {kind}."),
            }
        }
    };
    format!("{what} {who}")
}

/// "To agents in Inline. Not read yet." / "… claude-code read it on 12 Dec." /
/// "claude-code wrote this to agents in Inline. They won't see it until you send it."
fn letter_line(vault: &Vault, s: &NoteSummary, by: Option<&str>, now: Option<LocalTime>) -> String {
    let to = match about_name(vault, s) {
        Some(name) => format!("agents in {name}"),
        None => "agents".to_string(),
    };
    if s.proposed {
        let by = by.filter(|b| !b.is_empty()).unwrap_or("An agent");
        return format!("{by} wrote this to {to}. They won't see it until you send it.");
    }
    match &s.acked_by {
        Some(reader) => {
            let on = s
                .acked_at
                .as_deref()
                .and_then(parse_rfc3339_secs)
                .and_then(platform::local_time)
                .map(|t| format!(" on {}", day(t, now)))
                .unwrap_or_default();
            format!("To {to}. {reader} read it{on}.")
        }
        None => format!("To {to}. Not read yet."),
    }
}

pub fn local_now() -> Option<LocalTime> {
    platform::local_time(now_unix_secs())
}

/// `11 Dec`, with the year when it isn't this year.
pub fn day(t: LocalTime, now: Option<LocalTime>) -> String {
    let month = MONTHS
        .get(usize::from(t.month.saturating_sub(1)))
        .copied()
        .unwrap_or("");
    if now.is_some_and(|n| n.year == t.year) {
        format!("{} {month}", t.day)
    } else {
        format!("{} {month} {}", t.day, t.year)
    }
}

/// `11 Dec, 14:03`.
pub fn day_and_time(t: LocalTime, now: Option<LocalTime>) -> String {
    format!("{}, {:02}:{:02}", day(t, now), t.hour, t.minute)
}

/// Today's local date as `YYYY-MM-DD`, for reminders.
pub fn local_today() -> String {
    let t = local_now();
    match t {
        Some(t) => format!("{:04}-{:02}-{:02}", t.year, t.month, t.day),
        None => {
            let days = (now_unix_secs() / 86_400) as i64;
            civil(days)
        }
    }
}

/// The local date `days` days from today, as `YYYY-MM-DD`.
pub fn local_date_in(days: i64) -> String {
    let today = local_today();
    let parse = |a: usize, b: usize| today.get(a..b).and_then(|s| s.parse::<i64>().ok());
    match (parse(0, 4), parse(5, 7), parse(8, 10)) {
        (Some(y), Some(m), Some(d)) => civil(days_from_civil(y, m, d) + days),
        _ => today,
    }
}

/// A reminder date for a menu: `14 Dec`, with the year when it isn't this year.
/// Now, by the user's clock: `YYYY-MM-DD HH:MM`.
pub fn local_moment() -> String {
    moment_in(0)
}

/// The local day and time so many minutes from now.
pub fn moment_in(minutes: u64) -> String {
    match platform::local_time(now_unix_secs() + minutes * 60) {
        Some(t) => format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            t.year, t.month, t.day, t.hour, t.minute
        ),
        None => local_today(),
    }
}

/// `YYYY-MM-DD` as numbers.
fn ymd(date: &str) -> Option<(i64, i64, i64)> {
    let part = |a: usize, b: usize| date.get(a..b)?.parse::<i64>().ok();
    Some((part(0, 4)?, part(5, 7)?, part(8, 10)?))
}

/// The Monday after this day.
pub fn next_monday(date: &str) -> String {
    let Some((y, m, d)) = ymd(date) else {
        return date.to_string();
    };
    let day = days_from_civil(y, m, d);
    // Day 4 was a Monday.
    civil(day + 7 - (day - 4).rem_euclid(7))
}

/// A time as it was typed, as `HH:MM`: `18:30`, `9`, `930`, `6.30 pm`.
pub fn clock(typed: &str) -> Option<String> {
    let t = typed.trim().to_lowercase();
    let (t, half) = match t.strip_suffix("pm") {
        Some(t) => (t, Some(12)),
        None => match t.strip_suffix("am") {
            Some(t) => (t, Some(0)),
            None => (t.as_str(), None),
        },
    };
    let t = t.trim();
    let digits = |s: &str| !s.is_empty() && s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit());
    let (h, m) = match t.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h, m),
        Some(_) => return None,
        None if t.is_ascii() && (3..=4).contains(&t.len()) => t.split_at(t.len() - 2),
        None => (t, "00"),
    };
    if !digits(h) || !digits(m) {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    let h = match half {
        Some(_) if !(1..=12).contains(&h) => return None,
        Some(add) => h % 12 + add,
        None => h,
    };
    (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"))
}

/// A month to pick a day from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Month {
    year: i64,
    month: i64,
}

impl Month {
    pub fn of(date: &str) -> Month {
        let (year, month, _) = ymd(date).unwrap_or((1970, 1, 1));
        Month { year, month }
    }

    pub fn moved(self, by: i32) -> Month {
        let at = self.year * 12 + self.month - 1 + i64::from(by);
        Month {
            year: at.div_euclid(12),
            month: at.rem_euclid(12) + 1,
        }
    }

    pub fn name(self) -> String {
        let name = FULL.get((self.month - 1) as usize).copied();
        format!("{} {}", name.unwrap_or_default(), self.year)
    }

    pub fn date(self, day: u32) -> String {
        format!("{:04}-{:02}-{day:02}", self.year, self.month)
    }

    fn first(self) -> i64 {
        days_from_civil(self.year, self.month, 1)
    }

    /// How many days of the week come before the first, from Monday.
    pub fn lead(self) -> usize {
        (self.first() - 4).rem_euclid(7) as usize
    }

    pub fn days(self) -> u32 {
        (self.moved(1).first() - self.first()) as u32
    }
}

/// Today in full, such as "Friday, 18 December".
pub fn long_date() -> String {
    match local_now() {
        Some(t) => long_day(i64::from(t.year), i64::from(t.month), i64::from(t.day)),
        None => "Today".into(),
    }
}

const FULL: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn long_day(year: i64, month: i64, day: i64) -> String {
    const DAYS: [&str; 7] = [
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
    ];
    // Day 0 is 1 January 1970, a Thursday.
    let weekday = DAYS[days_from_civil(year, month, day).rem_euclid(7) as usize];
    let month = FULL.get((month - 1) as usize).copied().unwrap_or_default();
    format!("{weekday}, {day} {month}")
}

/// When a reminder comes back, as people say it: `14 Dec`, or `14 Dec, 18:30`.
pub fn remind_label(date: &str) -> String {
    if let Some((day, time)) = date.split_once(' ') {
        return format!("{}, {time}", remind_label(day));
    }
    let parse = |a: usize, b: usize| date.get(a..b).and_then(|s| s.parse::<u16>().ok());
    match (parse(0, 4), parse(5, 7), parse(8, 10)) {
        (Some(year), Some(month), Some(d)) => day(
            LocalTime {
                year,
                month,
                day: d,
                hour: 0,
                minute: 0,
            },
            local_now(),
        ),
        _ => date.to_string(),
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// How many notes about a place show as paper. The rest are a list of names.
pub const PAPERS: usize = 8;

/// A note about a place: its name and how it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paper {
    pub id: String,
    pub title: String,
    pub text: String,
}

/// What's about a project or profile, for the lists under its sheet.
#[derive(Debug, Clone, Default)]
pub struct AboutLists {
    pub letters: Vec<Paper>,
    pub notes: Vec<Paper>,
    pub linked: Vec<LinkRow>,
}

impl AboutLists {
    /// `target` is a project or a profile.
    pub fn load(vault: &Vault, target: &Target) -> Self {
        let _batch = vault.read_batch();
        let found = vault.notes_about(target);
        let mut about = vault.summaries(&found);
        about.reverse();
        let (letters, notes): (Vec<_>, Vec<_>) = about.into_iter().partition(|s| s.letter);
        let rows = |v: Vec<NoteSummary>| {
            v.into_iter()
                .enumerate()
                .map(|(i, s)| Paper {
                    // Only the ones shown as paper need their words.
                    text: (i < PAPERS)
                        .then(|| found.iter().find(|n| n.id == s.id))
                        .flatten()
                        .map(|n| first_words(n.body()))
                        .unwrap_or_default(),
                    id: s.id,
                    title: s.title,
                })
                .collect()
        };
        let linked = vault
            .link_list(&target.to_string())
            .map(|l| LinkRow::rows(vault, &l))
            .unwrap_or_default();
        AboutLists {
            letters: rows(letters),
            notes: rows(notes),
            linked,
        }
    }
}

/// The start of a note as plain words, for its sheet of paper.
pub fn first_words(body: &str) -> String {
    let mut out = String::new();
    for line in body.lines() {
        let line = line.trim();
        if line.starts_with("![") || line.starts_with("```") || line == "---" {
            continue;
        }
        // The words as the note shows them: no marks for bold, italic, code or links.
        let line: String = crate::markdown::spans(line.trim_start_matches(['#', '>', ' ']))
            .into_iter()
            .map(|s| s.text)
            .collect();
        if line.is_empty() && out.ends_with("\n\n") {
            continue;
        }
        out.push_str(&line);
        out.push('\n');
        if out.len() > 420 {
            break;
        }
    }
    out.trim().to_string()
}

/// The words under a card's title: [`first_words`] without a first line that only repeats
/// the title, which a note's title is by default. A one-line note then shows its line once.
pub fn words_under(title: &str, body: &str) -> String {
    let words = first_words(body);
    let (first, rest) = words.split_once('\n').unwrap_or((&words, ""));
    if first.trim() == title.trim() {
        rest.trim().to_string()
    } else {
        words
    }
}

/// Notes about one rule, reference or memory, newest first.
pub fn notes_about_item(vault: &Vault, id: &str) -> Vec<TitleRow> {
    let mut v = vault.summaries(&vault.notes_about(&Target::Id(id.to_string())));
    v.reverse();
    v.into_iter()
        .map(|s| TitleRow {
            id: s.id,
            title: s.title,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_read_as_the_thing_s_own_words() {
        assert_eq!(
            label_words("Rule in ui: Avoid pills: tall ones"),
            "Avoid pills: tall ones"
        );
        assert_eq!(label_words("Project Inline"), "Inline");
        assert_eq!(label_words("Profile UI"), "UI");
        assert_eq!(label_words("Note: Hotkey ideas"), "Hotkey ideas");
        assert_eq!(
            url_title("https://www.github.com/zed-industries/zed/issues/123?x=1"),
            "github.com \u{203a} issues 123"
        );
        assert_eq!(url_title("https://example.com/"), "example.com");
        assert_eq!(
            url_title("https://docs.rs/gpui/latest/gpui/struct.Div.html"),
            "docs.rs \u{203a} struct.Div.html"
        );
        assert_eq!(file_name("C:\\work\\app\\hotkeys.md"), "hotkeys.md");
        assert_eq!(file_name("app/docs/hotkeys.md"), "hotkeys.md");
    }

    #[test]
    fn home_says_the_day_in_full() {
        assert_eq!(long_day(2026, 12, 18), "Friday, 18 December");
        assert_eq!(long_day(2024, 2, 29), "Thursday, 29 February");
        assert_eq!(long_day(1970, 1, 1), "Thursday, 1 January");
    }

    #[test]
    fn dates_read_as_day_and_time() {
        let t = LocalTime {
            year: 2026,
            month: 12,
            day: 11,
            hour: 14,
            minute: 3,
        };
        let now = Some(LocalTime { day: 12, ..t });
        assert_eq!(day_and_time(t, now), "11 Dec, 14:03");
        let last_year = Some(LocalTime { year: 2027, ..t });
        assert_eq!(day_and_time(t, last_year), "11 Dec 2026, 14:03");
        assert_eq!(civil(days_from_civil(2026, 12, 31) + 1), "2027-01-01");
        assert_eq!(civil(days_from_civil(2028, 2, 28) + 1), "2028-02-29");
        assert_eq!(profile_order("main", "a"), std::cmp::Ordering::Less);
        assert_eq!(profile_order("ui", "ui/web"), std::cmp::Ordering::Less);
    }

    #[test]
    fn add_to_note_search_finds_older_notes_past_eight_newest() {
        let notes: Vec<TitleRow> = (0..15)
            .map(|i| TitleRow {
                id: format!("id-{i:02}"),
                title: if i == 14 {
                    "Old shader reference".into()
                } else {
                    format!("Recent note {i}")
                },
            })
            .collect();
        let rest = filter_notes(&notes, "", RECENT_NOTES);
        assert_eq!(rest.len(), RECENT_NOTES);
        assert!(!rest.iter().any(|n| n.id == "id-14"));

        let hits = filter_notes(&notes, "shader", RECENT_NOTES);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "id-14");
    }

    #[test]
    fn a_time_is_read_however_it_was_typed() {
        for (typed, is) in [
            ("18:30", Some("18:30")),
            ("9", Some("09:00")),
            ("930", Some("09:30")),
            ("1830", Some("18:30")),
            ("6.30 pm", Some("18:30")),
            ("12am", Some("00:00")),
            ("12 PM", Some("12:00")),
            ("25:00", None),
            ("9:5", None),
            ("13pm", None),
            ("soon", None),
            ("", None),
            ("\u{e9}\u{e9}", None),
        ] {
            assert_eq!(clock(typed).as_deref(), is, "{typed}");
        }
    }

    #[test]
    fn a_month_starts_on_its_weekday() {
        let dec = Month::of("2026-12-28");
        assert_eq!(
            (dec.name(), dec.lead(), dec.days()),
            ("December 2026".into(), 1, 31)
        );
        let feb = dec.moved(14);
        assert_eq!((feb.name(), feb.days()), ("February 2028".into(), 29));
        assert_eq!(dec.moved(-12).date(5), "2025-12-05");
        assert_eq!(next_monday("2026-12-23"), "2026-12-28");
        assert_eq!(next_monday("2026-12-28"), "2027-01-04");
    }
}
