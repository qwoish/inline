//! Notes: `notes/<slug>.md`, with images in `notes/<slug>/`. A note is about a
//! project, a profile or an item, or about nothing (a loose note). Notes are private:
//! agents see one only when it's shared (`share: agents`) or a letter.
//!
//! A letter is a note with `for: agents` about a project or a profile. It's shown at
//! every start in that project, or every load of that profile, until an agent
//! acknowledges it with `inl ack <id>`. Claude Code's start hook also fires on
//! `/compact`, resume and fork, so "shown once" would lose letters; reading stays
//! read-only and only `ack` writes.

use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use crate::frontmatter::Doc;
use crate::links::{Holder, Link, Target, doc_links};
pub use crate::notes_index::ReadBatchGuard;
pub(crate) use crate::notes_index::{
    META_FLAG_ABOUT, META_FLAG_ARCHIVED, META_FLAG_FOR, META_FLAG_LINKS, META_FLAG_REMIND,
    META_FLAG_SAVED, META_FLAG_SHARE, clear_read_batch, parse_note, read_batch_items,
};
use crate::ops::{ImageInput, Names, item_doc};
use crate::store::{Change, sha256_hex};
use crate::util::{inside_the_vault, new_id, now_rfc3339, one_line, slug, truncate};
use crate::{Error, Result, Saved, Vault};

pub const NOTES_DIR: &str = "notes";

/// About how long one letter may be in `start` and `load_profile` text.
pub const LETTER_CHARS: usize = 1_500;
/// The most `start` text may hold with its letters. Claude Code takes 10,000 characters
/// from a start hook, and the hook adds its own first lines.
pub const START_CHARS: usize = 9_000;

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// The first `max` characters of `text`, ending at a line break, or else a space, in the
/// second half when there is one, then "…".
fn cut_text(text: &str, max: usize) -> String {
    if chars(text) <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    // A whole line reads best; else a whole word, marked as cut.
    if let Some(i) = cut.rfind('\n').filter(|i| *i > cut.len() / 2) {
        return cut[..i].trim_end().to_string();
    }
    let kept = match cut.rfind(' ').filter(|i| *i > cut.len() / 2) {
        Some(i) => &cut[..i],
        None => &cut[..],
    };
    format!("{}…", kept.trim_end())
}

/// Letters that didn't fit in `start`, one line each, within `room` characters, and
/// whether every one of them is listed.
fn more_letters_text(rest: &[Note], room: usize) -> (String, bool) {
    let n = rest.len();
    let word = crate::count_word(n);
    let mut first = word.chars();
    let word = match first.next() {
        Some(c) => c.to_uppercase().collect::<String>() + first.as_str(),
        None => word,
    };
    let mut out = format!(
        "# More letters\n{word} more {} for agents here didn't fit at start. Read each with `inl get <id>` (or the MCP tool get), then acknowledge it as it says.\n",
        if n == 1 { "letter" } else { "letters" }
    );
    for (i, l) in rest.iter().enumerate() {
        let line = format!("- {} ({})\n", truncate(&l.title(), 80), l.id);
        let left = n - i - 1;
        let tail = if left > 0 {
            format!("- and {left} more: `inl note list --letters` lists them.\n")
        } else {
            String::new()
        };
        if chars(&out) + chars(&line) + chars(&tail) > room && i > 0 {
            out.push_str(&format!(
                "- and {} more: `inl note list --letters` lists them.\n",
                n - i
            ));
            return (out, false);
        }
        out.push_str(&line);
    }
    (out, true)
}

/// The text as a note's file keeps it: no trailing blank lines, one newline at the end, and
/// nothing at all when it's empty.
pub fn note_text_as_saved(text: &str) -> String {
    let t = text.trim_end();
    if t.is_empty() {
        String::new()
    } else {
        format!("{t}\n")
    }
}

/// What [`Vault::write_note_body`] did.
#[derive(Debug, Clone)]
pub struct BodyWrite {
    pub saved: Saved,
    /// The note's text on disk now.
    pub body: String,
    pub how: BodyHow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyHow {
    /// Yours, as written.
    Plain,
    /// Something was added at the end meanwhile: it went under yours. What was added, for the
    /// editor to put under its text.
    UnderYours(String),
    /// It had changed some other way: yours was written over it.
    Over,
}

#[derive(Debug, Clone)]
pub struct Note {
    pub id: String,
    /// The file name without `.md`; images sit in `notes/<name>/`.
    pub name: String,
    /// `notes/<name>.md`.
    pub rel: String,
    pub doc: Doc,
}

impl Note {
    pub fn title(&self) -> String {
        self.doc
            .get_str("title")
            .map(|t| one_line(&t))
            .unwrap_or_else(|| {
                self.doc
                    .body
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .map(|l| truncate(l.trim_start_matches(['#', ' ']), 60))
                    .unwrap_or_else(|| self.name.clone())
            })
    }
    pub fn body(&self) -> &str {
        &self.doc.body
    }
    /// What the note is about: `project:`, `profile:` or `id:`. None for a loose note.
    pub fn about(&self) -> Option<Target> {
        self.doc
            .get_str("about")
            .and_then(|a| Target::parse(&a).ok())
    }
    pub fn is_letter(&self) -> bool {
        self.doc
            .get_str("for")
            .is_some_and(|f| f.trim().eq_ignore_ascii_case("agents"))
    }
    pub fn is_shared(&self) -> bool {
        self.doc.get_str("share").is_some_and(|s| {
            let s = s.trim().to_ascii_lowercase();
            s == "agents" || s == "true"
        })
    }
    /// Agents may see it: it's not archived or proposed, and it's either a letter or shared.
    pub fn agents_see(&self) -> bool {
        !self.is_archived() && !self.is_proposed() && (self.is_letter() || self.is_shared())
    }
    /// Put away: off every list and out of agents' reach, until it's brought back.
    /// Kept at the top of the notes list (`pinned: true`).
    pub fn is_pinned(&self) -> bool {
        self.doc
            .get_str("pinned")
            .is_some_and(|p| p.trim().eq_ignore_ascii_case("true"))
    }

    pub fn is_archived(&self) -> bool {
        self.doc.get_str("archived").is_some_and(|a| {
            let a = a.trim().to_ascii_lowercase();
            !a.is_empty() && a != "false"
        })
    }
    /// `YYYY-MM-DD`, when it should come back to the user.
    pub fn remind(&self) -> Option<String> {
        self.doc.get_str("remind").map(|r| r.trim().to_string())
    }
    /// `HH:MM` on that day, by the user's own clock, when a time was asked for too.
    pub fn remind_at(&self) -> Option<String> {
        self.doc.get_str("remind_at").map(|r| r.trim().to_string())
    }
    /// The day, or the day and the time: `2026-12-20` or `2026-12-20 18:30`.
    pub fn reminds(&self) -> Option<String> {
        joined(self.remind()?, self.remind_at())
    }
    pub fn acked_by(&self) -> Option<String> {
        self.doc.get_str("acked_by")
    }
    pub fn acked_at(&self) -> Option<String> {
        self.doc.get_str("acked_at")
    }
    /// A letter an agent wrote, waiting for the user to send it on.
    pub fn is_proposed(&self) -> bool {
        self.doc.get_str("status").as_deref() == Some("proposed")
    }
    /// A sent letter no agent has acknowledged yet.
    pub fn is_waiting(&self) -> bool {
        self.is_letter() && !self.is_proposed() && !self.is_archived() && self.acked_by().is_none()
    }
    pub fn links(&self) -> Vec<Link> {
        doc_links(&self.doc)
    }
    pub fn created(&self) -> Option<String> {
        self.doc.get_str("created")
    }
    pub fn by(&self) -> Option<String> {
        self.doc.get_str("by")
    }
}

/// A website or picture kept in Saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedKind {
    Website,
    Picture,
}

impl SavedKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Website => "website",
            Self::Picture => "picture",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct NewSaved {
    pub title: Option<String>,
    pub url: Option<String>,
    pub body: String,
    pub about: Option<String>,
    pub share: Option<bool>,
    pub image: Option<ImageInput>,
}

impl Note {
    pub fn saved_kind(&self) -> Option<SavedKind> {
        match self.doc.get_str("saved").as_deref() {
            Some("website") => Some(SavedKind::Website),
            Some("picture") => Some(SavedKind::Picture),
            _ => None,
        }
    }

    pub fn saved_url(&self) -> Option<String> {
        if self.saved_kind() != Some(SavedKind::Website) {
            return None;
        }
        let raw = self.doc.get_str("url")?;
        valid_saved_url(&raw).ok()
    }

    /// The editable personal note, without the standalone image references.
    pub fn saved_note(&self) -> String {
        self.doc
            .body
            .lines()
            .filter(|line| image_rel(line).is_none())
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_owned()
    }
}

fn valid_saved_url(value: &str) -> Result<String> {
    let raw = value.trim();
    if let Some(kind) = crate::secrets::find(raw) {
        return Err(Error::Secret(kind));
    }
    let target = Target::parse(&format!("url:{raw}"))?;
    let Target::Url(url) = target else {
        return Err(Error::Invalid(
            "Give an HTTP or HTTPS website address.".into(),
        ));
    };
    let (_, rest) = url
        .split_once("://")
        .ok_or_else(|| Error::Invalid("Give a website address.".into()))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(Error::Invalid(
            "Give a website address with a host and no spaces.".into(),
        ));
    }
    if host.contains('@') {
        return Err(Error::Invalid(
            "Remove the credentials from the website address before saving it.".into(),
        ));
    }
    Ok(url)
}

/// Input for [`Vault::add_note`].
#[derive(Debug, Clone, Default)]
pub struct NewNote {
    /// Default: the body's first line.
    pub title: Option<String>,
    pub body: String,
    /// `project:<name>`, `profile:<name>` or `id:<id>`; None for a loose note.
    pub about: Option<String>,
    /// A letter to agents (`for: agents`). Needs a project or a profile.
    pub letter: bool,
    /// Shared with agents (`share: agents`).
    pub share: bool,
    /// `YYYY-MM-DD`.
    pub remind: Option<String>,
    pub image: Option<ImageInput>,
}

/// The note-derived parts of the desktop's Home base.
pub struct HomeNotes {
    pub proposed_letters: Vec<Note>,
    pub reminders: Vec<NoteSummary>,
    pub saved: Vec<Note>,
}

/// Which notes `note_list` returns: the Notes tab's All, Loose, Letters and Shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteFilter {
    #[default]
    All,
    Loose,
    Letters,
    Shared,
    /// Only archived notes. Every other filter leaves them out.
    Archived,
}

/// One note, for lists.
#[derive(Debug, Clone, Serialize)]
pub struct NoteSummary {
    pub id: String,
    pub name: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<Target>,
    /// What it's about, for people: "the Inline project", "the UI profile".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about_label: Option<String>,
    /// Where it sits on the Notes tab: the project or profile it's about, or the profile
    /// of the rule, reference or memory it's about. None for a loose note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home: Option<Target>,
    pub letter: bool,
    pub shared: bool,
    /// A letter an agent wrote, waiting for the user to send it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub proposed: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remind: Option<String>,
    /// The time that day, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remind_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acked_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acked_at: Option<String>,
    /// "Private", "Shared with agents", "Letter, waiting" or "Letter, acknowledged by …".
    pub state: String,
    pub path: String,
}

impl NoteSummary {
    /// When it comes back: the day, or the day and the time.
    pub fn reminds(&self) -> Option<String> {
        joined(self.remind.clone()?, self.remind_at.clone())
    }
}

/// A whole note for `inl note show`.
#[derive(Debug, Clone, Serialize)]
pub struct NoteView {
    #[serde(flatten)]
    pub summary: NoteSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    pub body: String,
    pub links: crate::LinkList,
}

/// What notes are about, as people read it, worked out once for a whole list rather than
/// once per note (each id used to load every profile and note again).
/// A label, and for a rule, reference or memory, its profile.
type Labelled = (String, Option<String>);

#[derive(Default)]
pub(crate) struct Labels {
    done: HashMap<String, String>,
    /// `id:<ID>` to its label and, for a profile item, its profile; from one read of the
    /// vault, built on the first id.
    ids: Option<HashMap<String, Labelled>>,
    /// Every note, when the caller has already read them, so they aren't read again.
    notes: Option<Vec<(String, Labelled)>>,
    /// For small lists (e.g. a single note page), resolve individual ids directly instead
    /// of scanning every file in the vault.
    direct_ids: bool,
}

impl Labels {
    pub(crate) fn direct() -> Labels {
        Labels {
            direct_ids: true,
            ..Labels::default()
        }
    }

    /// Labels for a list whose caller has every note in hand already.
    pub(crate) fn with_notes(all: &[Note]) -> Labels {
        Labels {
            notes: Some(
                all.iter()
                    .map(|n| {
                        let h = Holder::Note(n.clone());
                        (h.key().to_string().to_ascii_uppercase(), (h.label(), None))
                    })
                    .collect(),
            ),
            ..Labels::default()
        }
    }

    fn ids(&mut self, v: &Vault) -> &HashMap<String, Labelled> {
        let notes = self.notes.take();
        let entry = |h: Holder| {
            let profile = match &h {
                Holder::Item(i) => Some(i.profile.clone()),
                _ => None,
            };
            (
                h.key().to_string().to_ascii_uppercase(),
                (h.label(), profile),
            )
        };
        self.ids.get_or_insert_with(|| match notes {
            // Profile items, then the notes already read.
            Some(notes) => v
                .item_holders()
                .into_iter()
                .map(entry)
                .chain(notes)
                .collect(),
            None => v.holders().into_iter().map(entry).collect(),
        })
    }

    pub(crate) fn label(&mut self, v: &Vault, t: &Target) -> String {
        let key = t.to_string();
        if let Some(l) = self.done.get(&key) {
            return l.clone();
        }
        let l = match t {
            Target::Id(_) if self.direct_ids => v.about_label(t),
            Target::Id(_) => match self.ids(v).get(&key.to_ascii_uppercase()) {
                Some((l, _)) => l.clone(),
                None => v.about_label(t),
            },
            _ => v.about_label(t),
        };
        self.done.insert(key, l.clone());
        l
    }

    /// Where a note about `t` sits on the Notes tab: its project or profile, and for a
    /// rule, reference or memory, that item's profile.
    pub(crate) fn home(&mut self, v: &Vault, t: &Target) -> Option<Target> {
        match t {
            Target::Project(_) | Target::Profile(_) => Some(t.clone()),
            Target::Id(id) if self.direct_ids => match v.find_item(id) {
                Ok(item) => Some(Target::Profile(item.profile)),
                Err(_) => None,
            },
            Target::Id(_) => self
                .ids(v)
                .get(&t.to_string().to_ascii_uppercase())
                .and_then(|(_, p)| p.clone())
                .map(Target::Profile),
            _ => None,
        }
    }
}

/// A sound file in a note, written as `[Voice memo 0:42](slug/file.wav)`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NoteSound {
    pub label: String,
    pub path: PathBuf,
}

/// The sound files a note can hold.
const SOUND_EXTS: [&str; 4] = ["wav", "mp3", "m4a", "ogg"];

/// `[Voice memo 0:42](slug/file.wav)` as its label and path.
fn sound_rel(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    let rest = t.strip_prefix('[')?;
    let (label, path) = rest.split_once("](")?;
    let path = path.strip_suffix(')')?;
    let ext = path.rsplit_once('.')?.1;
    let ok = !label.contains(']')
        && !path.contains([')', '(', ' ', '\n', '\r'])
        && SOUND_EXTS.iter().any(|e| e.eq_ignore_ascii_case(ext));
    ok.then_some((label, path))
}

/// The sound file a line names, if it's there beside the note. A link to a sound online, or
/// to a file that's gone, stays in the text.
fn sound_here(dir: &std::path::Path, line: &str) -> Option<NoteSound> {
    let (label, rel) = sound_rel(line)?;
    let path = dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    (inside_the_vault(rel) && path.is_file()).then(|| NoteSound {
        label: label.to_string(),
        path,
    })
}

/// How long a WAV file plays, from its header.
pub fn wav_seconds(path: &std::path::Path) -> Option<f64> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(4096)
        .read_to_end(&mut head)
        .ok()?;
    if head.get(..4)? != b"RIFF" || head.get(8..12)? != b"WAVE" {
        return None;
    }
    let word = |at: usize| {
        let b = head.get(at..at + 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (mut at, mut rate) = (12usize, None);
    loop {
        let size = word(at + 4)?;
        match head.get(at..at + 4)? {
            b"fmt " => rate = word(at + 16),
            b"data" => {
                let rate = rate.filter(|r| *r > 0)?;
                return Some(f64::from(size) / f64::from(rate));
            }
            _ => {}
        }
        at = at.checked_add(8 + size as usize + (size as usize & 1))?;
    }
}

/// One part of a note: the text at the top, or a dated quick-add entry.
#[derive(Debug, Clone, Serialize)]
pub struct NotePart {
    /// The entry's time in UTC, such as `2026-12-12T14:03:00Z`. None for the text at the top.
    pub at: Option<String>,
    /// The words, without image lines.
    pub text: String,
    /// The images that are there, as full paths.
    pub images: Vec<PathBuf>,
    /// The voice memos that are there.
    pub sounds: Vec<NoteSound>,
    /// What the part holds in the body, after its heading.
    #[serde(skip)]
    range: Range<usize>,
    /// The part with its heading.
    #[serde(skip)]
    whole: Range<usize>,
    /// The image lines as written, kept when the words are edited.
    #[serde(skip)]
    image_lines: Vec<String>,
}

/// Comparable Markdown content of a note part, including references to missing images.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotePartKey {
    at: Option<String>,
    text: String,
    image_lines: Vec<String>,
}

impl NotePart {
    pub fn edit_key(&self) -> NotePartKey {
        NotePartKey {
            at: self.at.clone(),
            text: self.text.clone(),
            image_lines: self.image_lines.clone(),
        }
    }
}

/// The original entries through the selected position, plus the count of identical entries.
/// This rejects shifted duplicates while allowing unrelated content to be appended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotePartEdit {
    through_target: Vec<NotePartKey>,
    identical: usize,
}

impl NotePartEdit {
    pub fn capture(parts: impl IntoIterator<Item = NotePartKey>, index: usize) -> Option<Self> {
        let mut through_target: Vec<_> = parts.into_iter().collect();
        let target = through_target.get(index)?;
        let identical = through_target.iter().filter(|part| *part == target).count();
        through_target.truncate(index + 1);
        Some(Self {
            through_target,
            identical,
        })
    }
}

/// `## 2026-12-12 14:03 UTC` as `2026-12-12T14:03:00Z`.
fn entry_at(line: &str) -> Option<String> {
    let h = line.trim_end().strip_prefix("## ")?;
    let b = h.as_bytes();
    let digits =
        |r: std::ops::Range<usize>| b.get(r).is_some_and(|s| s.iter().all(u8::is_ascii_digit));
    let ok = b.len() == 20
        && digits(0..4)
        && b[4] == b'-'
        && digits(5..7)
        && b[7] == b'-'
        && digits(8..10)
        && b[10] == b' '
        && digits(11..13)
        && b[13] == b':'
        && digits(14..16)
        && &h[16..] == " UTC";
    ok.then(|| format!("{}T{}:00Z", &h[..10], &h[11..16]))
}

/// `![](slug/file.png)` as `slug/file.png`.
fn image_rel(line: &str) -> Option<&str> {
    let t = line.trim();
    let rest = t.strip_prefix("![")?;
    let (alt, path) = rest.split_once("](")?;
    let path = path.strip_suffix(')')?;
    if alt.contains(']') || path.is_empty() || path.contains([')', '\n', '\r']) {
        return None;
    }
    Some(path)
}

fn part(
    dir: &std::path::Path,
    body: &str,
    at: Option<String>,
    range: Range<usize>,
    whole: Range<usize>,
) -> NotePart {
    let mut text = Vec::new();
    let mut images = Vec::new();
    let mut sounds = Vec::new();
    let mut image_lines = Vec::new();
    for line in body[range.clone()].lines() {
        if let Some(rel) = image_rel(line) {
            image_lines.push(line.trim().to_string());
            let path = dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            if inside_the_vault(rel) && path.is_file() {
                images.push(path);
            }
        } else if let Some(sound) = sound_here(dir, line) {
            // Kept like image lines when the words are edited.
            image_lines.push(line.trim().to_string());
            sounds.push(sound);
        } else {
            text.push(line);
        }
    }
    let text = text.join("\n").trim_matches('\n').trim_end().to_string();
    NotePart {
        at,
        text,
        images,
        sounds,
        range,
        whole,
        image_lines,
    }
}

/// Agents and the app and SEED.md write as these; everything else is an agent.
pub(crate) fn by_user(by: &str) -> bool {
    crate::declined::is_the_user(by)
}

/// `YYYY-MM-DD` with a real month and day.
fn joined(day: String, time: Option<String>) -> Option<String> {
    Some(match time {
        Some(t) => format!("{day} {t}"),
        None => day,
    })
}

/// Whether a reminder has come by `now`, a day or a day and a time. By a day alone, whatever
/// is on it has.
fn has_come(reminds: &str, now: &str) -> bool {
    if now.len() <= 10 {
        reminds.get(..10).unwrap_or(reminds) <= now
    } else {
        reminds <= now
    }
}

/// `YYYY-MM-DD`, or that and `HH:MM`.
fn check_when(s: &str) -> Result<(String, Option<String>)> {
    let (day, time) = match s.trim().split_once([' ', 'T']) {
        Some((d, t)) => (d, Some(t.trim())),
        None => (s, None),
    };
    let day = check_date(day)?;
    let time = time
        .map(|t| {
            let (h, m) = t.split_once(':').unwrap_or((t, ""));
            let two = |s: &str| (s.len() == 2).then(|| s.parse::<u8>().ok()).flatten();
            match (two(h), two(m)) {
                (Some(0..=23), Some(0..=59)) => Ok(t.to_string()),
                _ => Err(Error::Invalid(format!(
                    "\"{t}\" isn't a time. Use HH:MM, such as 18:30."
                ))),
            }
        })
        .transpose()?;
    Ok((day, time))
}

pub(crate) fn check_date(s: &str) -> Result<String> {
    let s = s.trim();
    let b = s.as_bytes();
    let ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    let month: u32 = s.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(0);
    let day: u32 = s.get(8..10).and_then(|d| d.parse().ok()).unwrap_or(0);
    let year: u32 = s.get(0..4).and_then(|y| y.parse().ok()).unwrap_or(0);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    if ok && (1..=days).contains(&day) {
        Ok(s.to_string())
    } else {
        Err(Error::Invalid(format!(
            "\"{s}\" isn't a date. Use YYYY-MM-DD, such as 2026-12-20."
        )))
    }
}

/// Today's date in UTC, `YYYY-MM-DD`.
pub fn today() -> String {
    now_rfc3339()[..10].to_string()
}

/// `## 2026-12-12 14:03 UTC`, the heading of a quick-add entry.
fn entry_heading() -> String {
    let now = now_rfc3339();
    format!("## {} {} UTC", &now[..10], &now[11..16])
}

impl Vault {
    /// Resolves a note by exact id, file name, or unique id prefix.
    /// An explicit id selector never falls back to a file name or a different id.
    pub fn find_note(&self, spec: &str) -> Result<Note> {
        let spec = spec.trim();
        let explicit = spec
            .split_once(':')
            .filter(|(kind, _)| kind.trim().eq_ignore_ascii_case("id"));
        let needle = explicit.map_or(spec, |(_, id)| id.trim());
        let missing = || Error::NotFound(format!("No note has the id or name {needle}."));
        if needle.is_empty() {
            return Err(missing());
        }
        let complete_id = explicit.is_some() || needle.parse::<ulid::Ulid>().is_ok();
        let allow_prefix = !complete_id && needle.len() >= 6 && !needle.contains(['/', '\\']);
        let is_prefix = |id: &str| {
            allow_prefix
                && id
                    .get(..needle.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(needle))
        };
        let (notes, _) = self.notes_by_meta_or_name(
            |m| m.id.is_empty() || m.id.eq_ignore_ascii_case(needle) || is_prefix(&m.id),
            (!complete_id).then_some(needle),
        );
        // A copy of a note file (Explorer, a sync conflict) has the same id until Inline
        // gives it its own: until then the id means the original, the oldest file.
        if let Some(note) =
            self.original_of(notes.iter().filter(|n| n.id.eq_ignore_ascii_case(needle)))
        {
            return Ok(note.clone());
        }
        if complete_id {
            return Err(missing());
        }
        let mut prefixes = notes.iter().filter(|n| is_prefix(&n.id));
        let prefix = prefixes.next();
        if prefixes.next().is_some() {
            return Err(Error::Invalid(format!(
                "More than one note starts with {needle}. Give more of the id."
            )));
        }
        let mut names = notes.iter().filter(|n| n.name.eq_ignore_ascii_case(needle));
        let name = names.next();
        if names.next().is_some() {
            return Err(Error::Conflict(format!(
                "More than one note has the filename {needle}."
            )));
        }
        name.or(prefix).cloned().ok_or_else(missing)
    }

    /// Checks what a note is about, and gives an id its full form.
    /// When `allow_private` is false (agent callers), private, archived, proposed or
    /// folder-locked targets are refused identically to missing targets so agents cannot
    /// probe or leak metadata via save confirmations.
    fn check_about(&self, about: &str, allow_private: bool) -> Result<Target> {
        let s = about.trim();
        let t = if s.contains(':') {
            Target::parse(s)?
        } else {
            Target::Id(s.to_ascii_uppercase())
        };
        match t {
            Target::Id(_) | Target::Profile(_) | Target::Project(_) => {
                self.check_target_for_caller(t, allow_private)
            }
            _ => Err(Error::Invalid(
                "A note is about a project, a profile or an item: use project:<name>, profile:<name> or id:<id>. Link files and web addresses with inl link add.".into(),
            )),
        }
    }

    /// "the Inline project", "the UI profile", "Rule in ui: …".
    /// Of notes sharing an id, the original: the file made first, then the first by name.
    fn original_of<'a>(&self, notes: impl Iterator<Item = &'a Note>) -> Option<&'a Note> {
        notes.min_by_key(|n| (self.file_made(&n.rel), n.rel.clone()))
    }

    pub(crate) fn file_made(&self, rel: &str) -> Option<std::time::SystemTime> {
        std::fs::metadata(self.path(rel))
            .and_then(|m| m.created().or_else(|_| m.modified()))
            .ok()
    }

    /// Gives every copy of a note file its own id. A note copied in Explorer, or a sync
    /// tool's conflict copy, keeps the original's id; the original (made first) keeps it and
    /// each copy gets a new one, through the usual write path, so it can be undone. Returns
    /// how many notes got a new id.
    pub fn give_copies_their_own_ids(&self) -> Result<usize> {
        let (notes, _) = self.notes();
        let mut by_id: std::collections::BTreeMap<String, Vec<&Note>> = Default::default();
        for n in notes.iter().filter(|n| !n.id.is_empty()) {
            by_id.entry(n.id.to_ascii_lowercase()).or_default().push(n);
        }
        let copies: Vec<&Note> = by_id
            .into_values()
            .filter(|group| group.len() > 1)
            .flat_map(|group| {
                let keep = self
                    .original_of(group.iter().copied())
                    .map(|n| n.rel.clone());
                group
                    .into_iter()
                    .filter(move |n| Some(&n.rel) != keep.as_ref())
            })
            .collect();
        if copies.is_empty() {
            return Ok(0);
        }
        let lock = self.write_lock()?;
        let mut changes = Vec::new();
        let mut ids = Vec::new();
        for n in &copies {
            let original = self.current_doc_bytes(&n.rel, &n.doc)?;
            let mut doc = n.doc.clone();
            let id = crate::util::new_id();
            doc.set("id", id.clone());
            ids.push(id);
            changes.push(
                Change::write(n.rel.clone(), doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(original.as_bytes()))),
            );
        }
        self.commit_locked(&lock, "new_id_for_copy", Vec::new(), ids, changes, None)?;
        Ok(copies.len())
    }

    pub fn about_label(&self, t: &Target) -> String {
        match t {
            Target::Project(p) => match self.project(p) {
                Ok(p) => format!("the {} project", p.title()),
                Err(_) => format!("the {p} project"),
            },
            Target::Profile(p) => format!("the {} profile", self.profile_title(p)),
            Target::Id(id) => match self.find_any(id, true) {
                Ok(h) => h.label(),
                Err(_) => format!("item {id}"),
            },
            other => other.to_string(),
        }
    }

    /// Human-readable "about" label filtered through agent visibility rules.
    /// Returns `None` if the target is private, archived, proposed, or locked to other folders.
    pub(crate) fn agent_about_label(&self, t: &Target) -> Option<String> {
        match t {
            Target::Project(p) => Some(match self.project(p) {
                Ok(p) => format!("the {} project", p.title()),
                Err(_) => format!("the {p} project"),
            }),
            Target::Profile(p) => self
                .visible(p)
                .then(|| format!("the {} profile", self.profile_title(p))),
            Target::Id(id) => match self.find_any(id, false) {
                Ok(h) if self.agent_can_see_holder(&h) => match &h {
                    Holder::Item(i) if i.is_proposed() => None,
                    _ => Some(h.label()),
                },
                _ => None,
            },
            _ => None,
        }
    }
    fn note_image(
        &self,
        names: &mut Names,
        note: &str,
        img: &ImageInput,
    ) -> Result<(Change, String)> {
        let (bytes, ext) = img.load()?;
        let now = now_rfc3339();
        let base = format!("{}-{}{}", &now[..10], &now[11..13], &now[14..16]);
        let stem = names.free(&format!("{NOTES_DIR}/{note}"), &base, &[ext]);
        let file = format!("{}.{ext}", stem.rsplit('/').next().unwrap_or(&stem));
        Ok((Change::write(format!("{stem}.{ext}"), bytes), file))
    }

    /// Creates a note, or a letter to agents.
    pub fn add_note(&self, input: NewNote) -> Result<Saved> {
        self.write_note(input, None)
    }

    pub fn save_item(&self, input: NewSaved) -> Result<Saved> {
        let url = input.url.as_deref().map(valid_saved_url).transpose()?;
        let kind = if url.is_some() {
            SavedKind::Website
        } else if input.image.is_some() {
            SavedKind::Picture
        } else {
            return Err(Error::Invalid(
                "Give a website address or a picture.".into(),
            ));
        };
        let share = input.share.unwrap_or(!by_user(self.agent()));
        let title = input
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                url.as_ref().map(|u| {
                    truncate(
                        u.split_once("://").map_or(u.as_str(), |(_, part)| part),
                        120,
                    )
                })
            });
        self.write_note(
            NewNote {
                title,
                body: input.body,
                image: input.image,
                share,
                about: input.about,
                ..Default::default()
            },
            Some((kind, url)),
        )
    }

    /// First safe image attached to `note` that exists on disk, as `(vault_rel, full_path)`.
    pub(crate) fn note_first_image(&self, note: &Note) -> Option<(String, PathBuf)> {
        let dir = self.path(NOTES_DIR);
        for line in note.body().lines() {
            let Some(rel) = image_rel(line) else {
                continue;
            };
            if !inside_the_vault(rel) {
                continue;
            }
            let path = dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            if path.is_file() {
                return Some((format!("{NOTES_DIR}/{rel}"), path));
            }
        }
        None
    }

    /// Live saved pictures about `profile`, including private ones (for desktop Gallery/Home/CLI).
    pub(crate) fn saved_pictures_about_profile(&self, profile: &str) -> Vec<Note> {
        self.saved_pictures_about(&Target::Profile(profile.to_string()))
    }

    /// Live saved pictures about a profile or project, including private ones.
    pub(crate) fn saved_pictures_about(&self, target: &Target) -> Vec<Note> {
        let needle = target.to_string();
        self.notes_by_meta(|m| {
            (m.flags & META_FLAG_SAVED) != 0
                && (m.flags & META_FLAG_ABOUT) != 0
                && (m.about.is_empty() || m.about == needle)
        })
        .0
        .into_iter()
        .filter(|n| {
            !n.is_archived()
                && n.saved_kind() == Some(SavedKind::Picture)
                && n.about().as_ref() == Some(target)
        })
        .collect()
    }

    /// Live agent-visible saved pictures about `profile` (for `photos_agent_line` / `render`).
    pub(crate) fn shared_saved_pictures_about_profile(&self, profile: &str) -> Vec<Note> {
        let needle = Target::Profile(profile.to_string()).to_string();
        self.notes_by_meta(|m| {
            (m.flags & META_FLAG_SAVED) != 0
                && (m.flags & META_FLAG_SHARE) != 0
                && (m.flags & META_FLAG_ABOUT) != 0
                && (m.about.is_empty() || m.about == needle)
        })
        .0
        .into_iter()
        .filter(|n| {
            n.saved_kind() == Some(SavedKind::Picture)
                && self.agent_can_see_note(n)
                && n.about().as_ref() == Some(&Target::Profile(profile.to_string()))
        })
        .collect()
    }

    /// Collects unacknowledged letters for `targets` AND shared saved pictures for `profiles`
    /// in a single note scan (used by `start` and `load_profile`).
    pub(crate) fn start_notes(
        &self,
        targets: &[Target],
        profiles: &[String],
    ) -> (Vec<Note>, Vec<Note>) {
        let profile_targets: Vec<String> = profiles
            .iter()
            .map(|p| Target::Profile(p.clone()).to_string())
            .collect();
        let notes = self
            .notes_by_meta(|m| {
                let maybe_letter = (m.flags & META_FLAG_FOR) != 0;
                let maybe_shared_saved = (m.flags & META_FLAG_SAVED) != 0
                    && (m.flags & META_FLAG_SHARE) != 0
                    && (m.flags & META_FLAG_ABOUT) != 0
                    && (m.about.is_empty() || profile_targets.contains(&m.about));
                maybe_letter || maybe_shared_saved
            })
            .0;
        let mut letters = Vec::new();
        let mut saved_pics = Vec::new();
        for n in notes {
            if !self.agent_can_see_note(&n) {
                continue;
            }
            if n.is_waiting() && n.about().is_some_and(|a| targets.contains(&a)) {
                letters.push(n.clone());
            }
            if n.saved_kind() == Some(SavedKind::Picture)
                && let Some(Target::Profile(p)) = n.about()
                && profiles.iter().any(|want| want == &p)
            {
                saved_pics.push(n);
            }
        }
        (letters, saved_pics)
    }

    /// Resolves a note visible to agents without leaking the existence of private, archived,
    /// proposed or folder-locked notes through prefix ambiguity errors.
    fn find_agent_note(&self, spec: &str) -> Result<Note> {
        let spec = spec.trim();
        let explicit = spec
            .split_once(':')
            .filter(|(kind, _)| kind.trim().eq_ignore_ascii_case("id"));
        let needle = explicit.map_or(spec, |(_, id)| id.trim());
        let missing = || Error::NotFound(format!("No note has the id or name {needle}."));
        if needle.is_empty() {
            return Err(missing());
        }
        let complete_id = explicit.is_some() || needle.parse::<ulid::Ulid>().is_ok();
        let allow_prefix = !complete_id && needle.len() >= 6 && !needle.contains(['/', '\\']);
        let is_prefix = |id: &str| {
            allow_prefix
                && id
                    .get(..needle.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(needle))
        };
        let (notes, _) = self.notes_by_meta_or_name(
            |m| {
                (m.flags & (META_FLAG_SHARE | META_FLAG_FOR)) != 0
                    && (m.id.is_empty() || m.id.eq_ignore_ascii_case(needle) || is_prefix(&m.id))
            },
            (!complete_id).then_some(needle),
        );
        let visible: Vec<Note> = notes
            .into_iter()
            .filter(|n| self.agent_can_see_note(n))
            .collect();
        if let Some(note) =
            self.original_of(visible.iter().filter(|n| n.id.eq_ignore_ascii_case(needle)))
        {
            return Ok(note.clone());
        }
        if complete_id {
            return Err(missing());
        }
        let mut prefixes = visible.iter().filter(|n| is_prefix(&n.id));
        let prefix = prefixes.next();
        if prefixes.next().is_some() {
            return Err(Error::Invalid(format!(
                "More than one note starts with {needle}. Give more of the id."
            )));
        }
        let mut names = visible
            .iter()
            .filter(|n| n.name.eq_ignore_ascii_case(needle));
        let name = names.next();
        if names.next().is_some() {
            return Err(Error::Conflict(format!(
                "More than one note has the filename {needle}."
            )));
        }
        name.or(prefix).cloned().ok_or_else(missing)
    }

    /// Includes only live saved items. Agent access continues to use the note visibility check.
    pub fn saved_items(&self) -> Vec<Note> {
        self.notes_by_meta(|m| (m.flags & META_FLAG_SAVED) != 0)
            .0
            .into_iter()
            .filter(|note| note.saved_kind().is_some() && !note.is_archived())
            .collect()
    }

    /// Recent live notes and saved items, ordered by the filesystem's last write time.
    pub fn recent_notes(&self, limit: usize) -> Vec<Note> {
        let Ok(entries) = fs::read_dir(self.path(NOTES_DIR)) else {
            return Vec::new();
        };
        let mut paths: Vec<_> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let stem = name.strip_suffix(".md")?.to_string();
                if stem.starts_with('.') || !entry.file_type().ok()?.is_file() {
                    return None;
                }
                Some((
                    entry.metadata().ok()?.modified().ok()?,
                    name,
                    stem,
                    entry.path(),
                ))
            })
            .collect();
        paths.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        paths
            .into_iter()
            .filter_map(|(_, name, stem, path)| {
                read_note(&path, stem, format!("{NOTES_DIR}/{name}")).ok()
            })
            .filter(|n| !n.is_archived() && !n.is_letter())
            .take(limit)
            .collect()
    }

    pub fn edit_saved(
        &self,
        original: &Note,
        title: &str,
        body: &str,
        about: Option<&str>,
        url: Option<&str>,
    ) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut note = self.find_note(&format!("id:{}", original.id))?;
        if note.saved_kind().is_none() || note.is_archived() || note.doc != original.doc {
            return Err(Error::Conflict(
                "This saved item changed. Reopen it before saving your draft.".into(),
            ));
        }
        let raw = self.current_doc_bytes(&note.rel, &note.doc)?;
        let title = one_line(title);
        if title.is_empty() {
            return Err(Error::Invalid("A saved item needs a title.".into()));
        }
        let about = about
            .filter(|x| !x.trim().is_empty())
            .map(|target| self.check_about(target, by_user(self.agent())))
            .transpose()?;
        if let Some(target) = about {
            note.doc.set("about", target.to_string());
        } else {
            note.doc.remove("about");
        }
        if let Some(url) = url {
            if note.saved_kind() != Some(SavedKind::Website) {
                return Err(Error::Invalid(
                    "Only a saved website has an address.".into(),
                ));
            }
            note.doc.set("url", valid_saved_url(url)?);
        }
        note.doc.set("title", title);
        let body = body.trim();
        if body != note.saved_note() {
            let images = note
                .doc
                .body
                .lines()
                .filter(|line| image_rel(line).is_some())
                .collect::<Vec<_>>()
                .join("\n");
            note.doc.body = [body, images.as_str()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n")
                + "\n";
        }
        let op = self.commit_locked(
            &lock,
            "edit_saved",
            vec![],
            vec![note.id.clone()],
            vec![
                Change::write(note.rel.clone(), note.doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(raw.as_bytes()))),
            ],
            None,
        )?;
        Ok(self.note_saved(&note, Some(op), "Saved changes.".into()))
    }

    fn write_note(
        &self,
        input: NewNote,
        saved: Option<(SavedKind, Option<String>)>,
    ) -> Result<Saved> {
        let lock = self.write_lock()?;
        let body = input.body.trim().to_string();
        let titled = input.title.as_deref().is_some_and(|t| !t.trim().is_empty());
        if body.is_empty() && input.image.is_none() && !titled {
            return Err(Error::Invalid(
                "A note needs a title, some text or an image.".into(),
            ));
        }
        let allow_private = by_user(self.agent());
        let about = input
            .about
            .as_deref()
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(|a| self.check_about(a, allow_private))
            .transpose()?;
        if input.letter && !matches!(about, Some(Target::Project(_) | Target::Profile(_))) {
            return Err(Error::Invalid(
                "A letter goes to agents in a project or a profile: give project:<name> or profile:<name> as what it's about.".into(),
            ));
        }
        let remind = input.remind.as_deref().map(check_when).transpose()?;
        let title = input
            .title
            .as_deref()
            .map(one_line)
            .filter(|t| !t.is_empty())
            .or_else(|| {
                body.lines()
                    .find(|l| !l.trim().is_empty())
                    .map(|l| truncate(l.trim_start_matches(['#', ' ']), 60))
            })
            .unwrap_or_else(|| "Image".to_string());

        let id = new_id();
        let mut names = Names::new(self);
        // A folder left by an older note of the same name would mix their images.
        let base = slug(&title);
        let mut n = 1;
        let stem = loop {
            let b = if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            let rel_dir = format!("{NOTES_DIR}/{b}");
            let rel_md = format!("{NOTES_DIR}/{b}.md");
            if !self.path(&rel_dir).exists() && !self.path(&rel_md).exists() {
                break rel_dir;
            }
            n += 1;
        };
        let name = stem.rsplit('/').next().unwrap_or(&stem).to_string();
        let mut changes = Vec::new();
        let mut text = body.clone();
        if let Some(img) = &input.image {
            let (change, file) = self.note_image(&mut names, &name, img)?;
            changes.push(change);
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(&format!("![]({name}/{file})"));
        }

        let mut doc = item_doc(&id);
        doc.set("title", title.clone());
        if let Some((kind, url)) = &saved {
            doc.set("saved", kind.key());
            doc.set_opt("url", url.as_deref());
        }
        if let Some(a) = &about {
            doc.set("about", a.to_string());
        }
        // A letter an agent writes reaches every later agent, so it waits for the
        // user to send it, like a rule an agent thought up itself.
        let proposed = input.letter && !by_user(self.agent());
        if input.letter {
            doc.set("for", "agents");
        }
        if proposed {
            doc.set("status", "proposed");
        }
        if input.share {
            doc.set("share", "agents");
        }
        doc.set_opt("remind", remind.as_ref().map(|(d, _)| d.as_str()));
        doc.set_opt("remind_at", remind.as_ref().and_then(|(_, t)| t.as_deref()));
        doc.set("created", now_rfc3339());
        doc.set("by", self.agent().to_string());
        doc.body = format!("{text}\n");
        let rel = format!("{stem}.md");
        // The note goes last, so its image is in place before the note points to it.
        changes.push(Change::write(rel.clone(), doc.to_text()?).if_unchanged(None));
        let profiles = match &about {
            Some(Target::Profile(p)) => vec![p.clone()],
            _ => Vec::new(),
        };
        let action = if saved.is_some() {
            "save_item"
        } else if input.letter {
            "add_letter"
        } else {
            "add_note"
        };
        let op = self.commit_locked(
            &lock,
            action,
            profiles.clone(),
            vec![id.clone()],
            changes,
            None,
        )?;
        let place = about.as_ref().and_then(|a| {
            if allow_private {
                Some(self.about_label(a))
            } else {
                self.agent_about_label(a)
            }
        });
        let message = match (input.letter, &place, input.share) {
            (true, Some(p), _) if proposed => {
                format!("Letter proposed for {p}. The user sends it on before agents see it.")
            }
            (true, Some(p), _) => format!(
                "Letter saved. Agents see it at every start in {p} until one acknowledges it."
            ),
            (false, Some(p), true) => format!("Note saved on {p}, shared with agents."),
            (false, Some(p), false) => format!("Note saved on {p}. It's private."),
            (false, None, true) => "Loose note saved, shared with agents.".to_string(),
            _ => "Loose note saved. It's private.".to_string(),
        };
        Ok(Saved {
            kind: saved
                .as_ref()
                .map_or(if input.letter { "letter" } else { "note" }, |(kind, _)| {
                    kind.key()
                })
                .into(),
            id,
            profile: profiles.into_iter().next().unwrap_or_default(),
            path: self.path(&rel).to_string_lossy().into_owned(),
            status: proposed.then(|| "proposed".to_string()),
            screenshot: None,
            op: Some(op),
            message: if saved.is_some() {
                "Saved.".into()
            } else {
                message
            },
        })
    }

    /// Quick-add: puts a dated `## <date time>` entry, with an optional image, at the
    /// end of a note. The rest of the file, frontmatter included, keeps its bytes.
    pub fn append_note(&self, spec: &str, text: &str, image: Option<ImageInput>) -> Result<Saved> {
        let lock = self.write_lock()?;
        let note = self.find_note(spec)?;
        let text = text.trim();
        if text.is_empty() && image.is_none() {
            return Err(Error::Invalid(
                "Nothing to add: give some text or an image.".into(),
            ));
        }
        let path = self.path(&note.rel);
        let raw = self.current_doc_bytes(&note.rel, &note.doc)?;
        let mut names = Names::new(self);
        let mut changes = Vec::new();
        let mut entry = String::new();
        if !raw.ends_with('\n') {
            entry.push('\n');
        }
        if !note.body().trim().is_empty() {
            entry.push('\n');
        }
        entry.push_str(&entry_heading());
        entry.push('\n');
        if !text.is_empty() {
            entry.push_str(text);
            entry.push('\n');
        }
        if let Some(img) = &image {
            let (change, file) = self.note_image(&mut names, &note.name, img)?;
            changes.push(change);
            if !text.is_empty() {
                entry.push('\n');
            }
            entry.push_str(&format!("![]({}/{file})\n", note.name));
        }
        let original = sha256_hex(raw.as_bytes());
        changes.push(
            Change::write(note.rel.clone(), format!("{raw}{entry}")).if_unchanged(Some(original)),
        );
        let op = self.commit_locked(
            &lock,
            "append_note",
            Vec::new(),
            vec![note.id.clone()],
            changes,
            None,
        )?;
        Ok(Saved {
            kind: if note.is_letter() { "letter" } else { "note" }.into(),
            id: note.id.clone(),
            profile: String::new(),
            path: path.to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op: Some(op),
            message: format!("Added to {}.", note.title()),
        })
    }

    /// Adds a voice memo to the end of a note, as a dated entry with the sound file beside
    /// the note. `wav` is a whole WAV file; `seconds` is how long it plays.
    pub fn add_voice_memo(&self, spec: &str, wav: Vec<u8>, seconds: u32) -> Result<Saved> {
        let is_wav = wav.len() > 44 && &wav[..4] == b"RIFF" && &wav[8..12] == b"WAVE";
        if !is_wav {
            return Err(Error::Invalid("That recording isn't a WAV file.".into()));
        }
        let lock = self.write_lock()?;
        let note = self.find_note(spec)?;
        let path = self.path(&note.rel);
        let raw = self.current_doc_bytes(&note.rel, &note.doc)?;
        let mut names = Names::new(self);
        let now = now_rfc3339();
        let base = format!("{}-{}{}", &now[..10], &now[11..13], &now[14..16]);
        let stem = names.free(&format!("{NOTES_DIR}/{}", note.name), &base, &["wav"]);
        let file = format!("{}.wav", stem.rsplit('/').next().unwrap_or(&stem));
        let mut entry = String::new();
        if !raw.ends_with('\n') {
            entry.push('\n');
        }
        if !note.body().trim().is_empty() {
            entry.push('\n');
        }
        entry.push_str(&entry_heading());
        entry.push('\n');
        entry.push_str(&format!(
            "[Voice memo {}:{:02}]({}/{file})\n",
            seconds / 60,
            seconds % 60,
            note.name
        ));
        let original = sha256_hex(raw.as_bytes());
        let changes = vec![
            Change::write(format!("{stem}.wav"), wav),
            Change::write(note.rel.clone(), format!("{raw}{entry}")).if_unchanged(Some(original)),
        ];
        let op = self.commit_locked(
            &lock,
            "add_voice_memo",
            Vec::new(),
            vec![note.id.clone()],
            changes,
            None,
        )?;
        Ok(Saved {
            kind: if note.is_letter() { "letter" } else { "note" }.into(),
            id: note.id.clone(),
            profile: String::new(),
            path: path.to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op: Some(op),
            message: format!("Added a voice memo to {}.", note.title()),
        })
    }

    /// The note as its page shows it: the text at the top, then each dated entry.
    pub fn note_parts(&self, n: &Note) -> Vec<NotePart> {
        let body = n.body();
        let mut heads: Vec<(usize, usize, String)> = Vec::new();
        let mut pos = 0;
        for line in body.split_inclusive('\n') {
            if let Some(at) = entry_at(line) {
                heads.push((pos, pos + line.len(), at));
            }
            pos += line.len();
        }
        let dir = self.path(NOTES_DIR);
        let first_end = heads.first().map(|h| h.0).unwrap_or(body.len());
        let mut parts = vec![part(&dir, body, None, 0..first_end, 0..first_end)];
        for (i, (start, content, at)) in heads.iter().enumerate() {
            let end = heads.get(i + 1).map(|h| h.0).unwrap_or(body.len());
            parts.push(part(
                &dir,
                body,
                Some(at.clone()),
                *content..end,
                *start..end,
            ));
        }
        parts
    }

    /// Changes one part of a note: 0 is the text at the top, then the entries in order.
    /// Its images stay. An entry left with no words and no image is taken out.
    pub fn edit_note_part(&self, spec: &str, index: usize, text: &str) -> Result<Saved> {
        self.edit_note_part_inner(spec, index, None, text)
    }

    /// Keeps a picture beside a note without touching its text, for the note page to put
    /// where you are writing. Gives back the line that shows it: `![](<note>/<file>)`.
    pub fn add_note_picture(&self, spec: &str, image: ImageInput) -> Result<String> {
        let lock = self.write_lock()?;
        let note = self.find_note(spec)?;
        let mut names = Names::new(self);
        let (change, file) = self.note_image(&mut names, &note.name, &image)?;
        self.commit_locked(
            &lock,
            "add_note_picture",
            Vec::new(),
            vec![note.id.clone()],
            vec![change],
            None,
        )?;
        Ok(format!("![]({}/{file})", note.name))
    }

    /// Writes a note's whole text, as the note page does while you write in it. `base` is the
    /// text the editor started from (or last saved). If the file still has it, `mine` is
    /// written. If something was added at the end meanwhile (Quick capture, a voice memo, an
    /// agent's append), it goes under your writing. If it changed some other way, yours is
    /// written over it and the answer says so, with the op to undo. All under one lock, so
    /// nothing written in between is lost unseen. The frontmatter keeps its fields.
    pub fn write_note_body(&self, spec: &str, base: &str, mine: &str) -> Result<BodyWrite> {
        let lock = self.write_lock()?;
        let mut n = self.find_note(spec)?;
        let original = self.current_doc_bytes(&n.rel, &n.doc)?;
        let disk = n.body().to_string();
        let mine_saved = note_text_as_saved(mine);
        let (new_body, how) = if disk == base || mine_saved == disk {
            (mine_saved, BodyHow::Plain)
        } else if let Some(tail) = disk.strip_prefix(base) {
            let tail = tail.trim_start_matches('\n').trim_end().to_string();
            let merged = format!("{}\n\n{tail}", mine.trim_end());
            (note_text_as_saved(&merged), BodyHow::UnderYours(tail))
        } else {
            (mine_saved, BodyHow::Over)
        };
        if new_body == disk {
            let saved = self.note_saved(&n, None, "Nothing to change.".into());
            return Ok(BodyWrite {
                saved,
                body: disk,
                how,
            });
        }
        n.doc.body = new_body.clone();
        let op = self.commit_locked(
            &lock,
            "edit_note",
            Vec::new(),
            vec![n.id.clone()],
            vec![
                Change::write(n.rel.clone(), n.doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(original.as_bytes()))),
            ],
            None,
        )?;
        Ok(BodyWrite {
            saved: self.note_saved(&n, Some(op), "Saved.".into()),
            body: new_body,
            how,
        })
    }

    /// Optimistic-concurrency version of [`Vault::edit_note_part`]: verifies that part `index`
    /// still matches the Markdown entries the editor saw before writing, refusing with
    /// [`Error::Conflict`] if the entry changed or shifted externally.
    pub fn edit_note_part_checked(
        &self,
        spec: &str,
        index: usize,
        expected: &NotePartEdit,
        text: &str,
    ) -> Result<Saved> {
        self.edit_note_part_inner(spec, index, Some(expected), text)
    }

    fn edit_note_part_inner(
        &self,
        spec: &str,
        index: usize,
        expected: Option<&NotePartEdit>,
        text: &str,
    ) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut n = self.find_note(spec)?;
        let original = self.current_doc_bytes(&n.rel, &n.doc)?;
        let parts = self.note_parts(&n);
        if let Some(expected) = expected
            && NotePartEdit::capture(parts.iter().map(NotePart::edit_key), index).as_ref()
                != Some(expected)
        {
            return Err(Error::Conflict(
                "This entry changed or was removed on disk while you were editing it.".into(),
            ));
        }
        let Some(p) = parts.get(index) else {
            return Err(Error::NotFound(format!(
                "{} has no part {index}.",
                n.title()
            )));
        };
        let body = n.body().to_string();
        let t = text.trim();
        let last = p.whole.end >= body.len();
        let new_body = if index > 0 && t.is_empty() && p.image_lines.is_empty() {
            format!("{}{}", &body[..p.whole.start], &body[p.whole.end..])
        } else {
            let mut seg = String::new();
            if !t.is_empty() {
                seg.push_str(t);
                seg.push('\n');
            }
            if !p.image_lines.is_empty() {
                if !seg.is_empty() {
                    seg.push('\n');
                }
                for l in &p.image_lines {
                    seg.push_str(l);
                    seg.push('\n');
                }
            }
            if !last && !seg.is_empty() {
                seg.push('\n');
            }
            format!("{}{seg}{}", &body[..p.range.start], &body[p.range.end..])
        };
        let new_body = format!("{}\n", new_body.trim_end());
        if new_body.trim() == body.trim() && new_body.len() == body.len() {
            return Ok(self.note_saved(&n, None, "Nothing to change.".into()));
        }
        n.doc.body = new_body;
        let op = self.commit_locked(
            &lock,
            "edit_note",
            Vec::new(),
            vec![n.id.clone()],
            vec![
                Change::write(n.rel.clone(), n.doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(original.as_bytes()))),
            ],
            None,
        )?;
        Ok(self.note_saved(&n, Some(op), "Saved.".into()))
    }

    /// Gives a note a new title. Its file keeps its name, so its images stay where they are.
    pub fn set_note_title(&self, spec: &str, title: &str) -> Result<Saved> {
        self.set_note_title_inner(spec, None, title)
    }

    /// Optimistic-concurrency version of [`Vault::set_note_title`]: refuses with
    /// [`Error::Conflict`] if the title changed on disk since editing began.
    pub fn set_note_title_checked(
        &self,
        spec: &str,
        expected_title: &str,
        title: &str,
    ) -> Result<Saved> {
        self.set_note_title_inner(spec, Some(expected_title), title)
    }

    fn set_note_title_inner(
        &self,
        spec: &str,
        expected_title: Option<&str>,
        title: &str,
    ) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut n = self.find_note(spec)?;
        let original = self.current_doc_bytes(&n.rel, &n.doc)?;
        if let Some(exp) = expected_title
            && n.title() != one_line(exp)
        {
            return Err(Error::Conflict(
                "This note's title changed on disk while you were editing it. Your draft is still here — review the updated note and try again.".into(),
            ));
        }
        let title = one_line(title);
        if title.is_empty() {
            return Err(Error::Invalid("A note needs a title.".into()));
        }
        if n.doc.get_str("title").as_deref() == Some(title.as_str()) {
            return Ok(self.note_saved(&n, None, "Nothing to change.".into()));
        }
        n.doc.set("title", title.clone());
        let op = self.commit_locked(
            &lock,
            "edit_note",
            Vec::new(),
            vec![n.id.clone()],
            vec![
                Change::write(n.rel.clone(), n.doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(original.as_bytes()))),
            ],
            None,
        )?;
        Ok(self.note_saved(&n, Some(op), format!("Renamed it {title}.")))
    }

    /// Sets when a note comes back to the user, `YYYY-MM-DD` or `YYYY-MM-DD HH:MM` by their
    /// own clock, or clears it with None.
    pub fn set_note_remind(&self, spec: &str, remind: Option<&str>) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut n = self.find_note_for_caller(spec)?;
        let original = self.current_doc_bytes(&n.rel, &n.doc)?;
        let remind = remind
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(check_when)
            .transpose()?;
        if remind.clone().and_then(|(d, t)| joined(d, t)) == n.reminds() {
            return Ok(self.note_saved(&n, None, "Nothing to change.".into()));
        }
        match &remind {
            Some((day, _)) => n.doc.set("remind", day.clone()),
            None => n.doc.remove("remind"),
        }
        match remind.as_ref().and_then(|(_, t)| t.clone()) {
            Some(t) => n.doc.set("remind_at", t),
            None => n.doc.remove("remind_at"),
        }
        let op = self.commit_locked(
            &lock,
            "remind_note",
            Vec::new(),
            vec![n.id.clone()],
            vec![
                Change::write(n.rel.clone(), n.doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(original.as_bytes()))),
            ],
            None,
        )?;
        let msg = match &remind {
            Some((day, Some(t))) => format!("It comes back to you on {day} at {t}."),
            Some((day, None)) => format!("It comes back to you on {day}."),
            None => "Reminder cleared.".to_string(),
        };
        Ok(self.note_saved(&n, Some(op), msg))
    }

    /// Keeps a note at the top of the list, or lets it go.
    pub fn pin_note(&self, spec: &str, pinned: bool) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut n = self.find_note(spec)?;
        let original = self.current_doc_bytes(&n.rel, &n.doc)?;
        if n.is_pinned() == pinned {
            return Ok(self.note_saved(&n, None, "Nothing to change.".into()));
        }
        if pinned {
            n.doc.set("pinned", true);
        } else {
            n.doc.remove("pinned");
        }
        let op = self.commit_locked(
            &lock,
            "pin_note",
            Vec::new(),
            vec![n.id.clone()],
            vec![
                Change::write(n.rel.clone(), n.doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(original.as_bytes()))),
            ],
            None,
        )?;
        let msg = if pinned { "Pinned." } else { "Unpinned." };
        Ok(self.note_saved(&n, Some(op), msg.into()))
    }

    /// Puts a note away, or brings it back with `archived` false. An archived note leaves
    /// every list, and agents no longer see it, letters included.
    pub fn archive_note(&self, spec: &str, archived: bool) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut n = self.find_note_for_caller(spec)?;
        let original = self.current_doc_bytes(&n.rel, &n.doc)?;
        if n.is_archived() == archived {
            return Ok(self.note_saved(&n, None, "Nothing to change.".into()));
        }
        if archived {
            n.doc.set("archived", now_rfc3339());
        } else {
            n.doc.remove("archived");
        }
        let op = self.commit_locked(
            &lock,
            "archive_note",
            Vec::new(),
            vec![n.id.clone()],
            vec![
                Change::write(n.rel.clone(), n.doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(original.as_bytes()))),
            ],
            None,
        )?;
        let title = n.title();
        let msg = if archived {
            format!("Archived {title}.")
        } else {
            format!("{title} is back.")
        };
        Ok(self.note_saved(&n, Some(op), msg))
    }

    /// Deletes a note or letter. Its file goes to history, so Undo brings it back; pictures
    /// and recordings it holds stay where they are, for that Undo.
    pub fn delete_note(&self, spec: &str) -> Result<Saved> {
        let lock = self.write_lock()?;
        let n = self.find_note(spec)?;
        let original = self.current_doc_bytes(&n.rel, &n.doc)?;
        let op = self.commit_locked(
            &lock,
            "delete_note",
            Vec::new(),
            vec![n.id.clone()],
            vec![Change::delete(n.rel.clone()).if_unchanged(Some(sha256_hex(original.as_bytes())))],
            None,
        )?;
        let msg = format!("Deleted {}.", n.title());
        Ok(self.note_saved(&n, Some(op), msg))
    }

    fn summary(&self, n: &Note, labels: &mut Labels) -> NoteSummary {
        let about = n.about();
        let state = if n.is_letter() {
            match (n.acked_by(), n.acked_at()) {
                (Some(by), Some(at)) => format!("Letter, acknowledged by {by} at {at}"),
                (Some(by), None) => format!("Letter, acknowledged by {by}"),
                _ if n.is_proposed() => "Letter, waiting for you to send it".to_string(),
                _ => "Letter, waiting for an agent".to_string(),
            }
        } else if n.is_shared() {
            "Shared with agents".to_string()
        } else {
            "Private".to_string()
        };
        let state = if n.is_archived() {
            format!("{state}, archived")
        } else {
            state
        };
        NoteSummary {
            id: n.id.clone(),
            name: n.name.clone(),
            title: n.title(),
            about_label: about.as_ref().map(|a| labels.label(self, a)),
            home: about.as_ref().and_then(|a| labels.home(self, a)),
            about,
            letter: n.is_letter(),
            shared: n.is_shared(),
            proposed: n.is_letter() && n.is_proposed(),
            archived: n.is_archived(),
            pinned: n.is_pinned(),
            remind: n.remind(),
            remind_at: n.remind_at(),
            acked_by: n.acked_by(),
            acked_at: n.acked_at(),
            state,
            path: self.path(&n.rel).to_string_lossy().into_owned(),
        }
    }

    /// Summaries of these notes, with their labels worked out from one read of the vault.
    pub fn summaries(&self, notes: &[Note]) -> Vec<NoteSummary> {
        let mut labels = if notes.len() <= 8 {
            Labels::direct()
        } else {
            Labels::default()
        };
        notes.iter().map(|n| self.summary(n, &mut labels)).collect()
    }

    /// Summaries of the notes that pass `keep`, reading the notes folder once.
    fn summaries_where(&self, keep: impl Fn(&Note) -> bool) -> Vec<NoteSummary> {
        let all = self.notes().0;
        let mut labels = Labels::with_notes(&all);
        all.iter()
            .filter(|n| keep(n))
            .map(|n| self.summary(n, &mut labels))
            .collect()
    }

    /// Notes for people, oldest first. Archived notes only with [`NoteFilter::Archived`].
    pub fn note_list(&self, filter: NoteFilter) -> Vec<NoteSummary> {
        let mut list = self.every_note(filter);
        self.keep_what_caller_sees(&mut list);
        list
    }

    /// Whether the caller may have this note: the user any, an agent what's shared with agents
    /// and what it wrote itself. A door, not a lock: an agent that can read files can still
    /// open the note's own.
    fn caller_sees_note(&self, n: &Note) -> bool {
        by_user(self.agent())
            || self.agent_can_see_note(n)
            || n.by().as_deref() == Some(self.agent())
    }

    fn keep_what_caller_sees(&self, list: &mut Vec<NoteSummary>) {
        if !by_user(self.agent()) {
            list.retain(|s| {
                self.find_note(&format!("id:{}", s.id))
                    .is_ok_and(|n| self.caller_sees_note(&n))
            });
        }
    }

    /// A note by its id or title, for whoever asks: a private one isn't there for an agent.
    fn find_note_for_caller(&self, spec: &str) -> Result<Note> {
        let n = self.find_note(spec)?;
        if self.caller_sees_note(&n) {
            return Ok(n);
        }
        Err(Error::NotFound(format!(
            "No note {spec} that agents can see. The user's private notes stay theirs."
        )))
    }

    fn every_note(&self, filter: NoteFilter) -> Vec<NoteSummary> {
        match filter {
            NoteFilter::Letters => {
                let notes = self.notes_by_meta(|m| (m.flags & META_FLAG_FOR) != 0).0;
                let filtered: Vec<Note> = notes
                    .into_iter()
                    .filter(|n| !n.is_archived() && n.is_letter())
                    .collect();
                self.summaries(&filtered)
            }
            NoteFilter::Shared => {
                let notes = self.notes_by_meta(|m| (m.flags & META_FLAG_SHARE) != 0).0;
                let filtered: Vec<Note> = notes
                    .into_iter()
                    .filter(|n| !n.is_archived() && n.saved_kind().is_none() && n.is_shared())
                    .collect();
                self.summaries(&filtered)
            }
            NoteFilter::Archived => {
                let notes = self
                    .notes_by_meta(|m| (m.flags & META_FLAG_ARCHIVED) != 0)
                    .0;
                let filtered: Vec<Note> = notes.into_iter().filter(|n| n.is_archived()).collect();
                self.summaries(&filtered)
            }
            NoteFilter::All => {
                self.summaries_where(|n| !n.is_archived() && n.saved_kind().is_none())
            }
            NoteFilter::Loose => self.summaries_where(|n| {
                !n.is_archived() && n.saved_kind().is_none() && n.about().is_none()
            }),
        }
    }

    /// Notes about one project, profile or item, oldest first, for its page. Archived
    /// notes are left out.
    pub fn notes_about(&self, target: &Target) -> Vec<Note> {
        let needle = target.to_string();
        self.notes_by_meta(|m| {
            (m.flags & META_FLAG_ABOUT) != 0 && (m.about.is_empty() || m.about == needle)
        })
        .0
        .into_iter()
        .filter(|n| {
            !n.is_archived() && n.saved_kind().is_none() && n.about().as_ref() == Some(target)
        })
        .collect()
    }

    /// Notes whose `remind` date has come (today in UTC, or earlier).
    pub fn notes_due(&self) -> Vec<NoteSummary> {
        let mut list = self.notes_due_on(&today());
        self.keep_what_caller_sees(&mut list);
        list
    }

    /// Notes whose reminder is on `today` (`YYYY-MM-DD`) or earlier. With a time after it
    /// (`YYYY-MM-DD HH:MM`), a reminder at a time comes at that time. The app passes the
    /// local ones; files and `inl` keep UTC.
    pub fn notes_due_on(&self, today: &str) -> Vec<NoteSummary> {
        let notes = self.notes_by_meta(|m| (m.flags & META_FLAG_REMIND) != 0).0;
        let filtered: Vec<Note> = notes
            .into_iter()
            .filter(|n| !n.is_archived() && n.reminds().is_some_and(|r| has_come(&r, today)))
            .collect();
        self.summaries(&filtered)
    }

    /// When the next reminder after `now` comes.
    pub fn next_reminder(&self, now: &str) -> Option<String> {
        self.notes_by_meta(|m| (m.flags & META_FLAG_REMIND) != 0)
            .0
            .into_iter()
            .filter(|n| !n.is_archived())
            .filter_map(|n| n.reminds())
            .filter(|r| !has_come(r, now))
            .min()
    }

    /// A whole note, with its links checked and its backlinks.
    pub fn note_show(&self, spec: &str) -> Result<NoteView> {
        let n = self.find_note_for_caller(spec)?;
        Ok(NoteView {
            summary: self.summary(&n, &mut Labels::direct()),
            created: n.created(),
            by: n.by(),
            body: n.body().to_string(),
            links: self.link_list(&format!("id:{}", n.id))?,
        })
    }

    /// Collects desktop inbox and Saved entries in one content-validated scan.
    pub fn home_notes(&self, today: &str) -> HomeNotes {
        let notes = self
            .notes_by_meta(|m| {
                (m.flags & (META_FLAG_FOR | META_FLAG_REMIND | META_FLAG_SAVED)) != 0
            })
            .0;
        let mut proposed = Vec::new();
        let mut due = Vec::new();
        let mut saved = Vec::new();
        for note in notes {
            if note.is_archived() {
                continue;
            }
            if note.reminds().is_some_and(|r| has_come(&r, today)) {
                due.push(note.clone());
            }
            if note.is_letter() && note.is_proposed() {
                if note.saved_kind().is_some() {
                    saved.push(note.clone());
                }
                proposed.push(note);
            } else if note.saved_kind().is_some() {
                saved.push(note);
            }
        }
        HomeNotes {
            proposed_letters: proposed,
            reminders: self.summaries(&due),
            saved,
        }
    }

    /// Note-backed inbox entries for compatibility with existing core callers.
    pub fn note_attention(&self, today: &str) -> (Vec<Note>, Vec<NoteSummary>) {
        let notes = self.home_notes(today);
        (notes.proposed_letters, notes.reminders)
    }

    /// Letters no agent has acknowledged, about any of these targets, oldest first.
    pub fn letters_for(&self, targets: &[Target]) -> Vec<Note> {
        self.notes_by_meta(|m| (m.flags & META_FLAG_FOR) != 0)
            .0
            .into_iter()
            .filter(|n| {
                n.is_waiting()
                    && self.agent_can_see_note(n)
                    && n.about().is_some_and(|a| targets.contains(&a))
            })
            .collect()
    }

    /// The letters as agents receive them: after Main, the project and its account check.
    /// Each is cut to about [`LETTER_CHARS`], with a line saying how to read the rest.
    pub(crate) fn letters_text(&self, letters: &[Note]) -> String {
        let mut labels = Labels::default();
        letters
            .iter()
            .map(|n| self.letter_block(n, &mut labels))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The letters for `start`, kept so the whole start text stays under [`START_CHARS`]:
    /// `used` is what comes before them. Letters that don't fit are listed by title and
    /// id, so an agent can still read and acknowledge each one; fewer letters are shown
    /// whole when that's what it takes to list every other one.
    pub(crate) fn start_letters_text(&self, letters: &[Note], used: usize) -> String {
        let mut labels = Labels::default();
        let blocks: Vec<String> = letters
            .iter()
            .map(|n| self.letter_block(n, &mut labels))
            .collect();
        // The joining newline before the letters counts too.
        let room = START_CHARS.saturating_sub(used + 1);
        let mut shown = blocks.len();
        loop {
            let mut text = blocks[..shown].join("\n");
            let rest = &letters[shown..];
            let mut all_listed = true;
            if !rest.is_empty() {
                if !text.is_empty() {
                    text.push('\n');
                }
                let (more, all) = more_letters_text(rest, room.saturating_sub(chars(&text)));
                text.push_str(&more);
                all_listed = all;
            }
            // One whole letter fewer is better than a letter left off the list: each
            // one's id is how an agent reads and acknowledges it.
            if (chars(&text) <= room && all_listed) || shown == 0 {
                return text;
            }
            shown -= 1;
        }
    }

    /// A letter exactly as agents get it at start, cut to about [`LETTER_CHARS`].
    pub fn letter_agent_text(&self, spec: &str) -> Result<String> {
        let n = self.find_note(spec)?;
        Ok(self.letter_block(&n, &mut Labels::default()))
    }

    /// One letter, cut to about [`LETTER_CHARS`].
    fn letter_block(&self, n: &Note, labels: &mut Labels) -> String {
        let flag = match self.agent() {
            "" | "cli" | "mcp" => String::new(),
            a => format!(" --agent {a}"),
        };
        let from = match n.by() {
            Some(b) if !by_user(&b) => b,
            _ => "the user".to_string(),
        };
        let (to, when) = match n.about() {
            Some(Target::Profile(p)) => (
                format!("that load {}", labels.label(self, &Target::Profile(p))),
                "each time that profile loads",
            ),
            Some(Target::Project(p)) => (
                format!("working in {}", labels.label(self, &Target::Project(p))),
                "at every start there",
            ),
            Some(t) => match self.agent_about_label(&t) {
                Some(label) => (format!("working in {label}"), "at every start there"),
                None => (String::new(), ""),
            },
            None => (String::new(), ""),
        };
        let head = format!(
            "# Letter: {}\nFrom {from} to agents {to}. It shows {when} until an agent acknowledges it.\n\n",
            n.title()
        );
        let ack = format!(
            "When you've read it and acted on it, acknowledge it: `inl ack {}{flag}`, or the MCP tool ack with id {}.\n",
            n.id, n.id
        );
        let body = self.agent_body(n);
        let whole = chars(&head) + chars(&body) + 2 + chars(&ack);
        let body = if whole <= LETTER_CHARS {
            body
        } else {
            let more = format!(
                "That's the start of it. Read the whole letter with `inl get {}`, or the MCP tool get with id {}.",
                n.id, n.id
            );
            let room = LETTER_CHARS.saturating_sub(chars(&head) + chars(&ack) + chars(&more) + 4);
            format!("{}\n\n{more}", cut_text(&body, room))
        };
        let mut out = head;
        if !body.is_empty() {
            out.push_str(&body);
            out.push_str("\n\n");
        }
        out.push_str(&ack);
        out
    }

    /// The note's body for agents: images point at their full path.
    pub(crate) fn agent_body(&self, n: &Note) -> String {
        let dir = self.path(&format!("{NOTES_DIR}/{}", n.name));
        n.body()
            .trim()
            .replace(&format!("]({}/", n.name), &format!("]({}\\", dir.display()))
    }

    /// A shared note or a letter, as `get` gives it to agents.
    pub(crate) fn note_agent_text(&self, n: &Note) -> String {
        let mut t = format!("# {}\n", n.title());
        let raw_about = n.about();
        let about = raw_about.as_ref().and_then(|a| self.agent_about_label(a));
        let line = if n.is_letter() {
            let state = match (n.acked_by(), n.acked_at()) {
                (Some(by), Some(at)) => format!("Acknowledged by {by} at {at}."),
                (Some(by), None) => format!("Acknowledged by {by}."),
                _ => format!("Waiting: acknowledge it with inl ack {}.", n.id),
            };
            match about {
                Some(a) => format!("A letter to agents about {a}. {state}"),
                None => format!("A letter to agents. {state}"),
            }
        } else {
            match (about, raw_about) {
                (Some(a), _) => format!("A note about {a}, shared with agents."),
                (None, Some(_)) => "A note, shared with agents.".into(),
                (None, None) => "A loose note, shared with agents.".into(),
            }
        };
        t.push_str(&line);
        t.push('\n');
        if let Some(url) = n.saved_url() {
            t.push_str(&format!("\nWebsite: {url}\n"));
        }
        let body = self.agent_body(n);
        if !body.is_empty() {
            t.push('\n');
            t.push_str(&body);
            t.push('\n');
        }
        t.trim_end().to_string()
    }

    /// An agent says it has read a letter. It stops showing until the user re-sends it.
    pub fn ack(&self, id: &str) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut n = self.find_agent_note(id)?;
        let original = self.current_doc_bytes(&n.rel, &n.doc)?;
        if !n.is_letter() {
            return Err(Error::Invalid(format!(
                "{} is a note, not a letter, so there's nothing to acknowledge.",
                n.id
            )));
        }
        if let Some(by) = n.acked_by() {
            let at = n.acked_at().map(|a| format!(" at {a}")).unwrap_or_default();
            return Ok(self.note_saved(&n, None, format!("Already acknowledged by {by}{at}.")));
        }
        n.doc.set("acked_by", self.agent().to_string());
        n.doc.set("acked_at", now_rfc3339());
        let op = self.commit_locked(
            &lock,
            "ack",
            Vec::new(),
            vec![n.id.clone()],
            vec![
                Change::write(n.rel.clone(), n.doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(original.as_bytes()))),
            ],
            None,
        )?;
        Ok(self.note_saved(
            &n,
            Some(op),
            "Acknowledged. The letter won't show again unless the user re-sends it.".into(),
        ))
    }

    /// Shows an acknowledged letter again, or sends on a letter an agent proposed. It
    /// shows at every start until an agent acknowledges it.
    pub fn resend(&self, id: &str) -> Result<Saved> {
        self.only_the_user("Sending a letter on")?;
        let lock = self.write_lock()?;
        let mut n = self.find_note(id)?;
        let original = self.current_doc_bytes(&n.rel, &n.doc)?;
        if !n.is_letter() {
            return Err(Error::Invalid(format!("{} isn't a letter.", n.id)));
        }
        let proposed = n.is_proposed();
        if n.acked_by().is_none() && !proposed {
            return Ok(self.note_saved(
                &n,
                None,
                "No agent has acknowledged it yet, so it's still showing.".into(),
            ));
        }
        n.doc.remove("status");
        n.doc.remove("acked_by");
        n.doc.remove("acked_at");
        let op = self.commit_locked(
            &lock,
            "resend",
            Vec::new(),
            vec![n.id.clone()],
            vec![
                Change::write(n.rel.clone(), n.doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(original.as_bytes()))),
            ],
            None,
        )?;
        Ok(self.note_saved(
            &n,
            Some(op),
            if proposed {
                "Sent. Agents see it until one acknowledges it."
            } else {
                "Re-sent. Agents see it again until one acknowledges it."
            }
            .into(),
        ))
    }

    /// Shares a note with agents, or makes it private again.
    pub fn set_note_share(&self, id: &str, share: bool) -> Result<Saved> {
        self.only_the_user("Sharing a note with agents")?;
        let lock = self.write_lock()?;
        let mut n = self.find_note(id)?;
        let original = self.current_doc_bytes(&n.rel, &n.doc)?;
        if n.is_shared() == share {
            return Ok(self.note_saved(&n, None, "Nothing to change.".into()));
        }
        if share {
            n.doc.set("share", "agents");
        } else {
            n.doc.remove("share");
        }
        let op = self.commit_locked(
            &lock,
            "share_note",
            Vec::new(),
            vec![n.id.clone()],
            vec![
                Change::write(n.rel.clone(), n.doc.to_text()?)
                    .if_unchanged(Some(sha256_hex(original.as_bytes()))),
            ],
            None,
        )?;
        let msg = match (share, n.is_letter()) {
            (true, _) => "Shared with agents.",
            (false, true) => "Not shared. Agents still see it while it's a letter.",
            (false, false) => "Private again.",
        };
        Ok(self.note_saved(&n, Some(op), msg.into()))
    }

    pub(crate) fn note_saved(&self, n: &Note, op: Option<String>, message: String) -> Saved {
        Saved {
            kind: n
                .saved_kind()
                .map_or(if n.is_letter() { "letter" } else { "note" }, |k| k.key())
                .into(),
            id: n.id.clone(),
            profile: String::new(),
            path: self.path(&n.rel).to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op,
            message,
        }
    }

    /// Notes agents may see in search, if they're about a profile visible here.
    pub(crate) fn agent_notes(&self) -> Vec<Note> {
        self.notes_by_meta(|m| (m.flags & (META_FLAG_SHARE | META_FLAG_FOR)) != 0)
            .0
            .into_iter()
            .filter(|n| self.agent_can_see_note(n))
            .collect()
    }

    /// Centralised agent-visibility check for a note: must be visible to agents (shared or
    /// approved letter, not archived, not proposed) and not scoped to a folder-locked profile.
    pub(crate) fn agent_can_see_note(&self, n: &Note) -> bool {
        n.agents_see() && !self.note_hidden(n)
    }

    /// A note about a profile, an item in a profile, or another note locked to other folders.
    pub(crate) fn note_hidden(&self, n: &Note) -> bool {
        let mut seen = std::collections::HashSet::new();
        self.note_hidden_rec(n, &mut seen)
    }

    fn note_hidden_rec(&self, n: &Note, seen: &mut std::collections::HashSet<String>) -> bool {
        if !seen.insert(n.id.to_ascii_uppercase()) {
            return false;
        }
        match n.about() {
            Some(Target::Profile(p)) => !self.visible(&p),
            Some(Target::Id(id)) => match self.find_any(&id, true) {
                Ok(Holder::Item(item)) => !self.visible(&item.profile),
                Ok(Holder::Note(other)) => self.note_hidden_rec(&other, seen),
                Ok(_) | Err(Error::NotFound(_)) => false,
                Err(_) => true,
            },
            _ => false,
        }
    }
}

fn read_note(
    path: &std::path::Path,
    name: String,
    rel: String,
) -> std::result::Result<Note, String> {
    let bytes = fs::read(path).map_err(|error| format!("{rel}: {error}"))?;
    parse_note(&bytes, name, rel)
}
