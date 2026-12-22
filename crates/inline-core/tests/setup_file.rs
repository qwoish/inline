use std::fs;

use inline_core::{SetupFileOptions, Vault};

fn put(v: &Vault, rel: &str, text: &str) {
    let p = v.root().join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn get(v: &Vault, rel: &str) -> String {
    fs::read_to_string(v.root().join(rel)).unwrap()
}

fn vault(dir: &std::path::Path) -> Vault {
    let v = Vault::open(dir).unwrap();
    v.profile_names().unwrap();
    v
}

#[test]
fn another_inline_is_set_up_from_one_file_and_it_can_be_undone() {
    let tmp = tempfile::tempdir().unwrap();
    let mine = vault(&tmp.path().join("mine"));
    put(
        &mine,
        "profiles/games/roblox/profile.md",
        "---\ntitle: Roblox\nwhen: 'Roblox: games'\nlock:\n- C:\\work\n---\n## How to work\n- Small steps.\n",
    );
    put(
        &mine,
        "profiles/games/profile.md",
        "---\ntitle: Games\nwhen: Games.\n---\n",
    );
    put(
        &mine,
        "profiles/ui/rules/mine.md",
        "---\nid: 01MAC4483NJDFA4P22PPTN0001\nlevel: never\nuser_said: my own words\nscreenshot: 01X\n---\nGlow.\n",
    );
    put(
        &mine,
        "profiles/ui/rules/asked.md",
        "---\nid: 01MAC4483NJDFA4P22PPTN0002\nlevel: never\nstatus: proposed\n---\nNot yet agreed.\n",
    );
    put(
        &mine,
        "profiles/ui/references/shot.md",
        "---\nid: 01MAC4483NJDFA4P22PPTN0003\ntitle: Shot\nimage: shot.png\n---\nA picture.\n",
    );
    let guide = "---\nid: 01MAC4483NJDFA4P22PPTN0004\ntitle: Guide\n---\nRun it:\n````sh\n### profiles/x/profile.md\n```\n````\n";
    put(&mine, "profiles/ui/memory/guide.md", guide);

    let f = mine.setup_file(SetupFileOptions::default()).unwrap();
    assert!(f.profiles.contains(&"games/roblox".to_string()) && !f.profiles.contains(&"me".into()));
    assert_eq!(f.pictures_left, 1);
    for gone in ["my own words", "C:\\work", "Not yet agreed", "A picture"] {
        assert!(!f.text.contains(gone), "{gone}");
    }
    let quoted = mine
        .setup_file(SetupFileOptions {
            with_me: true,
            with_quotes: true,
        })
        .unwrap();
    assert!(quoted.text.contains("my own words") && quoted.profiles.contains(&"me".into()));

    // A friend's fresh one, through Windows' line ends.
    let theirs = vault(&tmp.path().join("theirs"));
    put(
        &theirs,
        "profiles/ui/rules/theirs.md",
        "---\nid: 01MAC4483NJDFA4P22PPTN0005\nlevel: never\n---\nOld.\n",
    );
    let text = f.text.replace('\n', "\r\n");
    let plan = theirs.setup_file_plan(&text).unwrap();
    assert!(plan.new.contains(&"games".into()) && plan.replaced.contains(&"ui".into()));
    assert!(plan.kept.contains(&"me".into()));
    let saved = theirs.use_setup_file(&text).unwrap();
    assert_eq!(get(&theirs, "profiles/ui/memory/guide.md"), guide);
    assert!(!theirs.root().join("profiles/ui/rules/theirs.md").exists());
    assert!(
        theirs
            .load_profile("games/roblox")
            .unwrap()
            .contains("Small steps.")
    );
    // What it makes of itself is the same file again.
    assert_eq!(
        theirs.setup_file(SetupFileOptions::default()).unwrap().text,
        f.text
    );

    theirs.undo(saved.op.as_deref()).unwrap();
    assert!(theirs.root().join("profiles/ui/rules/theirs.md").exists());
    assert!(!theirs.root().join("profiles/games/profile.md").exists());
}

#[test]
fn a_file_only_reaches_profiles() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    let with = |rel: &str| format!("# Inline setup\n\n### {rel}\n```md\n---\ntitle: X\n---\n```\n");
    for bad in [
        "profiles/../notes/x/profile.md",
        "profiles/ui/rules/../../x.md",
        "profiles/ui/rules/x.exe",
        "profiles/ui/other/x.md",
        "profiles/profile.md",
        "profiles/UI/profile.md",
    ] {
        assert!(v.setup_file_plan(&with(bad)).is_err(), "{bad}");
    }
    assert!(v.setup_file_plan("# Something else\n").is_err());
    assert!(
        v.setup_file_plan("# Inline setup\n### profiles/x/profile.md\n```md\n")
            .is_err()
    );
    // A rule with no profile to go with it.
    assert!(v.setup_file_plan(&with("profiles/x/rules/a.md")).is_err());
}
