//! Priority 3: Agent visibility, privacy, and search log redaction regression tests.

use std::fs;
use std::path::PathBuf;

use inline_core::{AddRule, Error, GitEnv, Level, NewNote, NoteFilter, Vault};

fn world() -> (tempfile::TempDir, Vault, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let app_dir = root.join("work/app");
    let secret_dir = root.join("work/secret-client");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&secret_dir).unwrap();

    let vault_root = root.join("vault");
    fs::create_dir_all(vault_root.join("projects")).unwrap();
    fs::write(
        vault_root.join("projects/app.md"),
        format!(
            "---\ntitle: App\nfolders:\n  - {}\n---\n",
            app_dir.display()
        ),
    )
    .unwrap();

    let env = GitEnv {
        home: Some(root.join("home")),
        git_config_nosystem: true,
        gh_config_dir: Some(root.join("gh")),
        ..GitEnv::default()
    };
    let v = Vault::open(&vault_root)
        .unwrap()
        .with_git_env(env)
        .with_cwd(&app_dir);
    (tmp, v, app_dir, secret_dir)
}

#[test]
fn proposed_letter_with_share_stays_invisible_across_all_agent_surfaces_until_approved() {
    let (_tmp, user_v, _app, _secret) = world();
    let agent_v = user_v.clone().with_agent("claude-code");

    // Agent proposes a letter WITH share: true enabled.
    let saved = agent_v
        .add_note(NewNote {
            title: Some("Quetzal proposed letter".into()),
            body: "Quetzal secret steering instruction.".into(),
            about: Some("project:app".into()),
            letter: true,
            share: true,
            ..NewNote::default()
        })
        .unwrap();
    assert_eq!(saved.status.as_deref(), Some("proposed"));
    assert!(saved.message.starts_with("Letter proposed"));

    // Also link a live rule to the proposed letter to test links/backlinks.
    let rule = user_v
        .add_rule(AddRule {
            profile: "ui".into(),
            level: Level::Prefer,
            text: "Calm spacing.".into(),
            why: None,
            user_said: Some("calm spacing".into()),
            screenshot: None,
        })
        .unwrap();
    user_v
        .add_link(&rule.id, &format!("id:{}", saved.id), Some("quetzal link"))
        .unwrap();
    user_v
        .add_link(
            &saved.id,
            &format!("id:{}", rule.id),
            Some("quetzal backlink"),
        )
        .unwrap();

    // Must NOT appear in search, get, get_many, ack, start, load_profile, or links/backlinks.
    assert!(agent_v.search("quetzal", None).unwrap().is_empty());
    assert!(matches!(agent_v.get(&saved.id), Err(Error::NotFound(_))));
    assert!(matches!(
        agent_v.get_many(&[&rule.id, &saved.id]),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(agent_v.ack(&saved.id), Err(Error::NotFound(_))));
    let start = agent_v.start().unwrap();
    assert!(!start.text.contains("Quetzal"));
    assert!(!start.letters.contains(&saved.id));
    assert!(!agent_v.load_profile("ui").unwrap().contains("Quetzal"));
    let rule_get = agent_v.get(&rule.id).unwrap();
    assert!(!rule_get.text.contains("Quetzal"));
    assert!(!rule_get.text.contains(&saved.id));

    // User approves / sends the letter via resend -> now visible and acknowledgeable.
    user_v.resend(&saved.id).unwrap();
    assert!(
        agent_v
            .start()
            .unwrap()
            .text
            .contains("Quetzal proposed letter")
    );
    assert!(!agent_v.search("quetzal", None).unwrap().is_empty());
    assert!(agent_v.get(&saved.id).unwrap().text.contains("Quetzal"));
    assert!(agent_v.get(&rule.id).unwrap().text.contains("Quetzal"));
    agent_v.ack(&saved.id).unwrap();
    assert!(!agent_v.start().unwrap().text.contains("Quetzal"));
}

#[test]
fn ack_refuses_inaccessible_letters_including_locked_profile_and_archived() {
    let (_tmp, user_v, _app, secret_dir) = world();
    let agent_v = user_v.clone().with_agent("claude-code");

    // Create a profile locked to secret_dir (not visible from app_dir).
    user_v
        .new_profile(
            "secret-client",
            "Client work.",
            None,
            std::slice::from_ref(&secret_dir),
        )
        .unwrap();
    let locked_letter = user_v
        .add_note(NewNote {
            title: Some("Locked client letter".into()),
            body: "Only for secret-client folder.".into(),
            about: Some("profile:secret-client".into()),
            letter: true,
            ..NewNote::default()
        })
        .unwrap();

    // Outside secret_dir, agent cannot get, search, load, or ack the locked letter.
    assert!(matches!(
        agent_v.get(&locked_letter.id),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        agent_v.ack(&locked_letter.id),
        Err(Error::NotFound(_))
    ));
    assert!(agent_v.search("Locked client", None).unwrap().is_empty());

    // Inside secret_dir, agent CAN see and ack it.
    let inside_agent = agent_v.clone().with_cwd(&secret_dir);
    assert!(
        inside_agent
            .load_profile("secret-client")
            .unwrap()
            .contains("Locked client letter")
    );
    inside_agent.ack(&locked_letter.id).unwrap();

    // Archived letter cannot be acked either.
    let arch = user_v
        .add_note(NewNote {
            title: Some("Archived letter".into()),
            body: "Old news.".into(),
            about: Some("project:app".into()),
            letter: true,
            ..NewNote::default()
        })
        .unwrap();
    user_v.archive_note(&arch.id, true).unwrap();
    assert!(matches!(agent_v.ack(&arch.id), Err(Error::NotFound(_))));
}

#[test]
fn shared_note_about_private_archived_or_locked_targets_never_leaks_metadata() {
    let (_tmp, user_v, _app, secret_dir) = world();
    let agent_v = user_v.clone().with_agent("claude-code");

    // 1. Private note with explicit title.
    let priv_titled = user_v
        .add_note(NewNote {
            title: Some("TopSecretBananaTitle".into()),
            body: "Private body details.".into(),
            ..NewNote::default()
        })
        .unwrap();

    // 2. Private note with NO frontmatter `title:` (title derived from its body).
    let priv_body_only = user_v
        .add_note(NewNote {
            title: Some("placeholder".into()),
            body: "DerivedMangoBodySecret first line.\nMore details.".into(),
            ..NewNote::default()
        })
        .unwrap();
    // Strip `title:` from frontmatter so `Note::title()` derives from body.
    let raw = fs::read_to_string(&priv_body_only.path).unwrap();
    let stripped: String = raw
        .lines()
        .filter(|l| !l.starts_with("title:"))
        .map(|l| format!("{l}\n"))
        .collect();
    fs::write(&priv_body_only.path, stripped).unwrap();
    assert!(
        user_v
            .find_note(&priv_body_only.id)
            .unwrap()
            .title()
            .contains("DerivedMangoBodySecret")
    );

    // 3. Shared notes about each private note (created by user).
    let shared_about_titled = user_v
        .add_note(NewNote {
            title: Some("Shared wrapper one".into()),
            body: "Public commentary one (narwhal).".into(),
            about: Some(format!("id:{}", priv_titled.id)),
            share: true,
            ..NewNote::default()
        })
        .unwrap();
    let shared_about_body_only = user_v
        .add_note(NewNote {
            title: Some("Shared wrapper two".into()),
            body: "Public commentary two (narwhal).".into(),
            about: Some(format!("id:{}", priv_body_only.id)),
            share: true,
            ..NewNote::default()
        })
        .unwrap();

    // Agent reads both shared notes via get, get_many, and search -> zero private metadata!
    for id in [&shared_about_titled.id, &shared_about_body_only.id] {
        let got = agent_v.get(id).unwrap();
        assert!(
            !got.text.contains("TopSecretBananaTitle"),
            "leaked in: {}",
            got.text
        );
        assert!(
            !got.text.contains("DerivedMangoBodySecret"),
            "leaked body-derived title in: {}",
            got.text
        );
        assert!(
            !got.text.contains(&priv_titled.id),
            "leaked id in: {}",
            got.text
        );
        assert!(
            !got.text.contains(&priv_body_only.id),
            "leaked id in: {}",
            got.text
        );
        assert!(got.text.contains("Public commentary"));
    }
    let hits = agent_v.search("narwhal", None).unwrap();
    assert_eq!(hits.len(), 2);
    for h in &hits {
        assert!(
            !h.profile.contains(&priv_titled.id),
            "leaked id in hit: {h:?}"
        );
        assert!(
            !h.profile.contains(&priv_body_only.id),
            "leaked id in hit: {h:?}"
        );
        assert!(!h.text.contains("TopSecretBananaTitle"));
        assert!(!h.text.contains("DerivedMangoBodySecret"));
    }

    // 4. Target starts shared, then later becomes private -> immediately stops disclosing.
    let flip = user_v
        .add_note(NewNote {
            title: Some("FlippingTargetPapaya".into()),
            body: "Initially shared.".into(),
            share: true,
            ..NewNote::default()
        })
        .unwrap();
    let about_flip = user_v
        .add_note(NewNote {
            title: Some("Points to flipper".into()),
            body: "Commentary.".into(),
            about: Some(format!("id:{}", flip.id)),
            share: true,
            ..NewNote::default()
        })
        .unwrap();
    assert!(
        agent_v
            .get(&about_flip.id)
            .unwrap()
            .text
            .contains("FlippingTargetPapaya")
    );
    user_v.set_note_share(&flip.id, false).unwrap();
    let after_private = agent_v.get(&about_flip.id).unwrap();
    assert!(
        !after_private.text.contains("FlippingTargetPapaya"),
        "still leaked after target became private: {}",
        after_private.text
    );
    assert!(!after_private.text.contains(&flip.id));

    // 5. Archived target -> no longer disclosed.
    user_v.set_note_share(&flip.id, true).unwrap();
    user_v.archive_note(&flip.id, true).unwrap();
    let after_archive = agent_v.get(&about_flip.id).unwrap();
    assert!(!after_archive.text.contains("FlippingTargetPapaya"));

    // 6. Folder-restricted profile target -> shared note about a locked profile item is hidden.
    user_v
        .new_profile(
            "locked-proj",
            "Locked work.",
            None,
            std::slice::from_ref(&secret_dir),
        )
        .unwrap();
    let locked_rule = user_v
        .clone()
        .with_cwd(&secret_dir)
        .add_rule(AddRule {
            profile: "locked-proj".into(),
            level: Level::Always,
            text: "SecretLockedRuleKiwi.".into(),
            why: None,
            user_said: Some("locked kiwi".into()),
            screenshot: None,
        })
        .unwrap();
    let shared_on_locked = user_v
        .add_note(NewNote {
            title: Some("Shared on locked rule".into()),
            body: "Should be hidden outside secret_dir (platypus).".into(),
            about: Some(format!("id:{}", locked_rule.id)),
            share: true,
            ..NewNote::default()
        })
        .unwrap();
    assert!(matches!(
        agent_v.get(&shared_on_locked.id),
        Err(Error::NotFound(_))
    ));
    assert!(agent_v.search("platypus", None).unwrap().is_empty());

    // 7. Agent trying to create a note `about` a private note cannot probe or get its title back.
    let probe = agent_v.add_note(NewNote {
        title: Some("Probe".into()),
        body: "Trying to attach to private note.".into(),
        about: Some(format!("id:{}", priv_titled.id)),
        share: true,
        ..NewNote::default()
    });
    match probe {
        Err(Error::NotFound(msg)) => {
            assert!(!msg.contains("TopSecretBananaTitle"));
        }
        other => panic!("expected NotFound probing private note, got {other:?}"),
    }

    // 8. User's own interfaces still see all private notes and labels.
    assert!(user_v.note_list(NoteFilter::All).len() >= 4);
    assert!(
        user_v
            .note_show(&shared_about_titled.id)
            .unwrap()
            .summary
            .about_label
            .as_deref()
            .unwrap()
            .contains("TopSecretBananaTitle")
    );
}

#[test]
fn search_queries_with_fake_secrets_are_redacted_in_log() {
    let (tmp, v, _app, _secret) = world();

    // Generate synthetic fake secrets at runtime (never real credentials).
    let fake_aws = format!(
        "{}{}",
        "AKIA",
        (0..16)
            .map(|i| (b'A' + (i * 3 % 26) as u8) as char)
            .collect::<String>()
    );
    let fake_ghp = format!(
        "{}{}",
        "ghp_",
        (0..36)
            .map(|i| (b'a' + (i * 5 % 26) as u8) as char)
            .collect::<String>()
    );
    let fake_pwd = format!(
        "password={}",
        (0..18)
            .map(|i| if i % 3 == 0 {
                (b'0' + (i % 10) as u8) as char
            } else {
                (b'a' + (i % 26) as u8) as char
            })
            .collect::<String>()
    );

    v.search(&format!("deploy {fake_aws}"), None).unwrap();
    v.search(&fake_ghp, None).unwrap();
    v.search(&fake_pwd, None).unwrap();
    v.search("normal spacing query", None).unwrap();

    let log_raw = fs::read_to_string(tmp.path().join("vault/.inline/log.jsonl")).unwrap();
    assert!(
        !log_raw.contains(&fake_aws),
        "AWS key leaked into log: {log_raw}"
    );
    assert!(
        !log_raw.contains(&fake_ghp),
        "GitHub token leaked into log: {log_raw}"
    );
    assert!(
        !log_raw.contains(&fake_pwd),
        "Password leaked into log: {log_raw}"
    );
    assert!(log_raw.contains("[redacted: an AWS key]"));
    assert!(log_raw.contains("[redacted: a GitHub token]"));
    assert!(log_raw.contains("[redacted: a password or token]"));
    assert!(log_raw.contains("normal spacing query"));
}
