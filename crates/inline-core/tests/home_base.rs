use inline_core::{NewSaved, NoteFilter, ProfileTextKind, SavedKind, Vault};

#[test]
fn saved_sites_follow_note_privacy_and_history() {
    let temp = tempfile::tempdir().unwrap();
    let vault = Vault::open(temp.path()).unwrap().with_agent("you");
    let created = vault
        .save_item(NewSaved {
            url: Some("https://example.com/reference".into()),
            body: "Interesting typography".into(),
            about: Some("profile:ui".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(vault.get(&created.id).is_err());
    let original = vault.saved_items().pop().unwrap();
    assert_eq!(original.saved_kind(), Some(SavedKind::Website));
    assert!(vault.note_list(NoteFilter::All).is_empty());
    assert_eq!(vault.recent_notes(5)[0].id, created.id);
    let edit = vault
        .edit_saved(&original, "Typography reference", "Useful examples", None)
        .unwrap();
    assert!(
        vault
            .edit_saved(&original, "Stale", "Expected refusal", None)
            .is_err()
    );
    vault.undo(edit.op.as_deref()).unwrap();
    assert_eq!(
        vault.saved_items()[0].body().trim(),
        "Interesting typography"
    );
    vault
        .set_note_share(&format!("id:{}", created.id), true)
        .unwrap();
    assert!(
        vault
            .get(&created.id)
            .unwrap()
            .text
            .contains("https://example.com/reference")
    );
    assert!(
        vault
            .search("typography", None)
            .unwrap()
            .iter()
            .any(|hit| hit.id.as_deref() == Some(created.id.as_str()))
    );
    let removal = vault
        .archive_note(&format!("id:{}", created.id), true)
        .unwrap();
    assert!(vault.saved_items().is_empty());
    vault.undo(removal.op.as_deref()).unwrap();
    assert_eq!(vault.saved_items().len(), 1);

    let agent = vault.with_agent("test-agent");
    let shared = agent
        .save_item(NewSaved {
            url: Some("https://example.net".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(agent.get(&shared.id).is_ok());
    for url in [
        "javascript:alert(1)",
        "https://",
        "https://example.com/not valid",
    ] {
        assert!(
            agent
                .save_item(NewSaved {
                    url: Some(url.into()),
                    ..Default::default()
                })
                .is_err()
        );
    }
}

#[test]
fn workflows_render_and_prompts_remain_personal() {
    let temp = tempfile::tempdir().unwrap();
    let vault = Vault::open(temp.path()).unwrap();
    let workflow = vault
        .profile_texts("ui", ProfileTextKind::Workflow)
        .unwrap()
        .remove(0);
    assert!(
        vault
            .load_profile("ui")
            .unwrap()
            .contains("Wait for the user's approval")
    );
    vault
        .save_profile_text(
            "ui",
            ProfileTextKind::Prompt,
            None,
            "My reusable prompt",
            None,
            "Prompt body",
        )
        .unwrap();
    assert!(!vault.load_profile("ui").unwrap().contains("Prompt body"));
    vault
        .save_profile_text(
            "ui",
            ProfileTextKind::Workflow,
            Some(&workflow),
            "Revised workflow",
            Some("Web interfaces"),
            "1. Read the approved sketch.\n2. Obtain approval.",
        )
        .unwrap();
    assert!(vault.remove_profile_text(&workflow).is_err());
    assert!(
        vault
            .load_profile("ui")
            .unwrap()
            .contains("Read the approved sketch")
    );
}
#[test]
fn project_fields_are_checked_and_repository_context_is_read_only() {
    use std::{fs, path::PathBuf};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("vault");
    let folder = temp.path().join("work");
    fs::create_dir(&folder).unwrap();
    let vault = Vault::open(&root).unwrap().with_git_env(Default::default());
    let draft = vault.draft_project(&folder).unwrap();
    let p = vault.project(&draft.id).unwrap();
    assert!(vault.project_repositories(&p).is_empty());
    let raw = fs::read_to_string(&draft.path).unwrap();
    fs::write(
        &draft.path,
        raw.replacen("---\n", "---\ncustom: preserve\n", 1),
    )
    .unwrap();
    let c = vault.project(&draft.id).unwrap();
    let edit = inline_core::ProjectEdit {
        title: "A working home".into(),
        purpose: "Store references and notes".into(),
        folders: vec![PathBuf::from(&folder)],
        profiles: vec!["ui".into()],
    };
    assert!(vault.edit_project(&p, edit.clone()).is_err());
    vault.edit_project(&c, edit).unwrap();
    let updated = vault.project(&draft.id).unwrap();
    assert_eq!(updated.doc.get_str("custom").as_deref(), Some("preserve"));
    assert_eq!(updated.profiles(), ["ui"]);
    let git = folder.join(".git");
    fs::create_dir(&git).unwrap();
    let id = "0140123456789012345678901234567890123456";
    fs::write(git.join("HEAD"), "ref: refs/heads/feature\n").unwrap();
    fs::write(
        git.join("packed-refs"),
        format!("{id} refs/heads/feature\n"),
    )
    .unwrap();
    let view = vault.project_repositories(&updated);
    assert_eq!(view[0].branch.as_deref(), Some("feature"));
    assert_eq!(view[0].commit.as_deref(), Some(id));
    assert_eq!(
        fs::read_to_string(git.join("HEAD")).unwrap(),
        "ref: refs/heads/feature\n"
    );
}
