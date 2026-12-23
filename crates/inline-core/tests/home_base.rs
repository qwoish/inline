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
                ..Default::default()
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
        ..Default::default()
    };
    // The desktop shows its conflict choices only for this error.
    assert!(matches!(
        vault.edit_project(&p, edit.clone()),
        Err(inline_core::Error::Conflict(_))
    ));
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

const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

#[test]
fn workflows_and_prompts_dirs_are_reserved_and_builtin_collision_and_corrupt_files_are_safe() {
    let temp = tempfile::tempdir().unwrap();
    let vault = Vault::open(temp.path()).unwrap();

    // Reserved profile directories cannot be created as child profiles.
    assert!(vault.new_profile("ui/workflows", "Bad", None, &[]).is_err());
    assert!(vault.new_profile("ui/prompts", "Bad", None, &[]).is_err());

    // Creating a new workflow with the builtin's title on a fresh vault must not shadow it.
    let custom_first = vault
        .save_profile_text(
            "ui",
            ProfileTextKind::Workflow,
            None,
            "References, sketch, approval",
            Some("Custom take"),
            "1. Custom step.\n",
        )
        .unwrap();
    assert!(!custom_first.path.ends_with("references-sketch-approval.md"));
    let workflows = vault
        .profile_texts("ui", ProfileTextKind::Workflow)
        .unwrap();
    assert_eq!(workflows.len(), 2);

    // Removing the builtin, adding another workflow with the same title, and removing it must succeed.
    let builtin = workflows
        .iter()
        .find(|w| w.id != custom_first.id)
        .unwrap()
        .clone();
    vault.remove_profile_text(&builtin).unwrap();
    let recreated = vault
        .save_profile_text(
            "ui",
            ProfileTextKind::Workflow,
            None,
            "References, sketch, approval",
            Some("Recreated"),
            "1. New step.\n",
        )
        .unwrap();
    let created_item = vault
        .profile_texts("ui", ProfileTextKind::Workflow)
        .unwrap()
        .into_iter()
        .find(|w| w.id == recreated.id)
        .unwrap();
    let rm_op = vault.remove_profile_text(&created_item).unwrap();
    assert!(
        vault
            .profile_texts("ui", ProfileTextKind::Workflow)
            .unwrap()
            .iter()
            .all(|w| w.id != recreated.id)
    );
    vault.undo(Some(&rm_op)).unwrap();
    assert!(
        vault
            .profile_texts("ui", ProfileTextKind::Workflow)
            .unwrap()
            .iter()
            .any(|w| w.id == recreated.id)
    );

    // Pre-Stage-5 vault without the seeded file still exposes the virtual builtin and must not let
    // a new workflow with the same title take over the reserved builtin path.
    let legacy = tempfile::tempdir().unwrap();
    let legacy_vault = Vault::open(legacy.path()).unwrap();
    std::fs::remove_file(
        legacy
            .path()
            .join("profiles/ui/workflows/references-sketch-approval.md"),
    )
    .unwrap();
    let legacy_custom = legacy_vault
        .save_profile_text(
            "ui",
            ProfileTextKind::Workflow,
            None,
            "References, sketch, approval",
            Some("Legacy custom"),
            "1. Legacy step.\n",
        )
        .unwrap();
    assert!(
        !legacy_custom
            .path
            .ends_with("references-sketch-approval.md")
    );
    let legacy_workflows = legacy_vault
        .profile_texts("ui", ProfileTextKind::Workflow)
        .unwrap();
    assert_eq!(legacy_workflows.len(), 2);
    let virtual_builtin = legacy_workflows
        .iter()
        .find(|w| w.id == "ui-references-sketch-approval")
        .unwrap()
        .clone();
    legacy_vault.remove_profile_text(&virtual_builtin).unwrap();
    assert_eq!(
        legacy_vault
            .profile_texts("ui", ProfileTextKind::Workflow)
            .unwrap()
            .len(),
        1
    );

    // A malformed workflow file must not break start or load_profile.
    let bad = temp.path().join("profiles/main/workflows/broken.md");
    std::fs::create_dir_all(bad.parent().unwrap()).unwrap();
    std::fs::write(&bad, "---\ntitle: [unterminated\n---\nbody\n").unwrap();
    assert!(vault.start().is_ok());
    let (_, problems) = vault
        .profile_texts_with_problems("main", ProfileTextKind::Workflow)
        .unwrap();
    assert_eq!(problems.len(), 1);
}

#[test]
fn saved_pictures_integrate_into_gallery_respect_privacy_and_return_images_on_get() {
    let temp = tempfile::tempdir().unwrap();
    let user = Vault::open(temp.path()).unwrap().with_agent("you");
    let agent = user.clone().with_agent("test-agent");

    let private_pic = user
        .save_item(NewSaved {
            title: Some("Private moodboard".into()),
            body: "Warm lighting".into(),
            image: Some(inline_core::ImageInput::Bytes(TINY_PNG.to_vec())),
            about: Some("profile:ui".into()),
            share: Some(false),
            ..Default::default()
        })
        .unwrap();
    let shared_pic = user
        .save_item(NewSaved {
            title: Some("Shared calm header".into()),
            body: "Clean spacing".into(),
            image: Some(inline_core::ImageInput::Bytes(TINY_PNG.to_vec())),
            about: Some("profile:ui".into()),
            share: Some(true),
            ..Default::default()
        })
        .unwrap();

    // User gallery sees both pictures in Liked.
    let ui = user.load("ui").unwrap();
    let photos = user.profile_photos(&ui);
    let priv_photo = photos
        .iter()
        .find(|p| p.id == private_pic.id)
        .expect("private picture in user gallery");
    let shared_photo = photos
        .iter()
        .find(|p| p.id == shared_pic.id)
        .expect("shared picture in user gallery");
    assert!(priv_photo.is_saved && priv_photo.private);
    assert!(shared_photo.is_saved && !shared_photo.private);

    // Agent profile rendering includes ONLY the shared picture, never the private one.
    let rendered = agent.load_profile("ui").unwrap();
    assert!(rendered.contains(&shared_pic.id), "{rendered}");
    assert!(!rendered.contains(&private_pic.id), "{rendered}");

    // Agent get returns image bytes, mime, image_path and kind for shared picture; refuses private.
    assert!(agent.get(&private_pic.id).is_err());
    let got = agent.get(&shared_pic.id).unwrap();
    assert_eq!(got.kind, "picture");
    assert_eq!(got.mime.as_deref(), Some("image/png"));
    assert_eq!(got.image.as_deref(), Some(TINY_PNG));
    assert!(got.image_path.is_some());
}

#[test]
fn ack_prefix_lookup_does_not_leak_private_notes() {
    let temp = tempfile::tempdir().unwrap();
    let user = Vault::open(temp.path()).unwrap().with_agent("you");
    let letter = user
        .add_note(inline_core::NewNote {
            title: Some("Agent letter".into()),
            body: "Please read.".into(),
            about: Some("profile:main".into()),
            letter: true,
            ..Default::default()
        })
        .unwrap();
    let priv_note = user
        .add_note(inline_core::NewNote {
            title: Some("Secret personal note".into()),
            body: "Never show agents.".into(),
            ..Default::default()
        })
        .unwrap();
    // Force both notes to share an 8-char prefix (as happens within the same millisecond).
    let shared_prefix = &letter.id[..8];
    let colliding_id = format!("{shared_prefix}ZZZZZZZZZZZZZZZZZZ");
    let raw = std::fs::read_to_string(&priv_note.path).unwrap();
    std::fs::write(&priv_note.path, raw.replace(&priv_note.id, &colliding_id)).unwrap();

    let agent = user.with_agent("codex");
    // Prefix ack must find the visible letter cleanly without ambiguity from the private note.
    agent.ack(shared_prefix).unwrap();
    // Prefix matching only a private note must report NotFound, never ambiguity.
    assert!(matches!(
        agent.ack(&colliding_id[..12]),
        Err(inline_core::Error::NotFound(_))
    ));
}

#[test]
fn multi_folder_project_merges_git_metadata_and_deduplicates_case() {
    let temp = tempfile::tempdir().unwrap();
    let vault = Vault::open(temp.path().join("vault"))
        .unwrap()
        .with_git_env(Default::default());
    let plain = temp.path().join("plain-assets");
    let repo = temp.path().join("code-repo");
    std::fs::create_dir(&plain).unwrap();
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(
        repo.join(".git/config"),
        "[remote \"origin\"]\n\turl = https://github.com/example/sample.git\n",
    )
    .unwrap();

    // Start from the plain folder, then attach the Git repo as folder #2.
    let draft = vault.inspect_project_folder(&plain).unwrap();
    let repo_upper = std::path::PathBuf::from(repo.to_string_lossy().to_uppercase());
    let created = vault
        .create_project(
            &draft,
            inline_core::ProjectEdit {
                title: "Mixed project".into(),
                purpose: "Assets and code.".into(),
                folders: vec![plain.clone(), repo.clone(), repo_upper],
                profiles: vec!["ui".into()],
                ..Default::default()
            },
        )
        .unwrap();
    let project = vault.project(&created.id).unwrap();
    assert_eq!(project.folders().len(), 2);
    assert_eq!(
        project.remotes(),
        vec!["https://github.com/example/sample.git"]
    );
}

#[test]
fn unicode_search_and_credentialed_url_secret_check() {
    let temp = tempfile::tempdir().unwrap();
    let vault = Vault::open(temp.path()).unwrap().with_agent("you");
    let saved = vault
        .save_item(NewSaved {
            url: Some("https://example.com/cafe".into()),
            title: Some("Café typography".into()),
            body: "Über calm spacing".into(),
            ..Default::default()
        })
        .unwrap();
    let snap = vault.local_note_search_snapshot();
    assert!(
        snap.query("café über")
            .iter()
            .any(|hit| hit.id.as_deref() == Some(saved.id.as_str()))
    );
    let err = vault
        .save_item(NewSaved {
            url: Some("https://alice:hunter2secret@example.com/private".into()),
            ..Default::default()
        })
        .unwrap_err();
    assert!(matches!(err, inline_core::Error::Secret(_)), "{err:?}");
}
