//! Typed links. Rules, references, memory, notes and projects carry a `links:` list in
//! their frontmatter; each entry points at a vault item, a profile, a project, a web
//! address, a file, or a file inside a project, with an optional "why". Backlinks are
//! worked out by reading the vault when asked, with no index on disk. Inline only looks
//! at files outside the vault: it never moves, changes or removes them.

use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use yaml_serde::{Mapping, Value};

use crate::frontmatter::Doc;
use crate::notes::Note;
use crate::store::Change;
use crate::util::{absolute, one_line, truncate};
use crate::vault::{PROFILE_FILE, check_profile_name};
use crate::{Error, Item, Kind, Profile, Project, Result, Saved, Vault};

/// What a link points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A rule, reference, memory or note, by its full id.
    Id(String),
    Profile(String),
    Project(String),
    Url(String),
    /// A file or folder on disk, by its absolute path.
    File(String),
    /// A file inside a project's folder, so it survives moving the repo.
    ProjectFile {
        project: String,
        path: String,
    },
}

const PREFIXES: [&str; 6] = [
    "id:",
    "profile:",
    "project:",
    "url:",
    "file:",
    "project-file:",
];

const HOW: &str = "Use id:<id>, profile:<name>, project:<name>, url:<address>, file:<path> or project-file:<project>/<path>.";

impl Target {
    /// Parses a typed target such as `url:https://…` or `project-file:inline/src/main.rs`.
    pub fn parse(s: &str) -> Result<Target> {
        let s = s.trim();
        let Some((kind, rest)) = s.split_once(':') else {
            return Err(Error::Invalid(format!(
                "\"{s}\" isn't a link target. {HOW}"
            )));
        };
        let rest = rest.trim();
        if rest.is_empty() {
            return Err(Error::Invalid(format!(
                "\"{s}\" has nothing after the colon."
            )));
        }
        match kind.trim().to_ascii_lowercase().as_str() {
            "id" => Ok(Target::Id(rest.to_ascii_uppercase())),
            "profile" => Ok(Target::Profile(check_profile_name(rest)?)),
            "project" => Ok(Target::Project(rest.to_ascii_lowercase())),
            "url" => {
                let low = rest.to_ascii_lowercase();
                if low.starts_with("http://") || low.starts_with("https://") {
                    Ok(Target::Url(rest.to_string()))
                } else {
                    Err(Error::Invalid(format!(
                        "\"{rest}\" isn't a web address: it should start with https:// or http://."
                    )))
                }
            }
            "file" => Ok(Target::File(rest.to_string())),
            "project-file" => {
                let rest = rest.replace('\\', "/");
                let Some((project, path)) = rest.split_once('/') else {
                    return Err(Error::Invalid(format!(
                        "\"{s}\" needs a project and a path: project-file:<project>/<path>."
                    )));
                };
                let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
                if project.trim().is_empty()
                    || parts.is_empty()
                    || parts.iter().any(|p| *p == ".." || *p == ".")
                {
                    return Err(Error::Invalid(format!(
                        "\"{s}\" needs a project and a path inside it: project-file:<project>/<path>."
                    )));
                }
                Ok(Target::ProjectFile {
                    project: project.trim().to_ascii_lowercase(),
                    path: parts.join("/"),
                })
            }
            other => Err(Error::Invalid(format!(
                "\"{other}:\" isn't a link type. {HOW}"
            ))),
        }
    }

    /// True for `file:` and `project-file:` targets.
    pub fn is_file(&self) -> bool {
        matches!(self, Target::File(_) | Target::ProjectFile { .. })
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Target::Id(v) => write!(f, "id:{v}"),
            Target::Profile(v) => write!(f, "profile:{v}"),
            Target::Project(v) => write!(f, "project:{v}"),
            Target::Url(v) => write!(f, "url:{v}"),
            Target::File(v) => write!(f, "file:{v}"),
            Target::ProjectFile { project, path } => write!(f, "project-file:{project}/{path}"),
        }
    }
}

impl Serialize for Target {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

/// One entry of a `links:` list.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Link {
    pub to: Target,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

fn entry_link(v: &Value) -> Option<Link> {
    match v {
        Value::String(s) => Target::parse(s).ok().map(|to| Link { to, why: None }),
        Value::Mapping(m) => {
            let to = Target::parse(m.get("to")?.as_str()?).ok()?;
            let why = m
                .get("why")
                .and_then(Value::as_str)
                .map(one_line)
                .filter(|w| !w.is_empty());
            Some(Link { to, why })
        }
        _ => None,
    }
}

/// The links a file's frontmatter lists. Entries Inline can't read are skipped here
/// and left in the file untouched.
pub(crate) fn doc_links(doc: &Doc) -> Vec<Link> {
    match doc.meta.get("links") {
        Some(Value::Sequence(seq)) => seq.iter().filter_map(entry_link).collect(),
        _ => Vec::new(),
    }
}

fn links_seq(doc: &Doc, rel: &str) -> Result<Vec<Value>> {
    match doc.meta.get("links") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Sequence(s)) => Ok(s.clone()),
        Some(_) => Err(Error::Invalid(format!(
            "{rel}: links isn't a list, so Inline won't change it. Fix it by hand first."
        ))),
    }
}

/// Adds a link, or updates its "why" if the target is already there. False when nothing changed.
fn put_link(doc: &mut Doc, rel: &str, link: &Link) -> Result<bool> {
    let mut seq = links_seq(doc, rel)?;
    let mut m = Mapping::new();
    m.insert(
        Value::String("to".into()),
        Value::String(link.to.to_string()),
    );
    if let Some(w) = &link.why {
        m.insert(Value::String("why".into()), Value::String(w.clone()));
    }
    let entry = Value::Mapping(m);
    match seq
        .iter()
        .position(|v| entry_link(v).is_some_and(|l| l.to == link.to))
    {
        Some(i) if seq[i] == entry => return Ok(false),
        Some(i) => seq[i] = entry,
        None => seq.push(entry),
    }
    doc.set("links", Value::Sequence(seq));
    Ok(true)
}

/// Removes the link to `to`. False when there was none.
fn drop_link(doc: &mut Doc, rel: &str, to: &Target) -> Result<bool> {
    let mut seq = links_seq(doc, rel)?;
    let before = seq.len();
    seq.retain(|v| entry_link(v).is_none_or(|l| l.to != *to));
    if seq.len() == before {
        return Ok(false);
    }
    if seq.is_empty() {
        doc.remove("links");
    } else {
        doc.set("links", Value::Sequence(seq));
    }
    Ok(true)
}

/// Something that can carry links: a profile item, a note or a project.
#[derive(Debug, Clone)]
pub enum Holder {
    Item(Item),
    Note(Note),
    Project(Project),
    /// A profile, by its `profile.md`, whose relative path is kept beside it.
    Profile(Box<Profile>, String),
}

impl Holder {
    pub fn rel(&self) -> &str {
        match self {
            Holder::Item(i) => &i.rel,
            Holder::Note(n) => &n.rel,
            Holder::Project(p) => &p.rel,
            Holder::Profile(_, rel) => rel,
        }
    }
    pub fn doc(&self) -> &Doc {
        match self {
            Holder::Item(i) => &i.doc,
            Holder::Note(n) => &n.doc,
            Holder::Project(p) => &p.doc,
            Holder::Profile(p, _) => &p.doc,
        }
    }
    fn doc_mut(&mut self) -> &mut Doc {
        match self {
            Holder::Item(i) => &mut i.doc,
            Holder::Note(n) => &mut n.doc,
            Holder::Project(p) => &mut p.doc,
            Holder::Profile(p, _) => &mut p.doc,
        }
    }
    /// The target that points here: `id:<id>` or `project:<name>`.
    pub fn key(&self) -> Target {
        match self {
            Holder::Item(i) => Target::Id(i.id.to_ascii_uppercase()),
            Holder::Note(n) => Target::Id(n.id.to_ascii_uppercase()),
            Holder::Project(p) => Target::Project(p.name.clone()),
            Holder::Profile(p, _) => Target::Profile(p.name.clone()),
        }
    }
    pub fn links(&self) -> Vec<Link> {
        doc_links(self.doc())
    }
    /// "Rule in ui: …", "Note: …", "Project Inline".
    pub fn label(&self) -> String {
        match self {
            Holder::Item(i) => {
                let what = match i.kind {
                    Kind::Rule => "Rule",
                    Kind::Reference => "Reference",
                    Kind::Memory => "Memory",
                };
                let text = match i.kind {
                    Kind::Rule => i.text(),
                    _ => i.title(),
                };
                format!("{what} in {}: {}", i.profile, truncate(&text, 80))
            }
            Holder::Note(n) => {
                let what = if n.is_letter() { "Letter" } else { "Note" };
                format!("{what}: {}", truncate(&n.title(), 80))
            }
            Holder::Project(p) => format!("Project {}", p.title()),
            Holder::Profile(p, _) => format!("Profile {}", p.title()),
        }
    }
    /// A note agents may not see.
    pub fn is_private(&self) -> bool {
        matches!(self, Holder::Note(n) if !n.agents_see())
    }
    fn profiles(&self) -> Vec<String> {
        match self {
            Holder::Item(i) => vec![i.profile.clone()],
            Holder::Note(n) => match n.about() {
                Some(Target::Profile(p)) => vec![p],
                _ => Vec::new(),
            },
            Holder::Project(_) => Vec::new(),
            Holder::Profile(p, _) => vec![p.name.clone()],
        }
    }
    fn id(&self) -> String {
        match self {
            Holder::Item(i) => i.id.clone(),
            Holder::Note(n) => n.id.clone(),
            Holder::Project(p) => p.name.clone(),
            Holder::Profile(p, _) => format!("profile:{}", p.name),
        }
    }
}

/// A link as a person sees it: where it goes, and whether a file is still there.
#[derive(Debug, Clone, Serialize)]
pub struct LinkView {
    pub to: Target,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The item's label, the project's title, the address or the path.
    pub what: String,
    /// True when the target can't be found.
    pub missing: bool,
    /// Said plainly when it's missing: what was looked for, and where.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// For a missing file: files with the same name inside the project, as targets.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<Target>,
}

/// Something that links to an item.
#[derive(Debug, Clone, Serialize)]
pub struct Backlink {
    pub from: Target,
    pub what: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// A private note: shown to the user, never to agents.
    pub private: bool,
}

/// `inl link list`: an item's links and what links to it.
#[derive(Debug, Clone, Serialize)]
pub struct LinkList {
    pub key: Target,
    pub what: String,
    pub links: Vec<LinkView>,
    pub backlinks: Vec<Backlink>,
}

/// Where a file target is, or what was found instead.
struct FileState {
    found: Option<PathBuf>,
    problem: String,
    suggestions: Vec<Target>,
}

/// At most this many entries are looked at when searching a project for a moved file.
const WALK_CAP: usize = 50_000;
const MAX_SUGGESTIONS: usize = 3;
/// The agent-facing "Linked:" list shows at most this many lines.
const LINKED_CAP: usize = 8;

impl Vault {
    /// Every rule, reference and memory in every profile.
    pub(crate) fn item_holders(&self) -> Vec<Holder> {
        let mut out = Vec::new();
        for name in self.profile_names().unwrap_or_default() {
            if let Ok(p) = self.load(&name) {
                out.extend(p.items().cloned().map(Holder::Item));
            }
        }
        out
    }

    /// Every profile, as something that carries links.
    fn profile_holders(&self) -> Vec<Holder> {
        self.profile_names()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|n| self.profile_holder(&n).ok())
            .collect()
    }

    fn profile_holder(&self, name: &str) -> Result<Holder> {
        let name = crate::vault::check_profile_name(name)?;
        let doc = self.load_profile_header(&name)?;
        let rel = format!("{}/{PROFILE_FILE}", Vault::profile_rel(&name));
        let p = Profile {
            name,
            doc,
            rules: Vec::new(),
            references: Vec::new(),
            memory: Vec::new(),
            children: Vec::new(),
            problems: Vec::new(),
        };
        Ok(Holder::Profile(Box::new(p), rel))
    }

    /// Every holder in the vault: profile items, notes, projects, then profiles.
    pub(crate) fn holders(&self) -> Vec<Holder> {
        let mut out = self.item_holders();
        out.extend(self.notes().0.into_iter().map(Holder::Note));
        out.extend(self.projects().0.into_iter().map(Holder::Project));
        out.extend(self.profile_holders());
        out
    }

    /// Only holders whose frontmatter declares a `links:` key, in canonical holder order
    /// (profile items, notes, projects, profiles). Used for fast backlink discovery.
    fn holders_with_links(&self) -> Vec<Holder> {
        let mut out: Vec<Holder> = self
            .items_with_links()
            .into_iter()
            .map(Holder::Item)
            .collect();
        out.extend(
            self.notes_by_meta(|m| (m.flags & crate::notes::META_FLAG_LINKS) != 0)
                .0
                .into_iter()
                .map(Holder::Note),
        );
        out.extend(
            self.projects()
                .0
                .into_iter()
                .filter(|p| !doc_links(&p.doc).is_empty())
                .map(Holder::Project),
        );
        out.extend(
            self.profile_holders()
                .into_iter()
                .filter(|h| !h.links().is_empty()),
        );
        out
    }

    /// Centralised agent-visibility predicate for any vault holder.
    pub(crate) fn agent_can_see_holder(&self, h: &Holder) -> bool {
        match h {
            Holder::Item(i) => self.visible(&i.profile),
            Holder::Note(n) => self.agent_can_see_note(n),
            Holder::Project(_) => true,
            Holder::Profile(p, _) => self.visible(&p.name),
        }
    }

    /// A rule, reference, memory or note by id or a 6+ character prefix.
    /// With `private` false, private/archived/proposed notes and items in profiles locked
    /// to other folders are treated as if they weren't there.
    pub(crate) fn find_any(&self, id: &str, private: bool) -> Result<Holder> {
        let raw = id.trim();
        let raw = raw
            .strip_prefix("id:")
            .or_else(|| raw.strip_prefix("ID:"))
            .unwrap_or(raw);
        let want = raw.trim().to_ascii_uppercase();
        if want.len() < 6 {
            return Err(Error::Invalid(
                "Give at least 6 characters of the id.".into(),
            ));
        }
        let mut found: Vec<Holder> = Vec::new();
        let mut consider = |have: &str, h: Holder| -> Option<Holder> {
            let have = have.to_ascii_uppercase();
            if have == want {
                return Some(h);
            }
            if have.starts_with(&want) {
                found.push(h);
            }
            None
        };
        let mut item_files: Vec<(PathBuf, String, String, Kind)> = Vec::new();
        for name in self.profile_names()? {
            if !private && !self.visible(&name) {
                continue;
            }
            let rel_base = Vault::profile_rel(&name);
            let dir = self.path(&rel_base);
            for kind in [Kind::Rule, Kind::Reference, Kind::Memory] {
                let kdir = dir.join(kind.dir());
                let Ok(entries) = std::fs::read_dir(&kdir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let fname = entry.file_name().to_string_lossy().into_owned();
                    if !fname.ends_with(".md") || fname.starts_with('.') {
                        continue;
                    }
                    let rel = format!("{rel_base}/{}/{fname}", kind.dir());
                    item_files.push((entry.path(), rel, name.clone(), kind));
                }
            }
        }
        let matched_items: Vec<crate::Item> =
            crate::util::par_map(item_files, |(path, rel, profile, kind)| {
                let text = std::fs::read_to_string(&path).ok()?;
                let fm = crate::frontmatter::frontmatter_slice(&text)?;
                if !crate::frontmatter::ascii_contains_ignore_case(fm, &want) {
                    return None;
                }
                let doc = crate::Doc::parse(&text).ok()?;
                let item_id = doc.get_str("id").unwrap_or_else(|| rel.clone());
                if item_id.to_ascii_uppercase().starts_with(&want) {
                    Some(crate::Item {
                        kind,
                        id: item_id,
                        profile,
                        rel,
                        doc,
                    })
                } else {
                    None
                }
            })
            .into_iter()
            .flatten()
            .collect();
        for item in matched_items {
            let item_id = item.id.clone();
            if let Some(h) = consider(&item_id, Holder::Item(item)) {
                return Ok(h);
            }
        }
        for n in self
            .notes_by_meta(|m| m.id.is_empty() || m.id.to_ascii_uppercase().starts_with(&want))
            .0
        {
            if !private && !self.agent_can_see_note(&n) {
                continue;
            }
            let id = n.id.clone();
            if let Some(h) = consider(&id, Holder::Note(n)) {
                return Ok(h);
            }
        }
        match found.len() {
            0 => Err(Error::NotFound(format!("Nothing has the id {raw}."))),
            1 => Ok(found.remove(0)),
            n => Err(Error::Invalid(format!(
                "{n} items start with {raw}. Give more of the id."
            ))),
        }
    }

    /// The item a link command names: `project:<name>`, or an id (`id:` optional).
    pub fn holder(&self, spec: &str) -> Result<Holder> {
        let s = spec.trim();
        let low = s.to_ascii_lowercase();
        if low.starts_with("project:") {
            let Target::Project(name) = Target::parse(s)? else {
                return Err(Error::Invalid(format!("\"{s}\" isn't a project.")));
            };
            return self.project(&name).map(Holder::Project);
        }
        if low.starts_with("profile:") {
            let Target::Profile(name) = Target::parse(s)? else {
                return Err(Error::Invalid(format!("\"{s}\" isn't a profile.")));
            };
            return self.profile_holder(&name);
        }
        if PREFIXES.iter().any(|p| low.starts_with(p)) && !low.starts_with("id:") {
            return Err(Error::Invalid(format!(
                "\"{s}\" can't carry links. Give a rule, reference, memory or note id, or project:<name>."
            )));
        }
        self.find_any(s, true)
    }

    /// The file target for a path: inside a project's folder it becomes
    /// `project-file:` (the deepest folder wins), else `file:` with the absolute path.
    pub fn file_target(&self, path: &Path) -> Target {
        let path = absolute(path);
        let mut best: Option<(usize, String, String)> = None;
        for p in self.projects().0 {
            for f in p.folders() {
                if let Some(rest) = strip_folder(Path::new(&f), &path) {
                    let depth = Path::new(&f).components().count();
                    if !rest.is_empty() && best.as_ref().is_none_or(|(d, _, _)| depth > *d) {
                        best = Some((depth, p.name.clone(), rest));
                    }
                }
            }
        }
        match best {
            Some((_, project, path)) => Target::ProjectFile { project, path },
            None => Target::File(path.to_string_lossy().into_owned()),
        }
    }

    /// Reads what a person or agent typed as a target. Typed targets are taken as they
    /// are; a bare web address, an existing path or an id is recognised too.
    fn read_target(&self, spec: &str) -> Result<Target> {
        let s = spec.trim();
        let low = s.to_ascii_lowercase();
        if PREFIXES.iter().any(|p| low.starts_with(p)) {
            return Target::parse(s);
        }
        if low.starts_with("http://") || low.starts_with("https://") {
            return Ok(Target::Url(s.to_string()));
        }
        let p = PathBuf::from(s);
        let p = if p.is_absolute() {
            p
        } else {
            self.cwd().join(p)
        };
        if !s.is_empty() && p.exists() {
            return Ok(self.file_target(&p));
        }
        if s.len() >= 6 && s.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Ok(Target::Id(s.to_ascii_uppercase()));
        }
        Err(Error::Invalid(format!(
            "\"{s}\" isn't a link target. {HOW}"
        )))
    }

    /// Checks a target exists, and gives an id its full form.
    pub(crate) fn check_target(&self, t: Target) -> Result<Target> {
        self.check_target_for_caller(t, true)
    }

    /// Checks a target exists, respecting agent visibility when `allow_private` is false.
    pub(crate) fn check_target_for_caller(&self, t: Target, allow_private: bool) -> Result<Target> {
        match t {
            Target::Id(id) => match self.find_any(&id, allow_private)? {
                Holder::Item(i) => Ok(Target::Id(i.id.to_ascii_uppercase())),
                Holder::Note(n) => Ok(Target::Id(n.id.to_ascii_uppercase())),
                Holder::Project(p) => Ok(Target::Project(p.name)),
                Holder::Profile(p, _) => Ok(Target::Profile(p.name)),
            },
            Target::Profile(p) => {
                if self.profile_exists(&p) && (allow_private || self.visible(&p)) {
                    Ok(Target::Profile(p))
                } else {
                    Err(Error::NotFound(format!("No profile named \"{p}\".")))
                }
            }
            Target::Project(p) => self.project(&p).map(|p| Target::Project(p.name)),
            Target::Url(u) => Ok(Target::Url(u)),
            Target::File(ref f) if !Path::new(f).is_absolute() => Err(Error::Invalid(format!(
                "file: needs a full path, such as file:C:\\folder\\name.png. Got \"{f}\"."
            ))),
            t @ (Target::File(_) | Target::ProjectFile { .. }) => {
                let projects = self.projects().0;
                let state = self.file_state(&t, &projects, true);
                if state.found.is_some() {
                    Ok(t)
                } else {
                    Err(Error::NotFound(with_suggestions(&state)))
                }
            }
        }
    }

    /// Where a file target is now. With `suggest`, a missing file is looked for by
    /// name inside its project, which reads folders but never changes them.
    fn file_state(&self, t: &Target, projects: &[Project], suggest: bool) -> FileState {
        match t {
            Target::File(f) => {
                let path = PathBuf::from(f);
                if path.exists() {
                    return FileState {
                        found: Some(path),
                        problem: String::new(),
                        suggestions: Vec::new(),
                    };
                }
                let mut suggestions = Vec::new();
                let owner = match self.file_target(&path) {
                    Target::ProjectFile { project, .. } => {
                        projects.iter().find(|p| p.name == project)
                    }
                    _ => None,
                };
                if suggest && let (Some(p), Some(name)) = (owner, path.file_name()) {
                    suggestions = find_in_project(p, &name.to_string_lossy());
                }
                let problem = match owner {
                    Some(p) => format!("{f} isn't there any more (in the {} project).", p.title()),
                    None => format!(
                        "{f} isn't there any more. It isn't inside a project's folder, so Inline can't suggest where it went."
                    ),
                };
                FileState {
                    found: None,
                    problem,
                    suggestions,
                }
            }
            Target::ProjectFile { project, path } => {
                let Some(p) = projects.iter().find(|p| p.name == *project) else {
                    return FileState {
                        found: None,
                        problem: format!("There's no project named \"{project}\"."),
                        suggestions: Vec::new(),
                    };
                };
                let folders: Vec<String> = p.folders();
                for f in &folders {
                    let full = join_rel(Path::new(f), path);
                    if full.exists() {
                        return FileState {
                            found: Some(full),
                            problem: String::new(),
                            suggestions: Vec::new(),
                        };
                    }
                }
                let name = path.rsplit('/').next().unwrap_or(path);
                let suggestions = if suggest {
                    find_in_project(p, name)
                } else {
                    Vec::new()
                };
                let looked = folders
                    .first()
                    .map(|f| join_rel(Path::new(f), path).display().to_string())
                    .unwrap_or_else(|| format!("{path} (the project lists no folders)"));
                FileState {
                    found: None,
                    problem: format!("{looked} isn't there any more."),
                    suggestions,
                }
            }
            _ => FileState {
                found: None,
                problem: String::new(),
                suggestions: Vec::new(),
            },
        }
    }

    /// Adds a link from an item, note or project. Adding the same target again updates its "why".
    pub fn add_link(&self, item: &str, target: &str, why: Option<&str>) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut holder = self.holder(item)?;
        let to = self.check_target(self.read_target(target)?)?;
        if to == holder.key() {
            return Err(Error::Invalid("An item can't link to itself.".into()));
        }
        let why = why.map(one_line).filter(|w| !w.is_empty());
        let rel = holder.rel().to_string();
        let link = Link {
            to: to.clone(),
            why,
        };
        if !put_link(holder.doc_mut(), &rel, &link)? {
            return Ok(self.link_saved(&holder, None, format!("Already linked to {to}.")));
        }
        let text = holder.doc().to_text()?;
        let op = self.commit_locked(
            &lock,
            "link_add",
            holder.profiles(),
            vec![holder.id()],
            vec![Change::write(rel, text)],
            None,
        )?;
        Ok(self.link_saved(&holder, Some(op), format!("Linked to {to}.")))
    }

    /// Removes a link. The target can be typed in full, or as it was given to `add_link`.
    pub fn remove_link(&self, item: &str, target: &str) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut holder = self.holder(item)?;
        let to = self.find_link(&holder, target)?;
        let rel = holder.rel().to_string();
        drop_link(holder.doc_mut(), &rel, &to)?;
        let text = holder.doc().to_text()?;
        let op = self.commit_locked(
            &lock,
            "link_remove",
            holder.profiles(),
            vec![holder.id()],
            vec![Change::write(rel, text)],
            None,
        )?;
        Ok(self.link_saved(&holder, Some(op), format!("Removed the link to {to}.")))
    }

    /// Points a link somewhere else in one change, keeping its place and its "why".
    pub fn relink(&self, item: &str, old: &str, new: &str) -> Result<Saved> {
        let lock = self.write_lock()?;
        let mut holder = self.holder(item)?;
        let old = self.find_link(&holder, old)?;
        let new = self.check_target(self.read_target(new)?)?;
        if new == holder.key() {
            return Err(Error::Invalid("An item can't link to itself.".into()));
        }
        if new != old && holder.links().iter().any(|l| l.to == new) {
            return Err(Error::Invalid(format!(
                "It already links to {new}. Remove the link to {old} instead."
            )));
        }
        let rel = holder.rel().to_string();
        let mut seq = links_seq(holder.doc(), &rel)?;
        for v in seq.iter_mut() {
            if entry_link(v).is_some_and(|l| l.to == old) {
                let why = entry_link(v).and_then(|l| l.why);
                let mut m = Mapping::new();
                m.insert(Value::String("to".into()), Value::String(new.to_string()));
                if let Some(w) = why {
                    m.insert(Value::String("why".into()), Value::String(w));
                }
                *v = Value::Mapping(m);
            }
        }
        holder.doc_mut().set("links", Value::Sequence(seq));
        let text = holder.doc().to_text()?;
        let op = self.commit_locked(
            &lock,
            "relink",
            holder.profiles(),
            vec![holder.id()],
            vec![Change::write(rel, text)],
            None,
        )?;
        Ok(self.link_saved(&holder, Some(op), format!("Relinked {old} to {new}.")))
    }

    /// The link on `holder` that `spec` names, without needing its target to exist.
    fn find_link(&self, holder: &Holder, spec: &str) -> Result<Target> {
        let links = holder.links();
        let s = spec.trim();
        let wanted = self.read_target(s).ok();
        let hit = links.iter().find(|l| {
            Some(&l.to) == wanted.as_ref()
                || match (&l.to, &wanted) {
                    // An id prefix names the link to the full id.
                    (Target::Id(full), Some(Target::Id(short))) => full.starts_with(short.as_str()),
                    _ => false,
                }
        });
        match hit {
            Some(l) => Ok(l.to.clone()),
            None => Err(Error::NotFound(format!(
                "{} has no link to {s}.",
                holder.label()
            ))),
        }
    }

    fn link_saved(&self, h: &Holder, op: Option<String>, message: String) -> Saved {
        Saved {
            kind: "link".into(),
            id: h.id(),
            profile: h.profiles().into_iter().next().unwrap_or_default(),
            path: self.path(h.rel()).to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op,
            message,
        }
    }

    /// An item's links, checked, and everything that links to it. `spec` is an id,
    /// `project:<name>` or `profile:<name>`.
    pub fn link_list(&self, spec: &str) -> Result<LinkList> {
        let h = self.holder(spec)?;
        let (key, what, links) = (h.key(), h.label(), h.links());
        let needs_projects = links.iter().any(|l| {
            matches!(
                l.to,
                Target::Project(_) | Target::File(_) | Target::ProjectFile { .. }
            )
        });
        let projects = if needs_projects {
            self.projects().0
        } else {
            Vec::new()
        };
        let views = links
            .into_iter()
            .map(|l| self.view_direct(l, &projects, true))
            .collect();
        let linkers = self.holders_with_links();
        let backlinks = backlinks(&linkers, &key)
            .into_iter()
            .map(|(h, why)| Backlink {
                from: h.key(),
                what: h.label(),
                why,
                private: h.is_private(),
            })
            .collect();
        Ok(LinkList {
            key,
            what,
            links: views,
            backlinks,
        })
    }

    fn view_direct(&self, l: Link, projects: &[Project], suggest: bool) -> LinkView {
        let mut v = LinkView {
            to: l.to.clone(),
            why: l.why,
            what: String::new(),
            missing: false,
            problem: None,
            suggestions: Vec::new(),
        };
        match &l.to {
            Target::Id(id) => match self.find_any(id, true) {
                Ok(h) => v.what = h.label(),
                Err(_) => {
                    v.what = id.clone();
                    v.missing = true;
                    v.problem = Some(format!("Nothing has the id {id} any more."));
                }
            },
            Target::Profile(p) => {
                v.what = format!("Profile {p}");
                if !self.profile_exists(p) {
                    v.missing = true;
                    v.problem = Some(format!("There's no profile named \"{p}\" any more."));
                }
            }
            Target::Project(p) => match projects.iter().find(|x| x.name == *p) {
                Some(x) => v.what = format!("Project {}", x.title()),
                None => {
                    v.what = format!("Project {p}");
                    v.missing = true;
                    v.problem = Some(format!("There's no project named \"{p}\" any more."));
                }
            },
            Target::Url(u) => v.what = u.clone(),
            Target::File(_) | Target::ProjectFile { .. } => {
                let s = self.file_state(&l.to, projects, suggest);
                match s.found {
                    Some(p) => v.what = p.display().to_string(),
                    None => {
                        v.what = match &l.to {
                            Target::File(f) => f.clone(),
                            Target::ProjectFile { project, path } => format!("{project}/{path}"),
                            _ => String::new(),
                        };
                        v.missing = true;
                        v.problem = Some(s.problem);
                        v.suggestions = s.suggestions;
                    }
                }
            }
        }
        v
    }

    /// The short "Linked:" list that ends `get`: the item's links, then what links
    /// to it. Private notes, and items in profiles hidden from this folder, are left out.
    pub(crate) fn linked_text(&self, holder: &Holder) -> String {
        let links = holder.links();
        let needs_projects = links.iter().any(|l| {
            matches!(
                l.to,
                Target::Project(_) | Target::File(_) | Target::ProjectFile { .. }
            )
        });
        let projects = if needs_projects {
            self.projects().0
        } else {
            Vec::new()
        };
        let hidden = |h: &Holder| -> bool {
            !self.agent_can_see_holder(h) || matches!(h, Holder::Item(i) if i.is_proposed())
        };
        let mut lines = Vec::new();
        for l in links {
            let why = l.why.clone();
            let line = match &l.to {
                Target::Id(id) => match self.find_any(id, false) {
                    Ok(h) if !hidden(&h) => format!("{} (get {})", h.label(), h.id()),
                    _ => continue,
                },
                Target::Profile(p) => {
                    if !self.profile_exists(p) || !self.visible(p) {
                        continue;
                    }
                    format!("Profile {p} (load_profile {p})")
                }
                Target::Project(p) => match projects.iter().find(|x| x.name == *p) {
                    Some(x) => format!("Project {}", x.title()),
                    None => continue,
                },
                Target::Url(u) => u.clone(),
                Target::File(_) | Target::ProjectFile { .. } => {
                    let v = self.view_direct(l.clone(), &projects, false);
                    if v.missing {
                        format!("File {} (missing)", v.what)
                    } else {
                        format!("File {}", v.what)
                    }
                }
            };
            lines.push(match why {
                Some(w) => format!("- {line}. Why: {w}"),
                None => format!("- {line}"),
            });
        }
        let linkers = self.holders_with_links();
        for (h, why) in backlinks(&linkers, &holder.key()) {
            if hidden(h) {
                continue;
            }
            let line = format!("- {} links here (get {})", h.label(), h.id());
            lines.push(match (why, h) {
                (_, Holder::Project(p)) => format!("- Project {} links here", p.title()),
                (_, Holder::Profile(p, _)) => {
                    format!(
                        "- Profile {} links here (load_profile {})",
                        p.title(),
                        p.name
                    )
                }
                (Some(w), _) => format!("{line}. Why: {w}"),
                (None, _) => line,
            });
        }
        if lines.is_empty() {
            return String::new();
        }
        let extra = lines.len().saturating_sub(LINKED_CAP);
        lines.truncate(LINKED_CAP);
        if extra > 0 {
            lines.push(format!("- {extra} more: inl link list {}", holder.id()));
        }
        format!("\n\nLinked:\n{}", lines.join("\n"))
    }
}

/// Holders whose links point at `key`, with the link's "why".
fn backlinks<'a>(holders: &'a [Holder], key: &Target) -> Vec<(&'a Holder, Option<String>)> {
    let mut out = Vec::new();
    for h in holders {
        if h.key() == *key {
            continue;
        }
        if let Some(l) = h.links().into_iter().find(|l| l.to == *key) {
            out.push((h, l.why));
        }
    }
    out
}

/// "x isn't there any more. Same name inside the project: …"
fn with_suggestions(s: &FileState) -> String {
    if s.suggestions.is_empty() {
        return s.problem.clone();
    }
    let list: Vec<String> = s.suggestions.iter().map(|t| t.to_string()).collect();
    format!(
        "{} A file with the same name is in the project: {}",
        s.problem,
        list.join(", ")
    )
}

/// The part of `path` inside `folder`, `/`-separated, compared without case. None when outside.
fn strip_folder(folder: &Path, path: &Path) -> Option<String> {
    let comps = |p: &Path| -> Vec<String> {
        p.components()
            .filter(|c| !matches!(c, Component::CurDir))
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect()
    };
    let f = comps(&absolute(folder));
    let p_low = comps(path);
    if f.is_empty() || p_low.len() < f.len() || p_low[..f.len()] != f[..] {
        return None;
    }
    let rest: Vec<String> = path
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .skip(f.len())
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(rest.join("/"))
}

fn join_rel(folder: &Path, rel: &str) -> PathBuf {
    let mut p = absolute(folder);
    for part in rel.split('/') {
        p.push(part);
    }
    p
}

/// Files or folders named `name` inside the project's folders, nearest first, as targets.
fn find_in_project(p: &Project, name: &str) -> Vec<Target> {
    let want = name.to_lowercase();
    let mut out: Vec<(usize, String)> = Vec::new();
    for f in p.folders() {
        let base = PathBuf::from(&f);
        let mut seen = 0usize;
        let mut stack = vec![base.clone()];
        'walk: while let Some(dir) = stack.pop() {
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                seen += 1;
                if seen > WALK_CAP {
                    break 'walk;
                }
                let fname = e.file_name().to_string_lossy().into_owned();
                let Ok(ft) = e.file_type() else { continue };
                if fname.to_lowercase() == want
                    && let Some(rel) = strip_folder(&base, &e.path())
                {
                    out.push((rel.matches('/').count(), rel));
                }
                if ft.is_dir()
                    && !fname.starts_with('.')
                    && fname != "target"
                    && fname != "node_modules"
                {
                    stack.push(e.path());
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out.into_iter()
        .take(MAX_SUGGESTIONS)
        .map(|(_, path)| Target::ProjectFile {
            project: p.name.clone(),
            path,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_round_trip() {
        for s in [
            "id:01JF2C4DX9M3T8ZKQ0W6R2Y9VB",
            "profile:ui/roblox",
            "project:inline",
            "url:https://example.com/a?b=1",
            "file:C:\\work\\shot.png",
            "project-file:inline/crates/inl/src/main.rs",
        ] {
            assert_eq!(Target::parse(s).unwrap().to_string(), s);
        }
        assert_eq!(
            Target::parse("project-file:Inline\\src\\x.rs")
                .unwrap()
                .to_string(),
            "project-file:inline/src/x.rs"
        );
        assert!(Target::parse("url:ftp://x").is_err());
        assert!(Target::parse("project-file:inline/../x").is_err());
        assert!(Target::parse("thing:x").is_err());
        assert!(Target::parse("nothing").is_err());
    }

    #[test]
    fn links_keep_entries_inline_cannot_read() {
        let mut doc = Doc::parse(
            "---\nid: X\nlinks:\n- to: url:https://a.example\n  why: the mock\n  colour: blue\n- something odd\n---\nBody\n",
        )
        .unwrap();
        assert_eq!(doc_links(&doc).len(), 1);
        let l = Link {
            to: Target::Profile("ui".into()),
            why: None,
        };
        assert!(put_link(&mut doc, "x.md", &l).unwrap());
        assert!(!put_link(&mut doc, "x.md", &l).unwrap());
        assert!(drop_link(&mut doc, "x.md", &Target::Url("https://a.example".into())).unwrap());
        let text = doc.to_text().unwrap();
        assert!(text.contains("something odd"));
        assert!(text.contains("profile:ui"));
        assert!(!text.contains("a.example"));
        assert!(text.ends_with("---\nBody\n"));
    }

    #[test]
    fn folders_strip_without_case() {
        assert_eq!(
            strip_folder(
                Path::new(r"C:\Work\Inline"),
                Path::new(r"c:\work\inline\src\Main.rs")
            ),
            Some("src/Main.rs".into())
        );
        assert_eq!(
            strip_folder(
                Path::new(r"C:\Work\Inline"),
                Path::new(r"C:\Work\Inline2\x")
            ),
            None
        );
    }
}
