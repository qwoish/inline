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
    assert!(
        vault
            .search("typography", None)
            .unwrap()
            .iter()
            .all(|hit| { hit.id.as_deref() != Some(created.id.as_str()) })
    );
    let desktop = vault.local_note_search_snapshot();
    assert!(
        desktop
            .query("in:ui is:saved typography")
            .iter()
            .any(|hit| { hit.id.as_deref() == Some(created.id.as_str()) })
    );
    let original = vault.saved_items().pop().unwrap();
    assert_eq!(original.saved_kind(), Some(SavedKind::Website));
    let home = vault.home_notes("2026-12-15");
    assert_eq!(home.saved[0].id, original.id);
    assert!(home.proposed_letters.is_empty() && home.reminders.is_empty());
    assert!(vault.note_list(NoteFilter::All).is_empty());
    assert_eq!(vault.recent_notes(5)[0].id, created.id);
    let edit = vault
        .edit_saved(
            &original,
            "Typography reference",
            "Useful examples",
            None,
            Some("https://example.com/updated"),
        )
        .unwrap();
    assert!(
        vault
            .edit_saved(&original, "Stale", "Expected refusal", None, None)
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
        "https://user@example.com/reference",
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
fn moving_a_saved_website_preserves_all_its_existing_markdown() {
    let temp = tempfile::tempdir().unwrap();
    let vault = Vault::open(temp.path()).unwrap().with_agent("you");
    let saved = vault
        .save_item(NewSaved {
            url: Some("https://example.com/reference".into()),
            ..Default::default()
        })
        .unwrap();
    let raw = std::fs::read_to_string(&saved.path).unwrap();
    let (header, _) = raw.split_once("\n---\n").unwrap();
    let body = "First thought.\r\n\r\n![](reference/image.png)\r\n\r\n## 2026-11-14 12:30 UTC\r\nAnother thought.  \r\n";
    std::fs::write(&saved.path, format!("{header}\n---\n{body}")).unwrap();
    let original = vault.saved_items().pop().unwrap();
    assert!(original.saved_note().contains("Another thought."));
    assert!(!original.saved_note().contains("image.png"));
    vault
        .edit_saved(
            &original,
            "Renamed title",
            &original.saved_note(),
            Some("profile:ui"),
            None,
        )
        .unwrap();
    assert_eq!(vault.saved_items().pop().unwrap().body(), body);
}

#[test]
fn folder_first_projects_preview_then_save_multiple_folders_and_profiles() {
    let temp = tempfile::tempdir().unwrap();
    let vault = Vault::open(temp.path().join("vault"))
        .unwrap()
        .with_git_env(Default::default());
    let workspace = temp.path().join("sample-work");
    let reference = temp.path().join("reference-assets");
    std::fs::create_dir_all(workspace.join(".git")).unwrap();
    std::fs::create_dir(&reference).unwrap();
    let head = "0123456789abcdef0123456789abcdef01234567";
    std::fs::write(workspace.join(".git/HEAD"), format!("{head}\n")).unwrap();
    std::fs::write(
        vault.root().join("inline.toml"),
        format!(
            "[[link]]\nfolder = '{}'\nprofiles = ['ui']\n",
            workspace.display()
        ),
    )
    .unwrap();
    let draft = vault.inspect_project_folder(&workspace).unwrap();
    assert_eq!(
        draft.defaults.folders.as_slice(),
        std::slice::from_ref(&workspace)
    );
    assert_eq!(draft.defaults.profiles, ["ui"]);
    assert_eq!(draft.repositories[0].commit.as_deref(), Some(head));
    assert!(vault.projects().0.is_empty());
    let saved = vault
        .create_project(
            &draft,
            inline_core::ProjectEdit {
                title: "Sample archive".into(),
                purpose: "Keep references close to ongoing work.".into(),
                folders: vec![workspace.clone(), reference.clone()],
                profiles: vec!["ui".into(), "me".into()],
            },
        )
        .unwrap();
    let project = vault.project(&saved.id).unwrap();
    assert_eq!(project.folders().len(), 2);
    assert_eq!(project.profiles(), ["ui", "me"]);
    assert_eq!(
        vault.match_project(&reference).unwrap().project.name,
        saved.id
    );
    assert!(vault.inspect_project_folder(&reference).is_err());
    assert_eq!(
        std::fs::read_to_string(workspace.join(".git/HEAD")).unwrap(),
        format!("{head}\n")
    );
    vault.undo(saved.op.as_deref()).unwrap();
    assert!(vault.projects().0.is_empty());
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
