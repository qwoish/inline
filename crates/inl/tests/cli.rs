//! `inl rule keep` and `inl rule discard` as a person runs them.

use std::process::{Command, Output};

fn inl(vault: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_inl"))
        .arg("--vault")
        .arg(vault)
        .args(args)
        .output()
        .expect("run inl")
}

fn propose(vault: &std::path::Path, text: &str) -> String {
    let out = inl(
        vault,
        &[
            "--json",
            "rule",
            "add",
            text,
            "--profile",
            "ui",
            "--level",
            "prefer",
        ],
    );
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["status"], "proposed");
    v["id"].as_str().unwrap().to_string()
}

fn ui(vault: &std::path::Path) -> String {
    String::from_utf8(inl(vault, &["load", "ui"]).stdout).unwrap()
}

#[test]
fn keep_and_discard_proposed_rules() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path();

    let a = propose(vault, "Prefer 8 px spacing steps.");
    let b = propose(vault, "Prefer rounded corners everywhere.");
    assert!(!ui(vault).contains("8 px spacing"));

    let out = inl(vault, &["rule", "keep", &a]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("Kept."));
    assert!(ui(vault).contains("- Prefer 8 px spacing steps."));

    let out = inl(vault, &["rule", "discard", &b]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("Discarded."));
    assert!(!ui(vault).contains("rounded corners"));

    // Keeping again, or an unknown id, fails with the documented exit codes.
    assert_eq!(inl(vault, &["rule", "keep", &a]).status.code(), Some(1));
    assert_eq!(
        inl(vault, &["rule", "discard", "01ZZZZZZZZZZZZZZZZZZZZZZZZ"])
            .status
            .code(),
        Some(2)
    );

    // The discarded rule comes back as proposed with undo.
    assert!(inl(vault, &["undo", &b]).status.success());
    let out = inl(vault, &["get", &b]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("Status: proposed"));
}
