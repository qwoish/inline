//! End to end: run `inl mcp` over stdio like an AI client does, and call
//! start → load_profile → add_rule (with a screenshot) → get.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

/// A 1x1 PNG, base64.
const PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";

struct Client {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    next_id: u64,
}

impl Client {
    fn start(vault: &std::path::Path) -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_inl"))
            .arg("--vault")
            .arg(vault)
            .arg("mcp")
            .current_dir(vault)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start inl mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout: ChildStdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Client {
            child,
            stdin,
            lines: rx,
            next_id: 1,
        }
    }

    fn send(&mut self, msg: Value) {
        writeln!(self.stdin, "{msg}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let line = self
                .lines
                .recv_timeout(Duration::from_secs(20))
                .expect("a reply from inl mcp");
            let v: Value = serde_json::from_str(&line).expect("JSON from inl mcp");
            if v.get("id") == Some(&json!(id)) {
                assert!(v.get("error").is_none(), "error reply: {v}");
                return v["result"].clone();
            }
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.request("tools/call", json!({"name": tool, "arguments": args}))
    }
}

fn text(result: &Value) -> String {
    result["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn start_load_profile_add_rule_over_stdio() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = Client::start(tmp.path());

    let init = c.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "e2e-client", "version": "1.0"}
        }),
    );
    assert_eq!(init["serverInfo"]["name"], "inline");
    assert_eq!(init["instructions"], inline_core::INSTRUCTIONS);
    c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

    let tools = c.request("tools/list", json!({}));
    let names: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "start",
            "load_profile",
            "search",
            "get",
            "add_rule",
            "save",
            "ack",
            "submit_for_review",
            "get_review"
        ]
    );

    let start = c.call("start", json!({}));
    let main = text(&start);
    assert!(main.starts_with("# Main\nEvery agent reads this first, every session.\n"));
    assert!(main.contains("- ui: Building or changing any interface"));

    let ui = text(&c.call("load_profile", json!({"name": "ui"})));
    assert!(ui.starts_with("# UI\n"));
    assert!(ui.contains("## Dislikes\n"));

    let added = c.call(
        "add_rule",
        json!({
            "profile": "ui",
            "level": "avoid",
            "text": "No tall pills with small text inside.",
            "why": "Tags read as buttons.",
            "user_said": "I don't like how the tags look",
            "screenshot": PNG_B64
        }),
    );
    assert_ne!(added["isError"], json!(true), "{added}");
    assert!(text(&added).starts_with("Saved to UI as a dislike."));

    let ui = text(&c.call("load_profile", json!({"name": "ui"})));
    let line = ui
        .lines()
        .find(|l| l.starts_with("- No tall pills"))
        .expect("the new rule is live");
    let shot = line
        .split("get ")
        .nth(1)
        .unwrap()
        .trim_end_matches(')')
        .to_string();

    let got = c.call("get", json!({"id": shot}));
    let image = got["content"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "image")
        .expect("an image block");
    assert_eq!(image["mimeType"], "image/png");
    assert_eq!(image["data"], PNG_B64);

    // Add a second screenshot rule and fetch both in one multi-id MCP get call.
    let added2 = c.call(
        "add_rule",
        json!({
            "profile": "ui",
            "level": "prefer",
            "text": "Big calm profile cards.",
            "user_said": "I like big calm cards",
            "screenshot": PNG_B64
        }),
    );
    assert_ne!(added2["isError"], json!(true), "{added2}");
    let ui2 = text(&c.call("load_profile", json!({"name": "ui"})));
    let photos_line = ui2.lines().last().expect("profile ends with Photos line");
    assert!(
        photos_line.starts_with("Photos: 1 disliked, 1 liked (get "),
        "{photos_line}"
    );
    let photo_ids: Vec<&str> = photos_line
        .split("(get ")
        .nth(1)
        .unwrap()
        .trim_end_matches(')')
        .split_whitespace()
        .collect();
    assert_eq!(photo_ids.len(), 2);
    let multi = c.call("get", json!({"ids": photo_ids}));
    assert_ne!(multi["isError"], json!(true), "{multi}");
    let images: Vec<_> = multi["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["type"] == "image")
        .collect();
    assert_eq!(images.len(), 2);
    assert_eq!(images[0]["data"], PNG_B64);
    assert_eq!(images[1]["data"], PNG_B64);

    // A rule the agent thought up itself waits for review.
    let idea = c.call(
        "add_rule",
        json!({"profile": "ui", "level": "prefer", "text": "Prefer 8 px spacing."}),
    );
    assert!(text(&idea).starts_with("Proposed a like for UI."));
    assert!(!text(&c.call("load_profile", json!({"name": "ui"}))).contains("8 px spacing"));

    // A secret is refused as a tool error the agent can read.
    let fake: String = (0..20)
        .map(|i| (b'A' + (i * 5 % 26) as u8) as char)
        .collect();
    let refused = c.call(
        "add_rule",
        json!({"profile": "main", "level": "always", "text": format!("Use AKIA{}", &fake[..16]), "user_said": "x"}),
    );
    assert_eq!(refused["isError"], json!(true));
    assert!(text(&refused).contains("AWS key"));

    // A plan for review: an id at once, its flags, then the answer.
    let sent = c.call(
        "submit_for_review",
        json!({
            "kind": "plan",
            "title": "Stage 3 plan",
            "body": "# Stage 3\n1. Store reviews in SQLite.\n2. Run the tests.\n\nDone when it works.\n"
        }),
    );
    assert_ne!(sent["isError"], json!(true), "{sent}");
    let sent = text(&sent);
    assert!(sent.contains("New database (line 2)"), "{sent}");
    let id = sent
        .lines()
        .last()
        .unwrap()
        .trim_start_matches("Id: ")
        .to_string();
    assert!(text(&c.call("get_review", json!({"id": id, "wait": 0}))).starts_with("pending:"));

    // A waiting get_review doesn't block other calls, and returns once the user answers.
    let wait_id = c.next_id;
    c.next_id += 1;
    c.send(
        json!({"jsonrpc": "2.0", "id": wait_id, "method": "tools/call",
        "params": {"name": "get_review", "arguments": {"id": id, "wait": 30}}}),
    );
    let start_again = text(&c.call("start", json!({})));
    assert!(start_again.starts_with("# Main\n"));
    inline_core::Vault::open(tmp.path())
        .unwrap()
        .answer_review(&id, inline_core::ReviewStatus::Approved, Some("Use files."))
        .unwrap();
    let answer = loop {
        let line = c
            .lines
            .recv_timeout(Duration::from_secs(20))
            .expect("the wait's reply");
        let v: Value = serde_json::from_str(&line).unwrap();
        if v.get("id") == Some(&json!(wait_id)) {
            break text(&v["result"]);
        }
    };
    assert!(answer.starts_with("approved:"), "{answer}");
    assert!(answer.contains("Use files."));

    drop(c.stdin);
    let _ = c.child.wait();

    // The log names the client.
    let log = std::fs::read_to_string(tmp.path().join(".inline/log.jsonl")).unwrap();
    assert!(log.contains(r#""agent":"e2e-client","action":"add_rule""#));
    assert!(log.contains(r#""agent":"e2e-client","action":"start""#));
}

#[test]
fn notes_and_letters_over_stdio() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let app = tmp.path().join("app");
    std::fs::create_dir_all(&app).unwrap();
    inline_core::Vault::open(&vault).unwrap();
    std::fs::create_dir_all(vault.join("projects")).unwrap();
    std::fs::write(
        vault.join("projects").join("app.md"),
        format!("---\ntitle: App\nfolders:\n  - {}\n---\n", app.display()),
    )
    .unwrap();
    let mut c = Client::start(&vault);
    c.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "e2e-client", "version": "1.0"}
        }),
    );
    c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let folder = app.to_string_lossy().into_owned();

    let saved = text(&c.call(
        "save",
        json!({"kind": "letter", "about": "project:app", "title": "Finish the hotkey", "body": "Record F13 too."}),
    ));
    // A letter an agent writes waits for the user to send it on.
    assert!(
        saved.starts_with("Letter proposed for the App project."),
        "{saved}"
    );
    let id = saved
        .trim_end_matches('.')
        .rsplit("Id ")
        .next()
        .unwrap()
        .to_string();
    let refused = c.call("save", json!({"kind": "letter", "body": "To nobody."}));
    assert_eq!(refused["isError"], json!(true));
    assert!(!text(&c.call("start", json!({"folder": folder}))).contains("# Letter"));
    inline_core::Vault::open(&vault)
        .unwrap()
        .resend(&id)
        .unwrap();

    for _ in 0..2 {
        let s = text(&c.call("start", json!({"folder": folder})));
        assert!(s.contains("# Letter: Finish the hotkey\n"), "{s}");
        assert!(s.contains(&format!("the MCP tool ack with id {id}.")));
    }
    assert!(!text(&c.call("start", json!({}))).contains("# Letter"));

    // A private note can't be found; a shared one can.
    c.call(
        "save",
        json!({"kind": "note", "body": "Wombat, just for me."}),
    );
    c.call(
        "save",
        json!({"kind": "note", "body": "Numbat, for agents.", "share": true}),
    );
    assert_eq!(
        text(&c.call("search", json!({"query": "wombat"}))),
        "No matches."
    );
    assert!(text(&c.call("search", json!({"query": "numbat"}))).contains("Note, get "));

    let acked = text(&c.call("ack", json!({"id": id})));
    assert!(acked.starts_with("Acknowledged."), "{acked}");
    assert!(!text(&c.call("start", json!({"folder": folder}))).contains("# Letter"));

    drop(c.stdin);
    let _ = c.child.wait();
    let v = inline_core::Vault::open(&vault).unwrap();
    assert_eq!(
        v.note_show(&id).unwrap().summary.acked_by.as_deref(),
        Some("e2e-client")
    );
}
