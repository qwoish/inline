//! The account check: which name and email commits carry, which account pushes sign
//! in as, and which account gh uses, all read from files. Inline never runs git or gh,
//! never changes their settings, and never reads a token.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::gitconfig::{Config, GitEnv, Repo};

/// A remote URL taken apart: `https://github.com/Owner/repo.git` or `git@github.com:Owner/repo`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RemoteUrl {
    pub host: String,
    /// `Owner/repo`, without `.git`.
    pub path: String,
    pub owner: String,
    /// A user name written into an HTTPS URL (`https://name@github.com/...`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    pub ssh: bool,
}

impl RemoteUrl {
    pub fn parse(url: &str) -> Option<RemoteUrl> {
        let url = url.trim();
        let (ssh, rest) = if let Some(r) = url.strip_prefix("https://") {
            (false, r)
        } else if let Some(r) = url.strip_prefix("http://") {
            (false, r)
        } else if let Some(r) = url.strip_prefix("ssh://") {
            (true, r)
        } else if let Some(r) = url.strip_prefix("git+ssh://") {
            (true, r)
        } else if let Some(r) = url.strip_prefix("git://") {
            (false, r)
        } else if !url.contains("://") && url.contains(':') && !looks_like_drive(url) {
            // scp-like: user@host:owner/repo
            let (host, path) = url.split_once(':')?;
            return Self::build(host, path, true);
        } else {
            return None;
        };
        let (authority, path) = rest.split_once('/')?;
        Self::build(authority, path, ssh)
    }

    fn build(authority: &str, path: &str, ssh: bool) -> Option<RemoteUrl> {
        let (user, host) = match authority.rsplit_once('@') {
            Some((u, h)) => (Some(u.split(':').next().unwrap_or(u).to_string()), h),
            None => (None, authority),
        };
        // Drop a port, but not an scp-like path.
        let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
        let path = path
            .trim_matches('/')
            .trim_end_matches(".git")
            .trim_matches('/')
            .to_string();
        let owner = path.split('/').next().unwrap_or("").to_string();
        if host.is_empty() || owner.is_empty() {
            return None;
        }
        Some(RemoteUrl {
            host,
            owner,
            path,
            // Over SSH the user is the SSH login (`git`), not an account.
            user: if ssh { None } else { user },
            ssh,
        })
    }

    /// `github.com/owner/repo`, lowercased, for matching projects to repos.
    pub fn key(&self) -> String {
        format!("{}/{}", self.host, self.path).to_ascii_lowercase()
    }

    /// Same repo: the same owner/repo on the same host. An SSH host alias
    /// (`github-work`, no dot) can stand for any host, so it matches on the path.
    pub fn same_repo(&self, other: &RemoteUrl) -> bool {
        if !self.path.eq_ignore_ascii_case(&other.path) {
            return false;
        }
        self.host == other.host || !self.host.contains('.') || !other.host.contains('.')
    }
}

fn looks_like_drive(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 2
        && b[1] == b':'
        && b[0].is_ascii_alphabetic()
        && (b.len() == 2 || b[2] == b'\\' || b[2] == b'/')
}

/// How pushes to the remote sign in.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "detail")]
pub enum PushSignIn {
    /// No remote to push to.
    NoRemote,
    /// gh's credential helper: pushes use gh's active account.
    Gh,
    /// Git Credential Manager, with `credential.*.username` if set.
    Gcm,
    /// The user name written into the HTTPS URL.
    UrlUser,
    /// An SSH key: the account can't be known from files.
    Ssh,
    /// Another credential helper (wincred, store, cache...).
    Other(String),
    /// HTTPS with no credential helper.
    NoHelper,
}

/// What the files say, before comparing with a project.
#[derive(Debug, Clone, Serialize)]
pub struct AccountFacts {
    /// The repo's top folder.
    pub repo: String,
    pub commit_name: Option<String>,
    /// Where the name came from: a config file, or `GIT_AUTHOR_NAME`.
    pub commit_name_from: Option<String>,
    pub commit_email: Option<String>,
    pub commit_email_from: Option<String>,
    pub remote_name: Option<String>,
    /// The push URL, after `insteadOf` rewrites.
    pub remote_url: Option<String>,
    pub remote: Option<RemoteUrl>,
    /// gh's active account for the remote's host (github.com without a remote).
    pub gh_user: Option<String>,
    pub gh_host: String,
    /// hosts.yml was found.
    pub gh_hosts_file: bool,
    /// `GH_TOKEN` or `GITHUB_TOKEN`, when set. Never the value.
    pub gh_token_var: Option<String>,
    pub push: PushSignIn,
    /// The account pushes sign in as, when files say so.
    pub push_account: Option<String>,
    /// `credential.*.username` for the remote, when set.
    pub credential_username: Option<String>,
    /// `core.sshCommand`, when set (pushes over SSH use it).
    pub ssh_command: Option<String>,
    /// Things Inline couldn't evaluate, said plainly.
    pub notes: Vec<String>,
}

/// Reads the facts for a repo. Reading only; nothing is run or written.
pub fn read_facts(env: &GitEnv, repo: &Repo) -> AccountFacts {
    let cfg = Config::load(env, Some(repo));
    facts_from(env, repo, &cfg)
}

pub(crate) fn facts_from(env: &GitEnv, repo: &Repo, cfg: &Config) -> AccountFacts {
    let mut notes = cfg.notes.clone();

    let (commit_name, commit_name_from) = match &env.author_name {
        Some(n) => (Some(n.clone()), Some("GIT_AUTHOR_NAME".to_string())),
        None => split(
            cfg.get_with_origin("author.name")
                .or_else(|| cfg.get_with_origin("user.name")),
        ),
    };
    let (commit_email, commit_email_from) = match &env.author_email {
        Some(e) => (Some(e.clone()), Some("GIT_AUTHOR_EMAIL".to_string())),
        None => split(
            cfg.get_with_origin("author.email")
                .or_else(|| cfg.get_with_origin("user.email")),
        ),
    };
    if let (Some(c), Some(a)) = (&env.committer_email, &commit_email)
        && !c.eq_ignore_ascii_case(a)
    {
        notes.push(format!(
            "GIT_COMMITTER_EMAIL is set to {c}, so commits name a different committer."
        ));
    }

    let remote_name = push_remote(cfg, repo.branch.as_deref());
    let remote_url = remote_name.as_ref().and_then(|r| {
        cfg.get_all(&format!("remote.{r}.pushurl"))
            .into_iter()
            .next()
            .map(|u| rewrite(cfg, &u, false))
            .or_else(|| {
                cfg.get_all(&format!("remote.{r}.url"))
                    .into_iter()
                    .next()
                    .map(|u| rewrite(cfg, &u, true))
            })
    });
    let remote = remote_url.as_deref().and_then(RemoteUrl::parse);
    let gh_host = remote
        .as_ref()
        .filter(|r| r.host.contains('.'))
        .map(|r| r.host.clone())
        .unwrap_or_else(|| "github.com".to_string());

    let (gh_hosts_file, gh_user) = match &env.gh_config_dir {
        Some(dir) => gh_active_user(&dir.join("hosts.yml"), &gh_host),
        None => (false, None),
    };
    let gh_token_var = env.gh_token_var.map(str::to_string);

    let ssh_command = cfg.get("core.sshcommand");
    let mut credential_username = None;
    let (push, push_account) = match &remote {
        None if remote_url.is_some() => {
            notes.push(format!(
                "The remote {} isn't a URL Inline can read.",
                remote_url.clone().unwrap_or_default()
            ));
            (PushSignIn::NoRemote, None)
        }
        None => (PushSignIn::NoRemote, None),
        Some(r) if r.ssh => (PushSignIn::Ssh, None),
        Some(r) => {
            let target = format!("https://{}/{}", r.host, r.path);
            credential_username = credential_value(cfg, &target, "username");
            let helpers = credential_helpers(cfg, &target);
            match (&r.user, helpers.first()) {
                (Some(u), _) => (PushSignIn::UrlUser, Some(u.clone())),
                (None, None) => (PushSignIn::NoHelper, None),
                (None, Some(h)) if is_gh_helper(h) => {
                    let acct = if gh_token_var.is_some() {
                        None
                    } else {
                        gh_user.clone()
                    };
                    (PushSignIn::Gh, acct)
                }
                (None, Some(h)) if is_gcm(h) => (PushSignIn::Gcm, credential_username.clone()),
                (None, Some(h)) => (PushSignIn::Other(helper_name(h)), None),
            }
        }
    };

    AccountFacts {
        repo: repo.top.display().to_string(),
        commit_name,
        commit_name_from,
        commit_email,
        commit_email_from,
        remote_name,
        remote_url,
        remote,
        gh_user,
        gh_host,
        gh_hosts_file,
        gh_token_var,
        push,
        push_account,
        credential_username,
        ssh_command,
        notes,
    }
}

fn split(v: Option<(String, String)>) -> (Option<String>, Option<String>) {
    match v {
        Some((a, b)) => (Some(a), Some(b)),
        None => (None, None),
    }
}

/// The remote `git push` uses: `branch.<b>.pushRemote`, `remote.pushDefault`,
/// `branch.<b>.remote`, then `origin`, then the first remote.
fn push_remote(cfg: &Config, branch: Option<&str>) -> Option<String> {
    let b = |k: &str| branch.and_then(|b| cfg.get(&format!("branch.{b}.{k}")));
    let has = |r: &str| cfg.get(&format!("remote.{r}.url")).is_some();
    let picked = b("pushremote")
        .or_else(|| cfg.get("remote.pushdefault"))
        .or_else(|| b("remote"))
        .filter(|r| has(r));
    if picked.is_some() {
        return picked;
    }
    if has("origin") {
        return Some("origin".into());
    }
    cfg.with_prefix("remote.")
        .find(|e| e.key.ends_with(".url"))
        .and_then(|e| {
            e.key
                .strip_prefix("remote.")
                .and_then(|k| k.strip_suffix(".url"))
                .map(str::to_string)
        })
}

/// `url.<base>.insteadOf` (and `pushInsteadOf` for a push URL taken from `url`):
/// the longest matching prefix is replaced by its base.
fn rewrite(cfg: &Config, url: &str, push_from_url: bool) -> String {
    let mut best: Option<(usize, String, String)> = None;
    for e in cfg.with_prefix("url.") {
        let Some(rest) = e.key.strip_prefix("url.") else {
            continue;
        };
        let base = if let Some(b) = rest.strip_suffix(".insteadof") {
            b
        } else if let Some(b) = rest.strip_suffix(".pushinsteadof") {
            if !push_from_url {
                continue;
            }
            b
        } else {
            continue;
        };
        let Some(prefix) = e.value.as_deref() else {
            continue;
        };
        if url.starts_with(prefix) && best.as_ref().is_none_or(|(n, _, _)| prefix.len() > *n) {
            best = Some((prefix.len(), prefix.to_string(), base.to_string()));
        }
    }
    match best {
        Some((_, prefix, base)) => format!("{base}{}", &url[prefix.len()..]),
        None => url.to_string(),
    }
}

/// True when a `credential.<url>` section applies to `target` (an https URL):
/// same scheme and host (a `*.` host matches subdomains), and the section's path,
/// if any, is a prefix of the target's.
fn credential_url_matches(section: &str, target: &str) -> bool {
    let split = |u: &str| -> Option<(String, String, String)> {
        let (scheme, rest) = u.split_once("://")?;
        let (auth, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host = auth.rsplit('@').next().unwrap_or(auth).to_ascii_lowercase();
        Some((
            scheme.to_ascii_lowercase(),
            host,
            path.trim_matches('/').to_string(),
        ))
    };
    let (Some((s1, h1, p1)), Some((s2, h2, p2))) = (split(section), split(target)) else {
        return false;
    };
    if s1 != s2 {
        return false;
    }
    let host_ok = match h1.strip_prefix("*.") {
        Some(suffix) => h2.ends_with(&format!(".{suffix}")),
        None => h1 == h2,
    };
    host_ok && (p1.is_empty() || p2 == p1 || p2.starts_with(&format!("{p1}/")))
}

/// Helpers that apply to `target`, in the order git asks them (an empty value resets).
fn credential_helpers(cfg: &Config, target: &str) -> Vec<String> {
    let mut out = Vec::new();
    for e in cfg.with_prefix("credential.") {
        let Some(rest) = e.key.strip_prefix("credential.") else {
            continue;
        };
        let applies = if rest == "helper" {
            true
        } else if let Some(url) = rest.strip_suffix(".helper") {
            credential_url_matches(url, target)
        } else {
            false
        };
        if applies {
            match e.value.as_deref() {
                Some("") | None => out.clear(),
                Some(v) => out.push(v.to_string()),
            }
        }
    }
    out
}

/// The last `credential.<url>.<name>` or `credential.<name>` that applies.
fn credential_value(cfg: &Config, target: &str, name: &str) -> Option<String> {
    let suffix = format!(".{name}");
    let mut found = None;
    for e in cfg.with_prefix("credential.") {
        let Some(rest) = e.key.strip_prefix("credential.") else {
            continue;
        };
        let applies = if rest == name {
            true
        } else if let Some(url) = rest.strip_suffix(&suffix) {
            credential_url_matches(url, target)
        } else {
            false
        };
        if applies {
            found = e.value.clone().filter(|v| !v.trim().is_empty());
        }
    }
    found
}

fn is_gh_helper(h: &str) -> bool {
    let l = h.to_ascii_lowercase();
    l.contains("gh auth git-credential")
        || l.contains("gh.exe auth git-credential")
        || l.contains("gh.exe' auth git-credential")
        || l.contains("gh.exe\" auth git-credential")
}

fn is_gcm(h: &str) -> bool {
    let l = h.to_ascii_lowercase();
    let first = l.split_whitespace().next().unwrap_or("");
    matches!(first, "manager" | "manager-core") || l.contains("credential-manager")
}

fn helper_name(h: &str) -> String {
    h.split_whitespace()
        .next()
        .unwrap_or(h)
        .trim_start_matches('!')
        .to_string()
}

/// From gh's hosts.yml, only the active `user:` under `host`. Every other line is
/// skipped unread beyond its key, so a token stored there is never kept or shown.
/// Returns (the file exists, the active user).
pub fn gh_active_user(path: &Path, host: &str) -> (bool, Option<String>) {
    let Ok(text) = fs::read_to_string(path) else {
        return (false, None);
    };
    let mut in_host = false;
    let mut child_indent: Option<usize> = None;
    let mut user = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        if indent == 0 {
            let key = trimmed
                .split(':')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches(['"', '\'']);
            in_host = key.eq_ignore_ascii_case(host);
            child_indent = None;
            continue;
        }
        if !in_host {
            continue;
        }
        let ci = *child_indent.get_or_insert(indent);
        if indent != ci {
            continue;
        }
        if let Some(v) = trimmed.strip_prefix("user:") {
            let v = v.trim().trim_matches(['"', '\'']).trim();
            if !v.is_empty() {
                user = Some(v.to_string());
            }
        }
    }
    (true, user)
}

/// What a project says it commits and pushes as.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Expected {
    pub account: Option<String>,
    pub name: Option<String>,
    pub email: Option<String>,
}

impl Expected {
    pub fn is_empty(&self) -> bool {
        self.account.is_none() && self.name.is_none() && self.email.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    /// Everything the project names agrees with the files.
    Ok,
    /// Something definitely disagrees: agents must not commit or push.
    Mismatch,
    /// No disagreement, but the push account can't be known from files.
    Unknown,
    /// The project names no account, name or email.
    NotSet,
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountCheck {
    pub state: CheckState,
    /// One plain sentence per problem, the most important first. Empty when Ok.
    pub sentences: Vec<String>,
    /// The exact commands that fix it, for the user to run. Inline never runs them.
    pub commands: Vec<String>,
    /// Extra facts worth knowing (a token variable, an unchecked include).
    pub notes: Vec<String>,
    pub expected: Expected,
    pub facts: AccountFacts,
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\\\""))
}

/// Compares the facts with what the project says.
pub fn check(expected: &Expected, facts: &AccountFacts) -> AccountCheck {
    let mut sentences = Vec::new();
    let mut commands: Vec<String> = Vec::new();
    let mut notes = facts.notes.clone();
    let repo = quote(&facts.repo);
    let host = facts.gh_host.clone();
    let mut mismatch = false;
    let mut unknown: Option<String> = None;

    if expected.is_empty() {
        return AccountCheck {
            state: CheckState::NotSet,
            sentences,
            commands,
            notes,
            expected: expected.clone(),
            facts: facts.clone(),
        };
    }

    if let Some(acct) = &expected.account {
        let gh_wrong = facts.gh_token_var.is_none()
            && facts.gh_user.as_deref().is_some_and(|g| !same(g, acct));
        let switch = format!("gh auth switch --hostname {host} --user {acct}");

        // How pushes sign in.
        match (&facts.push, &facts.push_account) {
            (PushSignIn::NoRemote, _) => {}
            (_, Some(p)) if !same(p, acct) => {
                mismatch = true;
                sentences.push(format!(
                    "This repo would push as {p}, but the project says {acct}."
                ));
                match facts.push {
                    PushSignIn::Gh => commands.push(switch.clone()),
                    PushSignIn::Gcm => commands.push(format!(
                        "git -C {repo} config credential.https://{host}.username {acct}"
                    )),
                    PushSignIn::UrlUser => {
                        if let (Some(r), Some(name)) = (&facts.remote, &facts.remote_name) {
                            commands.push(format!(
                                "git -C {repo} remote set-url --push {name} https://{acct}@{}/{}.git",
                                r.host, r.path
                            ));
                        }
                    }
                    _ => {}
                }
            }
            (_, Some(_)) => {}
            (PushSignIn::Ssh, None) => {
                let alias = facts
                    .remote
                    .as_ref()
                    .filter(|r| !r.host.contains('.'))
                    .map(|r| format!(" (through the SSH host {})", r.host))
                    .unwrap_or_default();
                unknown = Some(format!(
                    "pushes sign in with an SSH key{alias}, and the key's account isn't written in any file Inline reads"
                ));
            }
            (PushSignIn::Gcm, None) => {
                unknown = Some(
                    "Git Credential Manager picks the account, and no credential username is set"
                        .into(),
                );
                commands.push(format!(
                    "git -C {repo} config credential.https://{host}.username {acct}"
                ));
            }
            (PushSignIn::Gh, None) => {
                unknown = Some(match &facts.gh_token_var {
                    Some(v) => format!(
                        "pushes go through gh, and {v} is set, so gh uses that token's account"
                    ),
                    None if !facts.gh_hosts_file => {
                        "pushes go through gh, and gh's hosts.yml wasn't found".into()
                    }
                    None => "pushes go through gh, and gh has no active account".into(),
                });
            }
            (PushSignIn::Other(h), None) => {
                unknown = Some(format!(
                    "the credential helper {h} doesn't say which account it signs in as"
                ));
                commands.push("gh auth setup-git".into());
            }
            (PushSignIn::NoHelper, None) => {
                unknown = Some("no credential helper is set, so git asks when it pushes".into());
                commands.push("gh auth setup-git".into());
            }
            (PushSignIn::UrlUser, None) => {}
        }

        // gh itself (pull requests, and pushes when gh is the helper).
        if gh_wrong {
            let g = facts.gh_user.clone().unwrap_or_default();
            if !(facts.push == PushSignIn::Gh && mismatch) {
                mismatch = true;
                sentences.push(format!(
                    "gh is signed in as {g}, but the project says {acct}."
                ));
            }
            if !commands.contains(&switch) {
                commands.insert(0, switch.clone());
            }
        }
        let needs_gh =
            facts.push == PushSignIn::Gh || commands.iter().any(|c| c == "gh auth setup-git");
        if needs_gh && facts.gh_user.is_none() && facts.gh_token_var.is_none() {
            commands.insert(0, format!("gh auth login --hostname {host}"));
        }
        if let Some(v) = &facts.gh_token_var
            && facts.push != PushSignIn::Gh
        {
            notes.push(format!(
                "{v} is set, so gh commands use that token's account, which Inline doesn't read."
            ));
        }
    }

    // Commit identity.
    let mut author_wrong = Vec::new();
    if let Some(want) = &expected.name {
        match &facts.commit_name {
            Some(have) if have.trim() == want.trim() => {}
            Some(have) => author_wrong.push(("name", have.clone(), want.clone())),
            None => author_wrong.push(("name", String::new(), want.clone())),
        }
    }
    if let Some(want) = &expected.email {
        match &facts.commit_email {
            Some(have) if same(have, want) => {}
            Some(have) => author_wrong.push(("email", have.clone(), want.clone())),
            None => author_wrong.push(("email", String::new(), want.clone())),
        }
    }
    if !author_wrong.is_empty() {
        mismatch = true;
        // `Name <email>`, the way git shows an author.
        let person = |name: Option<&str>, email: Option<&str>| match (name, email) {
            (Some(n), Some(e)) if !n.is_empty() && !e.is_empty() => format!("{n} <{e}>"),
            (Some(n), _) if !n.is_empty() => n.to_string(),
            (_, Some(e)) if !e.is_empty() => format!("<{e}>"),
            _ => "no name or email".to_string(),
        };
        let pick = |field: &str, have: bool| {
            author_wrong
                .iter()
                .find(|(f, _, _)| *f == field)
                .map(|(_, h, w)| if have { h.clone() } else { w.clone() })
        };
        let have = person(
            pick("name", true).as_deref(),
            pick("email", true).as_deref(),
        );
        let want = person(
            pick("name", false).as_deref(),
            pick("email", false).as_deref(),
        );
        sentences.push(format!(
            "Commits would be authored as {have}, but the project says {want}."
        ));
        for (field, _, want) in &author_wrong {
            commands.push(format!("git -C {repo} config user.{field} {}", quote(want)));
            let (from, var) = if *field == "name" {
                (&facts.commit_name_from, "GIT_AUTHOR_NAME")
            } else {
                (&facts.commit_email_from, "GIT_AUTHOR_EMAIL")
            };
            if from.as_deref() == Some(var) {
                notes.push(format!(
                    "{var} is set in this environment and overrides git config. Unset it too."
                ));
            }
        }
    }

    let acct = expected.account.clone().unwrap_or_default();
    if let Some(why) = &unknown {
        sentences.push(format!(
            "Inline can't tell which account pushes from here use: {why}. The project says {acct}."
        ));
    }
    let state = if mismatch {
        CheckState::Mismatch
    } else if unknown.is_some() {
        CheckState::Unknown
    } else {
        commands.clear();
        CheckState::Ok
    };
    AccountCheck {
        state,
        sentences,
        commands,
        notes,
        expected: expected.clone(),
        facts: facts.clone(),
    }
}

impl AccountCheck {
    /// The block agents receive after the project's lines. Empty when it agrees.
    pub fn agent_text(&self) -> String {
        let mut out = String::new();
        match self.state {
            CheckState::Ok | CheckState::NotSet => return out,
            CheckState::Mismatch => {
                out.push_str("\n## Account check\n");
                for s in &self.sentences {
                    out.push_str(s);
                    out.push('\n');
                }
                out.push_str(
                    "Don't commit or push until the user fixes it. Show them these commands:\n",
                );
                for c in &self.commands {
                    out.push_str(&format!("  {c}\n"));
                }
            }
            CheckState::Unknown => {
                out.push_str("\n## Account check\n");
                for s in &self.sentences {
                    out.push_str(s);
                    out.push('\n');
                }
                out.push_str("Ask the user before pushing.");
                if self.commands.is_empty() {
                    out.push('\n');
                } else {
                    out.push_str(" These commands would make it certain:\n");
                    for c in &self.commands {
                        out.push_str(&format!("  {c}\n"));
                    }
                }
            }
        }
        for n in &self.notes {
            out.push_str(n);
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_urls() {
        let h = RemoteUrl::parse("https://github.com/Octo-Dev/current.git").unwrap();
        assert_eq!(
            (h.host.as_str(), h.owner.as_str(), h.path.as_str()),
            ("github.com", "Octo-Dev", "Octo-Dev/current")
        );
        assert!(!h.ssh);
        let s = RemoteUrl::parse("git@github.com:octo-dev/current.git").unwrap();
        assert!(s.ssh && s.same_repo(&h) && s.user.is_none());
        let u = RemoteUrl::parse("https://work-lab@github.com/x/y").unwrap();
        assert_eq!(u.user.as_deref(), Some("work-lab"));
        let alias = RemoteUrl::parse("git@github-work:octo-dev/current").unwrap();
        assert!(alias.same_repo(&h));
        assert!(RemoteUrl::parse(r"C:\repos\x").is_none());
        assert!(RemoteUrl::parse("../local").is_none());
        assert_eq!(h.key(), "github.com/octo-dev/current");
    }

    #[test]
    fn credential_sections() {
        assert!(credential_url_matches(
            "https://github.com",
            "https://github.com/a/b"
        ));
        assert!(!credential_url_matches(
            "https://gitlab.com",
            "https://github.com/a/b"
        ));
        assert!(credential_url_matches(
            "https://github.com/a",
            "https://github.com/a/b"
        ));
        assert!(!credential_url_matches(
            "https://github.com/c",
            "https://github.com/a/b"
        ));
        assert!(credential_url_matches(
            "https://*.example.com",
            "https://git.example.com/a"
        ));
        assert!(is_gh_helper("!gh auth git-credential"));
        assert!(is_gh_helper(
            "!'C:\\Program Files\\GitHub CLI\\gh.exe' auth git-credential"
        ));
        assert!(is_gcm("manager"));
        assert!(is_gcm(
            "C:/Program\\ Files/Git/mingw64/bin/git-credential-manager.exe"
        ));
    }
}
