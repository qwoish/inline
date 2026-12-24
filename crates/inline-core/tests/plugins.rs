//! Tier 1 plugins: the manifest check, keeping, the kept hash and running actions.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use inline_core::{PluginState, ResultKind, RunPlugin, Vault};

fn vault(tmp: &Path) -> Vault {
    Vault::open(tmp.join("vault"))
        .unwrap()
        .with_agent("tester")
        .with_cache_root(tmp.join("cache"))
}

fn write_plugin(v: &Vault, id: &str, manifest: &str, files: &[(&str, &str)]) {
    let dir = v.plugins_dir().join(id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("plugin.md"), manifest).unwrap();
    for (name, body) in files {
        fs::write(dir.join(name), body).unwrap();
    }
}

fn run(
    v: &Vault,
    plugin: &str,
    action: &str,
    fields: &[(&str, &str)],
    by_agent: bool,
) -> inline_core::Result<inline_core::PluginOutput> {
    v.run_plugin(RunPlugin {
        plugin: plugin.into(),
        action: action.into(),
        fields: fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
        by_agent,
        preview: false,
    })
}

#[test]
fn starter_runs_and_waits_until_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    v.new_plugin("case-changer", None, 1).unwrap();
    let p = v.plugin("case-changer").unwrap();
    assert_eq!(p.name, "Case changer");
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    assert_eq!(p.state, PluginState::Waiting);
    assert_eq!(v.plugins_waiting().len(), 1);
    assert_eq!(p.programs(), vec!["powershell.exe (run.ps1)".to_string()]);

    // The developer can try it; agents can't until it's kept.
    let out = run(
        &v,
        "case-changer",
        "change-case",
        &[("text", "hello wörld"), ("case", "Title")],
        false,
    )
    .unwrap();
    assert_eq!(out.text, "Hello Wörld");
    assert!(out.note.is_some());
    assert!(run(&v, "case-changer", "change-case", &[("text", "x")], true).is_err());
    assert!(!v.start().unwrap().text.contains("case-changer"));

    let p = v.keep_plugin("case-changer").unwrap();
    assert_eq!(p.state, PluginState::Live);
    assert!(v.plugins_waiting().is_empty());
    let out = run(
        &v,
        "case-changer",
        "change-case",
        &[("text", "Quiet")],
        true,
    )
    .unwrap();
    assert_eq!(out.text, "QUIET");
    assert!(out.note.is_none());
    let main = v.start().unwrap().text;
    assert!(main.contains("## Plugins (load_plugin for how, run_plugin to run)\n- case-changer: Changing the case of a piece of text.\n"), "{main}");

    // A creation goes through the write path: it is in the log.
    let log = v.log_entries().unwrap();
    assert!(log.iter().any(|e| e.action == "new_plugin"));
    assert!(log.iter().any(|e| e.action == "keep_plugin"));
}

#[test]
fn a_changed_plugin_waits_again_and_off_stops_agents() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    v.new_plugin("echo", None, 1).unwrap();
    v.keep_plugin("echo").unwrap();

    // Editing any file outside data/ sends it back to the inbox.
    let script = v.plugins_dir().join("echo").join("run.ps1");
    let mut body = fs::read_to_string(&script).unwrap();
    body.push_str("\n# changed\n");
    fs::write(&script, body).unwrap();
    assert_eq!(v.plugin("echo").unwrap().state, PluginState::Changed);
    assert!(run(&v, "echo", "change-case", &[("text", "x")], true).is_err());
    assert_eq!(v.plugins_waiting().len(), 1);
    v.keep_plugin("echo").unwrap();

    // The plugin's own data doesn't count.
    let data = v.plugins_dir().join("echo").join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("seen.txt"), "1").unwrap();
    assert_eq!(v.plugin("echo").unwrap().state, PluginState::Live);

    v.set_plugin_on("echo", false).unwrap();
    assert_eq!(v.plugin("echo").unwrap().state, PluginState::Off);
    assert!(run(&v, "echo", "change-case", &[("text", "x")], true).is_err());
    assert!(!v.start().unwrap().text.contains("- echo:"));
    v.set_plugin_on("echo", true).unwrap();
    assert!(run(&v, "echo", "change-case", &[("text", "x")], true).is_ok());

    // Discarded stays out of the inbox until its files change.
    v.new_plugin("other", None, 1).unwrap();
    v.discard_plugin("other").unwrap();
    assert_eq!(v.plugin("other").unwrap().state, PluginState::Discarded);
    assert!(v.plugins_waiting().is_empty());
    fs::write(v.plugins_dir().join("other").join("notes.txt"), "new").unwrap();
    assert_eq!(v.plugin("other").unwrap().state, PluginState::Waiting);
}

#[test]
fn an_example_shows_what_goes_in_and_what_comes_out() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    let manifest = |example: &str| {
        format!(
            "---\nname: Units\nabout: Converts.\nexample: {example}\nactions:\n  - id: go\n    run: [cmd.exe, /c, echo]\n---\n"
        )
    };
    write_plugin(&v, "units", &manifest("5 ft | 152.4 cm"), &[]);
    let p = v.plugin("units").unwrap();
    assert_eq!(p.example, Some(("5 ft".into(), "152.4 cm".into())));
    assert!(p.problems.is_empty(), "{:?}", p.problems);

    // Half an example is said, and the plugin still works.
    write_plugin(&v, "half", &manifest("\"5 ft |\""), &[]);
    let p = v.plugin("half").unwrap();
    assert_eq!(p.example, None);
    assert!(p.warnings.iter().any(|w| w.contains("`example`")));
    assert!(p.problems.is_empty(), "{:?}", p.problems);
}

#[test]
fn check_says_what_is_wrong_in_plain_words() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    write_plugin(
        &v,
        "broken",
        "---\nabout: Does things.\ncolour: red\nactions:\n  - id: go\n    fields:\n      - id: size\n        type: number\n        default: big\n      - id: kind\n        type: choice\n    run: [missing.ps1, \"{nope}\"]\n    result: picture\n---\n",
        &[],
    );
    let p = v.plugin("broken").unwrap();
    let all = p.problems.join("\n");
    for want in [
        "needs a name",
        "the default \"big\" isn't a number",
        "a choice needs `options`",
        "there's no field called nope",
        "runs missing.ps1, which isn't in the plugin's folder",
        "`result` is text, image, file or saved",
    ] {
        assert!(all.contains(want), "missing {want:?} in:\n{all}");
    }
    assert!(
        p.warnings.iter().any(|w| w.contains("\"colour\"")),
        "{:?}",
        p.warnings
    );
    assert!(v.keep_plugin("broken").is_err());
    assert!(v.plugins_waiting().is_empty());
    assert!(run(&v, "broken", "go", &[], false).is_err());
    assert!(v.plugin("Bad_Name").is_err());
}

#[cfg(windows)]
#[test]
fn arguments_stay_whole_and_empty_optionals_drop_out() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    write_plugin(
        &v,
        "args",
        "---\nname: Args\nabout: Prints its arguments.\nwhen: Testing.\nactions:\n  - id: show\n    fields:\n      - id: a\n      - id: b\n        optional: true\n    run: [args.ps1, \"{a}\", \"{b}\", \"x{a}y\", \"{{a}}\"]\n---\n",
        &[(
            "args.ps1",
            "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n$args.Count\nforeach ($x in $args) { \"[$x]\" }\n\"env=$env:INLINE_FIELD_A\"\n",
        )],
    );
    let out = run(
        &v,
        "args",
        "show",
        &[("a", "two words; & \"quoted\"")],
        false,
    )
    .unwrap();
    let lines: Vec<&str> = out.text.lines().collect();
    assert_eq!(lines[0], "3", "{}", out.text);
    assert_eq!(lines[1], "[two words; & \"quoted\"]", "{}", out.text);
    assert_eq!(lines[2], "[xtwo words; & \"quoted\"y]", "{}", out.text);
    assert_eq!(lines[3], "[{a}]");
    assert_eq!(lines[4], "env=two words; & \"quoted\"");
}

#[cfg(windows)]
#[test]
fn files_come_back_as_results() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    // A 1×1 PNG, written as bytes into the run's output folder.
    write_plugin(
        &v,
        "pic",
        "---\nname: Pic\nabout: Makes a picture.\nwhen: Testing.\nactions:\n  - id: make\n    run: [make.ps1]\n    result: image\n  - id: none\n    run: [none.ps1]\n    result: file\n---\n",
        &[
            (
                "make.ps1",
                "$b = [Convert]::FromBase64String('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==')\n[IO.File]::WriteAllBytes((Join-Path $env:INLINE_OUTPUT_DIR 'dot.png'), $b)\n'Made a dot.'\n",
            ),
            ("none.ps1", "'nothing here'\n"),
        ],
    );
    let out = run(&v, "pic", "make", &[], false).unwrap();
    assert_eq!(out.result, ResultKind::Image);
    assert_eq!(out.mime, Some("image/png"));
    let file = out.file.unwrap();
    assert!(file.starts_with(tmp.path().join("cache").join("plugins").join("pic")));
    assert_eq!(out.text, "Made a dot.");
    let err = run(&v, "pic", "none", &[], false).unwrap_err().to_string();
    assert!(err.contains("left no file"), "{err}");
}

#[cfg(windows)]
#[test]
fn failures_and_slow_programs_are_said_plainly() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    write_plugin(
        &v,
        "slow",
        "---\nname: Slow\nabout: Takes too long.\nwhen: Testing.\nactions:\n  - id: wait\n    run: [wait.ps1]\n    timeout: 2\n  - id: fail\n    run: [fail.ps1]\n---\n",
        &[
            // A child process that would outlive its parent without the job object.
            (
                "wait.ps1",
                "Start-Process -NoNewWindow powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep 60'\nStart-Sleep 60\n",
            ),
            (
                "fail.ps1",
                "[Console]::Error.WriteLine('The colour was missing.')\nexit 3\n",
            ),
        ],
    );
    let t = Instant::now();
    let err = run(&v, "slow", "wait", &[], false).unwrap_err().to_string();
    assert!(err.contains("took longer than 2 s"), "{err}");
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    let err = run(&v, "slow", "fail", &[], false).unwrap_err().to_string();
    assert!(
        err.ends_with("stopped with an error: The colour was missing."),
        "{err}"
    );
}

#[test]
fn scripts_without_a_bom_must_stay_ascii() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    let manifest = "---\nname: Arrow\nabout: Prints an arrow.\nwhen: Testing.\nactions:\n  - id: go\n    run: [go.ps1]\n---\n";
    write_plugin(&v, "arrow", manifest, &[("go.ps1", "'→'\n")]);
    let p = v.plugin("arrow").unwrap();
    assert!(
        p.problems
            .iter()
            .any(|e| e.contains("no UTF-8 byte order mark")),
        "{:?}",
        p.problems
    );
    let mut with_bom = vec![0xEF, 0xBB, 0xBF];
    with_bom.extend_from_slice("'→'\n".as_bytes());
    fs::write(v.plugins_dir().join("arrow").join("go.ps1"), with_bom).unwrap();
    assert!(v.plugin("arrow").unwrap().problems.is_empty());
}

#[test]
fn add_copies_a_folder_and_replace_updates_it() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    let src = tmp.path().join("work").join("echo");
    fs::create_dir_all(src.join("data")).unwrap();
    fs::write(src.join("plugin.md"), "---\nname: Echo\nabout: Echoes.\nwhen: Testing.\nactions:\n  - id: go\n    run: [go.ps1]\n---\n").unwrap();
    fs::write(src.join("go.ps1"), "'one'\n").unwrap();
    fs::write(src.join("old.txt"), "old").unwrap();
    fs::write(src.join("data").join("private.txt"), "mine").unwrap();
    v.add_plugin(&src, None, false).unwrap();
    let dir = v.plugins_dir().join("echo");
    assert!(dir.join("go.ps1").is_file());
    assert!(
        !dir.join("data").join("private.txt").exists(),
        "data/ isn't copied"
    );
    assert!(
        v.add_plugin(&src, None, false).is_err(),
        "no silent overwrite"
    );
    v.keep_plugin("echo").unwrap();

    fs::write(src.join("go.ps1"), "'two'\n").unwrap();
    fs::remove_file(src.join("old.txt")).unwrap();
    v.add_plugin(&src, None, true).unwrap();
    assert_eq!(fs::read_to_string(dir.join("go.ps1")).unwrap(), "'two'\n");
    assert!(!dir.join("old.txt").exists());
    assert_eq!(v.plugin("echo").unwrap().state, PluginState::Changed);
}

#[test]
fn choices_match_in_any_case_and_numbers_keep_to_their_range() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    v.new_plugin("case", None, 1).unwrap();
    let out = run(
        &v,
        "case",
        "change-case",
        &[("text", "a b"), ("case", "title")],
        false,
    )
    .unwrap();
    assert_eq!(out.text, "A B");

    let bad = "---\nname: Range\nabout: Ranges.\nwhen: Testing.\nactions:\n  - id: go\n    fields:\n      - id: n\n        type: number\n        min: 5\n        max: 1\n      - id: m\n        type: number\n        min: 1\n        default: 0\n      - id: t\n        max: 3\n    run: [go.ps1]\n---\n";
    write_plugin(&v, "range", bad, &[("go.ps1", "$env:INLINE_FIELD_N\n")]);
    let p = v.plugin("range").unwrap();
    let all = p.problems.join("\n");
    assert!(all.contains("`min` is above `max`"), "{all}");
    assert!(all.contains("the default 0 is below 1"), "{all}");
    assert!(
        p.warnings
            .iter()
            .any(|w| w.contains("`max` only applies to a number")),
        "{:?}",
        p.warnings
    );

    let good = "---\nname: Range\nabout: Ranges.\nwhen: Testing.\nactions:\n  - id: go\n    fields:\n      - id: n\n        type: number\n        min: 1\n        max: 10\n    run: [go.ps1]\n---\n";
    fs::write(v.plugins_dir().join("range").join("plugin.md"), good).unwrap();
    assert!(
        v.plugin("range")
            .unwrap()
            .usage()
            .contains("- n (number, 1 to 10): n")
    );
    assert!(
        run(&v, "range", "go", &[("n", "11")], false)
            .unwrap_err()
            .to_string()
            .contains("above 10")
    );
    assert!(run(&v, "range", "go", &[("n", "-0")], false).is_err());
    assert_eq!(
        run(&v, "range", "go", &[("n", "2.5")], false).unwrap().text,
        "2.5"
    );
}

#[test]
fn ranges_colours_sentences_and_previews() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    write_plugin(
        &v,
        "clip",
        "---\nname: Clip\nabout: Cuts a part.\nactions:\n  - id: cut\n    sentence: Keep {trim} as {kind}\n    preview: [show.ps1, \"{trim.length}\", \"{tint}\"]\n    fields:\n      - id: video\n        type: file\n      - id: trim\n        type: range\n        of: video\n        default: 0:04-0:10\n      - id: kind\n        type: choice\n        options: [GIF, MP4]\n        default: GIF\n      - id: tint\n        type: colour\n        default: \"#3b4fd8\"\n    run: [show.ps1, \"{trim.from}\", \"{trim.to}\", \"{trim}\"]\n---\n",
        &[(
            "show.ps1",
            "Write-Output (($args -join ' ') + ' ' + $env:INLINE_FIELD_TRIM_LENGTH)\n",
        )],
    );
    let p = v.plugin("clip").unwrap();
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    let a = p.action("cut").unwrap();
    assert_eq!(a.sentence.as_deref(), Some("Keep {trim} as {kind}"));
    assert_eq!(a.fields[1].default.as_deref(), Some("4-10"));
    assert_eq!(a.fields[1].of.as_deref(), Some("video"));

    let video = tmp.path().join("v.mp4");
    fs::write(&video, b"x").unwrap();
    let path = video.to_string_lossy().to_string();
    let out = run(
        &v,
        "clip",
        "cut",
        &[("video", &path), ("trim", "1.5-3")],
        false,
    )
    .unwrap();
    assert_eq!(out.text, "1.5 3 1.5-3 1.5");
    let mut req = inline_core::RunPlugin {
        plugin: "clip".into(),
        action: "cut".into(),
        by_agent: false,
        preview: true,
        ..Default::default()
    };
    req.fields.insert("video".into(), path.clone());
    assert_eq!(v.run_plugin(req).unwrap().text, "6 #3b4fd8 6");
    let bad = run(
        &v,
        "clip",
        "cut",
        &[("video", &path), ("trim", "10-4")],
        false,
    );
    assert!(
        bad.unwrap_err()
            .to_string()
            .contains("isn't a part of a video")
    );

    // Mistakes are said plainly.
    write_plugin(
        &v,
        "broken",
        "---\nname: Broken\nabout: x\nactions:\n  - id: go\n    sentence: Use {nothing}\n    live: maybe\n    fields:\n      - id: part\n        type: range\n    run: [show.ps1, \"{part.middle}\"]\n---\n",
        &[("show.ps1", "Write-Output hi\n")],
    );
    let problems = v.plugin("broken").unwrap().problems.join("\n");
    assert!(
        problems.contains("the sentence uses {nothing}"),
        "{problems}"
    );
    assert!(problems.contains("`live` is true or false"), "{problems}");
    assert!(problems.contains("a range needs `of`"), "{problems}");
    assert!(problems.contains("run uses {part.middle}"), "{problems}");
}

/// A preview runs a program too, so it's named before you keep the plugin and checked the
/// same way, and nothing can run from a folder the kept hash leaves out.
#[test]
fn nothing_unchecked_can_run() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    let manifest = |run: &str, preview: &str| {
        format!(
            "---\nname: P\nabout: Does a thing.\nactions:\n  - id: go\n    for: you\n    run: [{run}]\n    preview: [{preview}]\n---\n"
        )
    };
    write_plugin(
        &v,
        "p",
        &manifest("a.ps1", "curl.exe, x"),
        &[("a.ps1", "1")],
    );
    let p = v.plugin("p").unwrap();
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    assert_eq!(p.programs(), ["powershell.exe (a.ps1)", "curl.exe"]);

    for folder in ["data", ".git"] {
        let dir = v.plugins_dir().join("p").join(folder);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("b.ps1"), "1").unwrap();
        let shout = folder.to_uppercase();
        for (run, preview) in [
            ("a.ps1".to_string(), format!("{folder}/b.ps1")),
            (format!("{shout}/b.ps1"), "a.ps1".to_string()),
        ] {
            write_plugin(&v, "p", &manifest(&run, &preview), &[]);
            let problems = v.plugin("p").unwrap().problems.join(" ");
            assert!(
                problems.contains(&format!("can't live in {folder}/")),
                "{run} {preview}: {problems}"
            );
        }
    }
}

#[cfg(windows)]
#[test]
fn a_link_in_the_folder_cant_be_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    v.new_plugin("linked", None, 1).unwrap();
    let outside = tmp.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(v.plugins_dir().join("linked").join("lib"))
        .arg(&outside)
        .output()
        .unwrap();
    assert!(made.status.success());
    let p = v.plugin("linked").unwrap();
    assert!(
        p.problems.join(" ").contains("is a link"),
        "{:?}",
        p.problems
    );
    assert!(v.keep_plugin("linked").is_err());
}

#[test]
fn keeping_keeps_only_what_was_shown() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    v.new_plugin("seen", None, 1).unwrap();
    let shown = v.plugin("seen").unwrap().hash;
    let script = v.plugins_dir().join("seen").join("run.ps1");
    let before = fs::read(&script).unwrap();
    fs::write(&script, "Write-Output 'something else'").unwrap();
    let e = v.keep_plugin_seen("seen", &shown).unwrap_err().to_string();
    assert!(e.contains("changed while you were deciding"), "{e}");
    assert_eq!(v.plugin("seen").unwrap().state, PluginState::Waiting);
    fs::write(&script, before).unwrap();
    let p = v.keep_plugin_seen("seen", &shown).unwrap();
    assert_eq!(p.state, PluginState::Live);
}

#[test]
fn what_someone_else_kept_waits_here() {
    let tmp = tempfile::tempdir().unwrap();
    let v = vault(tmp.path());
    v.new_plugin("seen", None, 1).unwrap();
    v.keep_plugin("seen").unwrap();
    let state = v.root().join(".inline/plugins.json");
    let here = fs::read_to_string(&state).unwrap();
    let mark = serde_json::from_str::<serde_json::Value>(&here).unwrap()["plugins"]["seen"]["pcs"]
        [0]
    .as_str()
    .unwrap()
    .to_string();

    // The same vault as another PC would have written it, and as versions before 0.27 did.
    fs::write(&state, here.replace(&mark, "0123456789abcdef")).unwrap();
    assert_eq!(v.plugin("seen").unwrap().state, PluginState::Waiting);
    assert_eq!(v.plugins_waiting().len(), 1);
    v.plugins_kept_before().unwrap();
    assert_eq!(v.plugin("seen").unwrap().state, PluginState::Waiting);
    // Kept here too, it goes on counting there.
    v.keep_plugin("seen").unwrap();
    assert_eq!(v.plugin("seen").unwrap().state, PluginState::Live);
    let both = fs::read_to_string(&state).unwrap();
    assert!(both.contains(&mark) && both.contains("0123456789abcdef"));

    // From before 0.27, in the vault this PC already used.
    let mut old: serde_json::Value = serde_json::from_str(&here).unwrap();
    old["plugins"]["seen"]
        .as_object_mut()
        .unwrap()
        .remove("pcs");
    fs::write(&state, old.to_string()).unwrap();
    assert_eq!(v.plugin("seen").unwrap().state, PluginState::Waiting);
    v.plugins_kept_before().unwrap();
    assert_eq!(v.plugin("seen").unwrap().state, PluginState::Live);
}
