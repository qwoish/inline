//! Projects: `projects/<name>.md`. A folder finds its project by the project's
//! folders, then by the repo's remote URL, so a worktree anywhere still matches.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::account::{self, AccountCheck, AccountFacts, Expected, RemoteUrl};
use crate::frontmatter::Doc;
use crate::gitconfig::{Config, GitEnv, Repo};
use crate::notes::by_user;
use crate::reach::folder_there;
use crate::store::Change;
use crate::util::{
    absolute, folder_contains, norm_folder, now_rfc3339, one_line, short_code, slug,
};
use crate::vault::default_title;
use crate::{Error, Result, Saved, Target, Vault};

pub const PROJECTS_DIR: &str = "projects";
/// `get references:<project>` lists what the user picked for it.
pub(crate) const REFERENCES_OF: &str = "references:";

/// The short id, as `get` takes it in any shell.
fn code(id: &str) -> String {
    short_code(id).trim_start_matches('#').to_string()
}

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
    /// What an editor starts from.
    pub fn facts(&self) -> ProjectFacts {
        ProjectFacts {
            notes: self.notes(),
            account: self.account().unwrap_or_default(),
            commit_name: self.commit_name().unwrap_or_default(),
            commit_email: self.commit_email().unwrap_or_default(),
            tests: self.tests().unwrap_or_default(),
            data: self.data().unwrap_or_default(),
        }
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
    /// The rest of the file. None leaves it as it is.
    pub facts: Option<ProjectFacts>,
}

/// What agents are told about a project besides its name. Empty is not set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectFacts {
    pub notes: String,
    pub account: String,
    pub commit_name: String,
    pub commit_email: String,
    pub tests: String,
    pub data: String,
}

/// Uncommitted settings inferred from a selected folder.
#[derive(Debug, Clone)]
pub struct ProjectDraft {
    project: Project,
    pub defaults: ProjectEdit,
    pub repositories: Vec<ProjectRepository>,
    account_source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRepository {
    pub folder: PathBuf,
    pub branch: Option<String>,
    pub commit: Option<String>,
}

#[derive(Debug)]
pub struct ProjectFolders {
    pub folders: Vec<PathBuf>,
    pub profiles: Vec<String>,
    pub repositories: Vec<ProjectRepository>,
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

/// The folder a repo's own working tree is in, when this one is a linked worktree of it.
fn main_folder(repo: &Repo) -> Option<PathBuf> {
    let main = repo.common_dir.parent()?;
    (repo.common_dir != repo.git_dir && repo.common_dir.ends_with(".git"))
        .then(|| main.to_path_buf())
}

/// The folder a project would be: the whole repo this one is in, else the folder itself.
fn whole_folder(folder: &Path) -> PathBuf {
    match Repo::find(folder) {
        Some(r) => main_folder(&r).unwrap_or(r.top),
        None => absolute(folder),
    }
}

/// Folders the user said aren't projects, one on each line.
const NOT_PROJECTS: &str = ".inline/not-projects.txt";

/// Whether work can live here: not a drive, the home folder, one of its own folders such as
/// Downloads, a tool's settings, or a folder of the system's (`system`).
fn could_be_a_project(folder: &Path, home: &Path, system: &[PathBuf]) -> bool {
    if folder.parent().is_none() || !folder.is_dir() {
        return false;
    }
    let (here, home) = (
        norm_folder(&folder.to_string_lossy()),
        norm_folder(&home.to_string_lossy()),
    );
    if here == home {
        return false;
    }
    if let Some(inside) = here.strip_prefix(&format!("{home}\\")) {
        let first = inside.split('\\').next().unwrap_or_default();
        let own = [
            "desktop",
            "documents",
            "downloads",
            "music",
            "onedrive",
            "pictures",
            "videos",
        ];
        if first.starts_with('.') || first == "appdata" || own.contains(&inside) {
            return false;
        }
    }
    !system
        .iter()
        .any(|d| folder_contains(&d.to_string_lossy(), folder))
}

/// Temporary folders and Windows' own.
fn system_folders() -> Vec<PathBuf> {
    [
        "TEMP",
        "TMP",
        "SystemRoot",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ]
    .iter()
    .filter_map(std::env::var_os)
    .map(PathBuf::from)
    .collect()
}

impl ProjectDraft {
    /// What was found out from the folder.
    pub fn facts(&self) -> ProjectFacts {
        self.project.facts()
    }
}

impl Vault {
    /// What `start` says in a folder that's no project yet: ask the user, once. Empty when
    /// they said no before, or nothing lives there.
    pub(crate) fn project_offer(&self) -> String {
        let folder = whole_folder(self.cwd());
        if folder_contains(&self.root().to_string_lossy(), &folder)
            || !could_be_a_project(&folder, &crate::home(), &system_folders())
            || self
                .not_projects()
                .iter()
                .any(|n| folder_contains(n, &folder))
        {
            return String::new();
        }
        format!(
            "# {} isn't an Inline project\nIf this chat is work that will go on, end your first answer with one question: \"Should I make this an Inline project?\" Don't wait for the answer.\n- Yes: `inl project draft \"{}\" --purpose \"<what it's for, in one line>\" --profiles <the ones its work is in>`, then set it up as Main says.\n- No, or no answer: `inl project skip \"{1}\"`, so it isn't asked again.\n",
            folder
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "This folder".into()),
            folder.display()
        )
    }

    fn not_projects(&self) -> Vec<String> {
        fs::read_to_string(self.path(NOT_PROJECTS))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .filter(|l| !l.trim().is_empty())
            .collect()
    }

    /// The user doesn't want this folder as a project: agents there don't ask again. It can
    /// still be made one.
    pub fn skip_project(&self, folder: &Path) -> Result<String> {
        let folder = whole_folder(&absolute(folder));
        if let Some(m) = self.match_project(&folder) {
            return Err(Error::Invalid(format!(
                "{} already belongs to the {} project.",
                folder.display(),
                m.project.title()
            )));
        }
        let _lock = self.write_lock()?;
        let mut all = self.not_projects();
        let line = folder.to_string_lossy().into_owned();
        if !all.iter().any(|a| norm_folder(a) == norm_folder(&line)) {
            all.push(line);
            let path = self.path(NOT_PROJECTS);
            fs::write(&path, all.join("\n") + "\n").map_err(|e| Error::io(path.display(), e))?;
        }
        Ok(format!("Agents in {} won't ask again.", folder.display()))
    }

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
        let mut env_cache: Option<GitEnv> = None;
        let mut cfg: Option<Config> = None;
        let found = match best {
            Some((_, p, f)) => Some((p.clone(), MatchedBy::Folder(f))),
            None => {
                let r = repo.as_ref()?;
                let env = env_cache.get_or_insert_with(|| self.git_env());
                let c = cfg.insert(Config::load(env, Some(r)));
                let urls: Vec<RemoteUrl> = c
                    .with_prefix("remote.")
                    .filter(|e| e.key.ends_with(".url") || e.key.ends_with(".pushurl"))
                    .filter_map(|e| e.value.as_deref().and_then(RemoteUrl::parse))
                    .collect();
                let by_remote = projects.iter().find_map(|p| {
                    p.remotes().iter().find_map(|want| {
                        let w = RemoteUrl::parse(want)?;
                        urls.iter()
                            .any(|u| u.same_repo(&w))
                            .then(|| (p.clone(), MatchedBy::Remote(want.clone())))
                    })
                });
                // A linked worktree without a remote belongs where its own repo is.
                by_remote.or_else(|| {
                    let main = main_folder(r)?;
                    projects.iter().find_map(|p| {
                        let f = p
                            .folders()
                            .into_iter()
                            .find(|f| folder_contains(f, &main))?;
                        Some((p.clone(), MatchedBy::Folder(f)))
                    })
                })
            }
        };
        let (project, by) = found?;
        let check = match &repo {
            Some(r) if !project.expected().is_empty() => {
                let env = env_cache.get_or_insert_with(|| self.git_env());
                let c = match cfg {
                    Some(c) => c,
                    None => Config::load(env, Some(r)),
                };
                Some(account::check(
                    &project.expected(),
                    &account::facts_from(env, r, &c),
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

    /// The account check for a project across its git folders: returns the first mismatch
    /// or uncertain check if any repo fails, otherwise `Ok` when at least one repo checks out.
    pub fn check_project(&self, project: &Project) -> Option<AccountCheck> {
        if project.expected().is_empty() {
            return None;
        }
        let expected = project.expected();
        let mut env_cache: Option<GitEnv> = None;
        let mut seen_tops: Vec<String> = Vec::new();
        let mut first_ok: Option<AccountCheck> = None;
        let mut first_uncertain: Option<AccountCheck> = None;
        for f in project.folders() {
            let path = Path::new(&f);
            if !folder_there(path) {
                continue;
            }
            let Some(repo) = Repo::find(path) else {
                continue;
            };
            let key = norm_folder(&repo.top.to_string_lossy());
            if seen_tops.contains(&key) {
                continue;
            }
            seen_tops.push(key);
            let env = env_cache.get_or_insert_with(|| self.git_env());
            let checked = account::check(&expected, &account::read_facts(env, &repo));
            match checked.state {
                crate::CheckState::Mismatch => return Some(checked),
                crate::CheckState::Unknown | crate::CheckState::NotSet => {
                    if first_uncertain.is_none() {
                        first_uncertain = Some(checked);
                    }
                }
                crate::CheckState::Ok => {
                    if first_ok.is_none() {
                        first_ok = Some(checked);
                    }
                }
            }
        }
        first_uncertain.or(first_ok)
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
        out.push_str(&project.lead_text());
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
            None => out.push_str(
                "Tests: not set. Find the command that proves a change yourself, and say which you used.\n",
            ),
        }
        match project.data() {
            Some(d) => out.push_str(&format!("Data: {d}\n")),
            None => out.push_str(
                "Data: not set. Keep large files and test output out of the project's folder, in your scratch folder.\n",
            ),
        }
        out.push_str(&self.colour_line(project));
        out.push_str(&self.references_line(project));
        // One line when the project has a board agents may read: the first one about it.
        let about = format!("project:{}", project.name);
        if let Some(b) = self
            .boards()
            .into_iter()
            .filter(|b| b.shared && b.about.as_deref() == Some(about.as_str()))
            // The one on its Board tab, before any you made beside it.
            .min_by_key(|b| (b.beside, b.slug.clone()))
        {
            let open: Vec<String> = self
                .find_board(&b.slug)
                .map(|b| b.nodes)
                .unwrap_or_default()
                .into_iter()
                .filter(|n| n.open)
                .map(|n| format!("\"{}\"", n.text))
                .collect();
            out.push_str(&if open.is_empty() {
                format!(
                    "It has a board, {} ({}): read it with board show; what you add waits in To place for the user.\n",
                    b.title, b.slug
                )
            } else {
                format!(
                    "Its board, {} ({}), is where the user looks at the work. Put references you use, designs, pieces and documents (as shared notes) in its frames as you go: `inl board add {1} <id> --in {}`, or {}. Work you show with `inl preview` goes under Work in progress by itself. `inl show board:{1}` opens it in a tab for the user.\n",
                    b.title,
                    b.slug,
                    open[0],
                    open[1..].join(", ")
                )
            });
        }
        // How to hear from the user while working: one line, the same in every project.
        // Under its own name, or two chats of one tool would wait for the same messages.
        let me = self.me();
        let named = match self.agent_session(&me) {
            Ok(a) => a.name,
            Err(_) => "<your name>".into(),
        };
        if !self.woken_by_itself() {
            out.push_str(&format!(
            "Messages: if you can run a command in the background, keep `inl msg wait --agent {named}` running; it returns when the user or another agent writes to you. Answer, then run it again.\n"
        ));
        }
        let notes = project.notes();
        if !notes.is_empty() {
            out.push_str(&notes);
            out.push('\n');
        }
        out
    }

    /// The pictures the user kept as this project's references, newest first.
    fn project_references(&self, project: &Project) -> Vec<crate::Note> {
        let mut kept = self.saved_pictures_about(&Target::Project(project.name.clone()));
        kept.retain(|n| self.agent_can_see_note(n) && n.by().is_none_or(|b| by_user(&b)));
        kept.sort_by(|a, b| b.id.cmp(&a.id));
        kept
    }

    /// The newest few and how to get the rest: every start carries this line.
    fn references_line(&self, project: &Project) -> String {
        const SHOWN: usize = 4;
        let kept = self.project_references(project);
        if kept.is_empty() {
            return String::new();
        }
        let ids: Vec<String> = kept
            .iter()
            .take(SHOWN)
            .map(|n| format!("{} ({})", one_line(&n.title()), code(&n.id)))
            .collect();
        let rest = if kept.len() > SHOWN {
            format!(
                ". These are the newest of {}; get {REFERENCES_OF}{} lists them all",
                kept.len(),
                project.name
            )
        } else {
            String::new()
        };
        format!(
            "References the user picked for how it should look, to open with get: {}{rest}.\n",
            ids.join(", ")
        )
    }

    /// Every one of them in a line, for `get references:<project>`.
    pub(crate) fn references_text(&self, project: &Project) -> String {
        let kept = self.project_references(project);
        let mut out = format!("# References of {}\n", project.title());
        if kept.is_empty() {
            out.push_str("The user hasn't picked any yet.\n");
            return out;
        }
        out.push_str("The user picked these, newest first. Open one with get and its id.\n");
        for n in &kept {
            out.push_str(&format!("- {} ({})", one_line(&n.title()), code(&n.id)));
            if let Some(day) = n.created().as_deref().and_then(|c| c.get(..10)) {
                out.push_str(&format!(", {day}"));
            }
            let body = self.agent_body(n);
            if let Some(words) = body.lines().map(str::trim).find(|l| !l.is_empty()) {
                let few: String = words.chars().take(140).collect();
                out.push_str(&format!(": {few}"));
            }
            out.push('\n');
        }
        out
    }

    pub fn project_repositories(&self, project: &Project) -> Vec<ProjectRepository> {
        let mut repositories = Vec::new();
        for folder in project.folders() {
            let path = PathBuf::from(folder);
            if !folder_there(&path) {
                continue;
            }
            let Some(repo) = Repo::find(&path) else {
                continue;
            };
            if repositories.iter().any(|seen: &ProjectRepository| {
                norm_folder(&seen.folder.to_string_lossy())
                    == norm_folder(&repo.top.to_string_lossy())
            }) {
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
        let lock = self.write_lock()?;
        let raw = self.current_doc_bytes(&original.rel, &original.doc)?;
        let (mut doc, profiles) = self.apply_project_edit(original, edit, Some(&original.name))?;
        self.merge_folder_git_metadata(&mut doc);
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
        Ok(self.project_saved(original, Some(op), "Saved project changes.".into()))
    }

    fn apply_project_edit(
        &self,
        original: &Project,
        edit: ProjectEdit,
        existing: Option<&str>,
    ) -> Result<(Doc, Vec<String>)> {
        let title = one_line(&edit.title);
        if title.is_empty() || edit.folders.is_empty() {
            return Err(Error::Invalid(
                "Give the project a name and at least one existing folder.".into(),
            ));
        }
        let mut folders: Vec<String> = Vec::new();
        for folder in edit.folders {
            let folder = absolute(&folder);
            if !folder.is_dir() {
                return Err(Error::NotFound(format!(
                    "{} isn't a folder.",
                    folder.display()
                )));
            }
            if let Some(other) = self.match_project(&folder)
                && existing != Some(other.project.name.as_str())
            {
                return Err(Error::Conflict(format!(
                    "{} is already associated with {}.",
                    folder.display(),
                    other.project.title()
                )));
            }
            let folder = folder.to_string_lossy().into_owned();
            let norm = norm_folder(&folder);
            if !folders.iter().any(|seen| norm_folder(seen) == norm) {
                folders.push(folder);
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
        let purpose = one_line(&edit.purpose);
        if !purpose.is_empty() {
            doc.set("purpose", purpose);
        } else {
            doc.remove("purpose");
        }
        doc.set("folders", yaml_list(&folders));
        doc.set("profiles", yaml_list(&profiles));
        if let Some(f) = edit.facts {
            for (key, value) in [
                ("account", &f.account),
                ("tests", &f.tests),
                ("data", &f.data),
            ] {
                let value = one_line(value);
                doc.set(
                    key,
                    if value.is_empty() {
                        "not set".into()
                    } else {
                        value
                    },
                );
            }
            for (key, value) in [
                ("commit_name", &f.commit_name),
                ("commit_email", &f.commit_email),
            ] {
                let value = one_line(value);
                if value.is_empty() {
                    doc.remove(key);
                } else {
                    doc.set(key, value);
                }
            }
            // The same words keep the file's own spacing.
            if f.notes.trim() != original.notes() {
                doc.body = match f.notes.trim() {
                    "" => String::new(),
                    t => format!("{t}\n"),
                };
            }
        }
        Ok((doc, profiles))
    }

    /// Reads Git remotes (and default account metadata when absent) across all folders in `doc`.
    fn merge_folder_git_metadata(&self, doc: &mut Doc) {
        let folders = doc.get_list("folders");
        let mut env_cache: Option<GitEnv> = None;
        let mut remotes = doc.get_list("remotes");
        let mut seen_tops: Vec<String> = Vec::new();
        let mut need_account = doc.get_str("account").is_none();
        for folder in folders {
            let path = PathBuf::from(&folder);
            if !folder_there(&path) {
                continue;
            }
            let Some(repo) = Repo::find(&path) else {
                continue;
            };
            let top_key = norm_folder(&repo.top.to_string_lossy());
            if seen_tops.contains(&top_key) {
                continue;
            }
            seen_tops.push(top_key);
            let env = env_cache.get_or_insert_with(|| self.git_env());
            let cfg = Config::load(env, Some(&repo));
            for e in cfg.with_prefix("remote.") {
                if e.key.ends_with(".url")
                    && let Some(v) = e.value.clone()
                    && RemoteUrl::parse(&v).is_some()
                    && !remotes.contains(&v)
                {
                    remotes.push(v);
                }
            }
            if need_account {
                let facts = account::facts_from(env, &repo, &cfg);
                let account = facts.push_account.or(facts.gh_user);
                doc.set("account", account.unwrap_or_else(|| "not set".into()));
                if doc.get_str("commit_name").is_none() {
                    doc.set_opt("commit_name", facts.commit_name.as_deref());
                }
                if doc.get_str("commit_email").is_none() {
                    doc.set_opt("commit_email", facts.commit_email.as_deref());
                }
                need_account = false;
            }
        }
        if !remotes.is_empty() {
            doc.set("remotes", yaml_list(&remotes));
        }
    }

    /// Describe selected folders for the desktop editor without writing either project data or Git settings.
    pub fn inspect_project_folders(
        &self,
        folders: &[PathBuf],
        existing: Option<&str>,
    ) -> Result<ProjectFolders> {
        let mut result = ProjectFolders {
            folders: Vec::new(),
            profiles: Vec::new(),
            repositories: Vec::new(),
        };
        for folder in folders {
            let folder = absolute(folder);
            if !folder.is_dir() {
                return Err(Error::NotFound(format!(
                    "{} isn't a folder.",
                    folder.display()
                )));
            }
            if let Some(other) = self.match_project(&folder)
                && existing != Some(other.project.name.as_str())
            {
                return Err(Error::Conflict(format!(
                    "{} is already associated with {}.",
                    folder.display(),
                    other.project.title()
                )));
            }
            for profile in self.links_for(&folder) {
                if !result.profiles.contains(&profile) && self.profile_exists(&profile) {
                    result.profiles.push(profile);
                }
            }
            if let Some(repo) = Repo::find(&folder)
                && !result.repositories.iter().any(|seen| {
                    norm_folder(&seen.folder.to_string_lossy())
                        == norm_folder(&repo.top.to_string_lossy())
                })
            {
                result.repositories.push(ProjectRepository {
                    branch: repo.branch.clone(),
                    commit: repo.head_commit(),
                    folder: repo.top,
                });
            }
            let norm = norm_folder(&folder.to_string_lossy());
            if !result
                .folders
                .iter()
                .any(|seen| norm_folder(&seen.to_string_lossy()) == norm)
            {
                result.folders.push(folder);
            }
        }
        Ok(result)
    }

    /// Preview a new project's settings without writing to the vault or to Git.
    pub fn inspect_project_folder(&self, folder: &Path) -> Result<ProjectDraft> {
        let folder = absolute(folder);
        if !folder.is_dir() {
            return Err(Error::NotFound(format!(
                "{} isn't a folder.",
                folder.display()
            )));
        }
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
        let leaf = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".into());
        let name = slug(&leaf);
        let rel = format!("{PROJECTS_DIR}/{name}.md");
        let mut doc = Doc::default();
        doc.set("title", one_line(&leaf));
        doc.set("purpose", "not set");
        let folder_text = folder.to_string_lossy().into_owned();
        doc.set("folders", yaml_list(std::slice::from_ref(&folder_text)));
        // Folder links are inherited from their matching parents in inline.toml.
        doc.set("profiles", yaml_list(&self.links_for(&folder)));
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
        let project = Project { name, rel, doc };
        Ok(ProjectDraft {
            defaults: ProjectEdit {
                title: project.title(),
                purpose: project.purpose().unwrap_or_default(),
                folders: vec![folder],
                profiles: project.profiles(),
                facts: None,
            },
            repositories: self.project_repositories(&project),
            project,
            account_source: source,
        })
    }

    /// Commits the corrected preview as a single undoable creation.
    pub fn create_project(&self, draft: &ProjectDraft, edit: ProjectEdit) -> Result<Saved> {
        let lock = self.write_lock()?;
        let refreshed = match edit.folders.first() {
            Some(folder) if draft.defaults.folders.first() != Some(folder) => {
                Some(self.inspect_project_folder(folder)?)
            }
            _ => None,
        };
        let mut project = refreshed.as_ref().unwrap_or(draft).project.clone();
        let (mut doc, profiles) = self.apply_project_edit(&project, edit, None)?;
        self.merge_folder_git_metadata(&mut doc);
        project.doc = doc;
        let base = slug(&project.title());
        let path = crate::ops::Names::new(self).free(PROJECTS_DIR, &base, &["md"]);
        let Some((_, name)) = path.rsplit_once('/') else {
            return Err(Error::Invalid(
                "The project name could not be saved.".into(),
            ));
        };
        project.name = name.to_owned();
        project.rel = format!("{path}.md");
        let op = self.commit_locked(
            &lock,
            "create_project",
            profiles,
            vec![project.name.clone()],
            vec![Change::write(&project.rel, project.doc.to_text()?).if_unchanged(None)],
            None,
        )?;
        drop(lock);
        // The project stands without its board, so one that fails is no reason to stop.
        let _ = self.give_project_board(&project.name);
        Ok(self.project_saved(&project, Some(op), "Project added.".into()))
    }

    /// Writes a CLI draft using the repository root, when one contains the selected folder.
    pub fn draft_project(&self, folder: &Path) -> Result<Saved> {
        self.draft_project_with(folder, None, &[])
    }

    /// The same, with what it's for and the profiles its work is in already filled in.
    pub fn draft_project_with(
        &self,
        folder: &Path,
        purpose: Option<&str>,
        profiles: &[String],
    ) -> Result<Saved> {
        let chosen = absolute(folder);
        if !chosen.is_dir() {
            return Err(Error::NotFound(format!(
                "{} isn't a folder.",
                chosen.display()
            )));
        }
        let folder = whole_folder(&chosen);
        let lock = self.write_lock()?;
        let mut draft = self.inspect_project_folder(&folder)?;
        draft
            .project
            .doc
            .set("title", default_title(&draft.project.name));
        if let Some(p) = purpose.map(one_line).filter(|p| !p.is_empty()) {
            draft.project.doc.set("purpose", p);
        }
        if !profiles.is_empty() {
            let mut all = draft.project.profiles();
            for p in profiles {
                let p = p.trim().to_lowercase();
                if !self.profile_exists(&p) {
                    return Err(Error::NotFound(format!("No profile named \"{p}\".")));
                }
                if !all.contains(&p) {
                    all.push(p);
                }
            }
            draft.project.doc.set("profiles", yaml_list(&all));
        }
        let project = &draft.project;
        if self.path(&project.rel).exists() {
            return Err(Error::Invalid(format!(
                "A project named \"{}\" already exists: {}",
                project.name,
                self.path(&project.rel).display()
            )));
        }
        let op = self.commit_locked(
            &lock,
            "draft_project",
            Vec::new(),
            vec![project.name.clone()],
            vec![Change::write(&project.rel, project.doc.to_text()?).if_unchanged(None)],
            None,
        )?;
        drop(lock);
        let board = if self.give_project_board(&project.name).unwrap_or_default() {
            " It has a board of its own: `inl board list`."
        } else {
            ""
        };
        let result = format!(
            "Drafted the {} project from {}. {} Check every line, then fix what's wrong: {}.{board}",
            project.title(),
            folder.display(),
            draft.account_source,
            self.path(&project.rel).display()
        );
        Ok(self.project_saved(project, Some(op), result))
    }

    pub(crate) fn project_saved(
        &self,
        project: &Project,
        op: Option<String>,
        message: String,
    ) -> Saved {
        Saved {
            kind: "project".into(),
            id: project.name.clone(),
            profile: String::new(),
            message,
            path: self.path(&project.rel).to_string_lossy().into_owned(),
            status: None,
            screenshot: None,
            op,
        }
    }
}

fn account_is_unset(doc: &Doc) -> bool {
    set_value(doc, "account").is_none()
}

pub(crate) fn yaml_list(items: &[String]) -> yaml_serde::Value {
    yaml_serde::Value::Sequence(
        items
            .iter()
            .map(|s| yaml_serde::Value::String(s.clone()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_folder_work_lives_in_is_offered() {
        let tmp = tempfile::tempdir().expect("folder");
        let home = tmp.path().join("home");
        let system = [tmp.path().join("Windows")];
        let ok = |p: &str| {
            let at = tmp.path().join(p);
            std::fs::create_dir_all(&at).expect("made");
            could_be_a_project(&at, &home, &system)
        };
        assert!(ok("work/shop") && ok("home/shop") && ok("home/Documents/shop"));
        assert!(!ok("home") && !ok("home/Downloads") && !ok("home/.codex/x"));
        assert!(!ok("home/AppData/Local/x") && !ok("Windows/x"));
        assert!(!could_be_a_project(Path::new("C:\\"), &home, &system));
        assert!(!could_be_a_project(
            &tmp.path().join("gone"),
            &home,
            &system
        ));
    }
}
