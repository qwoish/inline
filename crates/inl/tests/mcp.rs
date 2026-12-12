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
