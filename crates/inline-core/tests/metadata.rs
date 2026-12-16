use std::fs;
use std::path::Path;

use inline_core::{Doc, Error, Note, NoteFilter, Target, Vault};

const SHARED_ID: &str = "SHARED-METADATA";
const FLOW_ID: &str = "FLOW-LETTER";

fn notes_from_disk(root: &Path) -> Vec<Note> {
    let mut notes: Vec<_> = fs::read_dir(root.join("notes"))
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_type().unwrap().is_file())
        .filter_map(|entry| {
            let filename = entry.file_name().into_string().unwrap();
            let stem = filename.strip_suffix(".md")?;
            if stem.starts_with('.') {
                return None;
            }
            let rel = format!("notes/{filename}");
            let doc = Doc::parse(&fs::read_to_string(entry.path()).unwrap()).unwrap();
            Some(Note {
                id: doc.get_str("id").unwrap_or_else(|| rel.clone()),
                name: stem.to_string(),
                rel,
                doc,
            })
        })
        .collect();
    notes.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.rel.cmp(&b.rel)));
    notes
}

fn ids(notes: &[Note]) -> Vec<&str> {
    notes.iter().map(|note| note.id.as_str()).collect()
}

fn check_parity(vault: &Vault) {
    let all = notes_from_disk(vault.root());
    let target = Target::Profile("main".into());
    let reference = |keep: &dyn Fn(&Note) -> bool| {
        all.iter()
            .filter(|note| keep(note))
            .map(|note| note.id.clone())
            .collect::<Vec<_>>()
    };
    let listed = |filter| {
        vault
            .note_list(filter)
            .into_iter()
            .map(|note| note.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        listed(NoteFilter::Letters),
        reference(&|note| !note.is_archived() && note.is_letter())
    );
    assert_eq!(
        listed(NoteFilter::Shared),
        reference(&|note| !note.is_archived() && note.is_shared())
    );
    assert_eq!(
        listed(NoteFilter::Archived),
        reference(&|note| note.is_archived())
    );
    assert_eq!(
        ids(&vault.notes_about(&target)),
        reference(&|note| !note.is_archived() && note.about().as_ref() == Some(&target))
    );
    assert_eq!(
        vault
            .notes_due_on("2026-12-14")
            .into_iter()
            .map(|note| note.id)
            .collect::<Vec<_>>(),
        reference(&|note| !note.is_archived()
            && note
                .remind()
                .is_some_and(|date| date.as_str() <= "2026-12-14"))
    );
    assert_eq!(
        vault.start().unwrap().letters,
        reference(&|note| note.is_waiting() && note.about().as_ref() == Some(&target))
    );
    let (proposed, due) = vault.note_attention("2026-12-14");
    assert_eq!(
        ids(&proposed),
        reference(&|note| !note.is_archived() && note.is_letter() && note.is_proposed())
    );
    assert_eq!(
        due.into_iter().map(|note| note.id).collect::<Vec<_>>(),
        reference(&|note| !note.is_archived()
            && note
                .remind()
                .is_some_and(|date| date.as_str() <= "2026-12-14"))
    );
    // One common search term in the small fixture set. Sort IDs to compare
    // membership independently of the ranking implementation and tie-breakers.
    let mut hits: Vec<_> = vault
        .search("marmotproof", None)
        .unwrap()
        .into_iter()
        .filter_map(|hit| hit.id)
        .collect();
    hits.sort();
    assert_eq!(
        hits,
        reference(&|note| note.agents_see() && note.body().contains("marmotproof"))
    );
}

fn populate(root: &Path) {
    for (name, raw) in [
        (
            "flow",
            "---\n{id: FLOW-LETTER, title: Flow letter, for: agents, about: 'profile : main', unknown: {nested: [1, true]}}\n---\nmarmotproof on a flow mapping.\n",
        ),
        (
            "indented",
            "\u{feff}---\r\n  'id': INDENTED-ID # inline comment\r\n  'share': 'agents'\r\n  'about': 'profile : main'\r\n  'remind': '2026-12-01'\r\n---\r\nmarmotproof in indented frontmatter.\r\n",
        ),
        (
            "quoted",
            "---\n\"id\": \"SHARED-METADATA\" # comment\n\"sh\\u0061re\": true\nabout: \"pr\\u006ffile: main\"\n---\nmarmotproof on escaped YAML.\n",
        ),
        (
            "fallback",
            "---\nshare: agents\n---\nmarmotproof with a fallback id.\n",
        ),
        (
            "plain",
            "\u{feff}marmotproof in private plain Markdown.\r\n",
        ),
        (
            "proposed",
            "---\n{id: PROPOSED-ID, for: agents, share: true, status: proposed, about: 'profile:main'}\n---\nmarmotproof proposed letter.\n",
        ),
        (
            "archived",
            "---\n  id: ARCHIVED-ID\n  archived: true\n  share: agents\n---\nmarmotproof archived letter.\n",
        ),
    ] {
        fs::write(root.join("notes").join(format!("{name}.md")), raw).unwrap();
    }
}

#[test]
fn metadata_queries_match_full_yaml_in_small_and_large_vaults() {
    for fillers in [0, 64] {
        let tmp = tempfile::tempdir().unwrap();
        let vault = Vault::open(tmp.path()).unwrap();
        let root = vault.root();
        fs::create_dir_all(root.join("notes")).unwrap();
        populate(root);
        for n in 0..fillers {
            fs::write(
                root.join(format!("notes/filler-{n}.md")),
                "Private filler.\n",
            )
            .unwrap();
        }
        let cache = root.join(".inline/notes-meta.tsv");
        assert!(!cache.exists());
        check_parity(&vault);
        assert_eq!(cache.exists(), fillers > 0);
        check_parity(&vault);
        assert!(vault.load_profile("main").unwrap().contains("Flow letter"));
        assert!(vault.get(SHARED_ID).unwrap().text.contains("escaped YAML"));
        assert!(
            vault
                .get("notes/fallback.md")
                .unwrap()
                .text
                .contains("fallback id")
        );
        for hidden in ["notes/plain.md", "PROPOSED-ID", "ARCHIVED-ID"] {
            assert!(
                matches!(vault.get(hidden), Err(Error::NotFound(_))),
                "{hidden}"
            );
        }
        assert_eq!(
            vault.find_note(FLOW_ID).unwrap().doc.meta.get("unknown"),
            notes_from_disk(root)
                .iter()
                .find(|note| note.id == FLOW_ID)
                .unwrap()
                .doc
                .meta
                .get("unknown")
        );

        // Edit in place, add and remove files, and atomically replace one file.
        fs::write(root.join("notes/indented.md"), "Now private.\n").unwrap();
        fs::remove_file(root.join("notes/quoted.md")).unwrap();
        let replacement = root.join("notes/.swap");
        fs::write(
            &replacement,
            "---\nshare: true\n---\nmarmotproof in a replacement file with no id.\n",
        )
        .unwrap();
        fs::rename(replacement, root.join("notes/plain.md")).unwrap();
        fs::write(
            root.join("notes/external.md"),
            "---\n{id: NEW-SHARED, share: true}\n---\nmarmotproof in a new file.\n",
        )
        .unwrap();
        check_parity(&vault);
        check_parity(&vault);

        if fillers > 0 {
            // Damage a cache row without changing its shape. Flags are used to
            // exclude notes before their Markdown is parsed.
            let raw = fs::read_to_string(&cache).unwrap();
            let damaged = raw
                .lines()
                .map(|line| {
                    if line.starts_with("flow\t") {
                        let mut columns: Vec<_> = line.split('\t').collect();
                        columns[2] = "0";
                        columns.join("\t")
                    } else {
                        line.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
                + "\n";
            assert_ne!(damaged, raw);
            fs::write(&cache, damaged).unwrap();
            check_parity(&vault);
            fs::remove_file(&cache).unwrap();
            check_parity(&vault);
        }
    }
}

#[test]
fn handwritten_references_support_fallback_ids_and_parsed_backlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = Vault::open(tmp.path()).unwrap();
    let root = vault.root();
    fs::create_dir_all(root.join("profiles/main/references")).unwrap();
    let plain_relative = "profiles/main/references/handwritten.md";
    let flow_relative = "profiles/main/references/flow.md";
    fs::write(root.join(plain_relative), "Handwritten reference.\n").unwrap();
    fs::write(
        root.join(flow_relative),
        format!(
            "\u{feff}---\r\n{{'id': \"\\u0045SCAPED-ID\", title: Flow backlink, \"l\\u0069nks\": ['id : {plain_relative}'], unknown: [a, b]}}\r\n---\r\nHandwritten body.\r\n"
        ),
    )
    .unwrap();

    let plain = vault.get(plain_relative).unwrap();
    assert_eq!(plain.id, plain_relative);
    assert!(
        plain.text.contains("Flow backlink links here"),
        "{}",
        plain.text
    );
    assert!(
        vault
            .get("ESCAPED-ID")
            .unwrap()
            .text
            .contains("Flow backlink")
    );
    vault
        .edit_item(plain_relative, "Updated reference")
        .unwrap();
    vault
        .edit_item("ESCAPED-ID", "Updated flow reference")
        .unwrap();
    let plain = Doc::parse(&fs::read_to_string(root.join(plain_relative)).unwrap()).unwrap();
    assert_eq!(plain.get_str("title").as_deref(), Some("Updated reference"));
    assert_eq!(plain.body, "Handwritten reference.\n");
    let flow = Doc::parse(&fs::read_to_string(root.join(flow_relative)).unwrap()).unwrap();
    assert_eq!(flow.get_list("unknown"), ["a", "b"]);
    assert_eq!(flow.body, "Handwritten body.\r\n");
}

#[test]
fn warmed_metadata_reads_same_size_edits_with_restored_mtime() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = Vault::open(tmp.path()).unwrap();
    let dir = tmp.path().join("notes");
    fs::create_dir_all(&dir).unwrap();
    for n in 0..64 {
        fs::write(dir.join(format!("filler-{n}.md")), "Private filler.").unwrap();
    }
    let letter = dir.join("restored-mtime.md");
    let hidden = "---\nid: TIMESTAMP-PROBE\ntitle: Timestamp probe\nfor: ignore\nabout: 'profile:main'\n---\nContents\n";
    let visible = hidden.replace("ignore", "agents");
    assert_eq!(hidden.len(), visible.len());
    fs::write(&letter, hidden).unwrap();
    assert!(vault.start().unwrap().letters.is_empty());
    assert!(tmp.path().join(".inline/notes-meta.tsv").is_file());
    let original_time = fs::metadata(&letter).unwrap().modified().unwrap();
    for (body, expected) in [(visible.as_str(), true), (hidden, false)] {
        fs::write(&letter, body).unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&letter)
            .unwrap()
            .set_modified(original_time)
            .unwrap();
        assert_eq!(
            fs::metadata(&letter).unwrap().modified().unwrap(),
            original_time
        );
        let reopened = Vault::open(tmp.path()).unwrap();
        assert_eq!(
            reopened.start().unwrap().letters == ["TIMESTAMP-PROBE"],
            expected
        );
    }
}

#[test]
fn read_batches_share_one_read_and_drop_it_on_writes() {
    for fillers in [0, 64] {
        let tmp = tempfile::tempdir().unwrap();
        let vault = Vault::open(tmp.path()).unwrap();
        let root = vault.root().to_path_buf();
        fs::create_dir_all(root.join("notes")).unwrap();
        populate(&root);
        for n in 0..fillers {
            fs::write(
                root.join(format!("notes/filler-{n}.md")),
                "Private filler.\n",
            )
            .unwrap();
        }
        {
            // Every lookup in a batch agrees with full YAML parsing.
            let _batch = vault.read_batch();
            check_parity(&vault);
            let nested = vault.read_batch();
            check_parity(&vault);
            drop(nested);
            assert!(vault.load_profile("main").unwrap().contains("Flow letter"));

            // A write inside the batch drops its snapshot, so the next lookup sees it.
            let saved = vault
                .add_note(inline_core::NewNote {
                    title: Some("Batch letter".into()),
                    body: "marmotproof written during a batch.".into(),
                    about: Some("profile:main".into()),
                    letter: true,
                    share: true,
                    remind: None,
                    image: None,
                })
                .unwrap();
            assert_eq!(vault.find_note(&saved.id).unwrap().id, saved.id);
            assert!(vault.load_profile("main").unwrap().contains("Batch letter"));
            check_parity(&vault);
        }

        // After the batch, an in-place edit with the same size and restored time is seen.
        let path = root.join("notes/flow.md");
        let before = fs::read_to_string(&path).unwrap();
        let stamp = fs::metadata(&path).unwrap().modified().unwrap();
        {
            let _batch = vault.read_batch();
            assert!(vault.load_profile("main").unwrap().contains("Flow letter"));
        }
        let edited = before.replace("Flow letter", "Flow lettex");
        assert_eq!(edited.len(), before.len());
        fs::write(&path, &edited).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        let _batch = vault.read_batch();
        let text = vault.load_profile("main").unwrap();
        assert!(text.contains("Flow lettex") && !text.contains("Flow letter"));
        check_parity(&vault);
    }
}

#[test]
fn batches_seeded_with_loaded_profiles_match_item_files() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = Vault::open(tmp.path()).unwrap();
    let root = vault.root().to_path_buf();
    fs::create_dir_all(root.join("profiles/main/references")).unwrap();
    let plain = "profiles/main/references/handwritten.md";
    fs::write(root.join(plain), "Handwritten reference.\n").unwrap();
    fs::write(
        root.join("profiles/main/references/flow.md"),
        format!("---\n{{id: FLOW-REF, title: Flow backlink, links: ['id:{plain}']}}\n---\nBody.\n"),
    )
    .unwrap();
    let listed = |v: &Vault| {
        let list = v.link_list(plain).unwrap();
        list.backlinks
            .iter()
            .map(|b| b.from.to_string())
            .collect::<Vec<_>>()
    };
    let unbatched = listed(&vault);
    assert_eq!(unbatched, ["id:FLOW-REF"]);
    let profiles: Vec<_> = vault
        .profile_names()
        .unwrap()
        .iter()
        .map(|name| vault.load(name).unwrap())
        .collect();
    {
        let _batch = vault.read_batch_with_profiles(&profiles);
        assert_eq!(listed(&vault), unbatched);
        assert_eq!(vault.get("FLOW-REF").unwrap().id, "FLOW-REF");
        // A write inside the batch drops the seeded items, so new links are seen.
        vault.add_link("FLOW-REF", "profile:main", None).unwrap();
        let linked = vault.link_list("profile:main").unwrap();
        assert_eq!(linked.backlinks.len(), 1, "{linked:?}");
    }
    assert_eq!(vault.link_list("profile:main").unwrap().backlinks.len(), 1);
}

/// A note written through a handle that stays open has no close record yet, and a second
/// write through the same handle may add no record at all. It is read again until closed.
#[test]
fn notes_still_open_for_writing_are_read_until_closed() {
    use std::io::{Seek, SeekFrom, Write};
    let tmp = tempfile::tempdir().unwrap();
    let vault = Vault::open(tmp.path()).unwrap();
    let dir = tmp.path().join("notes");
    fs::create_dir_all(&dir).unwrap();
    for n in 0..64 {
        fs::write(dir.join(format!("filler-{n}.md")), "Private filler.").unwrap();
    }
    let path = dir.join("open.md");
    let hidden = "---\nid: OPEN-PROBE\nfor: ignore\nabout: 'profile:main'\n---\nContents\n";
    let visible = hidden.replace("ignore", "agents");
    fs::write(&path, hidden).unwrap();
    assert!(vault.start().unwrap().letters.is_empty());

    let mut file = fs::File::options().write(true).open(&path).unwrap();
    let mut write = |text: &str| {
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(text.as_bytes()).unwrap();
        file.flush().unwrap();
    };
    write(&visible);
    assert_eq!(vault.start().unwrap().letters, ["OPEN-PROBE"]);
    write(hidden);
    assert!(vault.start().unwrap().letters.is_empty());
    write(&visible);
    drop(file);
    assert_eq!(vault.start().unwrap().letters, ["OPEN-PROBE"]);
    assert_eq!(vault.start().unwrap().letters, ["OPEN-PROBE"]);
}

/// Profile items stay parsed in memory between loads; edits are always seen, including
/// same-size edits with restored times and writes through a handle that stays open.
#[test]
fn loaded_items_follow_same_size_edits_and_open_writes() {
    use std::io::{Seek, SeekFrom, Write};
    let tmp = tempfile::tempdir().unwrap();
    let vault = Vault::open(tmp.path()).unwrap();
    let rules = tmp.path().join("profiles/ui/rules");
    fs::create_dir_all(&rules).unwrap();
    fs::write(
        tmp.path().join("profiles/ui/profile.md"),
        "---\ntitle: UI\nwhen: Interfaces.\n---\n",
    )
    .unwrap();
    for n in 0..70 {
        fs::write(
            rules.join(format!("filler-{n}.md")),
            format!("---\nid: FILLER-{n:03}\nlevel: prefer\n---\nPrefer filler {n}.\n"),
        )
        .unwrap();
    }
    let path = rules.join("probe.md");
    let text = |word: &str| format!("---\nid: ITEM-PROBE\nlevel: prefer\n---\nPrefer {word}.\n");
    fs::write(&path, text("amber")).unwrap();
    let body = |v: &Vault| {
        v.load("ui")
            .unwrap()
            .rules
            .iter()
            .find(|r| r.id == "ITEM-PROBE")
            .unwrap()
            .text()
    };
    assert_eq!(body(&vault), "Prefer amber.");
    assert_eq!(
        vault.find_item("ITEM-PROBE").unwrap().text(),
        "Prefer amber."
    );

    let time = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, text("ochre")).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    assert_eq!(body(&Vault::open(tmp.path()).unwrap()), "Prefer ochre.");
    assert_eq!(
        vault.find_item("ITEM-PROBE").unwrap().text(),
        "Prefer ochre."
    );

    let mut file = fs::File::options().write(true).open(&path).unwrap();
    let mut write = |word: &str| {
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(text(word).as_bytes()).unwrap();
        file.flush().unwrap();
    };
    write("slate");
    assert_eq!(body(&vault), "Prefer slate.");
    write("umber");
    assert_eq!(body(&vault), "Prefer umber.");
    drop(file);
    assert_eq!(body(&vault), "Prefer umber.");

    fs::remove_file(&path).unwrap();
    assert!(
        vault
            .load("ui")
            .unwrap()
            .rules
            .iter()
            .all(|r| r.id != "ITEM-PROBE")
    );
    assert!(vault.find_item("ITEM-PROBE").is_err());
}

/// The content mark tells notes-only changes from others, ignores reads (which only write
/// Inline's log), and sees same-size edits with restored times.
#[test]
fn content_marks_classify_changes_and_ignore_reads() {
    use inline_core::ContentChange;
    let tmp = tempfile::tempdir().unwrap();
    let vault = Vault::open(tmp.path())
        .unwrap()
        .with_git_env(Default::default());
    vault.start().unwrap();
    fs::create_dir_all(tmp.path().join("notes")).unwrap();
    let Some(mark) = vault.content_mark() else {
        // No change journal here: the desktop compares files instead.
        return;
    };
    let since = |m: &inline_core::ContentMark| vault.content_changes_since(&mut m.clone()).unwrap();
    vault.start().unwrap();
    vault.load_profile("ui").unwrap();
    vault.search("typography", None).unwrap();
    assert_eq!(since(&mark), ContentChange::Nothing);

    vault
        .add_note(inline_core::NewNote {
            body: "New note".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(since(&mark), ContentChange::NotesOnly);

    let mark = vault.content_mark().unwrap();
    let profile = vault.profile_file_path("ui").unwrap();
    let before = fs::read_to_string(&profile).unwrap();
    let time = fs::metadata(&profile).unwrap().modified().unwrap();
    let edited: String = before
        .chars()
        .map(|c| if c == 'a' { 'e' } else { c })
        .collect();
    assert_ne!(edited, before);
    assert_eq!(edited.len(), before.len());
    fs::write(&profile, edited).unwrap();
    fs::File::options()
        .write(true)
        .open(&profile)
        .unwrap()
        .set_modified(time)
        .unwrap();
    assert_eq!(since(&mark), ContentChange::Other);

    // A new folder under profiles, and a new projects folder, count as well.
    let mark = vault.content_mark().unwrap();
    fs::create_dir_all(tmp.path().join("profiles/new-one")).unwrap();
    assert_eq!(since(&mark), ContentChange::Other);
    let mark = vault.content_mark().unwrap();
    fs::create_dir_all(tmp.path().join("projects")).unwrap();
    assert_eq!(since(&mark), ContentChange::Other);
    let mut mark = vault.content_mark().unwrap();
    assert_eq!(since(&mark), ContentChange::Nothing);

    // Checking moves a quiet mark forward; a later change is still seen.
    let before = format!("{mark:?}");
    vault.start().unwrap();
    assert_eq!(
        vault.content_changes_since(&mut mark),
        Some(ContentChange::Nothing)
    );
    assert_ne!(format!("{mark:?}"), before);
    fs::write(tmp.path().join("projects/p.md"), "---\ntitle: P\n---\n").unwrap();
    assert_eq!(
        vault.content_changes_since(&mut mark),
        Some(ContentChange::Other)
    );
}
