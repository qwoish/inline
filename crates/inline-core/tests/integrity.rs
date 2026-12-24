//! Priority 2: Safe undo, history validation, and journal crash recovery tests.

use std::fs;
use std::path::Path;

use inline_core::{AddRule, Error, ImageInput, Level, NewNote, RecoveryReport, Vault};

const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn vault() -> (tempfile::TempDir, Vault) {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("tester");
    (tmp, v)
}

#[test]
fn edit_a_then_edit_b_same_file_refuses_undo_a() {
    let (_tmp, v) = vault();
    let note = v
        .add_note(NewNote {
            title: Some("Overlap".into()),
            body: "Base.".into(),
            ..NewNote::default()
        })
        .unwrap();
    let op_a = v
        .append_note(&note.id, "Entry A", None)
        .unwrap()
        .op
        .unwrap();
    let _op_b = v
        .append_note(&note.id, "Entry B", None)
        .unwrap()
        .op
        .unwrap();

    // Attempting to undo A directly must refuse instead of wiping Entry B.
    let err = v.undo(Some(&op_a)).unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "got {err:?}");
    let body = v.find_note(&note.id).unwrap().body().to_string();
    assert!(body.contains("Entry A"));
    assert!(body.contains("Entry B"));

    // Undoing B first, then A, succeeds cleanly.
    v.undo(None).unwrap();
    let body = v.find_note(&note.id).unwrap().body().to_string();
    assert!(body.contains("Entry A"));
    assert!(!body.contains("Entry B"));

    v.undo(Some(&op_a)).unwrap();
    let body = v.find_note(&note.id).unwrap().body().to_string();
    assert!(!body.contains("Entry A"));
}

#[test]
fn edit_a_then_unrelated_edit_b_allows_undo_a_and_preserves_b() {
    let (_tmp, v) = vault();
    let note_a = v
        .add_note(NewNote {
            title: Some("Note A".into()),
            body: "Alpha.".into(),
            ..NewNote::default()
        })
        .unwrap();
    let note_b = v
        .add_note(NewNote {
            title: Some("Note B".into()),
            body: "Beta.".into(),
            ..NewNote::default()
        })
        .unwrap();

    let op_a = v
        .append_note(&note_a.id, "Change A", None)
        .unwrap()
        .op
        .unwrap();
    v.append_note(&note_b.id, "Change B", None).unwrap();

    // Undoing A succeeds because B touched a different file.
    v.undo(Some(&op_a)).unwrap();
    assert!(!v.find_note(&note_a.id).unwrap().body().contains("Change A"));
    assert!(v.find_note(&note_b.id).unwrap().body().contains("Change B"));
}

#[test]
fn external_modification_blocks_undo_and_preserves_external_work() {
    let (_tmp, v) = vault();
    let note = v
        .add_note(NewNote {
            title: Some("External edit".into()),
            body: "Start.".into(),
            ..NewNote::default()
        })
        .unwrap();
    let op = v
        .append_note(&note.id, "Inline edit", None)
        .unwrap()
        .op
        .unwrap();

    // User edits the file outside Inline.
    let mut raw = fs::read_to_string(&note.path).unwrap();
    raw.push_str("\nHandwritten note from editor.\n");
    fs::write(&note.path, &raw).unwrap();

    let err = v.undo(Some(&op)).unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "got {err:?}");
    assert!(
        err.to_string().contains("modified externally"),
        "clear message: {err}"
    );
    assert_eq!(fs::read_to_string(&note.path).unwrap(), raw);
}

#[test]
fn creation_followed_by_modification_refuses_undo_of_creation() {
    let (_tmp, v) = vault();
    let created = v
        .add_note(NewNote {
            title: Some("Created".into()),
            body: "V1.".into(),
            ..NewNote::default()
        })
        .unwrap();
    let create_op = created.op.clone().unwrap();
    v.append_note(&created.id, "V2 addition.", None).unwrap();

    let err = v.undo(Some(&create_op)).unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "got {err:?}");
    assert!(Path::new(&created.path).is_file());
    assert!(
        v.find_note(&created.id)
            .unwrap()
            .body()
            .contains("V2 addition.")
    );
}

#[test]
fn deletion_followed_by_recreation_at_same_path_refuses_undo_of_deletion() {
    let (_tmp, v) = vault();
    let rule = v
        .add_rule(AddRule {
            profile: "ui".into(),
            level: Level::Avoid,
            text: "Avoid flashing borders.".into(),
            why: None,
            user_said: Some("no flashing borders".into()),
            screenshot: None,
        })
        .unwrap();
    let path = rule.path.clone();
    let removed = v.remove_item(&rule.id).unwrap();
    assert!(!Path::new(&path).exists());

    // Recreate a new file at the exact same path.
    fs::write(
        &path,
        "---\nid: 01NEWFILE00000000000000000\nlevel: avoid\n---\nBrand new rule at same path.\n",
    )
    .unwrap();

    let err = v.undo(removed.op.as_deref()).unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "got {err:?}");
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("Brand new rule at same path.")
    );
}

#[test]
fn sequential_undo_and_redo_and_multi_file_preflight_validation() {
    let (tmp, v) = vault();
    let shot = tmp.path().join("shot.png");
    fs::write(&shot, PNG).unwrap();
    let saved = v
        .add_rule(AddRule {
            profile: "ui".into(),
            level: Level::Avoid,
            text: "Multi file rule.".into(),
            why: None,
            user_said: Some("multi file".into()),
            screenshot: Some(ImageInput::Path(shot)),
        })
        .unwrap();
    let shot_id = saved.screenshot.clone().unwrap();

    // Move rule + screenshot from ui to main (multi-file op: 4 file changes).
    let moved = v.move_item(&saved.id, "main").unwrap();
    assert_eq!(v.find_item(&saved.id).unwrap().profile, "main");
    assert_eq!(v.find_item(&shot_id).unwrap().profile, "main");

    // Sequential undo -> back in ui; redo -> back in main.
    let u1 = v.undo(moved.op.as_deref()).unwrap();
    assert_eq!(v.find_item(&saved.id).unwrap().profile, "ui");
    assert_eq!(v.find_item(&shot_id).unwrap().profile, "ui");

    let r1 = v.undo(Some(&u1.op)).unwrap();
    assert_eq!(v.find_item(&saved.id).unwrap().profile, "main");
    assert_eq!(v.find_item(&shot_id).unwrap().profile, "main");

    // Modify ONLY the moved rule file externally; attempting to undo the move must
    // fail pre-flight validation WITHOUT touching the screenshot files either!
    let moved_rule_path = v.item_file_path(&v.find_item(&saved.id).unwrap());
    let moved_shot_path = v.item_file_path(&v.find_item(&shot_id).unwrap());
    let mut raw = fs::read_to_string(&moved_rule_path).unwrap();
    raw.push_str("External edit.\n");
    fs::write(&moved_rule_path, &raw).unwrap();

    let err = v.undo(Some(&r1.op)).unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "got {err:?}");
    assert!(moved_rule_path.is_file(), "rule stays intact");
    assert!(
        moved_shot_path.is_file(),
        "screenshot must not be partially moved back"
    );
}

#[test]
fn journal_recovery_rolls_back_interrupted_op_is_idempotent_and_preserves_newer_work() {
    let (tmp, v) = vault();
    let existing = v
        .add_note(NewNote {
            title: Some("Existing".into()),
            body: "Clean state.".into(),
            ..NewNote::default()
        })
        .unwrap();
    let existing_rel = v.find_note(&existing.id).unwrap().rel;
    let existing_orig = fs::read(&existing.path).unwrap();

    // Case 1: Simulate a crash halfway through a 2-file op (1 modified file + 1 newly created file,
    // no entry in log.jsonl).
    let op1 = "01CRASHED00000000000000001";
    let hist1 = tmp.path().join(".inline/history").join(op1);
    fs::create_dir_all(hist1.join("notes")).unwrap();
    fs::write(hist1.join(&existing_rel), &existing_orig).unwrap();

    let corrupted_bytes = b"---partial overwrite---".to_vec();
    fs::write(&existing.path, &corrupted_bytes).unwrap();
    let created_rel = "notes/partial-new.md";
    let created_path = tmp.path().join(created_rel);
    let created_bytes = b"---\nid: 01PARTIAL\n---\nhalf written\n".to_vec();
    fs::write(&created_path, &created_bytes).unwrap();

    // Compute exact SHA-256 via committing/inspecting or using inline_core's FileChange format
    // — we write a real .pending.json with real sha256 hashes from a helper.
    let h_before = sha256_of(&existing_orig);
    let h_after1 = sha256_of(&corrupted_bytes);
    let h_after2 = sha256_of(&created_bytes);
    let pending_json = serde_json::json!({
        "op": op1,
        "action": "test_crash",
        "time": "2026-12-13T00:00:00Z",
        "files": [
            {
                "path": existing_rel,
                "existed": true,
                "before_sha256": h_before,
                "after_sha256": h_after1,
                "deleted": false
            },
            {
                "path": created_rel,
                "existed": false,
                "before_sha256": null,
                "after_sha256": h_after2,
                "deleted": false
            }
        ]
    });
    fs::write(
        hist1.join(".pending.json"),
        serde_json::to_vec(&pending_json).unwrap(),
    )
    .unwrap();

    // First recovery rolls back both files cleanly.
    let rep = v.recover_interrupted().unwrap();
    assert_eq!(rep.rolled_back, 1);
    assert_eq!(rep.skipped_conflicts, 0);
    assert_eq!(fs::read(&existing.path).unwrap(), existing_orig);
    assert!(!created_path.exists());
    assert!(!hist1.join(".pending.json").exists());

    // Repeating recovery is safe and does nothing.
    assert_eq!(v.recover_interrupted().unwrap(), RecoveryReport::default());

    // Case 2: Crash AFTER log entry committed (marker still present) -> finalize without rollback!
    let committed_note = v
        .add_note(NewNote {
            title: Some("Already committed".into()),
            body: "Must survive recovery.".into(),
            ..NewNote::default()
        })
        .unwrap();
    let committed_op = committed_note.op.clone().unwrap();
    let hist2 = tmp.path().join(".inline/history").join(&committed_op);
    fs::create_dir_all(&hist2).unwrap();
    let stale_marker = serde_json::json!({
        "op": committed_op,
        "action": "add_note",
        "time": "2026-12-13T00:00:00Z",
        "files": [{
            "path": v.find_note(&committed_note.id).unwrap().rel,
            "existed": false,
            "after_sha256": sha256_of(&fs::read(&committed_note.path).unwrap()),
            "deleted": false
        }]
    });
    fs::write(
        hist2.join(".pending.json"),
        serde_json::to_vec(&stale_marker).unwrap(),
    )
    .unwrap();
    let rep2 = v.recover_interrupted().unwrap();
    assert_eq!(rep2.finalized, 1);
    assert_eq!(rep2.rolled_back, 0);
    assert!(Path::new(&committed_note.path).is_file());
    assert!(!hist2.join(".pending.json").exists());

    // Case 3: Interrupted op followed by newer external edit -> NEVER overwrites newer work!
    let op3 = "01CRASHED00000000000000003";
    let hist3 = tmp.path().join(".inline/history").join(op3);
    fs::create_dir_all(hist3.join("notes")).unwrap();
    fs::write(hist3.join(&existing_rel), &existing_orig).unwrap();
    let newer_bytes = b"Newer work written by user after crash!".to_vec();
    fs::write(&existing.path, &newer_bytes).unwrap();
    let pending3 = serde_json::json!({
        "op": op3,
        "action": "test_crash_conflict",
        "time": "2026-12-13T00:00:00Z",
        "files": [{
            "path": existing_rel,
            "existed": true,
            "before_sha256": sha256_of(&existing_orig),
            "after_sha256": sha256_of(b"some other interrupted bytes"),
            "deleted": false
        }]
    });
    fs::write(
        hist3.join(".pending.json"),
        serde_json::to_vec(&pending3).unwrap(),
    )
    .unwrap();

    let rep3 = v.recover_interrupted().unwrap();
    assert_eq!(rep3.skipped_conflicts, 1);
    assert_eq!(rep3.rolled_back, 0);
    assert!(!rep3.warnings.is_empty());
    assert_eq!(
        fs::read(&existing.path).unwrap(),
        newer_bytes,
        "newer work must never be overwritten by recovery"
    );
    assert!(hist3.join(".unresolved.json").is_file());
    assert!(!hist3.join(".pending.json").exists());
}

#[test]
fn checked_note_part_edit_detects_shift_and_concurrent_modifications_while_allowing_unrelated_appends()
 {
    let (_tmp, v) = vault();
    let note = v
        .add_note(NewNote {
            title: Some("Editing target".into()),
            body: "Opening paragraph.".into(),
            ..NewNote::default()
        })
        .unwrap();
    v.append_note(&note.id, "Entry one.", None).unwrap();
    v.append_note(&note.id, "Entry two.", None).unwrap();

    let before = v.find_note(&note.id).unwrap();
    let parts = v.note_parts(&before);
    assert_eq!(parts.len(), 3);
    let target =
        inline_core::NotePartEdit::capture(parts.iter().map(inline_core::NotePart::edit_key), 2)
            .unwrap();
    let target_text = parts[2].text.clone();
    assert_eq!(target_text, "Entry two.");

    // 1. Unrelated external append at the end: editing part 2 still matches its expected
    // timestamp and text, succeeds, and preserves the external addition!
    v.append_note(&note.id, "Entry three from elsewhere.", None)
        .unwrap();
    v.edit_note_part_checked(&note.id, 2, &target, "Entry two revised.")
        .unwrap();
    let after_ok = v.find_note(&note.id).unwrap();
    let parts_ok = v.note_parts(&after_ok);
    assert_eq!(parts_ok.len(), 4);
    assert_eq!(parts_ok[2].text, "Entry two revised.");
    assert_eq!(parts_ok[3].text, "Entry three from elsewhere.");

    // 2. Remove an earlier entry (entry one, index 1) externally while the editor still
    // holds index 2 ("Entry two revised."). Now index 2 is "Entry three from elsewhere.".
    // Checked edit must REFUSE instead of overwriting Entry three!
    let raw = fs::read_to_string(&note.path).unwrap();
    let heading_one = parts_ok[1]
        .at
        .as_deref()
        .unwrap()
        .replace('T', " ")
        .trim_end_matches('Z')
        .to_string();
    let heading_one = &heading_one[..16]; // YYYY-MM-DD HH:MM
    let entry_one_block = format!("\n\n## {heading_one} UTC\nEntry one.");
    assert!(raw.contains(&entry_one_block), "raw:\n{raw}");
    let removed_one = raw.replacen(&entry_one_block, "", 1);
    fs::write(&note.path, &removed_one).unwrap();
    let shifted_note = v.find_note(&note.id).unwrap();
    let shifted_parts = v.note_parts(&shifted_note);
    assert_eq!(shifted_parts.len(), 3);
    assert_eq!(shifted_parts[2].text, "Entry three from elsewhere.");

    let err = v
        .edit_note_part_checked(
            &note.id,
            2,
            &inline_core::NotePartEdit::capture(
                parts_ok.iter().map(inline_core::NotePart::edit_key),
                2,
            )
            .unwrap(),
            "User draft that must not hit Entry three.",
        )
        .unwrap_err();
    assert!(
        matches!(err, Error::Conflict(_)),
        "expected Conflict, got {err:?}"
    );
    let after_shift = v.find_note(&note.id).unwrap();
    assert!(
        after_shift.body().contains("Entry three from elsewhere."),
        "shifted entry must remain untouched"
    );
    assert!(
        !after_shift
            .body()
            .contains("User draft that must not hit Entry three."),
        "conflicting draft must not be written"
    );

    // 3. Modify the same entry externally while editing it -> Conflict, external edit survives.
    let current = v.find_note(&note.id).unwrap();
    let p0 = inline_core::NotePartEdit::capture(
        v.note_parts(&current)
            .iter()
            .map(inline_core::NotePart::edit_key),
        0,
    )
    .unwrap();
    v.edit_note_part(&note.id, 0, "Opening paragraph updated externally.")
        .unwrap();
    let err2 = v
        .edit_note_part_checked(&note.id, 0, &p0, "My stale edit.")
        .unwrap_err();
    assert!(matches!(err2, Error::Conflict(_)), "got {err2:?}");
    let after_ext = v.find_note(&note.id).unwrap();
    assert_eq!(
        v.note_parts(&after_ext)[0].text,
        "Opening paragraph updated externally."
    );

    // 4. Title conflict detection.
    v.set_note_title(&note.id, "Renamed externally").unwrap();
    let err3 = v
        .set_note_title_checked(&note.id, "Editing target", "My stale title")
        .unwrap_err();
    assert!(matches!(err3, Error::Conflict(_)), "got {err3:?}");
    assert_eq!(v.find_note(&note.id).unwrap().title(), "Renamed externally");
}

#[test]
fn checked_profile_bullet_when_and_item_edits_refuse_conflicts() {
    let (_tmp, v) = vault();
    let main_path = v.root().join("profiles/main/profile.md");
    let raw = fs::read_to_string(&main_path).unwrap();
    let with_bullets = format!(
        "{}\n## Communication\n- First bullet.\n- Second bullet.\n- Third bullet.\n",
        raw.trim_end()
    );
    fs::write(&main_path, with_bullets).unwrap();

    // External edit removes the first bullet so index 1 shifts from "Second bullet." to "Third bullet.".
    let shifted = fs::read_to_string(&main_path)
        .unwrap()
        .replace("- First bullet.\n", "");
    fs::write(&main_path, shifted).unwrap();

    let err = v
        .edit_profile_bullet_checked(
            "main",
            "Communication",
            1,
            "Second bullet.",
            Some("Updated second bullet."),
        )
        .unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "got {err:?}");
    let disk = fs::read_to_string(&main_path).unwrap();
    assert!(
        disk.contains("- Third bullet."),
        "shifted bullet must stay intact"
    );
    assert!(!disk.contains("Updated second bullet."));

    // Checked edit succeeds when expected text matches the current bullet at index 1.
    v.edit_profile_bullet_checked(
        "main",
        "Communication",
        1,
        "Third bullet.",
        Some("Third bullet refined."),
    )
    .unwrap();
    assert!(
        fs::read_to_string(&main_path)
            .unwrap()
            .contains("- Third bullet refined.")
    );

    // Checked profile `when` edit detects external changes.
    let current_when = v.load("main").unwrap().when();
    v.edit_profile_when("main", "External when description.")
        .unwrap();
    let err_when = v
        .edit_profile_when_checked("main", &current_when, "Stale when edit.")
        .unwrap_err();
    assert!(matches!(err_when, Error::Conflict(_)), "got {err_when:?}");
    assert_eq!(v.load("main").unwrap().when(), "External when description.");

    // Checked rule item edit detects external changes.
    let rule = v
        .add_rule(AddRule {
            profile: "ui".into(),
            level: Level::Prefer,
            text: "Original rule text.".into(),
            why: None,
            user_said: Some("original".into()),
            screenshot: None,
        })
        .unwrap();
    v.edit_item(&rule.id, "Externally updated rule.").unwrap();
    let err_item = v
        .edit_item_checked(&rule.id, "Original rule text.", "Stale UI edit.")
        .unwrap_err();
    assert!(matches!(err_item, Error::Conflict(_)), "got {err_item:?}");
    assert_eq!(
        v.find_item(&rule.id).unwrap().doc.body.trim(),
        "Externally updated rule."
    );
}

#[test]
fn notes_meta_cache_tracks_external_edits_deletions_and_corruption() {
    let (tmp, v) = vault();
    let notes_dir = tmp.path().join("notes");
    fs::create_dir_all(&notes_dir).unwrap();
    // Write 70 notes directly so the disposable .inline/notes-meta.tsv cache activates (>= 64 notes).
    for i in 0..70 {
        let id = format!("01M9RCACHE0000000000000{i:03}");
        let body = format!(
            "---\nid: {id}\ntitle: Cached note {i}\ncreated: 2026-12-01T00:00:00Z\n---\nBody {i}.\n"
        );
        fs::write(notes_dir.join(format!("note-{i:03}.md")), body).unwrap();
    }
    assert!(
        v.letters_for(&[inline_core::Target::Profile("main".into())])
            .is_empty()
    );
    let cache_path = tmp.path().join(".inline/notes-meta.tsv");
    assert!(
        cache_path.is_file(),
        "notes-meta cache should be created for >= 64 notes"
    );

    // 1. External in-place edit converts note-042 into a waiting letter (changes file size & mtime).
    let target_file = notes_dir.join("note-042.md");
    fs::write(
        &target_file,
        "---\nid: 01M9RCACHE0000000000000042\ntitle: Live letter\nfor: agents\nabout: profile:main\ncreated: 2026-12-01T00:00:00Z\n---\nRead me now.\n",
    )
    .unwrap();
    let letters = v.letters_for(&[inline_core::Target::Profile("main".into())]);
    assert_eq!(letters.len(), 1);
    assert_eq!(letters[0].id, "01M9RCACHE0000000000000042");

    // 2. Corrupt the cache file -> self-heals cleanly without losing the letter.
    fs::write(&cache_path, "corrupted garbage\nnot\ta\tvalid\tcache\n").unwrap();
    let letters2 = v.letters_for(&[inline_core::Target::Profile("main".into())]);
    assert_eq!(letters2.len(), 1);
    assert_eq!(letters2[0].id, "01M9RCACHE0000000000000042");

    // 3. Delete the letter file externally -> disappears immediately.
    fs::remove_file(&target_file).unwrap();
    assert!(
        v.letters_for(&[inline_core::Target::Profile("main".into())])
            .is_empty()
    );
}

fn sha256_of(bytes: &[u8]) -> String {
    // Reuse inline-core's logged hash by committing a temp vault write? No, compute via
    // a tiny pure-Rust SHA-256 test helper? Even simpler: let's add sha2 or compute directly.
    // Wait: sha2 is a direct dependency of inline-core; let's use a 4-line call or check log.
    // Actually we can compute SHA-256 directly in the test with a tiny helper or add sha2 to dev-deps?
    // Wait: sha2 is already in workspace Cargo.toml! Let's check if inline-core exposes anything or use sha2 directly.
    // Actually let's use sha2 in dev-dependencies of inline-core (it's already in [dependencies]!).
    use sha2::{Digest, Sha256};
    let d = Sha256::digest(bytes);
    let mut s = String::with_capacity(64);
    for b in d {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

#[test]
fn startup_repairs_unlogged_seed_at_each_interruption_point() {
    let (fixture, v) = vault();
    let seed = v
        .log_entries()
        .unwrap()
        .into_iter()
        .find(|e| e.action == "seed")
        .unwrap();
    let op = seed.op.as_deref().unwrap();
    for count in [0, 3, seed.files.len()] {
        let interrupted = tempfile::tempdir().unwrap();
        let root = interrupted.path();
        let marker = root.join(".inline/history").join(op).join(".pending.json");
        let pending =
            serde_json::json!({"op": op, "action": "seed", "time": seed.time, "files": seed.files});
        fs::create_dir_all(marker.parent().unwrap()).unwrap();
        fs::write(&marker, serde_json::to_vec(&pending).unwrap()).unwrap();
        fs::create_dir_all(root.join("profiles/main")).unwrap();
        for change in &seed.files[..count] {
            let dest = root.join(&change.path);
            fs::create_dir_all(dest.parent().unwrap()).unwrap();
            fs::copy(fixture.path().join(&change.path), dest).unwrap();
        }

        for _ in 0..2 {
            let opened = Vault::open(root).unwrap();
            assert_eq!(opened.profile_names().unwrap(), v.profile_names().unwrap());
            assert_eq!(
                opened.load("main").unwrap().rules.len(),
                v.load("main").unwrap().rules.len()
            );
            let entries = opened.log_entries().unwrap();
            assert_eq!(entries.iter().filter(|e| e.action == "seed").count(), 1);
            assert_ne!(entries[0].op.as_deref(), Some(op));
            assert!(!marker.exists());
        }
    }
}

#[test]
fn startup_preserves_a_preexisting_custom_vault_without_seed_log() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("profiles/custom/profile.md");
    let custom = "---\ntitle: Custom profile\ncustom_field: keep\n---\nA custom body.\n";
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, custom).unwrap();
    for _ in 0..2 {
        let opened = Vault::open(tmp.path()).unwrap();
        assert_eq!(opened.profile_names().unwrap(), ["custom"]);
        assert_eq!(fs::read_to_string(&path).unwrap(), custom);
        assert!(opened.log_entries().unwrap().is_empty());
    }
}

#[test]
fn legacy_undo_preserves_external_changes_and_restores_proven_deletions() {
    for (action, changes, should_undo) in [
        ("add_note", vec![("notes/file.md", false, true)], false),
        (
            "edit_item",
            vec![("profiles/ui/rules/file.md", true, true)],
            false,
        ),
        (
            "edit_item",
            vec![("profiles/ui/rules/file.md", true, false)],
            false,
        ),
        (
            "discard",
            vec![("profiles/ui/rules/file.md", true, true)],
            false,
        ),
        (
            "discard",
            vec![("profiles/ui/rules/file.md", true, false)],
            true,
        ),
        (
            "remove",
            vec![("profiles/ui/profile.md", true, false)],
            false,
        ),
        (
            "move",
            vec![
                ("profiles/ui/rules/file.md", true, false),
                ("profiles/main/rules/file.md", false, true),
            ],
            false,
        ),
        (
            "move",
            vec![
                ("profiles/ui/rules/file.md", true, false),
                ("profiles/main/rules/file.md", false, false),
            ],
            true,
        ),
        (
            "discard",
            vec![
                ("profiles/ui/rules/file.md", true, true),
                ("profiles/ui/references/file.png", true, false),
            ],
            false,
        ),
        (
            "discard",
            vec![
                ("profiles/ui/rules/file.md", true, false),
                ("profiles/ui/references/file.png", true, false),
            ],
            true,
        ),
    ] {
        let (tmp, v) = vault();
        let op = "01LEGACY000000000000000000";
        let history = tmp.path().join(".inline/history").join(op);
        let mut files = Vec::new();
        for &(rel, existed, now_present) in &changes {
            files.push(serde_json::json!({"path": rel, "existed": existed}));
            let path = tmp.path().join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            if now_present {
                fs::write(&path, "newer external work").unwrap();
            } else if path.exists() {
                fs::remove_file(&path).unwrap();
            }
            if existed {
                let backup = history.join(rel);
                fs::create_dir_all(backup.parent().unwrap()).unwrap();
                fs::write(backup, "history before legacy operation").unwrap();
            }
        }
        let legacy = serde_json::json!({"op": op, "action": action, "time": "2026-12-12T00:00:00Z", "agent": "cli", "files": files});
        let log = tmp.path().join(".inline/log.jsonl");
        let mut log_bytes = fs::read(&log).unwrap();
        log_bytes.extend_from_slice(format!("{legacy}\n").as_bytes());
        fs::write(&log, &log_bytes).unwrap();

        let result = v.clone().with_agent("app").undo(Some(op));
        if should_undo {
            assert!(result.is_ok(), "{action} {changes:?}: {result:?}");
        } else {
            let err = result.unwrap_err();
            assert!(matches!(err, Error::Conflict(_)), "{err:?}");
            assert!(
                err.to_string()
                    .contains("history/{op}".replace("{op}", op).as_str())
            );
            assert_eq!(fs::read(&log).unwrap(), log_bytes);
        }
        for &(rel, existed, now_present) in &changes {
            let path = tmp.path().join(rel);
            if now_present {
                assert_eq!(fs::read_to_string(path).unwrap(), "newer external work");
            } else if should_undo && existed {
                assert_eq!(
                    fs::read_to_string(path).unwrap(),
                    "history before legacy operation"
                );
            } else {
                assert!(!path.exists());
            }
            if existed {
                assert_eq!(
                    fs::read_to_string(history.join(rel)).unwrap(),
                    "history before legacy operation"
                );
            }
        }
    }
}
