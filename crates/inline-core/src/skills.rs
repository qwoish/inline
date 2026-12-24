//! The skills on this PC: folders with a `SKILL.md` that AI tools read by themselves. Inline
//! reads them where the tools keep them and never writes there. What you add (a group of your
//! own, a note, the profiles one belongs to) is in `<vault>/skills.toml`. A skill linked to a
//! profile is named to every agent that loads the profile, whatever tool it runs in.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::store::{Change, sha256_hex};
use crate::util::one_line;
use crate::{Error, Result, Vault, first_sentence};

pub(crate) const FILE: &str = "skills.toml";
const TOP: &str = "# Your skills: groups, notes, and the profiles they belong to.\n\n";
/// The head of a `SKILL.md` that says what it's for; the longest seen is under 4 KB.
const HEAD: u64 = 16 * 1024;
/// How much of what a skill is for goes to agents with a profile.
const SAYS_CHARS: usize = 160;

/// Where the tools keep skills under your user folder, and who reads each.
const PLACES: [(&str, &[&str]); 7] = [
    (".claude/skills", &["Claude Code"]),
    (".agents/skills", &["Codex", "Gemini"]),
    (".codex/skills", &["Codex"]),
    (".gemini/skills", &["Gemini"]),
    (".cursor/skills", &["Cursor"]),
    (".copilot/skills", &["Copilot"]),
    (".hub-global/skills", &[]),
];

/// The groups Inline sorts skills into by itself, and the words that put one there. A word that
/// ends in `*` fits any longer one. The first group wins when two fit as well.
const GROUPS: [(&str, &str); 10] = [
    (
        "Design",
        "design redesign* ui ux hig interface* layout* typography landing canvas palette hallmark \
         impeccable accessibility a11y wcag figma visual*",
    ),
    (
        "Video and motion",
        "video* motion anim* cinematic film youtube* voice* promo anime explainer title mv remotion",
    ),
    (
        "Cloud",
        "azure* aws gcp cloud kubernetes helm terraform docker* ms365 snowflake observability slo \
         devops",
    ),
    (
        "Code",
        "code* codebase coding minimalist engineer* senior api database* sql tdd test* testing git monorepo pr \
         review* debug* dependency migration refactor* performance ci cd security pentest \
         changelog* release* saas* stripe browser* playwright* frontend backend fullstack rag ml \
         tech stack architect* incident* runbook* secrets env worktree coverage bug*",
    ),
    (
        "Agents and prompts",
        "agent* prompt* skill* grill* mcp llm* claude cursor* hook* rule* subagent* memory zenflow* zen \
         fable* karpathy context loop goal autopilot orchestrat* handoff self eval* workflow*",
    ),
    (
        "Writing",
        "writ* copy* content* document* docs readme brief summar* humanizer research* paper \
         literature litreview notebooklm syllabus book* wiki caveman markdown md",
    ),
    (
        "Marketing",
        "market* seo ads ad ad-creative campaign* cro brand* social launch* growth email* \
         audience competitor* competitive webinar* referral* popup* paywall* signup* onboarding \
         twitter aeo",
    ),
    (
        "Compliance",
        "compliance iso* gdpr fda soc2 audit* regulatory qms qmr mdr* isms ra capa risk* legal \
         eu governance policy patent*",
    ),
    (
        "Office files",
        "docx xlsx pptx pdf office excel spreadsheet* slides workspace word powerpoint",
    ),
    (
        "Business",
        "business* advisor* ceo cfo cto coo cmo cro* chro cpo ciso caio cdo cco gc vpe board* \
         founder* executive* sales revenue* finance financial pricing* deal* commercial* product* \
         company customer* strateg* c-level level meeting* roadmap* scrum jira* confluence* \
         atlassian* procurement* vendor* rfp* contract* market okr* org inbox* experiment* culture* partnership* \
         hiring interview* grants operations ops",
    ),
];

/// Their names, in the order they're shown.
pub const SKILL_GROUPS: [&str; 10] = {
    let mut out = [""; 10];
    let mut i = 0;
    while i < 10 {
        out[i] = GROUPS[i].0;
        i += 1;
    }
    out
};

/// Where a skill nothing says anything about goes.
pub const UNSORTED: &str = "Unsorted";

/// One place a skill is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkillPlace {
    /// Its own folder there.
    pub folder: PathBuf,
    /// The tools that read that place by themselves.
    pub read_by: Vec<String>,
}

/// A skill, once, however many tools have it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Skill {
    pub name: String,
    /// What it's for, as its own file says it.
    pub says: String,
    pub group: String,
    /// Whether you or an agent chose the group, or Inline worked it out.
    pub sorted: bool,
    pub note: String,
    /// The profiles it's named in.
    pub profiles: Vec<String>,
    /// Every place it's in, the one Inline reads first.
    pub places: Vec<SkillPlace>,
    /// Two places have a different `SKILL.md` for it.
    pub differs: bool,
    pub changed_ms: u64,
}

impl Skill {
    pub fn file(&self) -> PathBuf {
        let at = self.places.first().map(|p| p.folder.join("SKILL.md"));
        at.unwrap_or_default()
    }

    /// What its file says, without the head tools read.
    pub fn body(&self) -> Result<String> {
        let path = self.file();
        let bytes = fs::read(&path).map_err(|e| Error::io(path.display(), e))?;
        let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
        let text = text.trim_start_matches('\u{feff}');
        let body = text
            .strip_prefix("---\n")
            .and_then(|t| t.split_once("\n---"))
            .map_or(text, |(_, rest)| rest.trim_start_matches('-'));
        Ok(body.trim().to_string())
    }

    /// The tools that have it without being told.
    pub fn read_by(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for t in self.places.iter().flat_map(|p| &p.read_by) {
            if !out.contains(t) {
                out.push(t.clone());
            }
        }
        out
    }

    /// How much each of these words says about it: most in its name, nothing when it isn't
    /// there. A word counts where one starts with it, so `ui` doesn't find `build`.
    fn answers(&self, words: &[String]) -> Vec<f32> {
        let name = self.name.to_lowercase();
        let rest = format!("{} {} {}", self.says, self.group, self.note).to_lowercase();
        let starts = |text: &str, w: &str| {
            text.split(|c: char| !c.is_alphanumeric())
                .any(|t| t.starts_with(w))
        };
        let of = |w: &String| match () {
            _ if name == *w => 5.0,
            _ if starts(&name, w) || (w.len() > 3 && name.contains(w.as_str())) => 3.0,
            _ if starts(&rest, w) => 1.0,
            _ => 0.0,
        };
        words.iter().map(of).collect()
    }
}

/// Words people type around what they mean.
const FILLER: &str = "a an and are be better can check create do for from get give good help how i in is \
                      it look looks make me more my need of on or please some something that the \
                      this to use want when with";

/// The skills that answer what was typed, best first, by their place in `all`. Those with
/// every word; when none has them all, the closest, where a rare word says more than one that
/// half of them have. Nothing typed is them all.
pub fn find_skills(all: &[Skill], typed: &str) -> Vec<usize> {
    let typed = typed.to_lowercase();
    let mut words: Vec<String> = typed
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    if words
        .iter()
        .any(|w| !FILLER.split_whitespace().any(|f| f == w))
    {
        words.retain(|w| !FILLER.split_whitespace().any(|f| f == w));
    }
    // `videos` is after `video` too.
    for w in &mut words {
        if w.len() > 4 && w.ends_with('s') && !w.ends_with("ss") {
            w.pop();
        }
    }
    if words.is_empty() {
        return (0..all.len()).collect();
    }
    let hits: Vec<Vec<f32>> = all.iter().map(|s| s.answers(&words)).collect();
    let weight = |w: usize| {
        let with = hits.iter().filter(|h| h[w] > 0.0).count();
        (all.len() as f32 / with.max(1) as f32).ln() + 0.1
    };
    let weights: Vec<f32> = (0..words.len()).map(weight).collect();
    let every = |h: &Vec<f32>| h.iter().all(|x| *x > 0.0);
    let some_have_every = hits.iter().any(every);
    let mut found: Vec<(usize, f32)> = hits
        .iter()
        .enumerate()
        .filter(|(_, h)| !some_have_every || every(h))
        .map(|(i, h)| {
            let score: f32 = h.iter().zip(&weights).map(|(x, w)| x * w).sum();
            // One you linked yourself is likelier the one you mean.
            let yours = if all[i].profiles.is_empty() { 1.0 } else { 2.0 };
            (i, score * yours)
        })
        .collect();
    let best = found.iter().map(|f| f.1).fold(0.0, f32::max);
    found.retain(|f| f.1 > 0.0 && (some_have_every || f.1 >= best * 0.4));
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    found.into_iter().map(|f| f.0).collect()
}

/// What to change about a skill. What's `None` stays.
#[derive(Debug, Clone, Default)]
pub struct SkillEdit {
    /// Empty gives it back to Inline's own sorting.
    pub group: Option<String>,
    pub note: Option<String>,
    pub link: Vec<String>,
    pub unlink: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Mark {
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    group: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    note: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    profiles: Vec<String>,
    #[serde(flatten)]
    other: toml::Table,
}

#[derive(Default, Serialize, Deserialize)]
struct Book {
    /// More folders to look in, beside the tools' own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    folders: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    skill: Vec<Mark>,
    #[serde(flatten)]
    other: toml::Table,
}

/// The value of a key at the head of a `SKILL.md`, on one line. Read loosely: many aren't
/// valid YAML, and the tools take them anyway.
fn head_value(text: &str, key: &str) -> String {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next().map(str::trim) != Some("---") {
        return String::new();
    }
    let mut out: Option<String> = None;
    for line in lines.take_while(|l| l.trim_end() != "---") {
        let inside = line.starts_with([' ', '\t']);
        match &mut out {
            Some(s) if inside || line.trim().is_empty() => {
                s.push(' ');
                s.push_str(line.trim());
            }
            Some(_) => break,
            None => {
                let rest = line.strip_prefix(key).and_then(|r| r.strip_prefix(':'));
                out = rest.map(|r| match r.trim() {
                    ">" | "|" | ">-" | "|-" | ">+" | "|+" => String::new(),
                    r => r.to_string(),
                });
            }
        }
    }
    let said = one_line(out.unwrap_or_default().trim());
    for q in ['"', '\''] {
        if let Some(s) = said.strip_prefix(q).and_then(|s| s.strip_suffix(q)) {
            return s.replace("\\\"", "\"").replace("''", "'");
        }
    }
    said
}

/// Where Inline would put a skill, going by its name and then by what it's for.
fn sort_into(name: &str, says: &str) -> &'static str {
    let words = |s: &str| -> Vec<String> {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    let (name, says) = (words(name), words(says));
    let has = |all: &[String], k: &str| match k.strip_suffix('*') {
        Some(k) => all.iter().filter(|w| w.starts_with(k)).count(),
        None => all.iter().filter(|w| *w == k).count(),
    };
    let mut best = (UNSORTED, 1);
    for (group, keys) in GROUPS {
        let score: usize = keys
            .split_whitespace()
            .map(|k| has(&name, k) * 4 + has(&says, k).min(2))
            .sum();
        if score > best.1 {
            best = (group, score);
        }
    }
    best.0
}

/// A folder's `SKILL.md`: what it's for, its hash, and when it changed.
fn read_skill(folder: &Path) -> Option<(String, String, u64)> {
    let path = folder.join("SKILL.md");
    let mut head = Vec::new();
    let f = fs::File::open(&path).ok()?;
    let meta = f.metadata().ok()?;
    f.take(HEAD).read_to_end(&mut head).ok()?;
    let ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64);
    let says = head_value(&String::from_utf8_lossy(&head), "description");
    Some((says, format!("{}{}", meta.len(), sha256_hex(&head)), ms))
}

/// The file's text as Inline writes it, for one put together by an undo (`lists.rs`).
pub(crate) fn rewrite(text: &str) -> Option<String> {
    let all: Book = toml::from_str(text).ok()?;
    Some(format!("{TOP}{}", toml::to_string_pretty(&all).ok()?))
}

impl Vault {
    fn skill_file(&self) -> Result<(Book, Option<String>)> {
        let path = self.root().join(FILE);
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Book::default(), None));
            }
            Err(e) => return Err(Error::io(path.display(), e)),
        };
        let book = toml::from_str(&text).map_err(|e| {
            Error::Invalid(format!(
                "Inline can't read {}: {}",
                path.display(),
                one_line(e.message())
            ))
        })?;
        Ok((book, Some(sha256_hex(text.as_bytes()))))
    }

    /// The folders skills are looked for in, that are there, and who reads each.
    fn skill_folders(book: &Book) -> Vec<(PathBuf, Vec<String>)> {
        let home = crate::places::home();
        let own = PLACES.iter().map(|(at, by)| {
            let by = by.iter().map(|b| b.to_string()).collect();
            (at.split('/').fold(home.clone(), |p, s| p.join(s)), by)
        });
        let more = book.folders.iter().map(|f| (f.clone(), Vec::new()));
        own.chain(more).filter(|(p, _)| p.is_dir()).collect()
    }

    fn found_skill(
        name: &str,
        folders: &[(PathBuf, Vec<String>)],
        mark: Option<&Mark>,
    ) -> Option<Skill> {
        let mut out = Skill {
            name: name.to_string(),
            ..Skill::default()
        };
        let mut first = String::new();
        for (at, by) in folders {
            let folder = at.join(name);
            let Some((says, hash, ms)) = read_skill(&folder) else {
                continue;
            };
            if out.places.is_empty() {
                (out.says, first, out.changed_ms) = (says, hash, ms);
            } else {
                out.differs |= hash != first;
            }
            out.places.push(SkillPlace {
                folder,
                read_by: by.clone(),
            });
        }
        if out.places.is_empty() {
            return None;
        }
        if let Some(m) = mark {
            out.group = m.group.clone();
            out.note = m.note.clone();
            out.profiles = m.profiles.clone();
        }
        out.sorted = !out.group.is_empty();
        if !out.sorted {
            out.group = sort_into(&out.name, &out.says).to_string();
        }
        Some(out)
    }

    /// Every skill on this PC, A to Z, each once. Reads a small file for each, so call it away
    /// from the window.
    pub fn skills(&self) -> Result<Vec<Skill>> {
        let book = self.skill_file()?.0;
        let folders = Self::skill_folders(&book);
        let marks: HashMap<String, &Mark> = book
            .skill
            .iter()
            .map(|m| (m.name.to_lowercase(), m))
            .collect();
        let mut names: Vec<String> = folders
            .iter()
            .flat_map(|(at, _)| fs::read_dir(at).into_iter().flatten().flatten())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !n.starts_with('.'))
            .collect();
        names.sort_by_cached_key(|n| n.to_lowercase());
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        Ok(names
            .iter()
            .filter_map(|n| {
                let mark = marks.get(&n.to_lowercase()).copied();
                Self::found_skill(n, &folders, mark)
            })
            .collect())
    }

    /// The skill with this name.
    pub fn skill(&self, name: &str) -> Result<Skill> {
        let name = name.trim();
        let none = || Error::NotFound(format!("There's no skill called {name} on this PC."));
        // A name is one folder's, never a way to somewhere else.
        if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', ':']) {
            return Err(none());
        }
        let book = self.skill_file()?.0;
        let mark = book
            .skill
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(name));
        Self::found_skill(name, &Self::skill_folders(&book), mark).ok_or_else(none)
    }

    /// Sorts skills, notes something about them, or links them to profiles. Returns what
    /// `undo` takes. The skills' own files stay as they are.
    pub fn edit_skills(&self, names: &[String], edit: &SkillEdit) -> Result<String> {
        let mut found = Vec::new();
        for n in names {
            found.push(self.skill(n)?.name);
        }
        let what = match &found[..] {
            [] => return Err(Error::Invalid("Say which skill.".into())),
            [one] => one.clone(),
            all => format!("{} skills", crate::util::count_word(all.len())),
        };
        let mut link = Vec::new();
        for p in &edit.link {
            link.push(self.load_visible(p)?.name);
        }
        let lock = self.write_lock()?;
        let (mut book, was) = self.skill_file()?;
        for name in found {
            let same = |m: &Mark| m.name.eq_ignore_ascii_case(&name);
            let i = book.skill.iter().position(same).unwrap_or_else(|| {
                book.skill.push(Mark {
                    name: name.clone(),
                    ..Mark::default()
                });
                book.skill.len() - 1
            });
            let m = &mut book.skill[i];
            if let Some(g) = &edit.group {
                m.group = one_line(g.trim());
            }
            if let Some(n) = &edit.note {
                m.note = one_line(n.trim());
            }
            for p in &link {
                if !m.profiles.contains(p) {
                    m.profiles.push(p.clone());
                }
            }
            let gone = |p: &String| edit.unlink.iter().any(|u| u.eq_ignore_ascii_case(p));
            m.profiles.retain(|p| !gone(p));
        }
        // One with nothing said about it any more needs no line.
        book.skill.retain(|m| {
            !(m.group.is_empty()
                && m.note.is_empty()
                && m.profiles.is_empty()
                && m.other.is_empty())
        });
        book.skill.sort_by_cached_key(|m| m.name.to_lowercase());
        let text = toml::to_string_pretty(&book)
            .map_err(|e| Error::Invalid(format!("Couldn't write your skills: {e}")))?;
        let change = Change::write(FILE, format!("{TOP}{text}")).if_unchanged(was);
        let items = vec![format!("skill:{what}")];
        self.commit_locked(&lock, "edit_skill", vec![], items, vec![change], None)
    }

    /// The lines a profile says about the skills linked to it. A skill that's gone, or a file
    /// that can't be read, never gets in the way of the profile.
    pub(crate) fn skill_lines(&self, profile: &str) -> Vec<String> {
        let Ok((book, _)) = self.skill_file() else {
            return Vec::new();
        };
        let mine: Vec<&Mark> = book
            .skill
            .iter()
            .filter(|m| m.profiles.iter().any(|p| p == profile))
            .collect();
        if mine.is_empty() {
            return Vec::new();
        }
        let folders = Self::skill_folders(&book);
        mine.into_iter()
            .filter_map(|m| Self::found_skill(&m.name, &folders, Some(m)))
            .map(|s| {
                let says = match s.note.is_empty() {
                    true => first_sentence(&s.says).unwrap_or_default(),
                    false => s.note.clone(),
                };
                let says = crate::util::truncate(&says, SAYS_CHARS);
                format!("{}: {says} ({})", s.name, s.file().display())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(at: &Path, name: &str, head: &str) {
        fs::create_dir_all(at.join(name)).unwrap();
        fs::write(at.join(name).join("SKILL.md"), head).unwrap();
    }

    #[test]
    fn the_head_of_a_skill_is_read_as_people_write_it() {
        let v = |t: &str| head_value(t, "description");
        assert_eq!(
            v("---\nname: a\ndescription: Use it: often\n---\n"),
            "Use it: often"
        );
        assert_eq!(
            v("---\r\ndescription: \"Say \\\"hi\\\"\"\r\n---\r\n"),
            "Say \"hi\""
        );
        assert_eq!(
            v("\u{feff}---\ndescription: >-\n  One line\n  and more.\nlicense: MIT\n---\n"),
            "One line and more."
        );
        assert_eq!(v("# No head\ndescription: not this\n"), "");
    }

    #[test]
    fn skills_sort_themselves() {
        assert_eq!(
            sort_into("ui-ux-pro-max", "UI/UX design intelligence."),
            "Design"
        );
        assert_eq!(sort_into("azure-cosmos-py", "Azure Cosmos SDK"), "Cloud");
        assert_eq!(sort_into("tdd-guide", "Test-driven development"), "Code");
        assert_eq!(sort_into("zq", "Nothing known"), UNSORTED);
    }

    #[test]
    fn a_linked_skill_is_named_with_its_profile() {
        let dir = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let v = Vault::open(dir.path()).unwrap().with_agent("app");
        let folders = toml::to_string(&Book {
            folders: vec![a.path().into(), b.path().into()],
            ..Book::default()
        });
        fs::write(dir.path().join(FILE), folders.unwrap()).unwrap();
        let head = "---\ndescription: Checks a zq screen. Then more.\n---\nHello";
        make(a.path(), "zq-screens", head);
        make(b.path(), "zq-screens", "---\ndescription: older\n---\n");
        make(b.path(), "zq-other", "no head");

        let mine: Vec<Skill> = v.skills().unwrap();
        let s = mine.iter().find(|s| s.name == "zq-screens").unwrap();
        assert_eq!((s.places.len(), s.differs, s.sorted), (2, true, false));
        assert!(s.says.starts_with("Checks a zq"));
        assert!(mine.iter().any(|s| s.name == "zq-other"));
        assert_eq!(s.body().unwrap(), "Hello");
        assert_eq!(find_skills(&mine, "how do i make zq checks").len(), 1);
        assert!(find_skills(&mine, "zebra").is_empty());

        v.new_profile("zq-kind", "Screens", None, &[]).unwrap();
        let before = v.load_profile("zq-kind").unwrap();
        let edit = SkillEdit {
            link: vec!["zq-kind".into()],
            group: Some("Mine".into()),
            ..SkillEdit::default()
        };
        let op = v.edit_skills(&["zq-screens".into()], &edit).unwrap();
        let text = v.load_profile("zq-kind").unwrap();
        assert!(
            text.contains("- zq-screens: Checks a zq screen. ("),
            "{text}"
        );
        assert!(text.contains("SKILL.md)"));
        assert_eq!(v.skill("zq-screens").unwrap().group, "Mine");

        let said = v.history(false, 5).unwrap();
        assert_eq!((&*said[0].did, &*said[0].title), ("Changed", "zq-screens"));
        v.undo(Some(&op)).unwrap();
        assert_eq!(v.load_profile("zq-kind").unwrap(), before);

        assert!(v.skill("..").is_err() && v.skill("a/b").is_err());
        assert!(v.edit_skills(&["nope-zq".into()], &edit).is_err());
    }
}
