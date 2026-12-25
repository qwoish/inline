//! Projects and the account check, on repos built by hand in temp folders.
//! Nothing here reads this machine's git or gh settings: every test passes its
//! own GitEnv.

use std::fs;
use std::path::{Path, PathBuf};

use inline_core::{CheckState, GitEnv, Vault};

fn write(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

/// A home folder, a gh config folder and a repo, all under one temp folder.
struct World {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    vault: PathBuf,
    home: PathBuf,
    gh: PathBuf,
    repo: PathBuf,
}

const TOKEN: &str = "gho_notARealTokenJustForTheTest0000000";

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let w = World {
            vault: root.join("vault"),
            home: root.join("home"),
            gh: root.join("gh"),
            repo: root.join("forge").join("current"),
            root,
            _tmp: tmp,
        };
        fs::create_dir_all(w.repo.join("src")).unwrap();
        write(&w.repo.join(".git").join("HEAD"), "ref: refs/heads/main\n");
        w
    }

    fn env(&self) -> GitEnv {
        GitEnv {
            home: Some(self.home.clone()),
            git_config_nosystem: true,
            gh_config_dir: Some(self.gh.clone()),
            ..GitEnv::default()
        }
    }

    fn vault(&self) -> Vault {
        Vault::open(&self.vault).unwrap().with_git_env(self.env())
    }

    fn repo_config(&self, text: &str) {
        write(&self.repo.join(".git").join("config"), text);
    }

    fn global(&self, text: &str) {
        write(&self.home.join(".gitconfig"), text);
    }

    /// hosts.yml in gh's current shape, with a token line that must never surface.
    fn gh_user(&self, user: &str) {
        write(
            &self.gh.join("hosts.yml"),
            &format!(
                "github.com:\n    users:\n        octo-dev:\n            oauth_token: {TOKEN}\n        work-lab:\n    git_protocol: https\n    oauth_token: {TOKEN}\n    user: {user}\n"
            ),
        );
    }

    fn project(&self, extra: &str) {
        write(
            &self.vault.join("projects").join("current.md"),
            &format!(
                "---\ntitle: Current\npurpose: The editor app, built on the Forge engine.\nfolders:\n  - {}\nremotes:\n  - https://github.com/octo-dev/current.git\nprofiles: [ui, nothing-here]\naccount: octo-dev\ncommit_name: octo-dev\ncommit_email: octo-dev@users.noreply.github.com\ntests: not set\ndata: not set\n{extra}---\nAsk before changing anything under engine/.\n",
                self.repo.display()
            ),
        );
    }

    fn start_in(&self, folder: &Path) -> inline_core::StartResult {
        self.vault().with_cwd(folder).start().unwrap()
    }

    /// The text with temp paths replaced, for snapshots.
    fn clean(&self, text: &str) -> String {
        text.replace(&self.repo.display().to_string(), "<repo>")
            .replace(&self.root.display().to_string(), "<tmp>")
    }
}

const HELPER_GH: &str =
    "[credential \"https://github.com\"]\n\thelper =\n\thelper = !gh auth git-credential\n";

fn wrong_account(w: &World) {
    w.repo_config("[core]\n\tbare = false\n[remote \"origin\"]\n\turl = https://github.com/octo-dev/current.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n[user]\n\tname = work-lab\n\temail = work-lab@users.noreply.github.com\n");
    w.global(HELPER_GH);
    w.gh_user("work-lab");
    w.project("");
}

#[test]
fn a_wrong_account_warns_with_the_fix() {
    let w = World::new();
    wrong_account(&w);
    let outside = w.start_in(&w.root);
    let inside = w.start_in(&w.repo.join("src"));

    // Main first and byte-identical, then the project.
    assert_eq!(outside.project, None);
    assert!(inside.text.starts_with(&outside.text));
    assert!(inside.text[outside.text.len()..].starts_with("\n# Project: Current\n"));
    assert_eq!(inside.project.as_deref(), Some("current"));
    assert_eq!(inside.account, Some(CheckState::Mismatch));
    assert!(
        !inside.text.contains(TOKEN),
        "a token reached the agent text"
    );
    insta::assert_snapshot!(
        "start_wrong_account",
        w.clean(&inside.text[outside.text.len()..])
    );
}

#[test]
fn an_agreeing_repo_prints_no_check() {
    let w = World::new();
    w.repo_config("[remote \"origin\"]\n\turl = https://github.com/octo-dev/current.git\n[user]\n\tname = octo-dev\n\temail = octo-dev@users.noreply.github.com\n");
    w.global(HELPER_GH);
    w.gh_user("octo-dev");
    w.project("");
    let r = w.start_in(&w.repo);
    assert_eq!(r.account, Some(CheckState::Ok));
    assert!(!r.text.contains("Account check"));
    insta::assert_snapshot!(
        "start_agreeing",
        w.clean(&r.text[r.text.find("# Project").unwrap()..])
    );
}

#[test]
fn agents_in_a_project_learn_in_one_line_that_it_has_a_board() {
    let w = World::new();
    w.repo_config("[remote \"origin\"]\n\turl = https://github.com/octo-dev/current.git\n[user]\n\tname = octo-dev\n\temail = octo-dev@users.noreply.github.com\n");
    w.global(HELPER_GH);
    w.gh_user("octo-dev");
    w.project("");
    let user = w.vault().with_agent("app");
    // A private board about it says nothing; the shared one is named.
    user.new_board("Sketches", Some("project:current"), Some(false))
        .unwrap();
    let before = w.start_in(&w.repo);
    assert!(!before.text.contains("board"), "{}", before.text);
    user.new_board("Current pictures", Some("project:current"), None)
        .unwrap();
    let r = w.start_in(&w.repo);
    insta::assert_snapshot!(
        "start_with_board",
        w.clean(&r.text[r.text.find("# Project").unwrap()..])
    );
}

#[test]
fn a_worktree_elsewhere_matches_by_remote() {
    let w = World::new();
    wrong_account(&w);
    // `git worktree add C:\worktrees\wt` leaves a .git file pointing into the main repo.
    let wt = w.root.join("worktrees").join("wt");
    let wt_git = w.repo.join(".git").join("worktrees").join("wt");
    write(&wt_git.join("commondir"), "../..\n");
    write(&wt_git.join("HEAD"), "ref: refs/heads/feature\n");
    write(&wt.join(".git"), &format!("gitdir: {}\n", wt_git.display()));
    fs::create_dir_all(wt.join("src")).unwrap();

    let m = w.vault().match_project(&wt.join("src")).unwrap();
    assert_eq!(m.project.name, "current");
    assert_eq!(
        m.by,
        inline_core::MatchedBy::Remote("https://github.com/octo-dev/current.git".into())
    );
    let c = m.check.unwrap();
    assert_eq!(c.state, CheckState::Mismatch);
    assert_eq!(c.facts.repo, wt.display().to_string());
    // An SSH remote of the same repo matches too.
    w.repo_config("[remote \"origin\"]\n\turl = git@github.com:OCTO-DEV/current.git\n");
    assert!(w.vault().match_project(&wt).is_some());
    // With another remote it's still a worktree of the repo in the project's folder.
    w.repo_config("[remote \"origin\"]\n\turl = https://github.com/octo-dev/other.git\n");
    let m = w.vault().match_project(&wt).unwrap();
    assert!(matches!(m.by, inline_core::MatchedBy::Folder(_)));
}

#[test]
fn include_if_gitdir_and_xdg_and_env() {
    let w = World::new();
    w.repo_config("[remote \"origin\"]\n\turl = https://github.com/octo-dev/current.git\n");
    // XDG first, then ~/.gitconfig wins; includeIf gitdir pulls in the work identity.
    write(
        &w.home.join(".config").join("git").join("config"),
        "[user]\n\tname = from-xdg\n\temail = xdg@example.com\n",
    );
    let forge = format!("{}/", w.root.join("forge").display()).replace('\\', "/");
    w.global(&format!(
        "[user]\n\temail = global@example.com\n[includeIf \"gitdir:{forge}\"]\n\tpath = forge.gitconfig\n[includeIf \"onbranch:release/**\"]\n\tpath = release.gitconfig\n[includeIf \"hasconfig:remote.*.url:https://github.com/**\"]\n\tpath = never.gitconfig\n{HELPER_GH}"
    ));
    write(
        &w.home.join("forge.gitconfig"),
        "[user]\n\tname = octo-dev\n\temail = octo-dev@users.noreply.github.com\n",
    );
    write(
        &w.home.join("release.gitconfig"),
        "[user]\n\tname = release\n",
    );
    w.gh_user("octo-dev");
    w.project("");
    let facts = w.vault().account_facts(&w.repo).unwrap();
    assert_eq!(facts.commit_name.as_deref(), Some("octo-dev"));
    assert_eq!(
        facts.commit_email.as_deref(),
        Some("octo-dev@users.noreply.github.com")
    );
    assert!(
        facts.notes.iter().any(|n| n.contains("hasconfig")),
        "an include Inline can't evaluate is said plainly"
    );
    assert_eq!(w.start_in(&w.repo).account, Some(CheckState::Ok));

    // GIT_AUTHOR_EMAIL beats every file, and the fix says so.
    let env = GitEnv {
        author_email: Some("someone@else.com".into()),
        ..w.env()
    };
    let c = w
        .vault()
        .with_git_env(env)
        .with_cwd(&w.repo)
        .match_project(&w.repo)
        .unwrap()
        .check
        .unwrap();
    assert_eq!(c.state, CheckState::Mismatch);
    assert!(c.notes.iter().any(|n| n.contains("GIT_AUTHOR_EMAIL")));
}

#[test]
fn when_it_cant_tell_it_says_so() {
    let w = World::new();
    w.project("");
    w.gh_user("octo-dev");
    let ok_identity = "[user]\n\tname = octo-dev\n\temail = octo-dev@users.noreply.github.com\n";

    // SSH: the key's account isn't in any file.
    w.repo_config(&format!(
        "[remote \"origin\"]\n\turl = git@github.com:octo-dev/current.git\n{ok_identity}"
    ));
    w.global("");
    let r = w.start_in(&w.repo);
    assert_eq!(r.account, Some(CheckState::Unknown));
    assert!(r.text.contains("SSH key"));
    assert!(r.text.contains("Ask the user before pushing."));

    // Git Credential Manager without a username, then with the right one.
    w.repo_config(&format!(
        "[remote \"origin\"]\n\turl = https://github.com/octo-dev/current.git\n{ok_identity}"
    ));
    w.global("[credential]\n\thelper = manager\n");
    let r = w.start_in(&w.repo);
    assert_eq!(r.account, Some(CheckState::Unknown));
    assert!(
        r.text
            .contains("credential.https://github.com.username octo-dev")
    );
    w.global("[credential]\n\thelper = manager\n[credential \"https://github.com\"]\n\tusername = octo-dev\n");
    assert_eq!(w.start_in(&w.repo).account, Some(CheckState::Ok));
    w.global("[credential]\n\thelper = manager\n\tusername = work-lab\n");
    let r = w.start_in(&w.repo);
    assert_eq!(r.account, Some(CheckState::Mismatch));
    assert!(r.text.contains("would push as work-lab"));

    // gh's helper with GH_TOKEN set: the token's account is unknown, and its value never read.
    w.global(HELPER_GH);
    let env = GitEnv {
        gh_token_var: Some("GH_TOKEN"),
        ..w.env()
    };
    let r = w
        .vault()
        .with_git_env(env)
        .with_cwd(&w.repo)
        .start()
        .unwrap();
    assert_eq!(r.account, Some(CheckState::Unknown));
    assert!(r.text.contains("GH_TOKEN is set"));

    // No hosts.yml at all.
    fs::remove_file(w.gh.join("hosts.yml")).unwrap();
    let r = w.start_in(&w.repo);
    assert_eq!(r.account, Some(CheckState::Unknown));
    assert!(r.text.contains("hosts.yml wasn't found"));
}

#[test]
fn outside_a_project_start_is_unchanged() {
    let w = World::new();
    wrong_account(&w);
    let plain = Vault::open(&w.vault)
        .unwrap()
        .with_cwd(&w.root)
        .start()
        .unwrap();
    let r = w.start_in(&w.root);
    assert_eq!(plain.text, r.text);
    assert_eq!(r.project, None);
}

#[test]
fn draft_reads_the_repo() {
    let w = World::new();
    wrong_account(&w);
    fs::remove_file(w.vault.join("projects").join("current.md")).unwrap();
    // A folder link carries over into the draft.
    write(
        &w.vault.join("inline.toml"),
        &format!(
            "[[link]]\nfolder = '{}'\nprofiles = [\"ui\"]\n",
            w.repo.display()
        ),
    );
    let saved = w.vault().draft_project(&w.repo.join("src")).unwrap();
    assert_eq!(saved.id, "current");
    let p = w.vault().project("current").unwrap();
    assert_eq!(p.folders(), [w.repo.display().to_string()]);
    assert_eq!(p.remotes(), ["https://github.com/octo-dev/current.git"]);
    assert_eq!(p.profiles(), ["ui"]);
    assert_eq!(p.account().as_deref(), Some("work-lab"));
    assert_eq!(p.commit_name().as_deref(), Some("work-lab"));
    assert_eq!(p.tests(), None);
    // A second draft for the same folder is refused, and so is a missing folder.
    assert!(w.vault().draft_project(&w.repo).is_err());
    assert!(w.vault().draft_project(&w.root.join("nope")).is_err());
    // The write went through the log.
    let log = w.vault().log_entries().unwrap();
    assert!(log.iter().any(|e| e.action == "draft_project"));
}

#[test]
fn a_worktree_of_a_repo_without_a_remote_is_still_its_project() {
    let w = World::new();
    let v = w.vault();
    v.draft_project(&w.repo).unwrap();
    let tree = w.root.join("trees").join("fix");
    let its_git = w.repo.join(".git").join("worktrees").join("fix");
    write(&its_git.join("HEAD"), "ref: refs/heads/fix\n");
    write(&its_git.join("commondir"), "../..\n");
    write(
        &tree.join(".git"),
        &format!("gitdir: {}\n", its_git.display()),
    );
    let m = v.match_project(&tree).expect("matched");
    assert_eq!(m.project.name, "current");
    assert_eq!(m.repo.unwrap().branch.as_deref(), Some("fix"));
}

/// Not under the temporary folder, where nothing is offered.
fn somewhere_to_work(name: &str) -> PathBuf {
    let at = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&at);
    write(&at.join(".git").join("HEAD"), "ref: refs/heads/main\n");
    fs::create_dir_all(at.join("src")).unwrap();
    at
}

#[test]
fn a_new_folder_is_offered_as_a_project_until_the_user_answers() {
    let w = World::new();
    let shop = somewhere_to_work("offered-shop");
    let v = w.vault().with_cwd(shop.join("src"));
    let said = v.start().unwrap().text;
    assert!(said.contains("# offered-shop isn't an Inline project"));
    assert!(said.contains("Should I make this an Inline project?"));

    // No: it isn't asked again, in there or further in.
    v.skip_project(&shop.join("src")).unwrap();
    assert!(!v.start().unwrap().text.contains("isn't an Inline project"));

    // Yes, after all: with its purpose and profiles in one go.
    let ui = ["ui".to_string()];
    v.draft_project_with(&shop, Some("A shop for\nlamps."), &ui)
        .unwrap();
    let text = v.start().unwrap().text;
    assert!(text.contains("# Project: ") && text.contains("A shop for lamps."));
    assert!(text.contains("Load these profiles before work in their areas: ui."));
    assert!(v.skip_project(&shop).is_err());
    let odd = ["nothing-like-it".to_string()];
    let other = somewhere_to_work("offered-other");
    assert!(v.draft_project_with(&other, None, &odd).is_err());

    // Nothing is asked in the vault or a temporary folder.
    for folder in [w.vault.clone(), w.repo.clone()] {
        let text = w.vault().with_cwd(folder).start().unwrap().text;
        assert!(!text.contains("isn't an Inline project"));
    }
    let _ = fs::remove_dir_all(shop);
    let _ = fs::remove_dir_all(other);
}

#[test]
fn start_names_the_projects_knowledge_and_says_what_to_tidy() {
    let w = World::new();
    let game = somewhere_to_work("knowing-game");
    let v = w.vault().with_cwd(game.join("src"));
    assert!(v.start().unwrap().knowledge.is_none());
    let bare = inline_core::hook_text_compacted(&v.start().unwrap());
    assert!(bare.starts_with("This chat was just compacted"));

    // Only an older handover file: that one is read.
    write(&game.join("HANDOFF.md"), "Next: jumping.");
    let text = v.start().unwrap().text;
    assert!(text.contains("HANDOFF.md` before you start"), "{text}");

    // A knowledge folder comes before it, and only the first two are read each time.
    let kept = game.join("knowledge");
    write(&kept.join("PURPOSE.md"), "A game about a lamp.");
    write(&kept.join("STATUS.md"), "The lamp jumps.");
    write(&kept.join("LOOK.md"), "Warm.");
    let start = v.start().unwrap();
    assert!(!start.text.contains("HANDOFF.md`"));
    assert!(start.text.contains("PURPOSE.md` and `"));
    assert!(start.text.contains("LOOK beside them only when"));
    assert!(!start.text.contains("Tidy at your next"));
    assert!(!start.text.contains("The lamp jumps."));
    let again = inline_core::hook_text_compacted(&start);
    assert!(again.contains("PURPOSE.md` and `") && again.contains("knowledge\\STATUS.md` again"));

    // Too long, and left behind by the work.
    write(&kept.join("STATUS.md"), &"Did a thing.\n".repeat(600));
    let line = |at: &str, what: &str| format!("0 1 A B <a@b> {at} +0100\t{what}\n");
    let mut log = line("1000", "commit: long ago");
    for _ in 0..7 {
        log.push_str(&line("99999999999", "commit: more"));
    }
    log.push_str(&line("99999999999", "checkout: moving from a to b"));
    write(&game.join(".git").join("logs").join("HEAD"), &log);
    let text = v.start().unwrap().text;
    assert!(
        text.contains("- STATUS.md is about 7800 characters")
            && text.contains("Bring it down to about 5000 in one go"),
        "{text}"
    );
    // A little over isn't worth a word.
    write(&kept.join("STATUS.md"), &"Did a thing.\n".repeat(520));
    assert!(!v.start().unwrap().text.contains("STATUS.md is about"));
    assert!(text.contains("- STATUS.md hasn't changed in the last 7 commits"));
    let _ = fs::remove_dir_all(game);
}

#[test]
fn a_profile_is_tied_to_a_project_and_let_go() {
    let w = World::new();
    w.project("");
    let v = w.vault();
    v.new_profile("glass", "Glass things.", None, &[]).unwrap();
    let before = v.project("current").unwrap();
    let saved = v.link_profile("current", "glass", true).unwrap();
    let after = v.project("current").unwrap();
    assert_eq!(after.profiles(), ["ui", "nothing-here", "glass"]);
    // Nothing else in the file changed.
    assert_eq!(after.notes(), before.notes());
    assert_eq!(after.facts(), before.facts());
    assert!(w.start_in(&w.repo).text.contains("glass"));
    // Again changes nothing, so there's nothing to undo.
    assert!(
        v.link_profile("current", "glass", true)
            .unwrap()
            .op
            .is_none()
    );
    // One that's gone can be taken off, not put on.
    v.link_profile("current", "nothing-here", false).unwrap();
    assert!(v.link_profile("current", "nothing-here", true).is_err());
    v.link_profile("current", "glass", false).unwrap();
    assert_eq!(v.project("current").unwrap().profiles(), ["ui"]);
    assert!(saved.op.is_some());
}

#[test]
fn a_projects_references_are_named_to_agents() {
    let w = World::new();
    w.project("");
    let v = w.vault();
    // The smallest picture there is.
    let png = [
        &b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89"[..],
        b"\0\0\0\rIDATx\x9cc\xf8\xcf\xc0\xf0\x1f\0\x05\0\x01\xff\x89\x99=\x1d",
        b"\0\0\0\0IEND\xaeB`\x82",
    ]
    .concat();
    let keep = |title: &str, share: bool| {
        v.save_item(inline_core::NewSaved {
            title: Some(title.into()),
            about: Some("project:current".into()),
            share: Some(share),
            image: Some(inline_core::ImageInput::Bytes(png.clone())),
            ..Default::default()
        })
        .unwrap()
        .id
    };
    assert!(!w.start_in(&w.repo).text.contains("References the user"));
    let id = keep("Harbour at dusk", true);
    keep("Mine alone", false);
    let text = w.start_in(&w.repo).text;
    let code = |id: &str| id[id.len() - 4..].to_lowercase();
    assert!(text.contains(&format!("Harbour at dusk ({}).", code(&id))));
    assert!(!text.contains("Mine alone"));

    // More of them: the newest four, how many there are, and one place with all.
    let more: Vec<String> = (1..=5).map(|i| keep(&format!("Pier {i}"), true)).collect();
    let text = w.start_in(&w.repo).text;
    let line = text
        .lines()
        .find(|l| l.starts_with("References the user"))
        .unwrap();
    assert!(
        line.contains(&format!("Pier 5 ({})", code(&more[4]))),
        "{line}"
    );
    assert!(line.contains("newest of 6; get references:current lists them all"));
    assert!(!line.contains("Pier 1") && !line.contains("Harbour") && line.len() < 260);
    let all = v.get("references:current").unwrap().text;
    assert_eq!(all.lines().filter(|l| l.starts_with("- ")).count(), 6);
    assert!(all.contains("Harbour at dusk") && !all.contains("Mine alone"));
    let one = v.get(&code(&more[0])).unwrap();
    assert!(one.text.contains("Pier 1") && one.image.is_some());
    assert!(v.get("references:nothing").is_err());
}

#[test]
fn a_reference_added_by_hand_is_laid_in_its_frame() {
    let w = World::new();
    w.project("");
    let v = w.vault();
    v.give_project_board("current").unwrap();
    let png = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/inline-128.png"
    ));
    let image = inline_core::ImageInput::Bytes(png.unwrap());
    let saved = v.add_project_reference("current", "Dusk", image).unwrap();
    let target = inline_core::Target::Project("current".into());
    let board = v.place_board(&target).unwrap();
    let node = board
        .nodes
        .iter()
        .find(|n| n.item.as_deref() == Some(&*saved.id));
    let frame = board.nodes.iter().find(|n| n.text == "References").unwrap();
    let node = node.expect("on the board");
    assert!(node.x >= frame.x && node.x + node.w <= frame.x + frame.w);
    assert!(board.tray.is_empty());
    assert_eq!(v.place_pictures(&target).unwrap().len(), 1);
}

#[test]
fn a_picture_can_be_kept_for_a_project_from_anywhere() {
    use inline_core::{ImageInput, NewSaved, Target};
    let w = World::new();
    w.project("");
    let v = w.vault();
    v.give_project_board("current").unwrap();
    let png = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/inline-128.png"
    ))
    .unwrap();
    let project = Target::Project("current".into());
    let places = v.reference_places();
    assert_eq!(places[0].0, project, "projects come first");
    assert!(places.iter().any(|(t, _)| matches!(t, Target::Profile(_))));

    // A copied picture, with a line about it.
    let image = || Some(ImageInput::Bytes(png.clone()));
    let kept = v
        .keep_reference(&project, "Copied", Some("The low sun"), image())
        .unwrap();
    assert!(kept.message.contains("as a reference"));
    assert!(v.keep_reference(&project, "Words", None, None).is_err());

    // One in Saved becomes the project's as it is; one that belongs elsewhere stays there.
    let save = |title: &str, about: Option<&str>| {
        v.save_item(NewSaved {
            title: Some(title.into()),
            about: about.map(Into::into),
            share: Some(false),
            image: image(),
            ..Default::default()
        })
        .unwrap()
        .id
    };
    let loose = save("Loose", None);
    let other = save("Of main", Some("profile:main"));
    assert_eq!(v.saved_to_project(&loose, "current").unwrap().id, loose);
    assert_eq!(v.saved_to_project(&loose, "current").unwrap().op, None);
    let copy = v.saved_to_project(&other, "current").unwrap().id;
    assert_ne!(copy, other);
    let still = v.find_note(&format!("id:{other}")).unwrap();
    assert_eq!(still.about(), Some(Target::Profile("main".into())));

    let on = v.place_board(&project).unwrap();
    for id in [&kept.id, &loose, &copy] {
        let nodes = on.nodes.iter().filter(|n| n.item.as_ref() == Some(id));
        assert_eq!(nodes.count(), 1, "once on the board");
    }
    let text = w.start_in(&w.repo).text;
    for title in ["Copied", "Loose", "Of main"] {
        assert!(text.contains(title), "agents are told of {title}");
    }
}

#[test]
fn what_a_start_hook_prints_always_fits() {
    let w = World::new();
    let game = somewhere_to_work("full-start");
    write(&game.join("knowledge").join("STATUS.md"), "The lamp jumps.");
    write(&game.join("knowledge").join("PURPOSE.md"), "A lamp.");
    let v = w.vault().with_cwd(&game).with_agent("claude-code");
    let short = v.start().unwrap();
    assert!(inline_core::hook_text(&short).ends_with(&short.text));

    // Main grows past what a hook may print.
    for i in 0..60 {
        for level in ["always", "never"] {
            write(
                &w.vault.join(format!("profiles/main/rules/{level}-{i}.md")),
                &format!(
                    "---\nid: 01JF3C000000000000000{}{i:04}\nlevel: {level}\nstatus: kept\n---\n{level} {i}: {}\n",
                    if level == "never" { 0 } else { 1 },
                    "a rule that takes its room ".repeat(4)
                ),
            );
        }
    }
    w.vault()
        .send_message("claude-code", None, "Look at the lamp.")
        .unwrap();
    let start = v.start().unwrap();
    assert!(start.text.chars().count() > inline_core::HOOK_CHARS);
    for text in [
        inline_core::hook_text(&start),
        inline_core::hook_text_compacted(&start),
    ] {
        let units = text.encode_utf16().count();
        assert!(units <= inline_core::HOOK_CHARS, "{units}");
        // The name, what the project keeps and the messages are in the first bit.
        let main = text.find("# Main\n").expect("Main's first lines");
        for early in ["Take a name", "STATUS.md`", "> Look at the lamp."] {
            assert!(text.find(early).is_some_and(|at| at < main), "{early}");
        }
        assert!(text.contains("## Profiles (load with load_profile)"));
        // The last line names what isn't there, and that command gives it.
        let last = text.trim_end().lines().last().unwrap();
        assert!(
            last.contains("`inl load --agent claude-code main --section \"Never\""),
            "{last}"
        );
        let missing: Vec<String> = last
            .split("--section \"")
            .skip(1)
            .map(|s| s.split('"').next().unwrap().to_string())
            .collect();
        for m in &missing {
            assert!(!text.contains(&format!("## {m}\n")), "{m}");
        }
        let rest = v.load_sections("main", &missing).unwrap();
        assert!(rest.contains("never 59: "), "{rest}");
    }
    let odd = v.load_sections("main", &["Nothing".into()]).unwrap_err();
    assert!(odd.to_string().contains("It has: "), "{odd}");
    let _ = fs::remove_dir_all(game);
}

#[test]
fn two_start_hooks_give_a_long_main_whole() {
    use inline_core::StartPart::{Main, Rest};
    let w = World::new();
    write(
        &w.vault.join("profiles/main/profile.md"),
        "---\ntitle: \"Main\"\n---\n## How to work\n- Look first.\n",
    );
    for i in 0..40 {
        for level in ["always", "never"] {
            write(
                &w.vault.join(format!("profiles/main/rules/{level}-{i}.md")),
                &format!(
                    "---\nid: 01JF3C000000000000000{}{i:04}\nlevel: {level}\n---\n{level} {i}: {}\n",
                    if level == "never" { 0 } else { 1 },
                    "a rule that takes its room ".repeat(4)
                ),
            );
        }
    }
    let me = std::process::id();
    let v = w
        .vault()
        .with_agent("claude-code")
        .with_caller(inline_core::Caller::of_process(Some("chat-long"), me));
    v.check_in(None, true).unwrap();
    w.vault()
        .send_message("claude-code", None, "Look at the lamp.")
        .unwrap();
    let whole = v.load_profile("main").unwrap();
    assert!(whole.chars().count() > inline_core::HOOK_CHARS);
    for source in ["startup", "compact"] {
        let [main, rest] = [Main, Rest].map(|p| v.hook_start(p, Some(source)).unwrap().0);
        for text in [&main, &rest] {
            assert!(text.encode_utf16().count() <= inline_core::HOOK_CHARS);
            assert!(!text.contains("Not shown here"), "{text}");
        }
        assert!(main.contains("# Main\n") && rest.contains("> Look at the lamp."));
        // Every line once, in one of them.
        for line in whole.lines().filter(|l| l.starts_with("- ")) {
            assert_ne!(main.contains(line), rest.contains(line), "{line}");
        }
    }
    for p in [Main, Rest] {
        assert_eq!(v.hook_start(p, Some("resume")).unwrap().0, "");
    }
    assert!(
        v.load_for_chat("main", &[], false)
            .unwrap()
            .contains("earlier in this chat")
    );
}
