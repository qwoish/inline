//! Projects: `projects/<name>.md`. A folder finds its project by the project's
//! folders, then by the repo's remote URL, so a worktree anywhere still matches.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::account::{self, AccountCheck, AccountFacts, Expected, RemoteUrl};
use crate::frontmatter::Doc;
use crate::gitconfig::{Config, GitEnv, Repo};
use crate::store::Change;
use crate::util::{absolute, folder_contains, norm_folder, now_rfc3339, one_line, slug};
use crate::vault::default_title;
use crate::{Error, Result, Saved, Vault};

pub const PROJECTS_DIR: &str = "projects";

/// A value that may be written as "not set".
fn set_value(doc: &Doc, key: &str) -> Option<String> {
    doc.get_str(key)
        .map(|v| one_line(&v))
        .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("not set"))
}

#[derive(Debug, Clone)]
pub struct Project {
    /// The file name without `.md`.
    pub name: String,
    /// `projects/<name>.md`.
    pub rel: String,
    pub doc: Doc,
}

impl Project {
    pub fn title(&self) -> String {
        self.doc
            .get_str("title")
            .map(|t| one_line(&t))
            .unwrap_or_else(|| default_title(&self.name))
    }
    pub fn purpose(&self) -> Option<String> {
        set_value(&self.doc, "purpose")
    }
    pub fn folders(&self) -> Vec<String> {
        self.doc.get_list("folders")
    }
    pub fn remotes(&self) -> Vec<String> {
        self.doc.get_list("remotes")
    }
    pub fn profiles(&self) -> Vec<String> {
        self.doc
            .get_list("profiles")
            .into_iter()
            .map(|p| p.trim().to_ascii_lowercase())
            .filter(|p| !p.is_empty())
            .collect()
    }
    /// The GitHub account it commits and pushes as.
    pub fn account(&self) -> Option<String> {
        set_value(&self.doc, "account")
    }
    pub fn commit_name(&self) -> Option<String> {
        set_value(&self.doc, "commit_name")
    }
    pub fn commit_email(&self) -> Option<String> {
        set_value(&self.doc, "commit_email")
    }
    /// The command that proves a change, or None when not set.
    pub fn tests(&self) -> Option<String> {
        set_value(&self.doc, "tests")
    }
    /// Where big data and test output go, or None when not set.
    pub fn data(&self) -> Option<String> {
        set_value(&self.doc, "data")
    }
    /// Free text for agents (the file's body).
    pub fn notes(&self) -> String {
        self.doc.body.trim().to_string()
    }
    pub fn expected(&self) -> Expected {
        Expected {
            account: self.account(),
            name: self.commit_name(),
            email: self.commit_email(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProjectEdit {
    pub title: String,
    pub purpose: String,
    pub folders: Vec<PathBuf>,
    pub profiles: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRepository {
    pub folder: PathBuf,
    pub branch: Option<String>,
    pub commit: Option<String>,
}

/// How a folder found its project.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "by", content = "value")]
pub enum MatchedBy {
    /// One of the project's folders contains it.
    Folder(String),
    /// The repo's remote is one of the project's remotes.
    Remote(String),
}

#[derive(Debug, Clone)]
pub struct ProjectMatch {
    pub project: Project,
    pub by: MatchedBy,
    /// The repo the folder is in, if any.
    pub repo: Option<Repo>,
    /// The account check, when the folder is in a repo and the project names an account.
    pub check: Option<AccountCheck>,
}

/// A project with its account check, for `inl project list` and the app.
#[derive(Debug, Clone, Serialize)]
pub struct ProjectSummary {
    pub name: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    pub folders: Vec<String>,
    pub path: String,
}

impl Vault {
    fn git_env(&self) -> GitEnv {
        match self.git_env_override() {
            Some(e) => e.clone(),
            None => GitEnv::from_process(),
        }
    }

    /// Every project, sorted by name, and the files that couldn't be read.
    pub fn projects(&self) -> (Vec<Project>, Vec<String>) {
        let dir = self.path(PROJECTS_DIR);
        let mut out = Vec::new();
        let mut problems = Vec::new();
        let Ok(entries) = fs::read_dir(&dir) else {
            return (out, problems);
        };
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().into_owned();
            let Some(stem) = fname.strip_suffix(".md") else {
                continue;
            };
            if stem.starts_with('.') {
                continue;
            }
            let rel = format!("{PROJECTS_DIR}/{fname}");
            match fs::read_to_string(entry.path())
                .map_err(|e| e.to_string())
                .and_then(|t| Doc::parse(&t).map_err(|e| e.to_string()))
            {
                Ok(doc) => out.push(Project {
                    name: stem.to_string(),
                    rel,
                    doc,
                }),
                Err(e) => problems.push(format!("{rel}: {e}")),
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        (out, problems)
    }

    pub fn project(&self, name: &str) -> Result<Project> {
        let name = name.trim().to_ascii_lowercase();
        self.projects()
            .0
            .into_iter()
            .find(|p| p.name == name)
            .ok_or_else(|| Error::NotFound(format!("No project named \"{name}\".")))
    }

    pub fn project_list(&self) -> Vec<ProjectSummary> {
        self.projects()
            .0
            .into_iter()
            .map(|p| ProjectSummary {
                title: p.title(),
                purpose: p.purpose(),
                folders: p.folders(),
                path: self.path(&p.rel).to_string_lossy().into_owned(),
                name: p.name,
            })
            .collect()
    }

    /// The project for a folder: by its folders (the deepest wins), else by the
    /// repo's remote URL. Also runs the account check there.
    pub fn match_project(&self, folder: &Path) -> Option<ProjectMatch> {
        let (projects, _) = self.projects();
        if projects.is_empty() {
            return None;
        }
        let folder = absolute(folder);
        let env = self.git_env();
        let repo = Repo::find(&folder);
        let mut best: Option<(usize, &Project, String)> = None;
        for p in &projects {
            for f in p.folders() {
                if folder_contains(&f, &folder) {
                    let len = norm_folder(&f).len();
                    if best.as_ref().is_none_or(|(l, _, _)| len > *l) {
                        best = Some((len, p, f.clone()));
                    }
                }
            }
        }
        let mut cfg: Option<Config> = None;
        let found = match best {
            Some((_, p, f)) => Some((p.clone(), MatchedBy::Folder(f))),
            None => {
                let r = repo.as_ref()?;
                let c = cfg.insert(Config::load(&env, Some(r)));
                let urls: Vec<RemoteUrl> = c
                    .with_prefix("remote.")
                    .filter(|e| e.key.ends_with(".url") || e.key.ends_with(".pushurl"))
                    .filter_map(|e| e.value.as_deref().and_then(RemoteUrl::parse))
                    .collect();
                projects.iter().find_map(|p| {
                    p.remotes().iter().find_map(|want| {
                        let w = RemoteUrl::parse(want)?;
                        urls.iter()
                            .any(|u| u.same_repo(&w))
                            .then(|| (p.clone(), MatchedBy::Remote(want.clone())))
                    })
                })
            }
        };
        let (project, by) = found?;
        let check = match &repo {
            Some(r) if !project.expected().is_empty() => {
                let c = match cfg {
                    Some(c) => c,
                    None => Config::load(&env, Some(r)),
                };
                Some(account::check(
                    &project.expected(),
                    &account::facts_from(&env, r, &c),
                ))
            }
            _ => None,
        };
        Some(ProjectMatch {
            project,
            by,
            repo,
            check,
        })
    }

    /// The account check for a project, run in its first folder that is a repo.
    pub fn check_project(&self, project: &Project) -> Option<AccountCheck> {
        if project.expected().is_empty() {
            return None;
        }
        let env = self.git_env();
        let repo = project
            .folders()
            .iter()
            .filter(|f| Path::new(f).is_dir())
            .find_map(|f| Repo::find(Path::new(f)))?;
        Some(account::check(
            &project.expected(),
            &account::read_facts(&env, &repo),
        ))
    }

    /// The facts the account check reads for a folder, without a project.
    pub fn account_facts(&self, folder: &Path) -> Option<AccountFacts> {
        let repo = Repo::find(folder)?;
        Some(account::read_facts(&self.git_env(), &repo))
    }

    /// The project's lines, as agents receive them after Main.
    pub fn project_text(&self, project: &Project) -> String {
        let mut out = format!("# Project: {}\n", project.title());
        if let Some(p) = project.purpose() {
            out.push_str(&format!("{p}\n"));
        }
        let profiles: Vec<String> = project
            .profiles()
            .into_iter()
            .filter(|p| self.profile_exists(p) && self.visible(p))
            .collect();
        if !profiles.is_empty() {
            out.push_str(&format!(
                "Load these profiles before work in their areas: {}.\n",
                profiles.join(", ")
            ));
        }
        match project.tests() {
            Some(t) => out.push_str(&format!("Tests: {t}\n")),
            None => out.push_str("Tests: not set. Ask the user which command proves a change.\n"),
        }
        match project.data() {
            Some(d) => out.push_str(&format!("Data: {d}\n")),
            None => out.push_str(
                "Data: not set. Ask the user before writing large files or test output.\n",
            ),
        }
        let notes = project.notes();
        if !notes.is_empty() {
            out.push_str(&notes);
            out.push('\n');
        }
        out
    }

    pub fn project_repositories(&self, project: &Project) -> Vec<ProjectRepository> {
        let mut repositories = Vec::new();
        for folder in project.folders() {
            let path = PathBuf::from(folder);
            if !path.is_dir() {
                continue;
            }
            let Some(repo) = Repo::find(&path) else {
                continue;
            };
            if repositories
                .iter()
                .any(|seen: &ProjectRepository| seen.folder == repo.top)
            {
                continue;
            }
            repositories.push(ProjectRepository {
                branch: repo.branch.clone(),
                commit: repo.head_commit(),
                folder: repo.top,
            });
        }
        repositories
    }

    /// Updates the user's project fields while preserving unrelated configuration and Markdown.
    pub fn edit_project(&self, original: &Project, edit: ProjectEdit) -> Result<Saved> {
        let title = one_line(&edit.title);
        if title.is_empty() || edit.folders.is_empty() {
            return Err(Error::Invalid(
                "Give the project a name and at least one existing folder.".into(),
            ));
        }
        let lock = self.write_lock()?;
        let raw = self.current_doc_bytes(&original.rel, &original.doc)?;
        let mut folders = Vec::new();
        for folder in edit.folders {
            let folder = absolute(&folder);
            if !folder.is_dir() {
                return Err(Error::NotFound(format!(
                    "{} isn't a folder.",
                    folder.display()
                )));
            }
            if let Some(other) = self.match_project(&folder)
                && other.project.name != original.name
            {
                return Err(Error::Conflict(format!(
                    "{} is already associated with {}.",
                    folder.display(),
                    other.project.title()
                )));
            }
            let text = folder.to_string_lossy().into_owned();
            if !folders.contains(&text) {
                folders.push(text);
            }
        }
        let mut profiles = Vec::new();
        for profile in edit.profiles {
            let profile = crate::vault::check_profile_name(&profile)?;
            if !self.profile_exists(&profile) {
                return Err(Error::NotFound(format!(
                    "Profile {profile} does not exist."
                )));
            }
            if !profiles.contains(&profile) {
                profiles.push(profile);
            }
        }
        let mut doc = original.doc.clone();
        doc.set("title", title);
        doc.remove("purpose");
        doc.set_opt("purpose", Some(&edit.purpose));
        doc.set("folders", yaml_list(&folders));
        doc.set("profiles", yaml_list(&profiles));
        let op = self.commit_locked(
            &lock,
            "edit_project",
            profiles,
            vec![original.name.clone()],
            vec![
                Change::write(&original.rel, doc.to_text()?)
                    .if_unchanged(Some(crate::store::sha256_hex(raw.as_bytes()))),
            ],
            None,
        )?;
        Ok(Saved {
            kind: "project".into(),
            id: original.name.clone(),
            profile: String::new(),
            path: self.path(&original.rel).to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op: Some(op),
            message: "Saved project changes.".into(),
        })
    }

    /// Writes a draft project for a folder from the repo's settings, for the user to correct.
    pub fn draft_project(&self, folder: &Path) -> Result<Saved> {
        let folder = absolute(folder);
        if !folder.is_dir() {
            return Err(Error::NotFound(format!(
                "{} isn't a folder.",
                folder.display()
            )));
        }
        let lock = self.write_lock()?;
        if let Some(m) = self.match_project(&folder) {
            return Err(Error::Invalid(format!(
                "{} already belongs to the {} project ({}).",
                folder.display(),
                m.project.title(),
                self.path(&m.project.rel).display()
            )));
        }
        let env = self.git_env();
        let repo = Repo::find(&folder);
        let top: PathBuf = repo
            .as_ref()
            .map(|r| r.top.clone())
            .unwrap_or_else(|| folder.clone());
        let leaf = top
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".into());
        let name = slug(&leaf);
        let rel = format!("{PROJECTS_DIR}/{name}.md");
        if self.path(&rel).exists() {
            return Err(Error::Invalid(format!(
                "A project named \"{name}\" already exists: {}",
                self.path(&rel).display()
            )));
        }

        let mut doc = Doc::default();
        doc.set("title", default_title(&name));
        doc.set("purpose", "not set");
        let top_s = top.to_string_lossy().into_owned();
        doc.set("folders", yaml_list(std::slice::from_ref(&top_s)));
        // A folder link from inline.toml carries over.
        doc.set("profiles", yaml_list(&self.links_for(&top)));
        let mut source = "It isn't a git repo, so it has no account.".to_string();
        if let Some(r) = &repo {
            let cfg = Config::load(&env, Some(r));
            let facts = account::facts_from(&env, r, &cfg);
            let mut remotes: Vec<String> = Vec::new();
            for e in cfg.with_prefix("remote.") {
                if e.key.ends_with(".url")
                    && let Some(v) = e.value.clone()
                    && RemoteUrl::parse(&v).is_some()
                    && !remotes.contains(&v)
                {
                    remotes.push(v);
                }
            }
            if !remotes.is_empty() {
                doc.set("remotes", yaml_list(&remotes));
            }
            let account = if let Some(a) = facts.push_account.clone() {
                source = format!("Its account, {a}, is the one pushes from there sign in as.");
                Some(a)
            } else if let Some(g) = facts.gh_user.clone() {
                source = format!("Its account, {g}, is gh's active account.");
                Some(g)
            } else {
                None
            };
            doc.set("account", account.unwrap_or_else(|| "not set".into()));
            doc.set_opt("commit_name", facts.commit_name.as_deref());
            doc.set_opt("commit_email", facts.commit_email.as_deref());
            if account_is_unset(&doc) {
                source = "Its account isn't set: no file says which account pushes.".into();
            }
        }
        doc.set("tests", "not set");
        doc.set("data", "not set");
        doc.set("created", now_rfc3339());
        doc.set("by", self.agent().to_string());
        let op = self.commit_locked(
            &lock,
            "draft_project",
            Vec::new(),
            vec![name.clone()],
            vec![Change::write(rel.clone(), doc.to_text()?)],
            None,
        )?;
        let path = self.path(&rel).to_string_lossy().into_owned();
        Ok(Saved {
            kind: "project".into(),
            id: name.clone(),
            profile: String::new(),
            message: format!(
                "Drafted the {} project from {}. {source} Check every line, then fix what's wrong: {path}",
                default_title(&name),
                top.display()
            ),
            path,
            status: None,
            screenshot: None,
            op: Some(op),
        })
    }
}

fn account_is_unset(doc: &Doc) -> bool {
    set_value(doc, "account").is_none()
}

fn yaml_list(items: &[String]) -> yaml_serde::Value {
    yaml_serde::Value::Sequence(
        items
            .iter()
            .map(|s| yaml_serde::Value::String(s.clone()))
            .collect(),
    )
}
