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
        Self::start_in(vault, vault)
    }

    fn start_in(vault: &std::path::Path, cwd: &std::path::Path) -> Client {
        let mut child = user_inl()
            .arg("--vault")
            .arg(vault)
            .arg("mcp")
            .env("INLINE_VAULT", vault)
            .env("INLINE_CACHE", vault.with_extension("cache"))
            .current_dir(cwd)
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

#[test]
fn mcp_resolves_each_request_in_its_explicit_project_folder() {
    use inline_core::{NewNote, Vault};

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("vault");
    let outside = tmp.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    let vault = Vault::open(&root).unwrap();
    let mut contexts = Vec::new();
    for (profile, marker) in [("alpha", "Armadillo"), ("beta", "Binturong")] {
        let folder = tmp.path().join(profile);
        std::fs::create_dir(&folder).unwrap();
        vault
            .new_profile(
                profile,
                "Project guidance.",
                None,
                std::slice::from_ref(&folder),
            )
            .unwrap();
        let letter = vault
            .add_note(NewNote {
                title: Some(format!("{marker} letter")),
                body: format!("{marker} instructions."),
                about: Some(format!("profile:{profile}")),
                letter: true,
                ..Default::default()
            })
            .unwrap();
        contexts.push((profile, marker, folder, letter.id));
    }
    let public = vault
        .add_note(NewNote {
            title: Some("Meerkat note".into()),
            body: "Meerkat instructions.".into(),
            share: true,
            ..Default::default()
        })
        .unwrap();
    let mut c = Client::start_in(&root, &outside);
    c.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "folder-client", "version": "1.0"}
        }),
    );
    c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let tools = c.request("tools/list", json!({}));

    for index in [0, 1, 0, 1] {
        let (profile, marker, folder, id) = &contexts[index];
        let unrelated = &contexts[1 - index].2;
        let loaded = text(&c.call("load_profile", json!({"name": profile, "folder": folder})));
        assert!(loaded.contains(marker), "{loaded}");
        assert_eq!(
            c.call(
                "load_profile",
                json!({"name": profile, "folder": unrelated})
            )["isError"],
            true
        );
        let got = c.call("get", json!({"ids": [id, public.id], "folder": folder}));
        assert!(text(&got).contains(marker), "{got}");
        assert!(text(&got).contains("Meerkat"));
        let search = c.call("search", json!({"query": marker, "folder": folder}));
        assert!(text(&search).contains(id), "{search}");
        assert_eq!(
            c.call("get", json!({"id": id, "folder": unrelated}))["isError"],
            true
        );
        assert_eq!(
            text(&c.call("search", json!({"query": marker, "folder": unrelated}))),
            "No matches."
        );
        assert_eq!(c.call("get", json!({"id": id}))["isError"], true);
        assert_eq!(c.call("ack", json!({"id": id}))["isError"], true);
        assert_eq!(
            c.call("ack", json!({"id": id, "folder": unrelated}))["isError"],
            true
        );
    }

    for (profile, marker, folder, id) in &contexts {
        let saved = c.call(
            "save",
            json!({"kind": "note", "title": "Project reminder", "about": format!("profile:{profile}"), "folder": folder}),
        );
        assert_ne!(saved["isError"], true, "{saved}");
        let acked = c.call("ack", json!({"id": id, "folder": folder}));
        assert!(text(&acked).starts_with("Acknowledged."), "{acked}");
        assert!(
            !text(&c.call("load_profile", json!({"name": profile, "folder": folder})))
                .contains(marker)
        );
    }
    assert!(text(&c.call("get", json!({"id": public.id}))).contains("Meerkat"));

    for name in [
        "start",
        "load_profile",
        "get",
        "search",
        "ack",
        "save",
        "add_rule",
    ] {
        let listed = tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap();
        assert_eq!(
            listed["inputSchema"]["properties"]["folder"]["type"],
            "string"
        );
        assert!(
            !listed["inputSchema"]["required"]
                .as_array()
                .is_some_and(|required| required.contains(&json!("folder")))
        );
    }

    drop(c.stdin);
    assert!(c.child.wait().unwrap().success());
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
            "get_review",
            "remind",
            "load_plugin",
            "run_plugin",
            "board",
            "agent",
            "message",
            "preview",
            "show"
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
            "every_project": true,
            "screenshot": PNG_B64
        }),
    );
    assert_ne!(added["isError"], json!(true), "{added}");
    assert!(
        text(&added).starts_with("Proposed a dislike for UI."),
        "{added}"
    );
    // What an agent says the user said still waits for the user.
    let ui = text(&c.call("load_profile", json!({"name": "ui"})));
    assert!(!ui.contains("No tall pills"));
    accept_all(tmp.path());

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
            "every_project": true,
            "screenshot": PNG_B64
        }),
    );
    assert_ne!(added2["isError"], json!(true), "{added2}");
    accept_all(tmp.path());
    let ui2 = text(&c.call("load_profile", json!({"name": "ui"})));
    let photos_line = ui2.lines().last().expect("profile ends with Photos line");
    assert!(
        photos_line.starts_with("Photos: 1 disliked, 1 liked. "),
        "{photos_line}"
    );
    let photo_ids: Vec<&str> = ui2
        .split("(screenshot: get ")
        .skip(1)
        .filter_map(|s| s.split(')').next())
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

    // One about a single project isn't saved in a profile, and the answer says where it goes.
    for said in [json!(null), json!(false)] {
        let niche = c.call(
            "add_rule",
            json!({
                "profile": "ui",
                "level": "always",
                "text": "Only build mechs when a reference came first.",
                "user_said": "thats a rule",
                "every_project": said
            }),
        );
        assert_eq!(niche["isError"], json!(true));
        assert!(text(&niche).contains("knowledge/DECISIONS.md"), "{niche}");
    }
    assert!(!text(&c.call("load_profile", json!({"name": "ui"}))).contains("mechs"));

    // A rule the agent thought up itself waits for review.
    let idea = c.call(
        "add_rule",
        json!({"profile": "ui", "level": "prefer", "text": "Prefer 8 px spacing.", "every_project": true}),
    );
    assert!(text(&idea).starts_with("Proposed a like for UI."));
    assert!(!text(&c.call("load_profile", json!({"name": "ui"}))).contains("8 px spacing"));

    // A secret is refused as a tool error the agent can read.
    let fake: String = (0..20)
        .map(|i| (b'A' + (i * 5 % 26) as u8) as char)
        .collect();
    let refused = c.call(
        "add_rule",
        json!({"profile": "main", "level": "always", "text": format!("Use AKIA{}", &fake[..16]), "user_said": "x", "every_project": true}),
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

#[test]
fn mcp_enforces_proposed_letter_privacy_about_redaction_and_search_log_redaction() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let app = tmp.path().join("app");
    std::fs::create_dir_all(&app).unwrap();
    let user_v = inline_core::Vault::open(&vault).unwrap();
    std::fs::create_dir_all(vault.join("projects")).unwrap();
    std::fs::write(
        vault.join("projects").join("app.md"),
        format!("---\ntitle: App\nfolders:\n  - {}\n---\n", app.display()),
    )
    .unwrap();

    // User creates a private note (no explicit title: body-derived) and a shared note about it.
    let priv_note = user_v
        .add_note(inline_core::NewNote {
            title: Some("temp".into()),
            body: "SecretCapybaraLine from private note.".into(),
            ..Default::default()
        })
        .unwrap();
    let raw = std::fs::read_to_string(&priv_note.path).unwrap();
    let no_title: String = raw
        .lines()
        .filter(|l| !l.starts_with("title:"))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&priv_note.path, no_title).unwrap();

    let shared_note = user_v
        .add_note(inline_core::NewNote {
            title: Some("Public wrapper".into()),
            body: "Safe content (axolotl).".into(),
            about: Some(format!("id:{}", priv_note.id)),
            share: true,
            ..Default::default()
        })
        .unwrap();

    let mut c = Client::start(&vault);
    c.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "privacy-agent", "version": "1.0"}
        }),
    );
    c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let folder = app.to_string_lossy().into_owned();

    // 1. Agent proposes a letter WITH share: true via MCP save.
    let proposed_reply = text(&c.call(
        "save",
        json!({
            "kind": "letter",
            "about": "project:app",
            "title": "UnapprovedTapirLetter",
            "body": "Tapir instructions before approval.",
            "share": true
        }),
    ));
    assert!(
        proposed_reply.starts_with("Letter proposed"),
        "{proposed_reply}"
    );
    let letter_id = proposed_reply
        .trim_end_matches('.')
        .rsplit("Id ")
        .next()
        .unwrap()
        .to_string();

    assert_eq!(
        text(&c.call("search", json!({"query": "Tapir"}))),
        "No matches."
    );
    assert_eq!(
        c.call("get", json!({"id": letter_id}))["isError"],
        json!(true)
    );
    assert_eq!(
        c.call("ack", json!({"id": letter_id}))["isError"],
        json!(true)
    );
    assert!(!text(&c.call("start", json!({"folder": folder}))).contains("Tapir"));

    // 2. MCP get and search on shared note about private note never leak private title/id.
    let got_shared = text(&c.call("get", json!({"id": shared_note.id})));
    assert!(got_shared.contains("Safe content (axolotl)."));
    assert!(!got_shared.contains("SecretCapybaraLine"), "{got_shared}");
    assert!(!got_shared.contains(&priv_note.id), "{got_shared}");
    let search_shared = text(&c.call("search", json!({"query": "axolotl"})));
    assert!(!search_shared.contains(&priv_note.id), "{search_shared}");

    // 3. MCP search with a generated fake secret never writes the raw secret to log.jsonl.
    let fake_key = format!(
        "sk-ant-{}",
        (0..28)
            .map(|i| (b'a' + (i * 7 % 26) as u8) as char)
            .collect::<String>()
    );
    let _ = c.call("search", json!({"query": format!("find {fake_key}")}));

    drop(c.stdin);
    let _ = c.child.wait();

    let log = std::fs::read_to_string(vault.join(".inline/log.jsonl")).unwrap();
    assert!(
        !log.contains(&fake_key),
        "MCP search leaked secret into log"
    );
    assert!(log.contains("[redacted: an Anthropic API key]"));
}
#[test]
fn saved_websites_and_reminders_use_the_stdio_vault() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = Client::start(tmp.path());
    c.request(
        "initialize",
        json!({"protocolVersion":"2025-06-18","capabilities":{},
        "clientInfo":{"name":"saved-client","version":"1.0"}}),
    );
    c.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    let saved = c.call(
        "save",
        json!({"kind":"website","url":"https://example.com/manual","title":"Manual site"}),
    );
    let line = text(&saved);
    let id = line
        .trim_end_matches('.')
        .split_whitespace()
        .last()
        .unwrap();
    let fetched = c.call("get", json!({"id":id}));
    assert!(
        text(&fetched).contains("https://example.com/manual"),
        "{saved} {fetched}"
    );
    // Saving a picture via MCP returns an image block when fetched with get,
    // and string "false" for share keeps a saved website private.
    let pic = c.call(
        "save",
        json!({"kind":"picture","title":"Calm grid","file":PNG_B64,"profile":"ui"}),
    );
    assert_ne!(pic["isError"], true, "{pic}");
    let pic_id = text(&pic)
        .trim_end_matches('.')
        .split_whitespace()
        .last()
        .unwrap()
        .to_string();
    let got_pic = c.call("get", json!({"id": pic_id}));
    assert!(
        got_pic["content"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["type"] == "image" && b["data"] == PNG_B64),
        "{got_pic}"
    );
    let priv_site = c.call(
        "save",
        json!({"kind":"website","url":"https://example.com/private-ref","share":"false"}),
    );
    let priv_id = text(&priv_site)
        .trim_end_matches('.')
        .split_whitespace()
        .last()
        .unwrap()
        .to_string();
    assert_eq!(
        c.call("get", json!({"id": priv_id}))["isError"],
        json!(true)
    );
    let reminder = c.call(
        "remind",
        json!({"date":"2030-07-14","text":"Review the manual"}),
    );
    assert_ne!(reminder["isError"], true);
    drop(c.stdin);
    assert!(c.child.wait().unwrap().success());
    assert!(
        inline_core::Vault::open(tmp.path())
            .unwrap()
            .notes_due_on("2030-07-14")
            .iter()
            .any(|n| n.title == "Review the manual")
    );
}

#[cfg(windows)]
#[test]
fn agents_load_and_run_only_live_plugins() {
    use inline_core::Vault;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("vault");
    let vault = Vault::open(&root).unwrap();
    vault.new_plugin("case-changer", None, 1).unwrap();
    vault.new_plugin("waiting-one", None, 1).unwrap();
    vault.keep_plugin("case-changer").unwrap();

    let mut c = Client::start(&root);
    c.request(
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}),
    );
    c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

    let main = text(&c.call("start", json!({})));
    assert!(
        main.contains("- case-changer: Changing the case of a piece of text."),
        "{main}"
    );
    assert!(!main.contains("waiting-one"), "{main}");

    let usage = text(&c.call("load_plugin", json!({"name": "case-changer"})));
    assert!(usage.contains("## Action change-case"), "{usage}");
    let out = c.call(
        "run_plugin",
        json!({"plugin": "case-changer", "action": "change-case", "fields": {"text": "loud", "case": "UPPER"}}),
    );
    assert_ne!(out["isError"], true, "{out}");
    assert_eq!(text(&out), "LOUD");

    let refused = c.call(
        "run_plugin",
        json!({"plugin": "waiting-one", "action": "change-case", "fields": {"text": "x"}}),
    );
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(
        text(&refused).contains("isn't live for agents"),
        "{refused}"
    );
    assert_eq!(
        c.call("load_plugin", json!({"name": "waiting-one"}))["isError"],
        true
    );
    drop(c.stdin);
    assert!(c.child.wait().unwrap().success());
}

/// While the user drags something on a board, a separate `inl mcp`
/// process adds a picture, and nothing of the user's moves. The app holds a drag in memory
/// and saves it once, when it ends, as a small edit on a fresh read of the file.
#[test]
fn an_agent_adds_a_picture_during_a_drag_and_nothing_of_the_users_moves() {
    use inline_core::{BoardEdit, ImageInput, NewNode, NewSaved, Vault, What};
    let tmp = tempfile::tempdir().unwrap();
    let user = Vault::open(tmp.path()).unwrap().with_agent("app");
    let pic = |t: &str| {
        user.save_item(NewSaved {
            title: Some(t.into()),
            image: Some(ImageInput::from_arg(PNG_B64).unwrap()),
            share: Some(true),
            ..Default::default()
        })
        .unwrap()
        .id
    };
    let (a, b) = (pic("Dunes"), pic("City"));
    let board = user.new_board("Refs", None, Some(true)).unwrap();
    let r = user
        .edit_board(
            &board.slug,
            vec![
                BoardEdit::Add(NewNode::new(What::Item(a)).at(0.0, 0.0).size(200.0, 150.0)),
                BoardEdit::Add(
                    NewNode::new(What::Item(b))
                        .at(300.0, 0.0)
                        .size(200.0, 150.0),
                ),
            ],
        )
        .unwrap();
    let dragged = r.ids[0].clone().unwrap();
    let before = r.board.nodes.clone();

    // The user picks up the first picture; the app saves nothing until it's let go.
    let mut c = Client::start(tmp.path());
    c.request(
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "claude-code", "version": "1"}}),
    );
    c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let said = text(&c.call(
        "board",
        json!({"action": "add", "board": board.slug, "image": PNG_B64, "title": "Fog"}),
    ));
    assert!(said.contains("Waiting in To place"), "{said}");
    // An agent can't move what the user placed, even by asking.
    let refused = c.request(
        "tools/call",
        json!({"name": "board", "arguments": {"action": "remove", "board": board.slug, "id": dragged}}),
    );
    assert_eq!(refused["isError"], json!(true), "{refused}");

    // The drag ends: one move, on a fresh read.
    let done = user
        .edit_board(
            &board.slug,
            vec![BoardEdit::Place {
                id: dragged.clone(),
                x: Some(40.0),
                y: Some(400.0),
                w: None,
                h: None,
            }],
        )
        .unwrap();
    let after = done.board;
    for n in &before {
        let now = after
            .node(&n.id)
            .expect("everything the user placed is still there");
        if n.id == dragged {
            assert_eq!((now.x, now.y), (40, 400));
        } else {
            assert_eq!((now.x, now.y, now.w, now.h), (n.x, n.y, n.w, n.h));
        }
    }
    assert_eq!(after.nodes.len(), before.len());
    assert_eq!(after.tray.len(), 1);
    assert_eq!(after.tray[0].by, "claude-code");
    let shown = text(&c.call("board", json!({"action": "show", "board": board.slug})));
    assert!(shown.contains("Fog"), "{shown}");
}

#[test]
fn messages_over_stdio_go_by_the_clients_name_and_a_wait_hears_the_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    let user = inline_core::Vault::open(&vault).unwrap().with_agent("app");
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

    let sent = text(&c.call(
        "message",
        json!({"action": "send", "to": "you", "text": "Version 1 is on the board."}),
    ));
    assert!(sent.contains("Sent to the user"), "{sent}");
    assert!(sent.contains("the message tool's wait"), "{sent}");
    let mine = user.messages_for_me();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].from, "e2e-client", "named by its client");

    // Nothing for the agent yet: a wait of 0 says so at once.
    let none = text(&c.call("message", json!({"action": "wait"})));
    assert!(none.starts_with("Nothing yet."), "{none}");

    // The user answers one second into a 20-second wait, which returns with it.
    let answer = std::thread::spawn({
        let user = user.clone();
        let id = mine[0].id.clone();
        move || {
            std::thread::sleep(Duration::from_secs(1));
            user.reply_message(&id, "Thicker fog, please.").unwrap()
        }
    });
    let heard = text(&c.call("message", json!({"action": "wait", "wait": 20})));
    let reply = answer.join().unwrap();
    assert!(heard.contains("Thicker fog, please."), "{heard}");
    assert!(
        heard.contains("the message tool with action reply"),
        "{heard}"
    );
    assert!(
        heard.contains(&format!("action ack, id {}", reply.id)),
        "{heard}"
    );

    let acked = text(&c.call("message", json!({"action": "ack", "id": reply.id})));
    assert!(acked.contains("is answered"), "{acked}");
    let list = text(&c.call("message", json!({"action": "list"})));
    assert!(list.contains("e2e-client, you · 2 messages"), "{list}");
    assert!(!list.contains("(waiting)"), "{list}");
}

#[test]
fn a_session_takes_a_name_and_later_calls_are_made_as_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = Client::start(tmp.path());
    c.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "e2e-client", "version": "1.0"}
        }),
    );
    c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    // A name for the session: later calls are made as it.
    let named = text(&c.call(
        "agent",
        json!({"action": "start", "word": "fix", "text": "Fixing"}),
    ));
    assert!(named.starts_with("You are FIX-1."), "{named}");
    c.call(
        "message",
        json!({"action": "send", "to": "you", "text": "Done soon."}),
    );
    let v = inline_core::Vault::open(tmp.path()).unwrap();
    assert_eq!(v.all_messages()[0].from, "FIX-1");
    assert_eq!(v.agent_session("FIX-1").unwrap().tool, "e2e-client");
}

/// `inl` as the user runs it: a test has no terminal, so it says so.
fn user_inl() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_inl"));
    c.env("INLINE_TEST_PERSON", "1");
    c
}

/// The user accepts every rule that waits in UI.
fn accept_all(vault: &std::path::Path) {
    let you = inline_core::Vault::open(vault).unwrap().with_agent("app");
    for r in you.load("ui").unwrap().rules {
        if r.is_proposed() {
            you.keep(&r.id).unwrap();
        }
    }
}
