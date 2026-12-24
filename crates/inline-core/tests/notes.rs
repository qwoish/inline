//! Notes, letters and links, on throwaway vaults. Nothing here reads this machine's
//! git or gh settings: every vault gets its own GitEnv.

use std::fs;
use std::path::{Path, PathBuf};

use inline_core::{
    AddRule, BodyHow, Error, GitEnv, ImageInput, Level, NewNote, NoteFilter, NotePart,
    NotePartEdit, Target, Vault, hook_text, note_text_as_saved,
};

/// A 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn write(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

#[test]
fn note_ids_cannot_redirect_writes_to_matching_filenames() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("you");
    let target = v
        .add_note(NewNote {
            title: Some("Intended letter".into()),
            body: "Original letter".into(),
            about: Some("profile:main".into()),
            letter: true,
            ..NewNote::default()
        })
        .unwrap();
    let decoy = v
        .add_note(NewNote {
            title: Some(target.id.clone()),
            body: "Sibling contents".into(),
            about: Some("profile:main".into()),
            letter: true,
            ..NewNote::default()
        })
        .unwrap();
    let decoy_before = fs::read(&decoy.path).unwrap();
    assert_eq!(v.find_note("intended-letter").unwrap().id, target.id);
    assert_eq!(
        v.append_note(&target.id, "First", None).unwrap().id,
        target.id
    );
    let typed = format!("id:{}", target.id);
    assert_eq!(v.append_note(&typed, "Second", None).unwrap().id, target.id);
    v.set_note_title(&typed, "Updated title").unwrap();
    v.set_note_share(&typed, true).unwrap();
    v.set_note_remind(&typed, Some("2030-01-01")).unwrap();
    assert_eq!(v.holder(&typed).unwrap().key().to_string(), typed);
    assert_eq!(v.ack(&typed).unwrap().id, target.id);
    v.archive_note(&typed, true).unwrap();
    let target_after = fs::read_to_string(&target.path).unwrap();
    assert!(target_after.contains("First"));
    assert!(target_after.contains("Second"));
    assert_eq!(fs::read(&decoy.path).unwrap(), decoy_before);

    fs::remove_file(&target.path).unwrap();
    assert!(matches!(
        v.append_note(&typed, "Third", None),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        v.append_note(&target.id, "Fourth", None),
        Err(Error::NotFound(_))
    ));
    assert_eq!(fs::read(&decoy.path).unwrap(), decoy_before);
}

#[test]
fn note_prefixes_must_be_unique_even_when_a_filename_matches() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap();
    let directory = tmp.path().join("notes");
    write(
        &directory.join("first.md"),
        "---\nid: ABCDEF1\n---\nFirst\n",
    );
    write(
        &directory.join("second.md"),
        "---\nid: ABCDEF2\n---\nSecond\n",
    );
    write(
        &directory.join("abcdef.md"),
        "---\nid: nearby\n---\nSibling\n",
    );
    assert!(matches!(
        v.append_note("ABCDEF", "Ambiguous", None),
        Err(Error::Invalid(_))
    ));
    assert_eq!(v.find_note("FIRST").unwrap().id, "ABCDEF1");
    assert_eq!(v.find_note("NEARBY").unwrap().id, "nearby");
}

/// A vault with one project (`app`, folder `work/app`) and a folder outside it.
struct World {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    app: PathBuf,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let app = root.join("work").join("app");
        fs::create_dir_all(app.join("src")).unwrap();
        fs::create_dir_all(root.join("elsewhere")).unwrap();
        let w = World {
            _tmp: tmp,
            root,
            app,
        };
        write(
            &w.root.join("vault").join("projects").join("app.md"),
            &format!(
                "---\ntitle: App\npurpose: A test app.\nfolders:\n  - {}\ntests: cargo test\ndata: not set\n---\n",
                w.app.display()
            ),
        );
        w
    }

    /// The vault as an agent working in `cwd` sees it.
    fn vault_in(&self, cwd: &Path) -> Vault {
        Vault::open(self.root.join("vault"))
            .unwrap()
            .with_git_env(GitEnv {
                home: Some(self.root.join("home")),
                git_config_nosystem: true,
                gh_config_dir: Some(self.root.join("gh")),
                ..GitEnv::default()
            })
            .with_cwd(cwd)
    }

    fn vault(&self) -> Vault {
        self.vault_in(&self.app)
    }

    fn rule(&self, text: &str) -> String {
        self.vault()
            .add_rule(AddRule {
                profile: "ui".into(),
                level: Level::Avoid,
                text: text.into(),
                why: None,
                user_said: Some("I don't like it".into()),
                screenshot: None,
            })
            .unwrap()
            .id
    }

    fn note(&self, input: NewNote) -> String {
        self.vault().add_note(input).unwrap().id
    }
}

fn note(body: &str, about: Option<&str>) -> NewNote {
    NewNote {
        body: body.into(),
        about: about.map(str::to_string),
        ..NewNote::default()
    }
}

#[test]
fn a_private_note_never_reaches_agent_text() {
    let w = World::new();
    let rule = w.rule("Tall pills with small text inside.");
    let private = w.note(note(
        "Zebrafish plan: the secret idea.",
        Some("project:app"),
    ));
    let loose = w.note(note("Zebrafish on its own.", None));
    let on_ui = w.note(note("Zebrafish about UI.", Some("profile:ui")));
    let shared = w.note(NewNote {
        share: true,
        ..note("Quokka, shared with agents.", Some("profile:ui"))
    });
    let v = w.vault();
    // A private note links to the rule, and the rule links to the private note.
    v.add_link(&private, &rule, Some("zebrafish reason"))
        .unwrap();
    v.add_link(&rule, &format!("id:{private}"), None).unwrap();
    v.add_link(&shared, &rule, None).unwrap();

    let mut agent_text = Vec::new();
    let start = v.start().unwrap();
    agent_text.push(start.text.clone());
    agent_text.push(hook_text(&start));
    agent_text.push(v.load_profile("ui").unwrap());
    agent_text.push(v.load_profile("main").unwrap());
    let found = v.search("zebrafish", None).unwrap();
    assert!(found.is_empty(), "search found a private note: {found:?}");
    let got = v.get(&rule).unwrap();
    assert!(got.text.contains("Linked:"));
    assert!(got.text.contains(&shared), "a shared note is listed");
    agent_text.push(got.text);
    for id in [&private, &loose, &on_ui] {
        for asked in [id.as_str(), &id[..10], &format!("id:{id}")] {
            match v.get(asked) {
                Err(Error::NotFound(m)) => {
                    // Exactly what an id nobody has gets.
                    let bare = asked.trim_start_matches("id:");
                    assert_eq!(m, format!("Nothing has the id {bare}."));
                    let missing = format!("{}ZZ", &bare[..bare.len() - 2]);
                    match v.get(&missing) {
                        Err(Error::NotFound(m2)) => {
                            assert_eq!(m2.replace(&missing, "X"), m.replace(bare, "X"))
                        }
                        other => panic!("{other:?}"),
                    }
                }
                other => panic!("get {asked} gave {other:?}"),
            }
        }
    }
    for t in &agent_text {
        assert!(!t.contains("ebrafish"), "private text in: {t}");
        for id in [&private, &loose, &on_ui] {
            assert!(!t.contains(id.as_str()), "private id in: {t}");
        }
    }

    // A shared note is found and read, like a reference.
    let hits = v.search("quokka", None).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id.as_deref(), Some(shared.as_str()));
    assert_eq!(hits[0].section, "Note");
    let got = v.get(&shared).unwrap();
    assert_eq!(got.kind, "note");
    assert!(got.text.contains("Quokka, shared with agents."));
    assert!(got.text.contains("shared with agents"));

    // The person's own view shows everything.
    assert_eq!(v.note_list(NoteFilter::All).len(), 4);
    assert_eq!(v.note_list(NoteFilter::Loose).len(), 1);
    assert_eq!(v.note_list(NoteFilter::Shared).len(), 1);
    assert!(
        v.link_list(&rule)
            .unwrap()
            .backlinks
            .iter()
            .any(|b| b.private && b.from == Target::Id(private.clone()))
    );

    // Making it private again hides it.
    v.set_note_share(&shared, false).unwrap();
    assert!(v.search("quokka", None).unwrap().is_empty());
    assert!(v.get(&shared).is_err());
}

fn files_except_log(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.ends_with("log.jsonl") {
            continue;
        }
        if p.is_dir() {
            files_except_log(&p, out);
        } else {
            out.push((p.clone(), fs::read(&p).unwrap()));
        }
    }
    out.sort();
}

#[test]
fn a_letter_shows_on_every_start_until_acknowledged() {
    let w = World::new();
    let letter = w.note(NewNote {
        title: Some("Finish the hotkey".into()),
        letter: true,
        ..note(
            "Next time you're here, finish the hotkey recorder.",
            Some("project:app"),
        )
    });
    let ui_letter = w.note(NewNote {
        letter: true,
        ..note("Check the 150% screenshots.", Some("profile:ui"))
    });
    let fresh = Vault::open(w.root.join("fresh")).unwrap();
    let main = fresh.load_profile("main").unwrap();

    // Startup, /compact, resume and fork all run start again: every one shows it.
    let v = w.vault().with_agent("claude-code");
    let mut before = Vec::new();
    files_except_log(&w.root.join("vault"), &mut before);
    for _ in 0..4 {
        let s = v.start().unwrap();
        assert!(s.text.starts_with(&main), "Main stays first, byte for byte");
        assert!(s.text.contains("# Letter: Finish the hotkey"));
        assert!(s.text.contains("finish the hotkey recorder."));
        assert!(s.text.contains(&format!(
            "`inl ack {letter} --agent claude-code`, or the MCP tool ack with id {letter}."
        )));
        assert!(!s.text.contains("150% screenshots"), "ui isn't loaded");
        // Letters come last.
        let at_project = s.text.find("# Project: App").unwrap();
        assert!(s.text.find("# Letter:").unwrap() > at_project);
        assert_eq!(s.letters, vec![letter.clone()]);
    }
    let mut after = Vec::new();
    files_except_log(&w.root.join("vault"), &mut after);
    assert_eq!(before, after, "start only writes its log line");

    // Elsewhere it doesn't show; loading ui shows ui's letter.
    let outside = w.vault_in(&w.root.join("elsewhere"));
    assert!(!outside.start().unwrap().text.contains("# Letter"));
    let ui = outside.load_profile("ui").unwrap();
    assert!(ui.contains("Check the 150% screenshots."));
    assert!(ui.contains(&format!("inl ack {ui_letter}")));

    // An agent acknowledges it: it never shows again.
    let r = v.ack(&letter).unwrap();
    assert!(r.op.is_some());
    for _ in 0..3 {
        let s = v.start().unwrap();
        assert!(!s.text.contains("# Letter"));
        assert!(s.letters.is_empty());
    }
    let again = v.ack(&letter).unwrap();
    assert!(again.op.is_none());
    assert!(
        again
            .message
            .starts_with("Already acknowledged by claude-code at ")
    );
    let shown = v.note_show(&letter).unwrap();
    assert_eq!(shown.summary.acked_by.as_deref(), Some("claude-code"));
    assert!(
        shown
            .summary
            .state
            .starts_with("Letter, acknowledged by claude-code at ")
    );

    // Re-sent, it shows again until the next acknowledgement.
    assert!(matches!(v.resend(&letter), Err(Error::Invalid(_))));
    v.clone().with_agent("app").resend(&letter).unwrap();
    assert!(
        v.start()
            .unwrap()
            .text
            .contains("# Letter: Finish the hotkey")
    );
    v.ack(&letter).unwrap();
    assert!(!v.start().unwrap().text.contains("# Letter"));

    // A letter an agent writes waits until the user sends it on.
    let proposed = w
        .vault()
        .with_agent("codex")
        .add_note(NewNote {
            letter: true,
            ..note("Codex says: rerun the snapshots.", Some("project:app"))
        })
        .unwrap();
    assert!(proposed.message.starts_with("Letter proposed"));
    assert!(!v.start().unwrap().text.contains("rerun the snapshots"));
    assert!(v.get(&proposed.id).is_err(), "agents can't read it yet");
    assert!(v.ack(&proposed.id).is_err());
    assert_eq!(
        w.vault().note_show(&proposed.id).unwrap().summary.state,
        "Letter, waiting for you to send it"
    );
    w.vault().resend(&proposed.id).unwrap();
    assert!(v.start().unwrap().text.contains("rerun the snapshots"));
    v.ack(&proposed.id).unwrap();

    // A note isn't a letter, and a letter needs a project or a profile.
    let plain = w.note(note("Just a note.", Some("project:app")));
    assert!(v.ack(&plain).is_err());
    let bad = w.vault().add_note(NewNote {
        letter: true,
        ..note("To nobody.", None)
    });
    assert!(bad.is_err());
}

#[test]
fn links_and_backlinks_round_trip() {
    let w = World::new();
    fs::create_dir_all(w.app.join("docs")).unwrap();
    fs::write(w.app.join("docs").join("shot.png"), PNG).unwrap();
    let outside = w.root.join("elsewhere").join("brief.txt");
    fs::write(&outside, "brief").unwrap();
    let rule = w.rule("No tall pills.");
    let n = w.note(NewNote {
        share: true,
        ..note("Pills again.", Some("project:app"))
    });
    let v = w.vault();
    let rule_file = v.find_any_path(&rule);
    let body_before = fs::read_to_string(&rule_file).unwrap();
    let body_before = body_before.split("---\n").nth(2).unwrap().to_string();

    v.add_link(
        &rule,
        "url:https://example.com/mock",
        Some("the approved mock"),
    )
    .unwrap();
    v.add_link(&rule, "profile:ui", None).unwrap();
    v.add_link(&rule, "project:app", None).unwrap();
    // A path inside the project becomes project-file:, so it survives moving the repo.
    v.add_link(
        &rule,
        &w.app.join("docs").join("shot.png").to_string_lossy(),
        None,
    )
    .unwrap();
    v.add_link(&rule, &format!("file:{}", outside.display()), None)
        .unwrap();
    v.add_link(&n, &rule[..10], Some("same pills")).unwrap();
    v.add_link("project:app", &format!("id:{rule}"), None)
        .unwrap();
    // Adding again only updates the why.
    let same = v
        .add_link(
            &rule,
            "url:https://example.com/mock",
            Some("the approved mock"),
        )
        .unwrap();
    assert!(same.op.is_none());

    let list = v.link_list(&rule).unwrap();
    let tos: Vec<String> = list.links.iter().map(|l| l.to.to_string()).collect();
    assert_eq!(
        tos,
        [
            "url:https://example.com/mock".to_string(),
            "profile:ui".into(),
            "project:app".into(),
            "project-file:app/docs/shot.png".into(),
            format!("file:{}", outside.display()),
        ]
    );
    assert!(list.links.iter().all(|l| !l.missing));
    assert_eq!(list.links[0].why.as_deref(), Some("the approved mock"));
    let from: Vec<String> = list.backlinks.iter().map(|b| b.from.to_string()).collect();
    assert_eq!(from, [format!("id:{n}"), "project:app".to_string()]);
    assert_eq!(list.backlinks[0].why.as_deref(), Some("same pills"));

    // Backlinks of a profile, and of a project.
    let ui = v.link_list("profile:ui").unwrap();
    assert_eq!(ui.backlinks.len(), 1);
    assert_eq!(ui.backlinks[0].from, Target::Id(rule.clone()));
    let app = v.link_list("project:app").unwrap();
    assert_eq!(app.links[0].to, Target::Id(rule.clone()));
    assert_eq!(app.backlinks[0].from, Target::Id(rule.clone()));

    // Agents see a short Linked: list at the end of get.
    let got = v.get(&rule).unwrap().text;
    let linked = got.split("\n\nLinked:\n").nth(1).unwrap();
    assert!(linked.contains("- https://example.com/mock. Why: the approved mock"));
    assert!(linked.contains("- Profile ui (load_profile ui)"));
    assert!(linked.contains("- Project App"));
    assert!(linked.contains(&format!(
        "- File {}",
        w.app.join("docs").join("shot.png").display()
    )));
    assert!(linked.contains(&format!(
        "- Note: Pills again. links here (get {n}). Why: same pills"
    )));
    assert!(linked.contains("- Project App links here"));

    // Removing round-trips: the rule's body and other keys are untouched.
    v.remove_link(&rule, "url:https://example.com/mock")
        .unwrap();
    v.remove_link(&rule, "profile:ui").unwrap();
    v.remove_link(&n, &rule[..8]).unwrap();
    let list = v.link_list(&rule).unwrap();
    assert_eq!(list.links.len(), 3);
    assert_eq!(list.backlinks.len(), 1);
    let text = fs::read_to_string(&rule_file).unwrap();
    assert!(text.ends_with(&body_before));
    assert!(text.contains("user_said: I don't like it"));
    assert!(matches!(
        v.remove_link(&rule, "profile:ui"),
        Err(Error::NotFound(_))
    ));

    // Bad targets are refused plainly.
    assert!(v.add_link(&rule, "profile:nothing-here", None).is_err());
    assert!(v.add_link(&rule, "project:nope", None).is_err());
    assert!(v.add_link(&rule, "id:01ZZZZZZZZ", None).is_err());
    assert!(v.add_link(&rule, &format!("id:{rule}"), None).is_err());

    // A profile carries links in profile.md's frontmatter. What agents load doesn't change.
    let ui_before = v.load_profile("ui").unwrap();
    let main_before = v.load_profile("main").unwrap();
    v.add_link("profile:ui", "url:https://x.example", Some("examples"))
        .unwrap();
    v.add_link("profile:main", &format!("id:{rule}"), None)
        .unwrap();
    assert_eq!(v.load_profile("ui").unwrap(), ui_before);
    assert_eq!(v.load_profile("main").unwrap(), main_before);
    let list = v.link_list("profile:ui").unwrap();
    assert_eq!(list.links.len(), 1);
    assert_eq!(list.links[0].why.as_deref(), Some("examples"));
    assert!(
        v.link_list(&rule)
            .unwrap()
            .backlinks
            .iter()
            .any(|b| b.from == Target::Profile("main".into()))
    );
    v.remove_link("profile:ui", "url:https://x.example")
        .unwrap();
    assert!(v.link_list("profile:ui").unwrap().links.is_empty());
}

#[test]
fn a_moved_file_is_reported_with_a_suggestion() {
    let w = World::new();
    fs::create_dir_all(w.app.join("docs")).unwrap();
    fs::create_dir_all(w.app.join("assets").join("old")).unwrap();
    fs::write(w.app.join("docs").join("shot.png"), PNG).unwrap();
    let gone = w.root.join("elsewhere").join("gone.txt");
    fs::write(&gone, "x").unwrap();
    let n = w.note(note("Where the shot lives.", Some("project:app")));
    let v = w.vault();
    v.add_link(&n, "project-file:app/docs/shot.png", Some("the bug"))
        .unwrap();
    v.add_link(&n, &format!("file:{}", gone.display()), None)
        .unwrap();

    // Someone moves the file inside the repo, and deletes the other.
    fs::rename(
        w.app.join("docs").join("shot.png"),
        w.app.join("assets").join("shot.png"),
    )
    .unwrap();
    fs::remove_file(&gone).unwrap();

    let list = v.link_list(&n).unwrap();
    let moved = &list.links[0];
    assert!(moved.missing);
    assert_eq!(
        moved.problem.as_deref(),
        Some(
            format!(
                "{} isn't there any more.",
                w.app.join("docs").join("shot.png").display()
            )
            .as_str()
        )
    );
    assert_eq!(
        moved.suggestions,
        [Target::ProjectFile {
            project: "app".into(),
            path: "assets/shot.png".into()
        }]
    );
    let deleted = &list.links[1];
    assert!(deleted.missing);
    assert!(deleted.suggestions.is_empty());
    assert!(
        deleted
            .problem
            .as_deref()
            .unwrap()
            .contains("isn't inside a project's folder")
    );

    // Agents are told plainly too.
    let shared_v = w.vault();
    shared_v.set_note_share(&n, true).unwrap();
    let got = shared_v.get(&n).unwrap().text;
    assert!(got.contains("- File app/docs/shot.png (missing). Why: the bug"));

    // Linking to the old place again is refused with the suggestion.
    match v.add_link(&n, "project-file:app/docs/shot.png", None) {
        Err(Error::NotFound(m)) => assert!(m.contains("project-file:app/assets/shot.png")),
        other => panic!("{other:?}"),
    }

    // Relink keeps its place and its why; nothing outside the vault changed.
    v.relink(
        &n,
        "project-file:app/docs/shot.png",
        "project-file:app/assets/shot.png",
    )
    .unwrap();
    let list = v.link_list(&n).unwrap();
    assert!(!list.links[0].missing);
    assert_eq!(list.links[0].why.as_deref(), Some("the bug"));
    assert_eq!(
        fs::read(w.app.join("assets").join("shot.png")).unwrap(),
        PNG
    );
}

#[test]
fn checked_edit_does_not_caption_a_shifted_image_entry() {
    let w = World::new();
    let v = w.vault();
    let id = w.note(note("Start.", None));
    let path = PathBuf::from(v.note_show(&id).unwrap().summary.path);
    let initial = fs::read_to_string(&path).unwrap();
    let entry = "## 2026-12-12 14:03 UTC";
    let image_a = format!("\n{entry}\n![](assets/first.png)\n");
    let image_b = format!("\n{entry}\n![](assets/second.png)\n");
    fs::write(&path, format!("{initial}{image_a}{image_b}")).unwrap();
    let before = v.note_parts(&v.find_note(&id).unwrap());
    let expected = NotePartEdit::capture(before.iter().map(NotePart::edit_key), 1).unwrap();
    let changed = format!("{initial}{image_b}");
    fs::write(&path, &changed).unwrap();

    assert!(matches!(
        v.edit_note_part_checked(&id, 1, &expected, "Caption A"),
        Err(Error::Conflict(_))
    ));
    assert_eq!(fs::read_to_string(path).unwrap(), changed);
}

#[test]
fn checked_edit_handles_duplicate_text_and_unrelated_appends() {
    let w = World::new();
    let v = w.vault();
    let id = w.note(note("Start.", None));
    let path = PathBuf::from(v.note_show(&id).unwrap().summary.path);
    let initial = fs::read_to_string(&path).unwrap();
    let entry = "\n## 2026-12-12 14:03 UTC\nDuplicate text.\n";
    let other = "\n## 2026-12-12 14:04 UTC\nA separate addition.\n";
    fs::write(&path, format!("{initial}{entry}{entry}")).unwrap();
    let before = v.note_parts(&v.find_note(&id).unwrap());
    let expected = NotePartEdit::capture(before.iter().map(NotePart::edit_key), 1).unwrap();
    let changed = format!("{initial}{entry}");
    fs::write(&path, &changed).unwrap();
    assert!(matches!(
        v.edit_note_part_checked(&id, 1, &expected, "My original draft."),
        Err(Error::Conflict(_))
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);

    fs::write(&path, format!("{initial}{entry}{entry}{other}")).unwrap();
    v.edit_note_part_checked(&id, 1, &expected, "My original draft.")
        .unwrap();
    let after = v.note_parts(&v.find_note(&id).unwrap());
    assert_eq!(after[1].text, "My original draft.");
    assert_eq!(after[2].text, "Duplicate text.");
    assert_eq!(after[3].text, "A separate addition.");
}

#[test]
fn quick_add_appends_and_keeps_the_rest() {
    let w = World::new();
    let v = w.vault();
    let id = w.note(NewNote {
        title: Some("Hotkey ideas".into()),
        remind: Some("2026-01-01".into()),
        ..note("First thought.\n\nSecond paragraph.", Some("project:app"))
    });
    let path = PathBuf::from(&v.note_show(&id).unwrap().summary.path);
    // A key Inline doesn't know survives, with the bytes before it.
    let mut before = fs::read_to_string(&path).unwrap();
    before = before.replacen("---\n", "---\ncolour: blue # mine\n", 1);
    fs::write(&path, &before).unwrap();

    v.append_note(&id, "Try F13.", None).unwrap();
    let shot = std::env::temp_dir().join(format!("inline-test-{id}.png"));
    fs::write(&shot, PNG).unwrap();
    v.append_note(&id, "", Some(ImageInput::Path(shot.clone())))
        .unwrap();
    let _ = fs::remove_file(&shot);

    let after = fs::read_to_string(&path).unwrap();
    assert!(
        after.starts_with(&before),
        "the rest of the note is untouched"
    );
    let added = &after[before.len()..];
    let lines: Vec<&str> = added.lines().collect();
    assert_eq!(lines[0], "");
    assert!(lines[1].starts_with("## 20") && lines[1].ends_with(" UTC"));
    assert_eq!(lines[1].len(), "## 2026-12-12 14:03 UTC".len());
    assert_eq!(lines[2], "Try F13.");
    assert_eq!(lines[3], "");
    assert!(lines[4].starts_with("## 20"));
    let img = lines[5]
        .strip_prefix("![](hotkey-ideas/")
        .unwrap()
        .strip_suffix(")")
        .unwrap();
    assert_eq!(
        fs::read(path.parent().unwrap().join("hotkey-ideas").join(img)).unwrap(),
        PNG
    );

    // Undo takes the last entry back off.
    v.undo(None).unwrap();
    let undone = fs::read_to_string(&path).unwrap();
    assert!(undone.contains("Try F13.") && !undone.contains("![]("));

    // Reminders: due today or earlier.
    w.note(NewNote {
        remind: Some("2999-01-01".into()),
        ..note("Later.", None)
    });
    let due = v.notes_due();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, id);
    assert!(
        w.vault()
            .add_note(NewNote {
                remind: Some("2026-02-30".into()),
                ..note("Bad date.", None)
            })
            .is_err()
    );
}

trait FindPath {
    fn find_any_path(&self, id: &str) -> PathBuf;
}

impl FindPath for Vault {
    fn find_any_path(&self, id: &str) -> PathBuf {
        let item = self.find_item(id).unwrap();
        self.item_file_path(&item)
    }
}

#[test]
fn archive_puts_a_note_away_from_lists_and_agents() {
    let w = World::new();
    let letter = w.note(NewNote {
        letter: true,
        ..note("Walrus letter: finish the hotkey.", Some("project:app"))
    });
    let shared = w.note(NewNote {
        share: true,
        ..note("Walrus shared note.", Some("project:app"))
    });
    let v = w.vault();
    assert!(v.start().unwrap().text.contains("Walrus letter"));

    for id in [&letter, &shared] {
        v.archive_note(id, true).unwrap();
    }
    assert!(v.note_list(NoteFilter::All).is_empty());
    assert!(v.notes_about(&Target::Project("app".into())).is_empty());
    assert_eq!(v.note_list(NoteFilter::Archived).len(), 2);
    assert!(!v.start().unwrap().text.contains("Walrus"));
    assert!(v.search("walrus", None).unwrap().is_empty());
    assert!(matches!(v.get(&shared), Err(Error::NotFound(_))));
    // The user still finds it by id.
    assert!(v.note_show(&shared).unwrap().summary.archived);

    let back = v.archive_note(&letter, false).unwrap();
    assert!(back.message.ends_with("is back."));
    assert!(v.start().unwrap().text.contains("Walrus letter"));
    // Archiving twice changes nothing.
    assert!(v.archive_note(&shared, true).unwrap().op.is_none());
}

#[test]
fn a_note_is_pinned_and_unpinned() {
    let w = World::new();
    let id = w.note(note("Desk lamp: warm, dimmable.", None));
    let v = w.vault();
    let before = fs::read_to_string(&v.note_show(&id).unwrap().summary.path).unwrap();
    let pinned = v.pin_note(&id, true).unwrap();
    assert!(v.note_list(NoteFilter::All)[0].pinned);
    // Pinning twice changes nothing, and unpinning leaves the file as it was.
    assert!(v.pin_note(&id, true).unwrap().op.is_none());
    v.pin_note(&id, false).unwrap();
    let shown = v.note_show(&id).unwrap().summary;
    assert!(!shown.pinned);
    assert_eq!(fs::read_to_string(&shown.path).unwrap(), before);
    assert!(pinned.op.is_some());
}

#[test]
fn a_reminder_is_set_and_cleared() {
    let w = World::new();
    let id = w.note(NewNote {
        remind: Some("2026-12-01".into()),
        ..note("Check the hotkey again.", None)
    });
    let v = w.vault();
    assert_eq!(v.notes_due_on("2026-12-01").len(), 1);
    assert!(v.notes_due_on("2026-11-30").is_empty());
    v.set_note_remind(&id, Some("2027-01-05")).unwrap();
    assert!(v.notes_due_on("2027-01-04").is_empty());
    assert_eq!(v.notes_due_on("2027-01-05").len(), 1);
    assert!(v.set_note_remind(&id, Some("2027-02-30")).is_err());
    // With a time, it comes at that time; by a day alone, on the day.
    v.set_note_remind(&id, Some("2027-01-05 18:30")).unwrap();
    assert!(v.notes_due_on("2027-01-05 18:29").is_empty());
    assert_eq!(v.notes_due_on("2027-01-05 18:30").len(), 1);
    assert_eq!(v.notes_due_on("2027-01-05").len(), 1);
    assert_eq!(
        v.next_reminder("2027-01-01 09:00").unwrap(),
        "2027-01-05 18:30"
    );
    assert_eq!(v.next_reminder("2027-01-05 18:30"), None);
    assert!(v.set_note_remind(&id, Some("2027-01-05 25:00")).is_err());
    let shown = v.note_show(&id).unwrap().summary;
    assert_eq!(
        shown.remind.as_deref(),
        Some("2027-01-05"),
        "older versions read the day"
    );
    let cleared = v.set_note_remind(&id, None).unwrap();
    assert_eq!(cleared.message, "Reminder cleared.");
    assert!(v.notes_due_on("2099-01-01").is_empty());
    let text = fs::read_to_string(&cleared.path).unwrap();
    assert!(!text.contains("remind:"));
}

#[test]
fn a_note_s_title_and_parts_edit_in_place() {
    let w = World::new();
    let v = w.vault();
    let saved = v
        .add_note(NewNote {
            image: Some(ImageInput::Bytes(PNG.to_vec())),
            ..note("The hotkey should work in games.", Some("project:app"))
        })
        .unwrap();
    let id = saved.id;
    // A key Inline doesn't know survives every rewrite.
    let raw = fs::read_to_string(&saved.path).unwrap();
    fs::write(&saved.path, raw.replacen("---\n", "---\nmood: calm\n", 1)).unwrap();
    v.append_note(&id, "F9 works from a game.", None).unwrap();
    v.append_note(
        &id,
        "Try a mouse button next.",
        Some(ImageInput::Bytes(PNG.to_vec())),
    )
    .unwrap();

    let n = v.find_note(&id).unwrap();
    let parts = v.note_parts(&n);
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0].text, "The hotkey should work in games.");
    assert!(parts[0].at.is_none());
    assert_eq!(parts[0].images.len(), 1);
    assert_eq!(parts[1].text, "F9 works from a game.");
    assert!(parts[1].at.as_deref().is_some_and(|a| a.ends_with(":00Z")));
    assert_eq!(parts[2].images.len(), 1);

    v.set_note_title(&id, "Hotkey ideas").unwrap();
    assert!(v.set_note_title(&id, "  ").is_err());
    v.edit_note_part(&id, 0, "It should work in games, without taking focus.")
        .unwrap();
    v.edit_note_part(&id, 1, "F9 works from a game, and Esc gives it back.")
        .unwrap();
    let n = v.find_note(&id).unwrap();
    assert_eq!(n.title(), "Hotkey ideas");
    assert_eq!(n.doc.get_str("mood").as_deref(), Some("calm"));
    let parts = v.note_parts(&n);
    assert_eq!(
        parts[0].text,
        "It should work in games, without taking focus."
    );
    assert_eq!(parts[0].images.len(), 1, "the image stays with its part");
    assert_eq!(
        parts[1].text,
        "F9 works from a game, and Esc gives it back."
    );
    assert_eq!(parts[2].text, "Try a mouse button next.");

    // Emptying an entry with no image takes it out; one with an image keeps the image.
    v.edit_note_part(&id, 1, "").unwrap();
    let parts = v.note_parts(&v.find_note(&id).unwrap());
    assert_eq!(parts.len(), 2);
    v.edit_note_part(&id, 1, "").unwrap();
    let parts = v.note_parts(&v.find_note(&id).unwrap());
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[1].text, "");
    assert_eq!(parts[1].images.len(), 1);
    assert!(v.edit_note_part(&id, 9, "x").is_err());
    // Each edit is one op that undo reverses.
    v.undo(None).unwrap();
    assert_eq!(
        v.note_parts(&v.find_note(&id).unwrap())[1].text,
        "Try a mouse button next."
    );
}

#[test]
fn a_note_about_a_rule_sits_with_its_profile() {
    let w = World::new();
    let rule = w.rule("Avoid tall pills with small text.");
    let on_rule = w.note(note("Pills again.", Some(&format!("id:{rule}"))));
    let on_app = w.note(note("App note.", Some("project:app")));
    let loose = w.note(note("Loose note.", None));
    let list = w.vault().note_list(NoteFilter::All);
    let home = |id: &str| {
        list.iter()
            .find(|s| s.id == id)
            .and_then(|s| s.home.clone())
    };
    assert_eq!(home(&on_rule), Some(Target::Profile("ui".into())));
    assert_eq!(home(&on_app), Some(Target::Project("app".into())));
    assert_eq!(home(&loose), None);

    let letter = w.note(NewNote {
        letter: true,
        title: Some("Hotkey".into()),
        ..note(&"Finish the hotkey. ".repeat(200), Some("project:app"))
    });
    let text = w.vault().letter_agent_text(&letter).unwrap();
    assert!(text.starts_with("# Letter: Hotkey"));
    assert!(text.chars().count() <= inline_core::LETTER_CHARS);
    assert!(w.vault().start().unwrap().text.contains(&text));
}

#[test]
fn a_note_can_be_just_a_title() {
    let w = World::new();
    let v = w.vault();
    let saved = v
        .add_note(NewNote {
            title: Some("Hotkey ideas".into()),
            ..note("", Some("project:app"))
        })
        .unwrap();
    let n = v.find_note(&saved.id).unwrap();
    assert_eq!(n.title(), "Hotkey ideas");
    assert!(n.body().trim().is_empty());
    assert!(v.add_note(note("  ", None)).is_err());
}

#[test]
fn a_deleted_note_is_gone_until_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("you");
    let made = v
        .add_note(NewNote {
            title: Some("Short lived".into()),
            body: "Words".into(),
            ..NewNote::default()
        })
        .unwrap();
    let typed = format!("id:{}", made.id);
    let gone = v.delete_note(&typed).unwrap();
    assert_eq!(gone.message, "Deleted Short lived.");
    assert!(!Path::new(&made.path).exists());
    assert!(matches!(v.find_note(&typed), Err(Error::NotFound(_))));
    assert!(v.note_list(NoteFilter::All).iter().all(|n| n.id != made.id));

    v.undo(gone.op.as_deref()).unwrap();
    let back = v.find_note(&typed).unwrap();
    assert_eq!(back.title(), "Short lived");
    assert!(back.body().contains("Words"));
}

#[test]
fn a_note_is_written_whole_and_what_came_meanwhile_is_kept_or_written_over_with_undo() {
    let w = World::new();
    let v = w.vault();
    let id = w.note(note("Warm, dimmable.", None));
    let path = PathBuf::from(v.note_show(&id).unwrap().summary.path);
    let seen = v.find_note(&id).unwrap().body().to_string();

    // Anything you write, anywhere in it.
    let wrote = v
        .write_note_body(&id, &seen, "Warm, **dimmable**, clamps on.\n\n- Under 60")
        .unwrap();
    assert_eq!(wrote.how, BodyHow::Plain);
    let n = v.find_note(&id).unwrap();
    assert_eq!(n.body(), "Warm, **dimmable**, clamps on.\n\n- Under 60\n");
    assert_eq!(wrote.body, n.body());
    assert!(fs::read_to_string(&path).unwrap().starts_with("---\n"));

    // Something is added at the end while you write: it goes under yours.
    let mine = n.body().to_string();
    v.append_note(&format!("id:{id}"), "From Quick capture.", None)
        .unwrap();
    let wrote = v.write_note_body(&id, &mine, "Warm, clamps on.").unwrap();
    let BodyHow::UnderYours(tail) = &wrote.how else {
        panic!("expected under yours, got {:?}", wrote.how);
    };
    assert!(tail.ends_with("From Quick capture."));
    assert_eq!(
        v.find_note(&id).unwrap().body(),
        note_text_as_saved(&format!("Warm, clamps on.\n\n{tail}"))
    );

    // It changed some other way: yours goes over it, with the op to undo.
    let base = v.find_note(&id).unwrap().body().to_string();
    v.write_note_body(&id, &base, "Someone else's.").unwrap();
    let wrote = v.write_note_body(&id, &base, "Mine.").unwrap();
    assert_eq!(wrote.how, BodyHow::Over);
    assert_eq!(v.find_note(&id).unwrap().body(), "Mine.\n");
    v.undo(wrote.saved.op.as_deref()).unwrap();
    assert_eq!(v.find_note(&id).unwrap().body(), "Someone else's.\n");

    // The same text again writes nothing.
    let now = v.find_note(&id).unwrap().body().to_string();
    let same = v.write_note_body(&id, &now, &now).unwrap();
    assert!(same.saved.op.is_none());
}

#[test]
fn a_pasted_picture_is_kept_beside_the_note_and_its_line_comes_back() {
    let w = World::new();
    let v = w.vault();
    let id = w.note(note("Lamp.", None));
    let before = v.find_note(&id).unwrap().body().to_string();
    let line = v
        .add_note_picture(&id, ImageInput::Bytes(PNG.to_vec()))
        .unwrap();
    let n = v.find_note(&id).unwrap();
    assert_eq!(
        n.body(),
        before,
        "the text waits for the page to put the line in"
    );
    let rel = line.trim_start_matches("![](").trim_end_matches(')');
    assert!(line.starts_with("![]("));
    let notes_dir = PathBuf::from(v.note_show(&id).unwrap().summary.path)
        .parent()
        .unwrap()
        .to_path_buf();
    assert_eq!(fs::read(notes_dir.join(rel)).unwrap(), PNG);
}

#[test]
fn a_copied_note_file_opens_and_then_gets_its_own_id() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("you");
    let saved = v
        .add_note(NewNote {
            title: Some("Desk lamp to buy".into()),
            body: "The brass one.".into(),
            ..NewNote::default()
        })
        .unwrap();
    let original = tmp.path().join(&saved.path);
    std::thread::sleep(std::time::Duration::from_millis(20));
    let copy = original.with_file_name("desk-lamp-to-buy - Copy.md");
    fs::copy(&original, &copy).unwrap();
    // Before Inline notices, the id means the original, for the app and for agents.
    let found = v.find_note(&saved.id).unwrap();
    assert_eq!(tmp.path().join(&found.rel), original);
    assert_eq!(v.give_copies_their_own_ids().unwrap(), 1);
    let (notes, _) = v.notes();
    let mut ids: Vec<&str> = notes.iter().map(|n| n.id.as_str()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 2, "both files open now, each by its own id");
    assert_eq!(
        tmp.path().join(&v.find_note(&saved.id).unwrap().rel),
        original
    );
    assert_eq!(v.give_copies_their_own_ids().unwrap(), 0);
}

#[test]
fn a_short_id_that_fits_two_items_undoes_neither() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("you");
    let a = v
        .add_note(NewNote {
            body: "First".into(),
            ..NewNote::default()
        })
        .unwrap();
    let b = v
        .add_note(NewNote {
            body: "Second".into(),
            ..NewNote::default()
        })
        .unwrap();
    assert_eq!(a.id[..6], b.id[..6]);
    let e = v.undo(Some(&a.id[..6])).unwrap_err();
    assert!(e.to_string().contains("Give more of the id"), "{e}");
    assert!(v.find_note(&a.id).is_ok() && v.find_note(&b.id).is_ok());
    // The whole id still undoes the one named.
    v.undo(Some(&a.id)).unwrap();
    assert!(v.find_note(&a.id).is_err() && v.find_note(&b.id).is_ok());
}

#[test]
fn an_outside_edit_is_blamed_on_the_outside_not_a_later_change() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("you");
    let n = v
        .add_note(NewNote {
            body: "First".into(),
            ..NewNote::default()
        })
        .unwrap();
    let created = v
        .log_entries()
        .unwrap()
        .into_iter()
        .rev()
        .find_map(|e| e.op)
        .unwrap();
    v.append_note(&n.id, "Then more", None).unwrap();
    let path = tmp.path().join(&n.path);
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{text}\nWritten in another editor.\n")).unwrap();
    let e = v.undo(Some(&created)).unwrap_err().to_string();
    assert!(e.contains("externally"), "{e}");
    assert!(!e.contains("by a later"), "{e}");
}

#[test]
fn the_same_rule_twice_is_added_once() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("you");
    let rule = |text: &str| AddRule {
        profile: "ui".into(),
        level: Level::Avoid,
        text: text.into(),
        why: None,
        user_said: Some("too dark".into()),
        screenshot: None,
    };
    let before = v.load("ui").unwrap().rules.len();
    v.add_rule(rule("Pure black backgrounds")).unwrap();
    let e = v.add_rule(rule("pure black  backgrounds.")).unwrap_err();
    assert!(e.to_string().contains("already in"), "{e}");
    assert_eq!(v.load("ui").unwrap().rules.len(), before + 1);
}
