//! Reading the vault: profiles and their rules, references and memory, straight from files.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::frontmatter::Doc;
use crate::util::folder_contains;
use crate::{Error, Result};

pub const PROFILE_FILE: &str = "profile.md";
const ITEM_DIRS: [&str; 3] = ["rules", "references", "memory"];

/// An open vault folder. Cheap to create; every call reads the files directly.
#[derive(Debug, Clone)]
pub struct Vault {
    root: PathBuf,
    agent: String,
    cwd: PathBuf,
    /// Set by tests so the account check never reads this machine's settings.
    git_env: Option<std::sync::Arc<crate::gitconfig::GitEnv>>,
    /// How long a write waits for the per-vault write lock before returning `Error::Busy`.
    lock_timeout: std::time::Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Rule,
    Reference,
    Memory,
}

impl Kind {
    /// rule, reference or memory.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Rule => "rule",
            Kind::Reference => "reference",
            Kind::Memory => "memory",
        }
    }
    pub fn dir(self) -> &'static str {
        match self {
            Kind::Rule => "rules",
            Kind::Reference => "references",
            Kind::Memory => "memory",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Avoid,
    Prefer,
    Never,
    Always,
}

impl Level {
    /// Render order: Dislikes, Likes, Never, Always.
    pub const ORDER: [Level; 4] = [Level::Avoid, Level::Prefer, Level::Never, Level::Always];

    pub fn parse(s: &str) -> Result<Level> {
        match s.trim().to_ascii_lowercase().as_str() {
            "avoid" | "dislike" => Ok(Level::Avoid),
            "prefer" | "like" => Ok(Level::Prefer),
            "never" => Ok(Level::Never),
            "always" => Ok(Level::Always),
            other => Err(Error::Invalid(format!(
                "unknown level \"{other}\": use never, always, avoid or prefer"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Level::Avoid => "avoid",
            Level::Prefer => "prefer",
            Level::Never => "never",
            Level::Always => "always",
        }
    }

    pub fn heading(self) -> &'static str {
        match self {
            Level::Avoid => "Dislikes",
            Level::Prefer => "Likes",
            Level::Never => "Never",
            Level::Always => "Always",
        }
    }

    /// "a dislike", used in confirmations.
    pub fn noun(self) -> &'static str {
        match self {
            Level::Avoid => "a dislike",
            Level::Prefer => "a like",
            Level::Never => "a never rule",
            Level::Always => "an always rule",
        }
    }
}

/// One rule, reference or memory file.
#[derive(Debug, Clone)]
pub struct Item {
    pub kind: Kind,
    pub id: String,
    pub profile: String,
    /// Path inside the vault, `/`-separated.
    pub rel: String,
    pub doc: Doc,
}

impl Item {
    pub fn text(&self) -> String {
        self.doc.body.trim().to_string()
    }
    pub fn title(&self) -> String {
        self.doc
            .get_str("title")
            .unwrap_or_else(|| crate::util::truncate(&self.text(), 80))
    }
    pub fn level(&self) -> Option<Level> {
        self.doc
            .get_str("level")
            .and_then(|l| Level::parse(&l).ok())
    }
    pub fn is_proposed(&self) -> bool {
        self.doc.get_str("status").as_deref() == Some("proposed")
    }
    pub fn is_external(&self) -> bool {
        self.doc.get_str("trust").as_deref() == Some("external")
    }
    /// True when an agent (anything other than the user, the app, or SEED.md) authored this item.
    pub fn is_agent_authored(&self) -> bool {
        let Some(by) = self.doc.get_str("by") else {
            return false;
        };
        let low = by.trim().to_ascii_lowercase();
        !low.is_empty() && !matches!(low.as_str(), "seed" | "you" | "user" | "app")
    }
    /// True when the user has explicitly kept/reviewed this item.
    pub fn is_reviewed(&self) -> bool {
        self.doc.get_str("reviewed").as_deref() == Some("true")
    }
    /// True when an agent added this live item and the user has not reviewed it yet.
    /// Nothing leaves review on its own.
    pub fn is_new(&self) -> bool {
        !self.is_proposed() && self.is_agent_authored() && !self.is_reviewed()
    }
    /// True when this item is waiting for review (proposed or newly added by an agent).
    pub fn needs_review(&self) -> bool {
        self.is_proposed() || self.is_new()
    }
}

#[derive(Debug, Clone)]
pub struct Profile {
    /// `main`, `ui`, `ui/roblox`.
    pub name: String,
    pub doc: Doc,
    pub rules: Vec<Item>,
    pub references: Vec<Item>,
    pub memory: Vec<Item>,
    /// Names of direct child profiles.
    pub children: Vec<String>,
    /// Files that couldn't be read, with the reason.
    pub problems: Vec<String>,
}

impl Profile {
    pub fn title(&self) -> String {
        self.doc
            .get_str("title")
            .unwrap_or_else(|| default_title(&self.name))
    }
    pub fn when(&self) -> String {
        self.doc.get_str("when").unwrap_or_default()
    }
    pub fn lock(&self) -> Vec<String> {
        self.doc.get_list("lock")
    }
    pub fn budget(&self) -> Option<u64> {
        self.doc.get_u64("budget")
    }
    /// `## Heading` sections of profile.md's body, in file order.
    /// Text before the first heading has an empty heading.
    pub fn sections(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut heading = String::new();
        let mut content = String::new();
        for line in self.doc.body.lines() {
            if let Some(h) = line.strip_prefix("## ") {
                if !content.trim().is_empty() || !heading.is_empty() {
                    out.push((heading.clone(), content.trim().to_string()));
                }
                heading = h.trim().to_string();
                content.clear();
            } else {
                content.push_str(line);
                content.push('\n');
            }
        }
        if !content.trim().is_empty() || !heading.is_empty() {
            out.push((heading, content.trim().to_string()));
        }
        out.retain(|(_, c)| !c.is_empty());
        out
    }
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.rules
            .iter()
            .chain(self.references.iter())
            .chain(self.memory.iter())
    }
}

pub fn default_title(name: &str) -> String {
    let last = name.rsplit('/').next().unwrap_or(name);
    if last.len() <= 2 {
        return last.to_uppercase();
    }
    let mut c = last.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Profile names are folder paths: lowercase letters, digits and `-`, joined by `/`.
pub fn check_profile_name(name: &str) -> Result<String> {
    let name = name.trim().trim_matches('/').to_ascii_lowercase();
    let ok = !name.is_empty()
        && name.split('/').all(|seg| {
            !seg.is_empty()
                && !ITEM_DIRS.contains(&seg)
                && seg.starts_with(|c: char| c.is_ascii_alphanumeric())
                && seg
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        });
    if ok {
        Ok(name)
    } else {
        Err(Error::Invalid(format!(
            "\"{name}\" isn't a valid profile name: use lowercase letters, digits and -, with / for a child profile"
        )))
    }
}

impl Vault {
    /// `--vault`, else `INLINE_VAULT`, else `%USERPROFILE%\Inline`.
    pub fn default_root() -> PathBuf {
        if let Some(v) = std::env::var_os("INLINE_VAULT").filter(|v| !v.is_empty()) {
            return PathBuf::from(v);
        }
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        home.join("Inline")
    }

    /// Opens a vault, building it from SEED.md on first use.
    pub fn open(root: impl Into<PathBuf>) -> Result<Vault> {
        let root = crate::util::absolute(&root.into());
        let vault = Vault {
            root,
            agent: "cli".to_string(),
            cwd: std::env::current_dir().unwrap_or_default(),
            git_env: None,
            lock_timeout: crate::store::DEFAULT_LOCK_TIMEOUT,
        };
        if !vault.root.join("profiles").is_dir() {
            crate::seed::build(&vault)?;
        }
        Ok(vault)
    }

    /// Sets how long write operations wait for the vault lock before returning `Error::Busy`.
    pub fn with_lock_timeout(mut self, timeout: std::time::Duration) -> Vault {
        self.lock_timeout = timeout;
        self
    }

    pub(crate) fn lock_timeout(&self) -> std::time::Duration {
        self.lock_timeout
    }

    pub fn with_agent(mut self, agent: impl Into<String>) -> Vault {
        let a = agent.into();
        if !a.trim().is_empty() {
            self.agent = a.trim().to_string();
        }
        self
    }

    /// The folder the agent is working in; decides linked and locked profiles.
    pub fn with_cwd(mut self, cwd: impl Into<PathBuf>) -> Vault {
        self.cwd = crate::util::absolute(&cwd.into());
        self
    }

    /// Reads git and gh settings from `env` instead of this process's environment.
    pub fn with_git_env(mut self, env: crate::gitconfig::GitEnv) -> Vault {
        self.git_env = Some(std::sync::Arc::new(env));
        self
    }

    pub(crate) fn git_env_override(&self) -> Option<&crate::gitconfig::GitEnv> {
        self.git_env.as_deref()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn agent(&self) -> &str {
        &self.agent
    }
    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    pub(crate) fn path(&self, rel: &str) -> PathBuf {
        let mut p = self.root.clone();
        for part in rel.split('/') {
            p.push(part);
        }
        p
    }

    /// Full filesystem path to a profile's `profile.md`.
    pub fn profile_file_path(&self, name: &str) -> Result<PathBuf> {
        let name = check_profile_name(name)?;
        Ok(self.path(&format!("{}/{PROFILE_FILE}", Self::profile_rel(&name))))
    }

    /// Full filesystem path to an item file.
    pub fn item_file_path(&self, item: &Item) -> PathBuf {
        self.path(&item.rel)
    }

    pub(crate) fn profile_rel(name: &str) -> String {
        format!("profiles/{name}")
    }

    pub fn profile_exists(&self, name: &str) -> bool {
        self.path(&format!("{}/{PROFILE_FILE}", Self::profile_rel(name)))
            .is_file()
    }

    /// Every profile name, in tree order (parents before children, alphabetical).
    pub fn profile_names(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        collect_profiles(&self.root.join("profiles"), "", &mut out)?;
        out.sort();
        // main first.
        if let Some(i) = out.iter().position(|n| n == "main") {
            let m = out.remove(i);
            out.insert(0, m);
        }
        Ok(out)
    }

    /// Loads a profile whatever its lock says. Use [`Vault::load_visible`] for agents.
    pub fn load(&self, name: &str) -> Result<Profile> {
        let name = check_profile_name(name)?;
        let rel = Self::profile_rel(&name);
        let dir = self.path(&rel);
        let file = dir.join(PROFILE_FILE);
        let text = match fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::NotFound(format!("No profile named \"{name}\".")));
            }
            Err(e) => return Err(Error::io(file.display(), e)),
        };
        let doc =
            Doc::parse(&text).map_err(|e| Error::Invalid(format!("{}: {e}", file.display())))?;
        let mut profile = Profile {
            name: name.clone(),
            doc,
            rules: Vec::new(),
            references: Vec::new(),
            memory: Vec::new(),
            children: Vec::new(),
            problems: Vec::new(),
        };
        for kind in [Kind::Rule, Kind::Reference, Kind::Memory] {
            let items = read_items(
                &dir.join(kind.dir()),
                &rel,
                &name,
                kind,
                &mut profile.problems,
            )?;
            match kind {
                Kind::Rule => profile.rules = items,
                Kind::Reference => profile.references = items,
                Kind::Memory => profile.memory = items,
            }
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().into_owned();
                if ITEM_DIRS.contains(&fname.as_str()) || fname.starts_with('.') {
                    continue;
                }
                if entry.path().join(PROFILE_FILE).is_file() {
                    profile.children.push(format!("{name}/{fname}"));
                }
            }
        }
        profile.children.sort();
        Ok(profile)
    }

    /// True when agents working in this vault's cwd may see the profile.
    /// A profile is hidden when it, or a parent, is locked to other folders.
    pub fn visible(&self, name: &str) -> bool {
        let mut prefix = String::new();
        for seg in name.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(seg);
            if let Ok(text) = fs::read_to_string(
                self.path(&format!("{}/{PROFILE_FILE}", Self::profile_rel(&prefix))),
            ) && let Ok(doc) = Doc::parse(&text)
            {
                let lock = doc.get_list("lock");
                if !lock.is_empty() && !lock.iter().any(|f| folder_contains(f, &self.cwd)) {
                    return false;
                }
            }
        }
        true
    }

    /// Loads a profile for an agent, refusing one locked to other folders.
    pub fn load_visible(&self, name: &str) -> Result<Profile> {
        let profile = self.load(name)?;
        if !self.visible(&profile.name) {
            return Err(Error::NotFound(format!(
                "Profile \"{}\" is locked to other project folders.",
                profile.name
            )));
        }
        Ok(profile)
    }

    /// Finds an item by id, or by a unique id prefix of at least 6 characters.
    pub fn find_item(&self, id: &str) -> Result<Item> {
        let want = id.trim().to_ascii_uppercase();
        if want.len() < 6 {
            return Err(Error::Invalid(
                "Give at least 6 characters of the id.".into(),
            ));
        }
        let mut found: Vec<Item> = Vec::new();
        for name in self.profile_names()? {
            let Ok(p) = self.load(&name) else { continue };
            for item in p.items() {
                let have = item.id.to_ascii_uppercase();
                if have == want {
                    return Ok(item.clone());
                }
                if have.starts_with(&want) {
                    found.push(item.clone());
                }
            }
        }
        match found.len() {
            0 => Err(Error::NotFound(format!("Nothing has the id {id}."))),
            1 => Ok(found.remove(0)),
            n => Err(Error::Invalid(format!(
                "{n} items start with {id}. Give more of the id."
            ))),
        }
    }
}

fn collect_profiles(dir: &Path, prefix: &str, out: &mut Vec<String>) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(Error::io(dir.display(), e)),
    };
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().into_owned();
        if fname.starts_with('.') || (!prefix.is_empty() && ITEM_DIRS.contains(&fname.as_str())) {
            continue;
        }
        let path = entry.path();
        if path.join(PROFILE_FILE).is_file() {
            let name = if prefix.is_empty() {
                fname.clone()
            } else {
                format!("{prefix}/{fname}")
            };
            if check_profile_name(&name).is_ok() {
                out.push(name.clone());
                collect_profiles(&path, &name, out)?;
            }
        }
    }
    Ok(())
}

fn read_items(
    dir: &Path,
    profile_rel: &str,
    profile: &str,
    kind: Kind,
    problems: &mut Vec<String>,
) -> Result<Vec<Item>> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::io(dir.display(), e)),
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().into_owned();
        if !fname.ends_with(".md") || fname.starts_with('.') {
            continue;
        }
        let rel = format!("{profile_rel}/{}/{fname}", kind.dir());
        let text = match fs::read_to_string(entry.path()) {
            Ok(t) => t,
            Err(e) => {
                problems.push(format!("{rel}: {e}"));
                continue;
            }
        };
        let doc = match Doc::parse(&text) {
            Ok(d) => d,
            Err(e) => {
                problems.push(format!("{rel}: {e}"));
                continue;
            }
        };
        let id = doc.get_str("id").unwrap_or_else(|| rel.clone());
        items.push(Item {
            kind,
            id,
            profile: profile.to_string(),
            rel,
            doc,
        });
    }
    // Ids are ULIDs, so this is creation order, and stable.
    items.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.rel.cmp(&b.rel)));
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_names() {
        assert_eq!(check_profile_name("UI/Roblox").unwrap(), "ui/roblox");
        assert!(check_profile_name("../x").is_err());
        assert!(check_profile_name("ui/rules").is_err());
        assert!(check_profile_name("").is_err());
        assert_eq!(default_title("ui"), "UI");
        assert_eq!(default_title("ui/roblox"), "Roblox");
    }
}
