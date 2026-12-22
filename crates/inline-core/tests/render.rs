//! Snapshots of the text agents receive. Update them only on purpose.

use std::fs;
use std::path::Path;

use inline_core::Vault;

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

/// A UI profile with rules at every level, a screenshot, a proposed rule,
/// a reference, a memory and a child profile, all with fixed ids.
fn fixture(root: &Path) {
    write(
        root,
        "profiles/main/profile.md",
        "---\ntitle: Main\nwhen: Every agent reads this first, every session.\n---\n## How to work\n- Do the smallest thing.\n",
    );
    write(
        root,
        "profiles/ui/profile.md",
        "---\ntitle: UI\nwhen: Building or changing any interface, visual design, CSS or mockup.\nbudget: 900\nlock: []\nnote_for_me: kept as is\n---\n## How to work\n- Mock in HTML first; get a yes on the feel before building for real.\n- Derive sizes from the type scale.\n\n## Skills\n- `frontend-design` for any mockup.\n\n## Ask first\n- Brand colours: don't invent them.\n",
    );
    write(
        root,
        "profiles/ui/rules/no-tall-pills.md",
        "---\nid: 01JF2C4DX9M3T8ZKQ0W6R2Y9VB\nlevel: avoid\nscreenshot: 01JF2C4E7Q8J5V0R6W3T1Y2K4M\nuser_said: \"I don't like how the tags look\"\nwhy: Tags read as buttons and the text becomes hard to read.\ncreated: 2026-12-10T19:02:11Z\nby: claude-code\n---\nControl height comes from the text size; no tall pills with small text inside.\n",
    );
    write(
        root,
        "profiles/ui/references/no-tall-pills.md",
        "---\nid: 01JF2C4E7Q8J5V0R6W3T1Y2K4M\ntitle: Screenshot for a dislike\nsummary: Control height comes from the text size\nimage: no-tall-pills.png\nrule: 01JF2C4DX9M3T8ZKQ0W6R2Y9VB\n---\n",
    );
    write(
        root,
        "profiles/ui/rules/calm-column.md",
        "---\nid: 01JF2B0000000000000000000A\nlevel: prefer\nuser_said: feels good\n---\nA calm, centred single reading column where details open in place.\n",
    );
    write(
        root,
        "profiles/ui/rules/small-text.md",
        "---\nid: 01JF2B0000000000000000000B\nlevel: never\n---\nText smaller than 12 px.\n",
    );
    write(
        root,
        "profiles/ui/rules/tokens.md",
        "---\nid: 01JF2B0000000000000000000C\nlevel: always\n---\nUse design tokens; no raw px or hex values in views.\n",
    );
    write(
        root,
        "profiles/ui/rules/agent-idea.md",
        "---\nid: 01JF2B0000000000000000000D\nlevel: prefer\nstatus: proposed\nby: codex\n---\nRound every corner to 12 px.\n",
    );
    write(
        root,
        "profiles/ui/references/mock.md",
        "---\nid: 01JF2A0000000000000000000R\ntitle: Approved Inline mock\nsummary: the calm single-column page\n---\nhttps://example.com/mock\n",
    );
    write(
        root,
        "profiles/ui/memory/scale.md",
        "---\nid: 01JF2A0000000000000000000M\n---\nThe user's main monitor runs at 150% scaling.\n",
    );
    write(
        root,
        "profiles/ui/roblox/profile.md",
        "---\ntitle: Roblox\nwhen: \"Roblox in-game UI: ScreenGui layout, scale versus offset, gamepad support.\"\n---\n",
    );
}

#[test]
fn main_from_seed() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_cwd(tmp.path());
    insta::assert_snapshot!("main_seeded", v.start().unwrap().text);
}

#[test]
fn ui_profile() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path());
    let v = Vault::open(tmp.path()).unwrap();
    let text = v.load_profile("ui").unwrap();
    assert!(
        !text.contains("Round every corner"),
        "proposed rules stay out"
    );
    insta::assert_snapshot!("ui_profile", text);
    insta::assert_snapshot!("ui_roblox_profile", v.load_profile("ui/roblox").unwrap());
}

#[test]
fn same_vault_same_bytes() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    fixture(a.path());
    fixture(b.path());
    // Touch b's files in another order: rendering must not depend on it.
    let rule = b.path().join("profiles/ui/rules/calm-column.md");
    let text = fs::read_to_string(&rule).unwrap();
    fs::remove_file(&rule).unwrap();
    fs::write(&rule, text).unwrap();
    let va = Vault::open(a.path()).unwrap();
    let vb = Vault::open(b.path()).unwrap();
    assert_eq!(
        va.load_profile("ui").unwrap(),
        vb.load_profile("ui").unwrap()
    );
    assert_eq!(
        va.load_profile("ui").unwrap(),
        va.load_profile("ui").unwrap()
    );
    assert_eq!(va.start().unwrap().text, vb.start().unwrap().text);
}

/// Letters come after Main and the project, and Main keeps its bytes. Private and
/// shared notes, and letters elsewhere, add nothing to start.
#[test]
fn letters_come_last() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("vault");
    let folder = tmp.path().join("app");
    fs::create_dir_all(&folder).unwrap();
    let seeded = Vault::open(tmp.path().join("plain"))
        .unwrap()
        .with_cwd(tmp.path());
    let main = seeded.start().unwrap().text;
    Vault::open(&root).unwrap();
    write(
        &root,
        "projects/app.md",
        &format!(
            "---\ntitle: App\npurpose: A test app.\nfolders:\n  - {}\ntests: cargo test\ndata: target/\n---\n",
            folder.display()
        ),
    );
    write(
        &root,
        "notes/finish-the-hotkey.md",
        "---\nid: 01JF3A0000000000000000000A\ntitle: Finish the hotkey\nabout: project:app\nfor: agents\ncreated: 2026-12-11T09:00:00Z\nby: cli\n---\nNext time you're here, finish the hotkey recorder.\n\n## 2026-12-11 10:00 UTC\nF13 should work too.\n",
    );
    write(
        &root,
        "notes/from-codex.md",
        "---\nid: 01JF3A0000000000000000000B\ntitle: Tests are slow\nabout: project:app\nfor: agents\nby: codex\n---\nRun only the core tests while iterating.\n",
    );
    write(
        &root,
        "notes/done.md",
        "---\nid: 01JF3A0000000000000000000C\nabout: project:app\nfor: agents\nacked_by: claude-code\nacked_at: 2026-12-11T12:00:00Z\n---\nAlready read.\n",
    );
    write(
        &root,
        "notes/private.md",
        "---\nid: 01JF3A0000000000000000000D\nabout: project:app\n---\nMy own thoughts.\n",
    );
    write(
        &root,
        "notes/shared.md",
        "---\nid: 01JF3A0000000000000000000E\nabout: project:app\nshare: agents\n---\nShared, but not a letter.\n",
    );
    write(
        &root,
        "notes/for-ui.md",
        "---\nid: 01JF3A0000000000000000000F\nabout: profile:ui\nfor: agents\n---\nOnly when ui loads.\n",
    );
    let outside = Vault::open(&root).unwrap().with_cwd(tmp.path());
    assert_eq!(outside.start().unwrap().text, main);
    let v = Vault::open(&root)
        .unwrap()
        .with_cwd(&folder)
        .with_agent("claude-code");
    let text = v.start().unwrap().text;
    assert!(text.starts_with(&main));
    insta::assert_snapshot!("start_with_letters", &text[main.len()..]);
}

/// A long letter is cut to about 1,500 characters with a line saying how to read the rest,
/// and many letters never push start past 9,000 characters: the ones that don't fit are
/// listed by title and id.
#[test]
fn letters_keep_start_within_its_limits() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("vault");
    let folder = tmp.path().join("app");
    fs::create_dir_all(&folder).unwrap();
    Vault::open(&root).unwrap();
    write(
        &root,
        "projects/app.md",
        &format!(
            "---\ntitle: App\npurpose: A test app.\nfolders:\n  - {}\n---\n",
            folder.display()
        ),
    );
    let para = "Keep the capture panel quick: it opens on the monitor under the cursor, takes focus, and gives it back on Esc. ";
    let long: String = (0..6)
        .map(|i| format!("Step {}. {}\n", i + 1, para.repeat(3)))
        .collect();
    write(
        &root,
        "notes/long-letter.md",
        &format!(
            "---\nid: 01JF3B0000000000000000000A\ntitle: A long letter\nabout: project:app\nfor: agents\nby: cli\n---\n{long}"
        ),
    );
    let v = Vault::open(&root)
        .unwrap()
        .with_cwd(&folder)
        .with_agent("claude-code");
    let main = v.clone().with_cwd(tmp.path()).start().unwrap().text;
    let text = v.start().unwrap().text;
    let letter = &text[text.find("# Letter:").unwrap()..];
    assert!(letter.chars().count() <= inline_core::LETTER_CHARS);
    assert!(letter.contains("inl get 01JF3B0000000000000000000A"));
    insta::assert_snapshot!("start_long_letter", letter);

    for i in 0..12 {
        write(
            &root,
            &format!("notes/letter-{i:02}.md"),
            &format!(
                "---\nid: 01JF3B00000000000000000{i:03}\ntitle: Letter number {i}\nabout: project:app\nfor: agents\nby: cli\n---\n{}",
                para.repeat(8)
            ),
        );
    }
    let text = v.start().unwrap().text;
    let main_end = ["\n# Project", "\n# Your name"]
        .iter()
        .filter_map(|h| main.find(h))
        .min()
        .unwrap_or(main.len());
    assert!(text.starts_with(&main[..main_end]));
    assert!(text.chars().count() <= inline_core::START_CHARS);
    assert!(inline_core::hook_text(&v.start().unwrap()).chars().count() < 10_000);
    let more = &text[text.find("# More letters").expect("a More letters list")..];
    // Every letter is either shown or listed, so each can be read and acknowledged.
    for i in 0..12 {
        assert!(text.contains(&format!("01JF3B00000000000000000{i:03}")));
    }
    insta::assert_snapshot!("start_more_letters", more);
}
