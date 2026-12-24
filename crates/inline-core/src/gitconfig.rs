//! Git's config files, read the way git reads them, without running git.
//!
//! Order (git-config(1), FILES; last value wins): system, XDG, global, the repo's
//! `config`, the worktree's `config.worktree`, then `GIT_CONFIG_COUNT` pairs.
//! `include.path` and `includeIf "gitdir:" / "gitdir/i:" / "onbranch:"` are followed
//! where they appear. Other conditions can't be evaluated from files and are noted.

use std::fs;
use std::path::{Path, PathBuf};

/// Everything from the environment the reader needs. Tests build one by hand so
/// they never depend on this machine's settings.
#[derive(Debug, Clone, Default)]
pub struct GitEnv {
    /// `HOME`, else `USERPROFILE` (what Git for Windows uses).
    pub home: Option<PathBuf>,
    pub xdg_config_home: Option<PathBuf>,
    pub git_config_global: Option<PathBuf>,
    pub git_config_system: Option<PathBuf>,
    pub git_config_nosystem: bool,
    /// System files to try, in order, when `GIT_CONFIG_SYSTEM` isn't set.
    pub system_files: Vec<PathBuf>,
    /// `GIT_CONFIG_COUNT` with its `GIT_CONFIG_KEY_n` / `GIT_CONFIG_VALUE_n`.
    pub command: Vec<(String, String)>,
    /// `GIT_AUTHOR_NAME`, `GIT_AUTHOR_EMAIL`, `GIT_COMMITTER_NAME`, `GIT_COMMITTER_EMAIL`.
    pub author_name: Option<String>,
    pub author_email: Option<String>,
    pub committer_name: Option<String>,
    pub committer_email: Option<String>,
    /// gh's config folder: `GH_CONFIG_DIR`, else `XDG_CONFIG_HOME\gh`, else
    /// `%APPDATA%\GitHub CLI`, else `~\.config\gh` (go-gh `config.ConfigDir`).
    pub gh_config_dir: Option<PathBuf>,
    /// Which of `GH_TOKEN` / `GITHUB_TOKEN` is set. The value is never read.
    pub gh_token_var: Option<&'static str>,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn var_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// True when the variable is set to something non-empty. Only its length is looked at.
fn is_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

fn truthy(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

impl GitEnv {
    /// Reads this process's environment.
    pub fn from_process() -> GitEnv {
        let home = var_path("HOME").or_else(|| var_path("USERPROFILE"));
        let xdg = var_path("XDG_CONFIG_HOME");
        let gh_config_dir = var_path("GH_CONFIG_DIR")
            .or_else(|| xdg.as_ref().map(|x| x.join("gh")))
            .or_else(|| var_path("APPDATA").map(|a| a.join("GitHub CLI")))
            .or_else(|| home.as_ref().map(|h| h.join(".config").join("gh")));
        let mut command = Vec::new();
        if let Some(n) = var("GIT_CONFIG_COUNT").and_then(|n| n.trim().parse::<usize>().ok()) {
            for i in 0..n.min(100) {
                if let (Some(k), Ok(v)) = (
                    var(&format!("GIT_CONFIG_KEY_{i}")),
                    std::env::var(format!("GIT_CONFIG_VALUE_{i}")),
                ) {
                    command.push((k, v));
                }
            }
        }
        let git_config_nosystem = var("GIT_CONFIG_NOSYSTEM").is_some_and(|v| truthy(&v));
        let git_config_system = var_path("GIT_CONFIG_SYSTEM");
        let system_files = if git_config_nosystem || git_config_system.is_some() {
            Vec::new()
        } else {
            system_candidates()
        };
        GitEnv {
            system_files,
            home,
            xdg_config_home: xdg,
            git_config_global: var_path("GIT_CONFIG_GLOBAL"),
            git_config_system,
            git_config_nosystem,
            command,
            author_name: var("GIT_AUTHOR_NAME"),
            author_email: var("GIT_AUTHOR_EMAIL"),
            committer_name: var("GIT_COMMITTER_NAME"),
            committer_email: var("GIT_COMMITTER_EMAIL"),
            gh_config_dir,
            gh_token_var: if is_set("GH_TOKEN") {
                Some("GH_TOKEN")
            } else if is_set("GITHUB_TOKEN") {
                Some("GITHUB_TOKEN")
            } else {
                None
            },
        }
    }
}

/// Where Git for Windows keeps its system config: `%PROGRAMDATA%\Git\config` (read
/// first, Windows-wide), then `<install>\etc\gitconfig`. The install folder is found
/// from `git.exe` on PATH (`<install>\cmd`, `<install>\bin` or `<install>\mingw64\bin`),
/// else `%ProgramFiles%\Git`.
fn system_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(pd) = var_path("PROGRAMDATA") {
        out.push(pd.join("Git").join("config"));
    }
    let mut install: Option<PathBuf> = None;
    if let Some(path) = std::env::var_os("PATH") {
        'dirs: for dir in std::env::split_paths(&path) {
            if !dir.join("git.exe").is_file() {
                continue;
            }
            let mut up = dir.clone();
            for _ in 0..3 {
                if !up.pop() {
                    break;
                }
                if up.join("etc").join("gitconfig").is_file() {
                    install = Some(up);
                    break 'dirs;
                }
            }
        }
    }
    let install = install.or_else(|| var_path("ProgramFiles").map(|p| p.join("Git")));
    if let Some(i) = install {
        out.push(i.join("etc").join("gitconfig"));
    }
    out
}

/// One `key = value`, in the order git would see it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// `section.subsection.name`, with section and name lowercased.
    pub key: String,
    /// `None` for a bare key (`[core] bare`), which git reads as true.
    pub value: Option<String>,
    /// The file it came from, or `GIT_CONFIG_COUNT`.
    pub origin: String,
}

/// A repo as git finds it from a folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Repo {
    /// The working tree's top folder.
    pub top: PathBuf,
    /// The `.git` folder, or for a linked worktree `<main>/.git/worktrees/<name>`.
    pub git_dir: PathBuf,
    /// Where `config` lives: `commondir` for a linked worktree, else `git_dir`.
    pub common_dir: PathBuf,
    /// The checked-out branch, from `HEAD`.
    pub branch: Option<String>,
}

impl Repo {
    /// The current object ID, including detached HEADs and packed branch refs.
    pub fn head_commit(&self) -> Option<String> {
        fn hash(value: &str) -> Option<String> {
            let value = value.trim();
            (matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
                .then(|| value.to_owned())
        }
        let head = fs::read_to_string(self.git_dir.join("HEAD")).ok()?;
        let Some(reference) = head.trim().strip_prefix("ref:").map(str::trim) else {
            return hash(&head);
        };
        if !reference.starts_with("refs/")
            || reference.contains(['\\', ':'])
            || reference
                .split('/')
                .any(|part| matches!(part, "" | "." | ".."))
        {
            return None;
        }
        for root in [&self.git_dir, &self.common_dir] {
            if let Ok(value) = fs::read_to_string(root.join(reference))
                && let Some(id) = hash(&value)
            {
                return Some(id);
            }
        }
        fs::read_to_string(self.common_dir.join("packed-refs"))
            .ok()?
            .lines()
            .find_map(|line| {
                let (object, name) = line.split_once(' ')?;
                (name == reference).then(|| hash(object)).flatten()
            })
    }

    /// Walks up from `start` to the first folder with a `.git` folder or file.
    pub fn find(start: &Path) -> Option<Repo> {
        let mut dir = crate::util::absolute(start);
        loop {
            let dot = dir.join(".git");
            let git_dir = if dot.is_dir() {
                Some(dot)
            } else if dot.is_file() {
                // A worktree or submodule: `gitdir: <path>`, relative to this folder.
                fs::read_to_string(&dot).ok().and_then(|t| {
                    t.lines().find_map(|l| l.strip_prefix("gitdir:")).map(|p| {
                        let p = PathBuf::from(p.trim());
                        crate::util::absolute(&if p.is_absolute() { p } else { dir.join(p) })
                    })
                })
            } else {
                None
            };
            if let Some(git_dir) = git_dir.filter(|g| g.is_dir()) {
                let common_dir = fs::read_to_string(git_dir.join("commondir"))
                    .ok()
                    .map(|c| {
                        let p = PathBuf::from(c.trim());
                        crate::util::absolute(&if p.is_absolute() { p } else { git_dir.join(p) })
                    })
                    .unwrap_or_else(|| git_dir.clone());
                let branch = fs::read_to_string(git_dir.join("HEAD")).ok().and_then(|h| {
                    h.trim()
                        .strip_prefix("ref: refs/heads/")
                        .map(str::to_string)
                });
                return Some(Repo {
                    top: dir,
                    git_dir,
                    common_dir,
                    branch,
                });
            }
            if !dir.pop() {
                return None;
            }
        }
    }
}

/// Every config entry that applies to a repo (or to no repo), in git's order.
#[derive(Debug, Clone, Default)]
pub struct Config {
    pub entries: Vec<Entry>,
    /// Things that couldn't be evaluated from files, said plainly.
    pub notes: Vec<String>,
    /// Files that were read.
    pub files: Vec<String>,
    home: Option<PathBuf>,
}

impl Config {
    pub fn load(env: &GitEnv, repo: Option<&Repo>) -> Config {
        let mut c = Config {
            home: env.home.clone(),
            ..Config::default()
        };
        if !env.git_config_nosystem {
            match &env.git_config_system {
                Some(f) => c.read_file(f, repo, 0),
                None => {
                    for f in &env.system_files {
                        c.read_file(f, repo, 0);
                    }
                }
            }
        }
        match &env.git_config_global {
            Some(f) => c.read_file(f, repo, 0),
            None => {
                let xdg = env
                    .xdg_config_home
                    .clone()
                    .or_else(|| env.home.as_ref().map(|h| h.join(".config")));
                if let Some(x) = xdg {
                    c.read_file(&x.join("git").join("config"), repo, 0);
                }
                if let Some(h) = &env.home {
                    c.read_file(&h.join(".gitconfig"), repo, 0);
                }
            }
        }
        if let Some(r) = repo {
            c.read_file(&r.common_dir.join("config"), Some(r), 0);
            if c.get_bool("extensions.worktreeconfig") {
                c.read_file(&r.git_dir.join("config.worktree"), Some(r), 0);
            }
        }
        for (k, v) in &env.command {
            c.entries.push(Entry {
                key: normalize_key(k),
                value: Some(v.clone()),
                origin: "GIT_CONFIG_COUNT".into(),
            });
        }
        c
    }

    fn read_file(&mut self, path: &Path, repo: Option<&Repo>, depth: usize) {
        if depth > 10 {
            self.notes
                .push(format!("Includes nest too deep at {}.", path.display()));
            return;
        }
        let Ok(text) = fs::read_to_string(path) else {
            return;
        };
        self.files.push(path.display().to_string());
        let origin = path.display().to_string();
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        for (key, value) in parse(&text) {
            let include = if key == "include.path" {
                value.clone()
            } else if let Some(cond) = key
                .strip_prefix("includeif.")
                .and_then(|k| k.strip_suffix(".path"))
            {
                match self.condition(cond, &dir, repo) {
                    Some(true) => value.clone(),
                    Some(false) => None,
                    None => {
                        self.notes.push(format!(
                            "{} has includeIf \"{cond}\", which Inline can't check without running git.",
                            path.display()
                        ));
                        None
                    }
                }
            } else {
                None
            };
            self.entries.push(Entry {
                key,
                value,
                origin: origin.clone(),
            });
            if let Some(inc) = include {
                let p = expand(&inc, &dir, self.home.as_deref(), false);
                self.read_file(&p, repo, depth + 1);
            }
        }
    }

    /// `Some(matches)` for conditions files can answer, `None` for the rest.
    fn condition(&self, cond: &str, dir: &Path, repo: Option<&Repo>) -> Option<bool> {
        let (kind, pattern) = cond.split_once(':')?;
        match kind {
            "gitdir" | "gitdir/i" => {
                let Some(r) = repo else { return Some(false) };
                let mut pat =
                    slashes(&expand(pattern, dir, self.home.as_deref(), true).to_string_lossy());
                if pattern.starts_with("./") || pattern.starts_with("~/") || is_abs(&pat) {
                    // Already absolute.
                } else {
                    pat = format!("**/{pat}");
                }
                if pat.ends_with('/') {
                    pat.push_str("**");
                }
                let mut gd = slashes(&r.git_dir.to_string_lossy());
                if kind == "gitdir/i" {
                    pat = pat.to_lowercase();
                    gd = gd.to_lowercase();
                }
                Some(glob(&pat, &gd))
            }
            "onbranch" => {
                let Some(b) = repo.and_then(|r| r.branch.as_deref()) else {
                    return Some(false);
                };
                let mut pat = pattern.to_string();
                if pat.ends_with('/') {
                    pat.push_str("**");
                }
                Some(glob(&pat, b))
            }
            _ => None,
        }
    }

    /// The last value for a key. Keys are `section.name` or `section.sub.name`.
    pub fn get(&self, key: &str) -> Option<String> {
        let key = normalize_key(key);
        self.entries
            .iter()
            .rev()
            .find(|e| e.key == key)
            .map(|e| e.value.clone().unwrap_or_else(|| "true".into()))
    }

    /// The last value and the file it came from.
    pub fn get_with_origin(&self, key: &str) -> Option<(String, String)> {
        let key = normalize_key(key);
        self.entries.iter().rev().find(|e| e.key == key).map(|e| {
            (
                e.value.clone().unwrap_or_else(|| "true".into()),
                e.origin.clone(),
            )
        })
    }

    pub fn get_bool(&self, key: &str) -> bool {
        self.get(key).is_some_and(|v| truthy(&v))
    }

    /// Every value for a key, in order. An empty value clears the list, as git does
    /// for multi-valued keys like `credential.helper`.
    pub fn get_all(&self, key: &str) -> Vec<String> {
        let key = normalize_key(key);
        let mut out = Vec::new();
        for e in &self.entries {
            if e.key == key {
                match e.value.as_deref() {
                    Some("") => out.clear(),
                    Some(v) => out.push(v.to_string()),
                    None => out.push("true".into()),
                }
            }
        }
        out
    }

    /// Entries whose key starts with `prefix`, in order.
    pub fn with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a Entry> + 'a {
        self.entries
            .iter()
            .filter(move |e| e.key.starts_with(prefix))
    }
}

fn is_abs(p: &str) -> bool {
    p.starts_with('/') || p.as_bytes().get(1) == Some(&b':')
}

fn slashes(p: &str) -> String {
    p.replace('\\', "/")
}

/// `~/x` from home, `./x` from the including file's folder, otherwise as written
/// (relative include paths are relative to the including file).
fn expand(p: &str, dir: &Path, home: Option<&Path>, pattern: bool) -> PathBuf {
    let p = p.trim();
    if let Some(rest) = p.strip_prefix("~/") {
        return match home {
            Some(h) => h.join(rest),
            None => PathBuf::from(p),
        };
    }
    if let Some(rest) = p.strip_prefix("./") {
        return dir.join(rest);
    }
    let path = PathBuf::from(p);
    if pattern || path.is_absolute() || is_abs(p) {
        path
    } else {
        dir.join(path)
    }
}

/// `user.Name` → `user.name`; `credential.https://GitHub.com.username` keeps its subsection.
fn normalize_key(k: &str) -> String {
    let k = k.trim();
    let Some((section, rest)) = k.split_once('.') else {
        return k.to_ascii_lowercase();
    };
    match rest.rsplit_once('.') {
        Some((sub, name)) => format!(
            "{}.{sub}.{}",
            section.to_ascii_lowercase(),
            name.to_ascii_lowercase()
        ),
        None => format!(
            "{}.{}",
            section.to_ascii_lowercase(),
            rest.to_ascii_lowercase()
        ),
    }
}

/// Wildmatch with WM_PATHNAME: `*` and `?` stop at `/`, `**/` matches any number of
/// folders, a trailing `**` matches the rest.
pub(crate) fn glob(pat: &str, text: &str) -> bool {
    fn go(p: &[u8], t: &[u8]) -> bool {
        if p.is_empty() {
            return t.is_empty();
        }
        if p.starts_with(b"**") {
            let rest = &p[2..];
            if rest.is_empty() {
                return true;
            }
            if rest[0] == b'/' {
                // Zero folders, or skip one folder at a time.
                if go(&rest[1..], t) {
                    return true;
                }
                let mut i = 0;
                while i < t.len() {
                    if t[i] == b'/' && go(&rest[1..], &t[i + 1..]) {
                        return true;
                    }
                    i += 1;
                }
                return false;
            }
            // `**x` outside a folder boundary acts like `*`.
            return go(&p[1..], t);
        }
        match p[0] {
            b'*' => {
                let mut i = 0;
                loop {
                    if go(&p[1..], &t[i..]) {
                        return true;
                    }
                    if i >= t.len() || t[i] == b'/' {
                        return false;
                    }
                    i += 1;
                }
            }
            b'?' => !t.is_empty() && t[0] != b'/' && go(&p[1..], &t[1..]),
            c => !t.is_empty() && t[0] == c && go(&p[1..], &t[1..]),
        }
    }
    go(pat.as_bytes(), text.as_bytes())
}

/// Parses one config file into `(key, value)` pairs, in order.
pub(crate) fn parse(text: &str) -> Vec<(String, Option<String>)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = Vec::new();
    let mut section = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let n = chars.len();
    while i < n {
        // Skip blank space at the start of a line.
        while i < n && (chars[i] == ' ' || chars[i] == '\t' || chars[i] == '\r') {
            i += 1;
        }
        if i >= n {
            break;
        }
        let c = chars[i];
        if c == '\n' {
            i += 1;
            continue;
        }
        if c == '#' || c == ';' {
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '[' {
            i += 1;
            let mut name = String::new();
            let mut sub: Option<String> = None;
            while i < n && chars[i] != ']' && chars[i] != '\n' {
                if chars[i] == '"' {
                    i += 1;
                    let mut s = String::new();
                    while i < n && chars[i] != '"' && chars[i] != '\n' {
                        if chars[i] == '\\' && i + 1 < n {
                            i += 1;
                        }
                        s.push(chars[i]);
                        i += 1;
                    }
                    sub = Some(s);
                    i += 1;
                } else {
                    if !chars[i].is_whitespace() {
                        name.push(chars[i]);
                    }
                    i += 1;
                }
            }
            if i < n && chars[i] == ']' {
                i += 1;
            }
            let name = name.to_ascii_lowercase();
            section = match sub {
                Some(s) => format!("{name}.{s}"),
                // The old `[section.sub]` form: the subsection is lowercased too.
                None => name,
            };
            continue;
        }
        // A key: letters, digits and `-`.
        let mut key = String::new();
        while i < n && (chars[i].is_ascii_alphanumeric() || chars[i] == '-') {
            key.push(chars[i].to_ascii_lowercase());
            i += 1;
        }
        if key.is_empty() {
            // Not something git would accept; skip the line.
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        while i < n && (chars[i] == ' ' || chars[i] == '\t') {
            i += 1;
        }
        let full = if section.is_empty() {
            key
        } else {
            format!("{section}.{key}")
        };
        if i >= n || chars[i] != '=' {
            // A bare key means true. Drop the rest of the line (a comment).
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            out.push((full, None));
            continue;
        }
        i += 1;
        // The value, as git's parse_value reads it: unquoted runs of white space
        // become one space each, except at the start and end; quotes toggle;
        // `#` and `;` outside quotes start a comment; `\` escapes and continues lines.
        let mut value = String::new();
        let mut quoted = false;
        let mut spaces = 0;
        let mut comment = false;
        while i < n {
            let mut c = chars[i];
            i += 1;
            if c == '\r' && i < n && chars[i] == '\n' {
                c = '\n';
                i += 1;
            }
            if c == '\n' {
                break;
            }
            if comment {
                continue;
            }
            if c.is_whitespace() && !quoted {
                if !value.is_empty() {
                    spaces += 1;
                }
                continue;
            }
            if !quoted && (c == '#' || c == ';') {
                comment = true;
                continue;
            }
            for _ in 0..spaces {
                value.push(' ');
            }
            spaces = 0;
            if c == '\\' && i < n {
                let mut next = chars[i];
                i += 1;
                if next == '\r' && i < n && chars[i] == '\n' {
                    next = '\n';
                    i += 1;
                }
                match next {
                    '\n' => continue,
                    'n' => value.push('\n'),
                    't' => value.push('\t'),
                    'b' => value.push('\u{8}'),
                    other => value.push(other),
                }
                continue;
            }
            if c == '"' {
                quoted = !quoted;
                continue;
            }
            value.push(c);
        }
        out.push((full, Some(value)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_what_git_writes() {
        let text = "[user]\n\tname = Ada Lovelace  # a comment\n\temail = \"ada@example.com\"\n[remote \"origin\"]\n\turl = https://github.com/Ada/engine.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n[core]\n\tbare\n; another comment\n[credential \"https://github.com\"]\n\thelper =\n\thelper = !gh auth git-credential\n[alias]\n\tlg = log --oneline \\\n  --graph\n\tq = \"say \\\"hi\\\" \"\n";
        let p = parse(text);
        let get = |k: &str| {
            p.iter()
                .rev()
                .find(|(key, _)| key == k)
                .and_then(|(_, v)| v.clone())
        };
        assert_eq!(get("user.name").as_deref(), Some("Ada Lovelace"));
        assert_eq!(get("user.email").as_deref(), Some("ada@example.com"));
        assert_eq!(
            get("remote.origin.url").as_deref(),
            Some("https://github.com/Ada/engine.git")
        );
        assert!(p.iter().any(|(k, v)| k == "core.bare" && v.is_none()));
        assert_eq!(
            get("credential.https://github.com.helper").as_deref(),
            Some("!gh auth git-credential")
        );
        // White space after a continuation folds to spaces, as in git.
        assert_eq!(get("alias.lg").as_deref(), Some("log --oneline   --graph"));
        assert_eq!(get("alias.q").as_deref(), Some("say \"hi\" "));
    }

    #[test]
    fn keys_and_old_subsections() {
        let p = parse("[Section.Sub]\nKey=v\n[a \"MiXed\"] k = 1\n");
        assert_eq!(p[0].0, "section.sub.key");
        assert_eq!(p[1], ("a.MiXed.k".to_string(), Some("1".to_string())));
        assert_eq!(normalize_key("User.Email"), "user.email");
        assert_eq!(
            normalize_key("credential.https://GitHub.com.UserName"),
            "credential.https://GitHub.com.username"
        );
    }

    #[test]
    fn globs_like_wildmatch() {
        assert!(glob("**/work/**", "C:/x/work/repo/.git"));
        assert!(glob("C:/forge/**", "C:/forge/current/.git"));
        assert!(!glob("C:/forge/**", "C:/forgeX/current/.git"));
        assert!(glob("**/.git", "C:/a/.git"));
        assert!(glob("feature/*", "feature/x"));
        assert!(!glob("feature/*", "feature/x/y"));
        assert!(glob("C:/a/*/.git", "C:/a/b/.git"));
    }

    #[test]
    fn multi_values_reset_on_empty() {
        let mut c = Config::default();
        for (k, v) in parse("[credential]\nhelper = manager\nhelper =\nhelper = store\n") {
            c.entries.push(Entry {
                key: k,
                value: v,
                origin: "t".into(),
            });
        }
        assert_eq!(c.get_all("credential.helper"), ["store"]);
    }
}
