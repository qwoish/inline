//! `inl rule keep` and `inl rule discard` as a person runs them.

use std::path::Path;
use std::process::{Command, Output};

fn inl(vault: &std::path::Path, args: &[&str]) -> Output {
    user_inl()
        .arg("--vault")
        .arg(vault)
        .args(args)
        .output()
        .expect("run inl")
}

fn propose(vault: &std::path::Path, text: &str) -> String {
    let out = inl(
        vault,
        &[
            "--json",
            "--agent",
            "codex",
            "rule",
            "add",
            text,
            "--profile",
            "ui",
            "--level",
            "prefer",
            "--every-project",
        ],
    );
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["status"], "proposed");
    v["id"].as_str().unwrap().to_string()
}

fn ui(vault: &std::path::Path) -> String {
    String::from_utf8(inl(vault, &["load", "ui"]).stdout).unwrap()
}

#[test]
fn keep_and_discard_proposed_rules() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path();

    let a = propose(vault, "Prefer 8 px spacing steps.");
    let b = propose(vault, "Prefer rounded corners everywhere.");
    assert!(!ui(vault).contains("8 px spacing"));

    let out = inl(vault, &["rule", "keep", &a]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("Kept."));
    assert!(ui(vault).contains("- Prefer 8 px spacing steps."));

    let out = inl(vault, &["rule", "discard", &b]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("Discarded."));
    assert!(!ui(vault).contains("rounded corners"));

    // Keeping again, or an unknown id, fails with the documented exit codes.
    assert_eq!(inl(vault, &["rule", "keep", &a]).status.code(), Some(1));
    // Kept, it can still be taken out, and brought back.
    assert!(inl(vault, &["rule", "remove", &a]).status.success());
    assert!(!ui(vault).contains("8 px spacing"));
    assert!(inl(vault, &["undo", &a]).status.success());
    assert!(ui(vault).contains("8 px spacing"));
    assert_eq!(
        inl(vault, &["rule", "discard", "01ZZZZZZZZZZZZZZZZZZZZZZZZ"])
            .status
            .code(),
        Some(2)
    );

    // The discarded rule comes back as proposed with undo.
    assert!(inl(vault, &["undo", &b]).status.success());
    let out = inl(vault, &["get", &b]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("Status: proposed"));
}

/// `inl` with git and gh settings taken only from a scratch home and gh folder.
fn inl_isolated(vault: &Path, home: &Path, cwd: &Path, args: &[&str]) -> Output {
    let mut cmd = user_inl();
    cmd.arg("--vault").arg(vault).args(args).current_dir(cwd);
    for v in [
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_SYSTEM",
        "GIT_CONFIG_COUNT",
        "XDG_CONFIG_HOME",
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GIT_AUTHOR_NAME",
        "GIT_AUTHOR_EMAIL",
        "GIT_COMMITTER_NAME",
        "GIT_COMMITTER_EMAIL",
    ] {
        cmd.env_remove(v);
    }
    cmd.env("HOME", home)
        .env("USERPROFILE", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GH_CONFIG_DIR", home.join("gh"));
    cmd.output().expect("run inl")
}

fn put(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

#[test]
fn start_in_a_project_and_draft() {
    let tmp = tempfile::tempdir().unwrap();
    let (vault, home, repo) = (
        tmp.path().join("vault"),
        tmp.path().join("home"),
        tmp.path().join("work").join("knock"),
    );
    put(&repo.join(".git").join("HEAD"), "ref: refs/heads/main\n");
    put(
        &repo.join(".git").join("config"),
        "[remote \"origin\"]\n\turl = https://github.com/octo-dev/knock.git\n[user]\n\tname = octo-dev\n\temail = octo-dev@users.noreply.github.com\n",
    );
    put(
        &home.join(".gitconfig"),
        "[credential \"https://github.com\"]\n\thelper =\n\thelper = !gh auth git-credential\n",
    );
    put(
        &home.join("gh").join("hosts.yml"),
        "github.com:\n    user: work-lab\n",
    );

    let plain = inl_isolated(&vault, &home, tmp.path(), &["start"]);
    assert!(plain.status.success());

    let out = inl_isolated(
        &vault,
        &home,
        tmp.path(),
        &["project", "draft", repo.to_str().unwrap()],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("Drafted the Knock project"));

    // The draft took gh's account; the user corrects it to the one the repo should use.
    let file = vault.join("projects").join("knock.md");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("account: work-lab"));
    std::fs::write(
        &file,
        text.replace("account: work-lab", "account: octo-dev"),
    )
    .unwrap();

    let out = inl_isolated(&vault, &home, &repo, &["start"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.starts_with(String::from_utf8_lossy(&plain.stdout).as_ref()));
    assert!(stdout.contains("This repo would push as work-lab, but the project says octo-dev."));
    assert!(stdout.contains("  gh auth switch --hostname github.com --user octo-dev\n"));
    assert!(String::from_utf8_lossy(&out.stderr).contains("doesn't match its project"));

    let json = inl_isolated(&vault, &home, &repo, &["--json", "start"]);
    let v: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(v["project"], "knock");
    assert_eq!(v["account"], "mismatch");

    // Fixed: gh is on the right account, and nothing more is printed.
    put(
        &home.join("gh").join("hosts.yml"),
        "github.com:\n    user: octo-dev\n",
    );
    let out = inl_isolated(&vault, &home, &repo, &["start"]);
    assert!(!String::from_utf8_lossy(&out.stdout).contains("Account check"));

    let list = inl_isolated(&vault, &home, tmp.path(), &["project", "list"]);
    assert!(String::from_utf8_lossy(&list.stdout).starts_with("knock  Knock\n"));
    let show = inl_isolated(&vault, &home, tmp.path(), &["project", "show", "knock"]);
    assert!(
        String::from_utf8_lossy(&show.stdout)
            .contains("Account check: commits and pushes go out as the project says.")
    );

    // Old link commands point to projects now.
    let link = inl_isolated(
        &vault,
        &home,
        tmp.path(),
        &["link", ".", "--profiles", "ui"],
    );
    assert_eq!(link.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&link.stderr).contains("inl project draft"));
}

#[test]
fn review_submit_and_get() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let plan = tmp.path().join("plan.md");
    std::fs::write(
        &plan,
        "# Stage 3\n- Restyle the Home page.\n- This takes a week.\n",
    )
    .unwrap();
    let out = inl(
        &vault,
        &[
            "--agent",
            "claude-code",
            "--json",
            "review",
            "submit",
            "--kind",
            "plan",
            "--title",
            "Stage 3 plan",
            "--file",
            plan.to_str().unwrap(),
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let id = v["id"].as_str().unwrap().to_string();
    let checks: Vec<&str> = v["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["check"].as_str().unwrap())
        .collect();
    assert_eq!(checks, ["done_when", "mock", "estimate", "tests"]);

    let pending = inl(&vault, &["review", "get", &id, "--wait", "1"]);
    assert_eq!(pending.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&pending.stdout).starts_with("pending\n"));

    inline_core::Vault::open(&vault)
        .unwrap()
        .answer_review(
            &id,
            inline_core::ReviewStatus::SentBack,
            Some("No estimates."),
        )
        .unwrap();
    let back = inl(&vault, &["review", "get", &id[..12]]);
    assert_eq!(back.status.code(), Some(3));
    let out = String::from_utf8_lossy(&back.stdout);
    assert!(out.starts_with("sent back\n"));
    assert!(out.contains("Notes: No estimates."));
    assert_eq!(
        inl(&vault, &["review", "get", "01ZZZZZZZZ"]).status.code(),
        Some(2)
    );
}

#[test]
fn me_is_shown_before_it_is_added() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path();
    inl(vault, &["start"]);
    std::fs::remove_dir_all(vault.join("profiles").join("me")).unwrap();
    let preview = inl(vault, &["profile", "seed", "me"]);
    let out = String::from_utf8_lossy(&preview.stdout);
    assert!(out.starts_with("Would add profiles/me/profile.md:\n"));
    assert!(out.contains("Nothing written yet."));
    assert!(!vault.join("profiles").join("me").exists());
    let added = inl(vault, &["profile", "seed", "me", "--yes"]);
    assert!(
        String::from_utf8_lossy(&added.stdout).starts_with("Added the Me profile from SEED.md.")
    );
    assert!(
        String::from_utf8_lossy(&inl(vault, &["start"]).stdout)
            .contains("- me: Anything about the user")
    );
}

#[test]
fn notes_letters_and_links_from_the_command_line() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let app = tmp.path().join("app");
    std::fs::create_dir_all(app.join("docs")).unwrap();
    std::fs::write(app.join("docs").join("plan.md"), "plan").unwrap();
    assert!(inl(&vault, &["profile", "ls"]).status.success());
    std::fs::create_dir_all(vault.join("projects")).unwrap();
    std::fs::write(
        vault.join("projects").join("app.md"),
        format!("---\ntitle: App\nfolders:\n  - {}\n---\n", app.display()),
    )
    .unwrap();
    let json = |args: &[&str]| -> serde_json::Value {
        let mut all = vec!["--json"];
        all.extend_from_slice(args);
        let out = inl(&vault, &all);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let letter = json(&[
        "note",
        "add",
        "Finish the hotkey.",
        "--about",
        "project:app",
        "--letter",
    ])["id"]
        .as_str()
        .unwrap()
        .to_string();
    let note = json(&["note", "add", "Loose thought.", "--remind", "2026-01-02"])["id"]
        .as_str()
        .unwrap()
        .to_string();

    let start = |args: &[&str]| -> String {
        let mut all = vec!["start", "--folder"];
        let f = app.to_string_lossy().into_owned();
        all.push(&f);
        all.extend_from_slice(args);
        String::from_utf8(inl(&vault, &all).stdout).unwrap()
    };
    assert!(start(&[]).contains("# Letter: Finish the hotkey."));
    assert!(
        inl(&vault, &["--agent", "codex", "ack", &letter])
            .status
            .success()
    );
    assert!(!start(&[]).contains("# Letter"));
    let shown = String::from_utf8(inl(&vault, &["note", "show", &letter]).stdout).unwrap();
    assert!(
        shown.contains("Letter, acknowledged by codex at "),
        "{shown}"
    );
    assert!(inl(&vault, &["note", "resend", &letter]).status.success());
    assert!(start(&[]).contains("# Letter: Finish the hotkey."));

    assert!(
        inl(&vault, &["note", "append", &note, "Second thought."])
            .status
            .success()
    );
    let due = json(&["note", "due"]);
    assert_eq!(due[0]["id"], note.as_str());
    assert_eq!(
        json(&["note", "list", "--letters"])
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let plan = app.join("docs").join("plan.md");
    json(&[
        "link",
        "add",
        &note,
        &plan.to_string_lossy(),
        "--why",
        "the plan",
    ]);
    json(&["link", "add", &note, &letter]);
    let list = json(&["link", "list", &note]);
    assert_eq!(list["links"][0]["to"], "project-file:app/docs/plan.md");
    assert_eq!(list["links"][1]["to"], format!("id:{letter}"));
    let back = json(&["link", "list", &letter]);
    assert_eq!(back["backlinks"][0]["from"], format!("id:{note}"));
    assert_eq!(back["backlinks"][0]["private"], true);
    json(&["link", "remove", &note, "project-file:app/docs/plan.md"]);
    assert_eq!(
        json(&["link", "list", &note])["links"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // The old folder-link form still explains itself.
    let old = inl(&vault, &["link", "C:\\games", "--profiles", "roblox"]);
    assert_eq!(old.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&old.stderr).contains("inl project draft"));
}

#[test]
fn gallery_add_list_and_multi_get() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8,
        0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let img_a = tmp.path().join("bad.png");
    let img_b = tmp.path().join("good.png");
    std::fs::write(&img_a, png).unwrap();
    std::fs::write(&img_b, png).unwrap();

    let a = inl(
        &vault,
        &[
            "--json",
            "gallery",
            "add",
            "ui",
            img_a.to_str().unwrap(),
            "--disliked",
            "--said",
            "Too much grey box clutter.",
        ],
    );
    assert!(a.status.success(), "{}", String::from_utf8_lossy(&a.stderr));
    let va: serde_json::Value = serde_json::from_slice(&a.stdout).unwrap();
    let shot_a = va["screenshot"].as_str().unwrap().to_string();

    let b = inl(
        &vault,
        &[
            "--json",
            "gallery",
            "add",
            "ui",
            img_b.to_str().unwrap(),
            "--liked",
            "--said",
            "Big calm profile cards.",
        ],
    );
    assert!(b.status.success(), "{}", String::from_utf8_lossy(&b.stderr));
    let vb: serde_json::Value = serde_json::from_slice(&b.stdout).unwrap();
    let shot_b = vb["screenshot"].as_str().unwrap().to_string();

    let list = inl(&vault, &["gallery", "list", "ui"]);
    assert!(list.status.success());
    let list_out = String::from_utf8_lossy(&list.stdout);
    assert!(list_out.contains("Disliked"), "{list_out}");
    assert!(list_out.contains("Liked"), "{list_out}");
    assert!(list_out.contains(&shot_a), "{list_out}");
    assert!(list_out.contains(&shot_b), "{list_out}");

    // Multi-id `inl get` returns every item and image.
    let got = inl(&vault, &["--json", "get", &shot_a, &shot_b]);
    assert!(got.status.success());
    let arr: serde_json::Value = serde_json::from_slice(&got.stdout).unwrap();
    assert_eq!(arr.as_array().unwrap().len(), 2);
    assert_eq!(arr[0]["id"], shot_a);
    assert_eq!(arr[1]["id"], shot_b);
    assert!(arr[0]["image_path"].as_str().is_some());
    assert!(arr[1]["image_path"].as_str().is_some());

    // Plain-text multi-id get prints both items and Image: lines.
    let plain = inl(&vault, &["get", &shot_a, &shot_b]);
    assert!(plain.status.success());
    let text = String::from_utf8_lossy(&plain.stdout);
    assert!(text.contains("Too much grey box clutter."), "{text}");
    assert!(text.contains("Big calm profile cards."), "{text}");
    assert_eq!(text.matches("Image: ").count(), 2);
}

#[test]
fn independent_cli_processes_append_and_create_without_data_loss() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path();

    // Seed vault and create a shared note to append to.
    let created = inl(
        vault,
        &[
            "--json",
            "note",
            "add",
            "Opening line.",
            "--title",
            "Concurrent CLI Note",
        ],
    );
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let note_id = serde_json::from_slice::<serde_json::Value>(&created.stdout).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Spawn 6 independent `inl.exe` processes appending to the same note simultaneously.
    let mut children = Vec::new();
    for i in 0..6 {
        let child = user_inl()
            .arg("--vault")
            .arg(vault)
            .args([
                "--agent",
                &format!("proc-{i}"),
                "note",
                "append",
                &note_id,
                &format!("cli-proc-{i}-entry"),
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn inl append");
        children.push((i, child));
    }
    for (i, child) in children {
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "append proc {i} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let shown = inl(vault, &["note", "show", &note_id]);
    assert!(shown.status.success());
    let body = String::from_utf8_lossy(&shown.stdout);
    for i in 0..6 {
        let needle = format!("cli-proc-{i}-entry");
        assert!(body.contains(&needle), "lost {needle} in:\n{body}");
    }

    // Spawn 4 independent `inl.exe` processes creating notes with identical titles simultaneously.
    let mut creators = Vec::new();
    for i in 0..4 {
        let child = user_inl()
            .arg("--vault")
            .arg(vault)
            .args([
                "--json",
                "note",
                "add",
                &format!("unique-body-{i}"),
                "--title",
                "Same CLI Title",
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn inl note add");
        creators.push((i, child));
    }
    let mut paths = std::collections::HashSet::new();
    for (i, child) in creators {
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "create proc {i} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let p = v["path"].as_str().unwrap().to_string();
        assert!(paths.insert(p.clone()), "duplicate note path {p}");
        assert!(
            std::fs::read_to_string(&p)
                .unwrap()
                .contains(&format!("unique-body-{i}"))
        );
    }
}

#[test]
fn two_start_processes_agree_and_restart_recovers_an_interrupted_seed() {
    let scratch = tempfile::tempdir().unwrap();
    let cwd = scratch.path();
    let spawn_start = |path: &Path| {
        user_inl()
            .env("INLINE_VAULT", path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", cwd.join("gitconfig"))
            .env("GH_CONFIG_DIR", cwd.join("gh"))
            .current_dir(cwd)
            .arg("start")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    };
    let start = |out: Output| {
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    let base = cwd.join("new");
    std::fs::create_dir(&base).unwrap();
    let first = spawn_start(&base);
    let second = spawn_start(&base);
    let expected = start(first.wait_with_output().unwrap());
    assert_eq!(start(second.wait_with_output().unwrap()), expected);
    assert!(String::from_utf8_lossy(&expected).contains("## How to work"));
    let log_path = ".inline/log.jsonl";
    let original_log = std::fs::read_to_string(base.join(log_path)).unwrap();
    let seed: serde_json::Value = original_log
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find(|entry| entry["action"] == "seed")
        .unwrap();
    assert_eq!(
        original_log
            .lines()
            .filter(|line| line.contains("\"action\":\"seed\""))
            .count(),
        1
    );

    let files = seed["files"].as_array().unwrap();
    for (label, count) in [
        ("directory", 0),
        ("some-files", 3),
        ("all-files", files.len()),
        ("logged", files.len()),
    ] {
        let restarted = cwd.join(label);
        let op = seed["op"].as_str().unwrap();
        let marker = restarted.join(format!(".inline/history/{op}/.pending.json"));
        let pending =
            serde_json::json!({"op": op, "action": "seed", "time": seed["time"], "files": files});
        put(&marker, &pending.to_string());
        put(&restarted.join(".inline/seed-state"), "building\n");
        put(&restarted.join(".inline/write.pending"), "");
        std::fs::create_dir_all(restarted.join("profiles/main")).unwrap();
        for file in &files[..count] {
            let relative = file["path"].as_str().unwrap();
            let dest = restarted.join(relative);
            std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
            std::fs::copy(base.join(relative), dest).unwrap();
        }
        if label == "logged" {
            put(&restarted.join(log_path), &original_log);
        }
        for _ in 0..2 {
            assert_eq!(
                start(spawn_start(&restarted).wait_with_output().unwrap()),
                expected,
                "{label}"
            );
            assert!(!marker.exists());
            assert!(!restarted.join(".inline/write.pending").exists());
        }
    }
}
#[test]
fn saved_websites_and_reminders_work_through_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let saved = inl(
        root,
        &[
            "--agent",
            "test-agent",
            "--json",
            "save",
            "--url",
            "https://example.com/reference",
            "--title",
            "CLI website",
        ],
    );
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&saved.stdout).unwrap();
    let id = value["id"].as_str().unwrap();
    assert_eq!(value["kind"], "website");
    let read = inl(root, &["get", id]);
    assert!(read.status.success());
    assert!(String::from_utf8_lossy(&read.stdout).contains("https://example.com/reference"));
    let remind = inl(root, &["remind", "2030-07-14", "Reopen the reference"]);
    assert!(
        remind.status.success(),
        "{}",
        String::from_utf8_lossy(&remind.stderr)
    );
    assert!(
        inline_core::Vault::open(root)
            .unwrap()
            .notes_due_on("2030-07-14")
            .iter()
            .any(|n| n.title == "Reopen the reference")
    );

    // Explicit `inl save website` and `inl save picture` + gallery list + image on `inl get`.
    let site = inl(
        root,
        &[
            "--agent",
            "test-agent",
            "--json",
            "save",
            "website",
            "--url",
            "https://example.org/guide",
            "--title",
            "Guide",
        ],
    );
    assert!(
        site.status.success(),
        "{}",
        String::from_utf8_lossy(&site.stderr)
    );

    let png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8,
        0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let img_path = tmp.path().join("saved-pic.png");
    std::fs::write(&img_path, png).unwrap();
    let pic = inl(
        root,
        &[
            "--agent",
            "test-agent",
            "--json",
            "save",
            "picture",
            "--image",
            img_path.to_str().unwrap(),
            "--title",
            "Saved calm card",
            "--profile",
            "ui",
        ],
    );
    assert!(
        pic.status.success(),
        "{}",
        String::from_utf8_lossy(&pic.stderr)
    );
    let pic_val: serde_json::Value = serde_json::from_slice(&pic.stdout).unwrap();
    let pic_id = pic_val["id"].as_str().unwrap();

    let gal = inl(root, &["gallery", "list", "ui"]);
    assert!(gal.status.success());
    assert!(String::from_utf8_lossy(&gal.stdout).contains(pic_id));

    let got_pic = inl(root, &["get", pic_id]);
    assert!(got_pic.status.success());
    assert!(String::from_utf8_lossy(&got_pic.stdout).contains("Image: "));
}

/// Rewrites `path` with `text` (same length as before) and puts its old modified time back,
/// so only the contents differ.
fn same_size_edit(path: &Path, text: &str) {
    let before = std::fs::read(path).unwrap();
    assert_eq!(before.len(), text.len());
    let time = std::fs::metadata(path).unwrap().modified().unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    assert_eq!(std::fs::metadata(path).unwrap().modified().unwrap(), time);
}

fn start_letters(vault: &Path) -> Vec<String> {
    let out = inl(vault, &["--json", "start"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    // Left out of the JSON when there are none.
    v["letters"]
        .as_array()
        .map(|letters| {
            letters
                .iter()
                .map(|l| l.as_str().unwrap().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn agent_finds(vault: &Path, word: &str) -> bool {
    let out = inl(vault, &["search", word]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).contains(word)
}

/// Each `inl` run is a new process that starts from the notes index file: edits made between
/// runs, even same-size edits with restored times and privacy flips, are always seen.
#[test]
fn notes_index_follows_edits_between_processes() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path();
    let notes = vault.join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    for n in 0..80 {
        put(
            &notes.join(format!("filler-{n:02}.md")),
            "Private filler.\n",
        );
    }
    let letter = notes.join("letter.md");
    let hidden = "---\nid: INDEX-LETTER\nfor: ignore\nabout: 'profile:main'\n---\nRead me.\n";
    let visible = hidden.replace("ignore", "agents");
    put(&letter, hidden);
    let shared = notes.join("shared.md");
    let open = "---\nid: INDEX-SHARED\nshare: agents\n---\nzebrafjord lives here.\n";
    let closed = open.replace("agents", "nobody");
    put(&shared, open);

    assert!(start_letters(vault).is_empty());
    assert!(agent_finds(vault, "zebrafjord"));
    let index = vault.join(".inline/notes-meta.tsv");
    assert!(index.is_file());
    // On Windows (NTFS) the index carries a change-journal mark, so the runs below trust
    // unchanged notes without reading them: this exercises that path, not only a full read.
    #[cfg(windows)]
    {
        let raw = std::fs::read_to_string(&index).unwrap();
        let header = raw.lines().next().unwrap();
        assert!(!header.ends_with("\t-\t-\t-"), "{header}");
    }

    same_size_edit(&letter, &visible);
    assert_eq!(start_letters(vault), ["INDEX-LETTER"]);
    same_size_edit(&letter, hidden);
    assert!(start_letters(vault).is_empty());

    // Making a shared note private is seen at once by the next agent call.
    same_size_edit(&shared, &closed);
    assert!(!agent_finds(vault, "zebrafjord"));
    same_size_edit(&shared, open);
    assert!(agent_finds(vault, "zebrafjord"));

    // A file replaced by rename, and a new note, are read.
    let tmp_file = notes.join("letter.tmp");
    put(&tmp_file, &visible);
    std::fs::rename(&tmp_file, &letter).unwrap();
    assert_eq!(start_letters(vault), ["INDEX-LETTER"]);
    put(
        &notes.join("second.md"),
        "---\nid: INDEX-SECOND\nfor: agents\nabout: 'profile:main'\n---\nAlso.\n",
    );
    assert_eq!(start_letters(vault), ["INDEX-LETTER", "INDEX-SECOND"]);
    std::fs::remove_file(notes.join("second.md")).unwrap();
    assert_eq!(start_letters(vault), ["INDEX-LETTER"]);

    // A damaged or missing index file is rebuilt from the notes.
    std::fs::write(
        &index,
        "v5\tnot-a-checksum\t1\t2\t3\nletter\tx\t0\tINDEX-LETTER\t\t1\t0\n",
    )
    .unwrap();
    same_size_edit(&letter, hidden);
    assert!(start_letters(vault).is_empty());
    std::fs::remove_file(&index).unwrap();
    same_size_edit(&letter, &visible);
    assert_eq!(start_letters(vault), ["INDEX-LETTER"]);
    assert!(index.is_file());
}

/// `inl board new | list | show | add | connect | remove`, as the user and as an agent.
#[test]
fn boards_from_the_command_line() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path();
    let inl_ok = |args: &[&str]| {
        let out = inl(vault, args);
        assert!(
            out.status.success(),
            "inl {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let run = |args: &[&str]| {
        // No terminal here, so the user names themselves, as the test kit does.
        let out = inl(vault, &[&["--agent", "you"], args].concat());
        assert!(
            out.status.success(),
            "inl {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(run(&["board", "new", "Moods", "--shared"]).contains("shared with agents"));
    let added: serde_json::Value = serde_json::from_str(&run(&[
        "--json",
        "board",
        "add",
        "moods",
        "--text",
        "Warm light",
        "--at",
        "10,20",
    ]))
    .unwrap();
    let words = added["ids"][0].as_str().unwrap().to_string();
    let frame: serde_json::Value = serde_json::from_str(&run(&[
        "--json", "board", "add", "moods", "--frame", "Lighting",
    ]))
    .unwrap();
    let frame = frame["ids"][0].as_str().unwrap().to_string();
    assert!(
        run(&[
            "board", "connect", "moods", &frame, &words, "--label", "why"
        ])
        .contains("Added the arrow")
    );
    let shown = run(&["board", "show", "moods"]);
    assert!(shown.contains("Text \"Warm light\" at 10,20"), "{shown}");
    assert!(shown.contains("\"why\""), "{shown}");
    assert!(run(&["board", "list"]).contains("moods  Moods (2 on it)"));

    // An agent can't remove the user's words, and its picture waits in To place.
    let refused = inl(
        vault,
        &["--agent", "codex", "board", "remove", "moods", &words],
    );
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("never move, change or remove"));
    let png = vault.join("pic.png");
    std::fs::write(&png, PNG_BYTES).unwrap();
    let out = inl_ok(&[
        "--agent",
        "codex",
        "board",
        "add",
        "moods",
        "--image",
        png.to_str().unwrap(),
        "--title",
        "Lamp",
    ]);
    assert!(out.contains("Waiting in To place"), "{out}");
    assert!(run(&["board", "show", "moods"]).contains("## To place"));

    // Without a terminal inl is an agent too, with no name or with one of the user's.
    for name in [&[][..], &["--agent", "you"], &["--agent", "app"]] {
        let nameless = agents_inl()
            .arg("--vault")
            .arg(vault)
            .args(name)
            .args(["board", "remove", "moods", &words])
            .output()
            .unwrap();
        assert_eq!(nameless.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&nameless.stderr).contains("never move, change or remove"));
    }

    assert!(run(&["board", "remove", "moods", &words]).contains("still in Inline"));
    assert!(!run(&["board", "show", "moods"]).contains("Warm light"));
}

/// A 1x1 PNG.
const PNG_BYTES: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// `inl msg` as agents run it, in separate processes: a wait that's stopped and started again
/// loses nothing, and one that's running returns as soon as the answer lands.
#[test]
fn messages_survive_a_stopped_wait_and_a_running_one_hears_at_once() {
    use std::time::{Duration, Instant};
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path();
    let run = |args: &[&str]| inl(vault, args);
    let text = |o: &Output| String::from_utf8_lossy(&o.stdout).into_owned();

    // Without a terminal and without --agent, a caller is an agent called "agent".
    let sent = agents_inl()
        .arg("--vault")
        .arg(vault)
        .args(["msg", "send", "--to", "you", "Version 1 is up."])
        .output()
        .unwrap();
    assert!(
        sent.status.success(),
        "{}",
        String::from_utf8_lossy(&sent.stderr)
    );
    let first = text(&sent).lines().next().unwrap().to_string();
    let list = text(&run(&["--agent", "you", "msg", "list"]));
    assert!(list.contains("agent → you: Version 1 is up."), "{list}");

    // A wait that runs out exits 7 and says so.
    let out = run(&["--agent", "claude", "msg", "wait", "--timeout", "0"]);
    assert_eq!(out.status.code(), Some(7));

    // The agent starts waiting, and is stopped before anything arrives.
    let mut gone = user_inl()
        .args(["--vault"])
        .arg(vault)
        .args(["--agent", "agent", "msg", "wait"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    gone.kill().unwrap();
    gone.wait().unwrap();
    // The user answers while nobody listens.
    let reply = run(&[
        "--agent",
        "you",
        "msg",
        "reply",
        &first,
        "Make the fog thicker.",
    ]);
    assert!(reply.status.success());
    assert!(text(&reply).contains("It shows at their next session start."));
    // Started again, the wait gets the answer at once, with how to answer it.
    let out = run(&["--agent", "agent", "msg", "wait", "--timeout", "5"]);
    assert_eq!(out.status.code(), Some(0));
    let said = text(&out);
    assert!(said.contains("## From the user"), "{said}");
    assert!(said.contains("Make the fog thicker."));
    assert!(said.contains("inl msg reply --agent agent "));

    // A running wait returns as soon as a message lands, from another process.
    let reply_id = text(&reply).lines().next().unwrap().to_string();
    run(&["--agent", "agent", "msg", "ack", &reply_id]);
    let waiting = user_inl()
        .arg("--vault")
        .arg(vault)
        .args(["--agent", "agent", "msg", "wait", "--timeout", "30"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(800));
    let t = Instant::now();
    let sent = run(&[
        "--agent",
        "you",
        "msg",
        "send",
        "--to",
        "agent",
        "Now version 2.",
    ]);
    assert!(
        text(&sent).contains("It's listening now."),
        "{}",
        text(&sent)
    );
    let out = waiting.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(text(&out).contains("Now version 2."));
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
}

/// `inl preview` publishes a copy for a project's board and prints its id and path; `--of`
/// adds a version; the user's reply on it comes back to the agent's wait.
#[test]
fn a_preview_is_published_versioned_and_answered_from_the_command_line() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let work = tmp.path().join("work");
    std::fs::create_dir_all(vault.join("projects")).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        vault.join("projects/market.md"),
        "---\ntitle: Night market\ntests: cargo test\ndata: none\n---\n",
    )
    .unwrap();
    // A 1x1 PNG.
    let png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8,
        0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let pic = work.join("arch.png");
    std::fs::write(&pic, png).unwrap();
    let run = |args: &[&str]| inl(&vault, args);
    let text = |o: &Output| String::from_utf8_lossy(&o.stdout).into_owned();
    let pic = pic.to_string_lossy().into_owned();

    let out = run(&[
        "--agent",
        "claude",
        "preview",
        &pic,
        "--project",
        "market",
        "--title",
        "The arch",
        "--caption",
        "First light.",
        "--tag",
        "lighting",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let said = text(&out);
    let id = said.lines().next().unwrap().to_string();
    assert!(said.contains("Published version 1 of “The arch”"), "{said}");
    assert!(said.contains("activity"), "the copy's path: {said}");

    let out = run(&[
        "--agent", "claude", "preview", &pic, "--of", &id, "--state", "wip",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text(&out).contains("version 2"));

    // The user answers on it like any message, and the agent's wait hears it.
    let show = text(&run(&["--agent", "you", "msg", "show", &id]));
    assert!(show.contains("First light."), "{show}");
    let reply = run(&["--agent", "you", "msg", "reply", &id, "Warmer, please."]);
    assert!(
        reply.status.success(),
        "{}",
        String::from_utf8_lossy(&reply.stderr)
    );
    let heard = text(&run(&[
        "--agent",
        "claude",
        "msg",
        "wait",
        "--timeout",
        "5",
    ]));
    assert!(heard.contains("Warmer, please."), "{heard}");

    let bad = run(&["--agent", "claude", "preview", &pic, "--state", "later"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("wip, review or done"));
}

/// `inl` as the user runs it: a test has no terminal, so it says so.
fn user_inl() -> Command {
    let mut c = agents_inl();
    c.env("INLINE_TEST_PERSON", "1");
    c
}

/// `inl` as an agent's tool runs it, with no terminal.
fn agents_inl() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_inl"));
    c.env_remove("INLINE_TEST_PERSON")
        .env_remove("INLINE_AGENT");
    c
}

#[test]
fn the_step_hook_hands_over_a_message_and_never_stands_in_the_way() {
    use std::io::Write;
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let hook = |args: &[&str], input: &str| {
        let mut child = user_inl()
            .arg("--vault")
            .arg(&vault)
            .args(args)
            .args(["--hook", "--agent", "claude-code"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        String::from_utf8(out.stdout).unwrap()
    };
    let input = |more: &str| {
        serde_json::json!({
            "session_id": "chat-a",
            "cwd": tmp.path(),
            "hook_event_name": "PostToolBatch",
            // A tool can answer a lot.
            "tool_calls": [{"tool_name": "Read", "tool_response": "x".repeat(2_000_000)}],
        })
        .to_string()
        .replacen('{', &format!("{{{more}"), 1)
    };
    let step = |input: &str| hook(&["msg", "new"], input);
    hook(&["start"], &input(r#""source":"startup","#));
    assert_eq!(step(&input("")), "");
    assert!(
        inl(
            &vault,
            &["msg", "send", "--to", "claude-code", "Say \"hi\"."]
        )
        .status
        .success()
    );
    // A helper it started isn't the one to read it, and what can't be read changes nothing.
    assert_eq!(step(&input(r#""agent_id":"helper","#)), "");
    assert_eq!(step("not json"), "");
    let got: serde_json::Value = serde_json::from_str(&step(&input(""))).unwrap();
    let got = &got["hookSpecificOutput"];
    assert_eq!(got["hookEventName"], "PostToolBatch");
    let text = got["additionalContext"].as_str().unwrap();
    assert!(text.contains("> Say \"hi\"."), "{text}");
    assert_eq!(step(&input("")), "");
}
