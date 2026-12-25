//! Messages between agents and the user: kept under `activity/`, written once,
//! answered by a reply or an acknowledgement, waited for without losing anything.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use inline_core::{Error, GitEnv, Vault};

struct World {
    _tmp: tempfile::TempDir,
    vault: PathBuf,
    /// The folder of project "market".
    market: PathBuf,
    /// A folder in no project.
    loose: PathBuf,
    home: PathBuf,
}

fn write(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let w = World {
            vault: root.join("vault"),
            market: root.join("work").join("market"),
            loose: root.join("work").join("loose"),
            home: root.join("home"),
            _tmp: tmp,
        };
        fs::create_dir_all(&w.market).unwrap();
        fs::create_dir_all(&w.loose).unwrap();
        fs::create_dir_all(&w.home).unwrap();
        for (name, folder) in [("market", &w.market), ("other", &root.join("work/other"))] {
            fs::create_dir_all(folder).unwrap();
            write(
                &w.vault.join("projects").join(format!("{name}.md")),
                &format!(
                    "---\ntitle: {name}\nfolders:\n  - {}\ntests: cargo test\ndata: none\n---\n",
                    folder.display()
                ),
            );
        }
        w
    }

    /// `who` working in `folder`.
    fn as_in(&self, who: &str, folder: &Path) -> Vault {
        Vault::open(&self.vault)
            .unwrap()
            .with_git_env(GitEnv {
                home: Some(self.home.clone()),
                git_config_nosystem: true,
                ..GitEnv::default()
            })
            .with_agent(who)
            .with_cwd(folder)
    }

    fn user(&self) -> Vault {
        self.as_in("app", &self.loose)
    }
    fn agent(&self, who: &str) -> Vault {
        self.as_in(who, &self.market)
    }
}

fn ids(v: &[inline_core::Message]) -> Vec<String> {
    v.iter().map(|m| m.id.clone()).collect()
}

#[test]
fn a_message_waits_until_it_is_answered_and_a_reply_comes_back() {
    let w = World::new();
    let ask = w
        .user()
        .send_message("claude-code", None, "Is the arch done?")
        .unwrap();
    assert_eq!(ask.to, "claude-code");
    assert!(
        w.vault
            .join(format!("activity/messages/{}.claude-code.md", ask.id))
            .is_file(),
        "whom it's for is in its name"
    );

    // It's for claude-code, wherever it works, and for nobody else.
    let claude = w.agent("claude-code");
    assert_eq!(
        ids(&claude.messages_for_me()),
        std::slice::from_ref(&ask.id)
    );
    assert!(w.agent("codex").messages_for_me().is_empty());
    assert!(w.user().messages_for_me().is_empty(), "not for its sender");

    // Read but not answered: still there, after a reconnect too.
    let got = claude.wait_messages(Some(Duration::ZERO), None).unwrap();
    assert_eq!(ids(&got), std::slice::from_ref(&ask.id));
    assert_eq!(
        ids(&w.agent("claude-code").messages_for_me()),
        std::slice::from_ref(&ask.id)
    );
    // --after skips what the agent already has.
    assert!(
        claude
            .wait_messages(Some(Duration::ZERO), Some(&ask.id))
            .unwrap()
            .is_empty()
    );

    // A reply answers it for the one who replied, and goes back to the user.
    let back = claude
        .reply_message(&ask.id[..8], "Yes, version 3 is up.")
        .unwrap();
    assert_eq!(back.to, "you");
    assert_eq!(back.thread, ask.id);
    assert!(claude.messages_for_me().is_empty());
    assert_eq!(
        ids(&w.user().messages_for_me()),
        std::slice::from_ref(&back.id)
    );

    // One conversation, both messages, the first one answered.
    let c = w.user().conversation(&back.id).unwrap();
    assert_eq!(ids(&c.messages), [ask.id.clone(), back.id.clone()]);
    assert!(c.messages[0].answered_by("claude-code"));
    assert!(c.messages[0].answered[0].replied);
    assert!(c.waiting, "the reply waits for the user");

    // The user acknowledges the reply without words: nothing waits any more.
    w.user().ack_message(&back.id).unwrap();
    assert!(w.user().messages_for_me().is_empty());
    assert!(!w.user().conversation(&ask.id).unwrap().waiting);
    // Twice is fine.
    assert!(
        w.user()
            .ack_message(&back.id)
            .unwrap()
            .contains("already answered")
    );
}

#[test]
fn anyone_is_taken_by_the_first_agent_that_answers_in_its_project() {
    let w = World::new();
    let ask = w
        .user()
        .send_message("anyone", Some("market"), "Who can render the arch?")
        .unwrap();
    let elsewhere = w.as_in("codex", &w.loose);
    assert!(
        elsewhere.messages_for_me().is_empty(),
        "anyone in market is for agents working there"
    );
    assert_eq!(
        ids(&w.agent("claude-code").messages_for_me()),
        std::slice::from_ref(&ask.id)
    );
    assert_eq!(
        ids(&w.agent("codex").messages_for_me()),
        std::slice::from_ref(&ask.id)
    );

    w.agent("codex").reply_message(&ask.id, "I will.").unwrap();
    assert!(
        w.agent("claude-code").messages_for_me().is_empty(),
        "taken by codex"
    );
    let late = w.agent("claude-code").reply_message(&ask.id, "Me too.");
    assert!(
        matches!(&late, Err(Error::Invalid(m)) if m.contains("codex already took")),
        "{late:?}"
    );
    // A message with no project is for any agent anywhere.
    let all = w.user().send_message("anyone", None, "Anybody?").unwrap();
    assert_eq!(ids(&elsewhere.messages_for_me()), [all.id]);
}

#[test]
fn agents_see_only_their_own_conversations_and_the_user_sees_all() {
    let w = World::new();
    let a = w
        .agent("claude-code")
        .send_message("codex", None, "Your tests broke main.")
        .unwrap();
    let b = w
        .agent("claude-code")
        .send_message("you", None, "Done for today.")
        .unwrap();
    let theirs: Vec<String> = w
        .agent("codex")
        .conversations()
        .into_iter()
        .map(|c| c.thread)
        .collect();
    assert_eq!(theirs, std::slice::from_ref(&a.id));
    assert!(w.agent("gemini").conversations().is_empty());
    assert!(matches!(
        w.agent("gemini").message(&a.id),
        Err(Error::NotFound(_))
    ));
    let all: Vec<String> = w
        .user()
        .conversations()
        .into_iter()
        .map(|c| c.thread)
        .collect();
    assert_eq!(all, [b.id.clone(), a.id.clone()], "newest first");
    // Agents can't write to themselves, and a message needs words.
    assert!(w.agent("codex").send_message("codex", None, "hi").is_err());
    assert!(w.agent("codex").send_message("you", None, "  ").is_err());
}

#[test]
fn a_secret_never_goes_into_a_message() {
    let w = World::new();
    let r = w.agent("claude-code").send_message(
        "you",
        None,
        "The key is ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    );
    assert!(matches!(r, Err(Error::Secret(_))), "{r:?}");
    assert!(w.user().conversations().is_empty());
}

#[test]
fn a_wait_returns_when_a_message_arrives_and_says_it_is_listening_meanwhile() {
    let w = World::new();
    let claude = w.agent("claude-code");
    let started = Instant::now();
    // Nothing yet: the wait runs out with nothing, and its listening file is gone after.
    assert!(
        claude
            .wait_messages(Some(Duration::from_millis(300)), None)
            .unwrap()
            .is_empty()
    );
    assert!(started.elapsed() >= Duration::from_millis(300));
    assert!(w.user().listening().is_empty());

    let waiter = std::thread::spawn({
        let v = w.agent("claude-code");
        move || {
            let t = Instant::now();
            let got = v
                .wait_messages(Some(Duration::from_secs(20)), None)
                .unwrap();
            (got, t.elapsed())
        }
    });
    // While it waits, the app can see it listening, and a sender is told so. A busy machine
    // running every test at once can take a while to start the thread.
    let until = Instant::now() + Duration::from_secs(15);
    while w.user().listening().is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    let l = w.user().listening();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].agent, "claude-code");
    assert_eq!(l[0].project.as_deref(), Some("market"));
    std::thread::sleep(Duration::from_millis(300));
    let sent = w
        .user()
        .send_message("claude-code", None, "Look at version 2.")
        .unwrap();
    assert!(sent.heard_now, "{}", sent.message);
    let (got, took) = waiter.join().unwrap();
    assert_eq!(ids(&got), [sent.id]);
    assert!(took < Duration::from_secs(5), "took {took:?}");
    assert!(
        w.user().listening().is_empty(),
        "its file goes when it returns"
    );
}

#[test]
fn a_listening_file_left_by_a_stopped_wait_counts_as_gone() {
    let w = World::new();
    let dir = w.vault.join("activity/listening");
    let me = std::process::id();
    // A live process's file counts, until it's older than 90 seconds.
    let live = dir.join(format!("claude-code-{me}.json"));
    write(
        &live,
        &format!(r#"{{"agent":"claude-code","since":"2026-12-20T10:00:00Z","pid":{me}}}"#),
    );
    // A process that has ended doesn't count at all.
    let ended = dir.join("codex-4000000000.json");
    write(
        &ended,
        r#"{"agent":"codex","since":"2026-12-20T10:00:00Z","pid":4000000000}"#,
    );
    let l = w.user().listening();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].agent, "claude-code");
    assert!(!ended.exists());
    let old = fs::File::options().write(true).open(&live).unwrap();
    old.set_modified(std::time::SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    drop(old);
    assert!(w.user().listening().is_empty());
    assert!(!live.exists());
}

#[test]
fn a_listening_file_still_being_written_is_not_counted() {
    let w = World::new();
    let me = std::process::id();
    let dir = w.vault.join("activity/listening");
    let body = format!(r#"{{"agent":"claude-code","since":"2026-12-20T10:00:00Z","pid":{me}}}"#);
    let half = dir.join(format!(".claude-code-{me}.json.01ABC.tmp"));
    write(&half, &body);
    assert!(w.user().listening().is_empty());
    assert!(half.exists(), "its writer still needs it");
    // While the file is written again, the wait counts once.
    write(&dir.join(format!("claude-code-{me}.json")), &body);
    assert_eq!(w.user().listening().len(), 1);
    // One left by a writer that was stopped is cleared like any old file.
    let old = fs::File::options().write(true).open(&half).unwrap();
    old.set_modified(std::time::SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    drop(old);
    assert_eq!(w.user().listening().len(), 1);
    assert!(!half.exists());
}

#[test]
fn messages_show_at_session_start_after_letters_until_answered() {
    let w = World::new();
    let ask = w
        .user()
        .send_message("claude-code", Some("market"), "Render a still first.")
        .unwrap();
    let s = w.agent("claude-code").start().unwrap();
    assert_eq!(s.messages, std::slice::from_ref(&ask.id));
    let at = s.text.find("# Messages for you").expect("a messages part");
    assert!(s.text[at..].contains("## From the user in market"));
    assert!(s.text[at..].contains("Render a still first."));
    assert!(s.text[at..].contains(&format!("inl msg reply --agent claude-code {}", ask.id)));
    assert!(
        s.text
            .starts_with(&w.agent("codex").start().unwrap().text[..200])
    );
    // The project says how to keep listening, in one line.
    assert!(
        s.text
            .contains("keep `inl msg wait --agent <your name>` running")
    );

    w.agent("claude-code").ack_message(&ask.id).unwrap();
    let s = w.agent("claude-code").start().unwrap();
    assert!(s.messages.is_empty());
    assert!(!s.text.contains("# Messages for you"));
}

#[test]
fn many_messages_never_push_start_past_what_a_hook_takes() {
    let w = World::new();
    let long = "A long message about the arch. ".repeat(60);
    for _ in 0..12 {
        w.user().send_message("claude-code", None, &long).unwrap();
    }
    let s = w.agent("claude-code").start().unwrap();
    assert!(
        s.text.chars().count() <= inline_core::START_CHARS,
        "{} characters",
        s.text.chars().count()
    );
    assert!(
        s.text
            .contains("more: `inl msg wait --agent claude-code --timeout 0` lists them")
    );
}

#[test]
fn two_senders_at_once_both_land() {
    let w = World::new();
    let threads: Vec<_> = (0..4)
        .map(|i| {
            let v = w.agent(&format!("agent-{i}"));
            std::thread::spawn(move || {
                for n in 0..5 {
                    v.send_message("you", None, &format!("{i}.{n}")).unwrap();
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    assert_eq!(w.user().messages_for_me().len(), 20);
}

/// A message file as Inline writes it, dated `days` ago.
fn old_message(w: &World, days: u64, thread: Option<&str>, from: &str, to: &str) -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        - days * 24 * 60 * 60 * 1000;
    let id = ulid::Ulid::from_parts(ms, rand_part()).to_string();
    if let Some(t) = thread {
        // A reply answers its message for the one who replied.
        write(
            &w.vault.join(format!("activity/answered/{t}.{from}.md")),
            &format!("---\nid: {t}\nby: {from}\nat: x\nreply: {id}\n---\n"),
        );
    }
    let thread = thread
        .map(|t| format!("thread: {t}\nreply_to: {t}\n"))
        .unwrap_or_default();
    write(
        &w.vault.join(format!("activity/messages/{id}.{to}.md")),
        &format!("---\nid: {id}\n{thread}from: {from}\nto: {to}\ncreated: x\n---\nold\n"),
    );
    id
}

fn rand_part() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos() as u128
}

#[test]
fn answered_conversations_are_cleared_after_thirty_days_and_open_ones_stay() {
    let w = World::new();
    // Answered and old: cleared, its reply too.
    let done = old_message(&w, 40, None, "you", "codex");
    let done_reply = old_message(&w, 39, Some(&done), "codex", "you");
    w.user().ack_message(&done_reply).unwrap();
    // Old but still waiting for codex: kept.
    let open = old_message(&w, 40, None, "you", "codex");
    // Answered but recent: kept.
    let recent = w.user().send_message("codex", None, "Thanks").unwrap();
    w.agent("codex").ack_message(&recent.id).unwrap();

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    assert_eq!(w.user().clear_old_messages(now).unwrap(), 2);
    let left: Vec<String> = w.user().all_messages().into_iter().map(|m| m.id).collect();
    assert_eq!(left, [open, recent.id]);
    assert!(
        fs::read_dir(w.vault.join("activity/answered"))
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().starts_with(&done_reply)),
        "its acknowledgement went too"
    );
    assert_eq!(w.user().clear_old_messages(now).unwrap(), 0);
}

#[test]
fn an_agent_takes_a_name_says_what_it_does_and_finishes_with_a_summary() {
    let w = World::new();
    let first = w
        .agent("codex")
        .start_agent("fix the tests", "Fixing the tests")
        .unwrap();
    assert_eq!(first.name, "FIX-1");
    assert_eq!(first.tool, "codex");
    assert_eq!(first.project.as_deref(), Some("market"));
    assert!(!first.finished());
    // Another agent with the same word gets the next number; another word starts at 1.
    let second = w
        .agent("claude-code")
        .start_agent("Fix", "Also fixing")
        .unwrap();
    assert_eq!(second.name, "FIX-2");
    assert_eq!(
        w.agent("codex").start_agent("textures", "").unwrap().name,
        "TEXTURES-1"
    );

    // From now on it calls as its name.
    let fix = w.agent("FIX-1");
    assert_eq!(
        fix.agent_doing("Moving the loader").unwrap().doing,
        "Moving the loader"
    );
    // Starting again as a named agent keeps the name.
    assert_eq!(fix.start_agent("other", "Still me").unwrap().name, "FIX-1");
    let done = fix.finish_agent("All 48 tests pass.", None).unwrap();
    assert!(done.finished());
    let read = w.user().agent_session("fix-1").unwrap();
    assert_eq!(read.summary, "All 48 tests pass.");
    assert_eq!(read.doing, "Still me");

    // Newest first.
    let names: Vec<String> = w
        .user()
        .agent_sessions()
        .into_iter()
        .map(|a| a.name)
        .collect();
    assert_eq!(names.len(), 3);
    assert!(names.contains(&"TEXTURES-1".to_string()));

    // Without a name, there's nothing to say it for; the user can't take one.
    assert!(matches!(
        w.agent("codex").agent_doing("x"),
        Err(Error::NotFound(_))
    ));
    assert!(w.user().start_agent("fix", "x").is_err());
    assert!(w.agent("codex").start_agent("  ", "x").is_err());
}

#[test]
fn a_message_can_point_to_a_board() {
    let w = World::new();
    let board = w
        .agent("FIX-1")
        .new_board("Lantern references", Some("project:market"), None)
        .unwrap();
    let sent = w
        .agent("FIX-1")
        .send_message_with_board(
            "you",
            None,
            "Both shadows are on the board.",
            Some("Lantern references"),
        )
        .unwrap();
    let m = w.user().message(&sent.id).unwrap();
    assert_eq!(m.board.as_deref(), Some(board.slug.as_str()));
    // A board that isn't there is refused, and nothing is sent.
    assert!(
        w.agent("FIX-1")
            .send_message_with_board("you", None, "Here.", Some("No such board"))
            .is_err()
    );
    assert_eq!(w.user().all_messages().len(), 1);
}

#[test]
fn the_knock_page_puts_working_agents_first_and_the_ones_waiting_for_you_at_the_top() {
    use inline_core::{AgentState, KnockAgent, KnockDone, KnockQueued, KnockStatus, Wait};
    let w = World::new();
    w.agent("codex")
        .start_agent("fix", "Fixing the tests")
        .unwrap();
    w.agent("codex").start_agent("textures", "Baking").unwrap();
    w.agent("claude-code")
        .start_agent("audio", "Mixing")
        .unwrap();
    // AUDIO-1 asks you something; TEXTURES-1 finishes; a codex with no name wrote long ago.
    let ask = w
        .agent("AUDIO-1")
        .send_message("you", None, "Should solo mute the sends?")
        .unwrap();
    w.agent("TEXTURES-1")
        .finish_agent("Baked the market textures.", None)
        .unwrap();
    let old = w
        .agent("codex")
        .send_message("you", None, "Hello.")
        .unwrap();
    w.user().ack_message(&old.id).unwrap();

    let knock = KnockStatus {
        requests_pending: 2,
        agents: vec![KnockAgent {
            chat: "EDITOR-9".into(),
            title: "Editor".into(),
            status_text: "Running the drag tests".into(),
            started_at: 1,
            updated_at: 2,
        }],
        input_queue: vec![KnockQueued {
            id: "r1".into(),
            chat: "EDITOR-9".into(),
            lease_seconds: 300,
        }],
        ..KnockStatus::default()
    };
    let done = [KnockDone {
        chat: "OLD-2".into(),
        summary: "Redesigned the window.".into(),
        finished_at: 5,
        ..KnockDone::default()
    }];
    let o = w.user().agents_overview(Some(&knock), &done);
    let working: Vec<&str> = o.working.iter().map(|a| a.name.as_str()).collect();
    // Both waiting ones first, then the one only working.
    assert_eq!(working.len(), 3, "{working:?}");
    assert!(working[..2].contains(&"AUDIO-1") && working[..2].contains(&"EDITOR-9"));
    assert_eq!(working[2], "FIX-1");
    let audio = o.working.iter().find(|a| a.name == "AUDIO-1").unwrap();
    assert_eq!(audio.tool, "claude-code");
    assert!(matches!(&audio.waits[0].1, Wait::Message { id, .. } if id == &ask.id));
    let editor = o.working.iter().find(|a| a.name == "EDITOR-9").unwrap();
    assert_eq!(editor.doing, "Running the drag tests");
    assert_eq!(editor.waits[0].1, Wait::Input { seconds: 300 });
    // A question asked in Knock's bar that Inline can't put with anyone.
    assert_eq!(o.other_requests, 1);

    let earlier: Vec<&str> = o.earlier.iter().map(|a| a.name.as_str()).collect();
    assert!(
        earlier.contains(&"TEXTURES-1") && earlier.contains(&"OLD-2") && earlier.contains(&"codex")
    );
    let tex = o.earlier.iter().find(|a| a.name == "TEXTURES-1").unwrap();
    assert!(matches!(tex.state, AgentState::Finished(_)));
    assert_eq!(tex.summary, "Baked the market textures.");
    let old2 = o.earlier.iter().find(|a| a.name == "OLD-2").unwrap();
    assert_eq!(old2.summary, "Redesigned the window.");
    let codex = o.earlier.iter().find(|a| a.name == "codex").unwrap();
    assert!(matches!(codex.state, AgentState::Quiet(_)));
}

#[test]
fn a_finished_agent_that_writes_afterwards_stays_finished_with_its_summary() {
    use inline_core::AgentState;
    let w = World::new();
    w.agent("codex").start_agent("tests", "Fixing").unwrap();
    let t = w.agent("TESTS-1");
    t.finish_agent("All 48 tests pass.", None).unwrap();
    let note = t
        .send_message("you", None, "Finished, see the summary.")
        .unwrap();
    w.user().ack_message(&note.id).unwrap();
    let o = w.user().agents_overview(None, &[]);
    let a = o.earlier.iter().find(|a| a.name == "TESTS-1").unwrap();
    assert!(matches!(a.state, AgentState::Finished(_)), "{:?}", a.state);
    assert_eq!(a.summary, "All 48 tests pass.");
}

#[test]
fn an_agents_file_keeps_keys_inline_does_not_know() {
    let w = World::new();
    w.agent("codex").start_agent("fix", "Fixing").unwrap();
    let file = w.vault.join("activity/agents/fix-1.md");
    let text = fs::read_to_string(&file)
        .unwrap()
        .replacen("---\n", "---\ncolor: blue\n", 1);
    fs::write(&file, text).unwrap();
    w.agent("FIX-1").agent_doing("Still fixing").unwrap();
    let after = fs::read_to_string(&file).unwrap();
    assert!(after.contains("color: blue"), "{after}");
    assert!(after.contains("doing: Still fixing"), "{after}");
}

#[test]
fn taking_a_name_says_who_is_there_and_how_to_be_woken() {
    let w = World::new();
    // Two accounts of one tool: a name each, so each waits for its own messages.
    let a = w
        .agent("claude-code")
        .start_agent("lead", "Leading")
        .unwrap();
    let alone = w.agent("claude-code").agent_hello(&a, false);
    assert!(alone.contains("inl msg wait --agent LEAD-1"));
    assert!(alone.contains("No other agent is working"));
    let b = w
        .agent("claude-code")
        .start_agent("look", "Checking")
        .unwrap();
    assert_eq!((a.name.as_str(), b.name.as_str()), ("LEAD-1", "LOOK-1"));
    let told = w.agent("LOOK-1").agent_hello(&b, false);
    assert!(told.contains("- LEAD-1 (claude-code): Leading"), "{told}");
    assert!(told.contains("--agent LOOK-1 --to LEAD-1"));
    // One that's done isn't offered.
    w.agent("LEAD-1").finish_agent("Led", None).unwrap();
    assert!(!w.agent("LOOK-1").agent_hello(&b, false).contains("LEAD-1"));
}

#[cfg(windows)]
#[test]
fn an_agent_is_seen_before_it_has_a_name_and_known_again_later() {
    use inline_core::{Caller, FIGURES};
    let w = World::new();
    let sleeper = || {
        std::process::Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let (mut one, mut two) = (sleeper(), sleeper());
    let chat = |id: &str, pid: u32| {
        w.agent("claude-code")
            .with_caller(Caller::of_process(Some(id), pid))
    };
    // Two chats start: both are here, without a name, as two different animals.
    chat("aaa", one.id()).check_in(None, true).unwrap();
    chat("bbb", two.id()).check_in(None, true).unwrap();
    let o = w.user().agents_overview(None, &[]);
    assert_eq!((o.arrived.len(), o.working.len()), (2, 0));
    assert_eq!(o.arrived[0].tool, "claude-code");
    assert_ne!(o.arrived[0].figure, o.arrived[1].figure);

    // One takes a name: it's the same animal, and no longer a stranger.
    let a = chat("aaa", one.id()).start_agent("fix", "Fixing").unwrap();
    assert_eq!(a.figure.as_deref(), Some(o.arrived[0].figure.as_str()));
    let o = w.user().agents_overview(None, &[]);
    assert_eq!((o.arrived.len(), o.working.len()), (1, 1));
    assert_eq!(o.working[0].figure, a.figure.clone().unwrap());

    // Compacted, it's told its own name; the other one is still asked for one.
    let start = chat("aaa", one.id()).start().unwrap().text;
    assert!(start.contains("You're FIX-1 in this chat"), "{start}");
    assert!(
        chat("bbb", two.id())
            .start()
            .unwrap()
            .text
            .contains("Take a name")
    );

    // A new chat in the same window takes the old one's place.
    chat("ccc", two.id()).check_in(None, true).unwrap();
    let o = w.user().agents_overview(None, &[]);
    assert_eq!(o.arrived.len(), 1);
    assert_eq!(o.arrived[0].chat.as_deref(), Some("ccc"));

    // Closed: the nameless one is gone, the named one moves to Earlier.
    for c in [&mut one, &mut two] {
        c.kill().unwrap();
        c.wait().unwrap();
    }
    let o = w.user().agents_overview(None, &[]);
    assert_eq!(
        (o.arrived.len(), o.working.len(), o.earlier.len()),
        (0, 0, 1)
    );

    // Opened again tomorrow, it's back under its name.
    let mut again = sleeper();
    chat("aaa", again.id()).check_in(None, true).unwrap();
    let o = w.user().agents_overview(None, &[]);
    assert_eq!((o.arrived.len(), o.working.len()), (0, 1));
    assert_eq!(o.working[0].name, "FIX-1");
    // Its animal can be changed, to one there is.
    let other = FIGURES
        .iter()
        .find(|f| Some(**f) != a.figure.as_deref())
        .unwrap();
    w.user().set_agent_figure("fix-1", other).unwrap();
    assert!(w.user().set_agent_figure("fix-1", "dragon").is_err());
    assert_eq!(
        &w.user().agents_overview(None, &[]).working[0].figure,
        other
    );
    again.kill().unwrap();
    again.wait().unwrap();

    // The user is nobody's agent.
    w.user()
        .with_caller(Caller::of_process(Some("mine"), std::process::id()))
        .check_in(None, false)
        .unwrap();
    assert!(w.user().here().is_empty());
}

#[test]
fn an_agent_that_waits_for_a_message_shows_as_waiting() {
    let w = World::new();
    w.agent("codex").start_agent("lead", "Leading").unwrap();
    let me = w.agent("LEAD-1");
    let wait = std::thread::spawn(move || {
        me.wait_messages(Some(std::time::Duration::from_secs(20)), None)
    });
    let mut seen = false;
    for _ in 0..100 {
        seen = w.user().agents_overview(None, &[]).working[0].listening;
        if seen {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(seen);
    w.user().send_message("LEAD-1", None, "Go on.").unwrap();
    assert_eq!(wait.join().unwrap().unwrap().len(), 1);
}

#[test]
fn a_message_reaches_an_agent_between_its_steps_once() {
    use inline_core::Caller;
    let w = World::new();
    let chat = |tool: &str| {
        w.agent(tool)
            .with_caller(Caller::of_process(Some("chat-a"), std::process::id()))
    };
    // A chat that never checked in hears nothing, and nothing goes wrong.
    assert_eq!(chat("claude-code").between_steps(), "");
    chat("claude-code").check_in(None, true).unwrap();
    let a = chat("claude-code").start_agent("fix", "Fixing").unwrap();
    // Nobody asks after its steps yet: the sender hears the old words.
    let sent = w.user().send_message(&a.name, None, "One.").unwrap();
    assert!(
        sent.message.contains("next session start"),
        "{}",
        sent.message
    );

    // The hook runs under the tool's name, and finds the one the chat took.
    let got = chat("claude-code").between_steps();
    assert!(got.starts_with("A message for you arrived"), "{got}");
    assert!(got.contains("> One."), "{got}");
    assert!(got.contains(&format!("inl msg reply --agent FIX-1 {}", sent.id)));
    // Once is enough, also while it isn't answered.
    assert_eq!(chat("claude-code").between_steps(), "");

    // The next sender hears that it arrives soon.
    let two = w.user().send_message("fix-1", None, "Two.").unwrap();
    assert!(
        two.message.contains("after its next step"),
        "{}",
        two.message
    );
    // Its own wait, or a new start, hands it over just as well.
    let waited = chat(&a.name)
        .wait_messages(Some(Duration::ZERO), None)
        .unwrap();
    assert_eq!(waited.len(), 2);
    assert_eq!(chat("claude-code").between_steps(), "");
    w.user().send_message("fix-1", None, "Three.").unwrap();
    assert!(chat(&a.name).start().unwrap().text.contains("> Three."));
    assert_eq!(chat("claude-code").between_steps(), "");

    // Another agent's message isn't its business.
    w.user().send_message("LOOK-1", None, "Not you.").unwrap();
    assert_eq!(chat("claude-code").between_steps(), "");
    // Many long ones come in parts, none lost.
    let long = "A long message about the arch. ".repeat(60);
    let ids: Vec<String> = (0..7)
        .map(|_| w.user().send_message("fix-1", None, &long).unwrap().id)
        .collect();
    let mut all = String::new();
    for _ in 0..7 {
        let part = chat("claude-code").between_steps();
        assert!(part.chars().count() < 8_000);
        all.push_str(&part);
    }
    for id in &ids {
        assert_eq!(all.matches(&format!("({id})")).count(), 1);
        assert!(all.contains(&format!("`inl msg show --agent FIX-1 {id}` has all of it")));
    }
    assert_eq!(chat("claude-code").between_steps(), "");
}

#[test]
fn a_running_wait_hands_the_message_over_itself() {
    use inline_core::Caller;
    let w = World::new();
    let me = std::process::id();
    let v = w
        .agent("claude-code")
        .with_caller(Caller::of_process(Some("chat-a"), me));
    v.check_in(None, true).unwrap();
    let a = v.start_agent("fix", "Fixing").unwrap();
    w.user().send_message(&a.name, None, "Hello.").unwrap();
    let file = w.vault.join(format!("activity/listening/fix-1-{me}.json"));
    write(
        &file,
        &format!(r#"{{"agent":"FIX-1","since":"2026-12-20T10:00:00Z","pid":{me}}}"#),
    );
    assert_eq!(v.between_steps(), "");
    // That wait was stopped before it could: the message still arrives.
    fs::remove_file(&file).unwrap();
    assert!(v.between_steps().contains("> Hello."));
}

/// A chat its tool wakes by itself, `name` for its id.
fn waking(w: &World, name: &str) -> Vault {
    let v = w
        .agent("claude-code")
        .with_caller(inline_core::Caller::of_process(
            Some(name),
            std::process::id(),
        ));
    v.check_in(None, false).unwrap();
    v
}

/// Runs the listener beside a chat and gives what it wakes the agent with.
fn listen(v: &Vault, resting: bool) -> std::thread::JoinHandle<String> {
    let v = v.clone();
    std::thread::spawn(move || v.listen_beside(resting))
}

fn wait_until(what: &str, is: impl Fn() -> bool) {
    for _ in 0..200 {
        if is() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("never happened: {what}");
}

#[test]
fn a_message_wakes_a_chat_without_the_agent_doing_anything() {
    let w = World::new();
    let v = waking(&w, "chat-a");
    // A turn's end alone starts nothing: this may be a tool that would wait for it.
    assert_eq!(v.listen_beside(true), "");
    let ear = listen(&v, false);
    wait_until("a listener", || w.user().listening().len() == 1);
    // One is enough: whatever asks for another gets out of the way at once.
    assert_eq!(v.listen_beside(false), "");
    assert!(v.woken_by_itself());
    // It took its name after the listener started. Working, it isn't shown as asleep.
    let a = v.start_agent("fix", "Fixing").unwrap();
    assert!(
        v.agent_hello(&a, false)
            .contains("come to you by themselves")
    );
    assert!(!v.agent_hello(&a, false).contains("msg wait"));
    assert_eq!(w.user().asleep().count(), 0);
    // Its turn ends.
    assert_eq!(v.listen_beside(true), "");
    wait_until("asleep under its name", || {
        w.user().asleep().collect::<Vec<_>>() == ["FIX-1"]
    });

    // Two in a row wake it once, the long one whole.
    let long = "The arch is too low. ".repeat(300);
    w.user().send_message("FIX-1", None, "First.").unwrap();
    let sent = w.user().send_message("FIX-1", None, &long).unwrap();
    assert!(sent.message.contains("listening now"), "{}", sent.message);
    let got = ear.join().unwrap();
    assert!(
        got.starts_with("Two messages for you from Inline."),
        "{got}"
    );
    assert!(got.contains("> First.") && got.contains(long.trim_end()));
    assert!(got.contains(&format!("inl msg reply --agent FIX-1 {}", sent.id)));
    assert!(got.chars().count() < 10_000);
    // Neither comes again, by another listener or a step.
    let again = listen(&v, false);
    std::thread::sleep(Duration::from_secs(1));
    assert!(!again.is_finished());
    // Its answer says it needn't wait for the next.
    let me = v.clone().with_agent("FIX-1");
    let asked = me.send_message("you", None, "Higher?").unwrap();
    assert!(asked.message.contains("comes to you by itself"));
    // Another agent's answer needs nothing back, so it's settled as it's read.
    let q = me.send_message("LOOK-1", None, "Red or blue?").unwrap();
    let r = w.agent("LOOK-1").reply_message(&q.id, "Blue.").unwrap();
    let got = again.join().unwrap();
    assert!(
        got.contains("> Blue.") && got.contains("Nothing to send back"),
        "{got}"
    );
    assert!(!got.contains("msg ack"));
    assert!(w.user().message(&r.id).unwrap().answered_by("FIX-1"));
    let again = listen(&v, false);
    wait_until("another", || w.user().listening().len() == 1);
    // Closed: the listener goes too.
    fs::remove_file(w.vault.join("activity/here/chat-a.json")).unwrap();
    assert_eq!(again.join().unwrap(), "");
    assert!(w.user().listening().is_empty());
}

#[test]
fn a_message_to_anyone_wakes_one_chat() {
    let w = World::new();
    let (a, b) = (waking(&w, "chat-a"), waking(&w, "chat-b"));
    let ears = [listen(&a, false), listen(&b, false)];
    wait_until("both", || w.user().listening().len() == 2);
    w.user()
        .send_message("anyone", None, "Who's free?")
        .unwrap();
    let [first, second] = ears;
    assert!(first.join().unwrap().contains("> Who's free?"));
    std::thread::sleep(Duration::from_secs(1));
    assert!(!second.is_finished());
    fs::remove_file(w.vault.join("activity/here/chat-b.json")).unwrap();
    assert_eq!(second.join().unwrap(), "");
}

#[test]
fn agents_that_keep_waking_each_other_are_held_back_but_the_user_never_is() {
    let w = World::new();
    let v = waking(&w, "chat-a");
    v.start_agent("fix", "Fixing").unwrap();
    // It was woken by agents all hour.
    let file = w.vault.join("activity/here/chat-a.json");
    let mut h: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    let now = h["seen_ms"].as_u64().unwrap();
    h["woken"] = serde_json::json!(vec![now; 30]);
    h["hears"] = serde_json::json!(true);
    write(&file, &h.to_string());
    let ear = listen(&v, true);
    w.agent("LEAD-1")
        .send_message("FIX-1", None, "Thanks!")
        .unwrap();
    std::thread::sleep(Duration::from_secs(3));
    assert!(!ear.is_finished());
    w.user().send_message("FIX-1", None, "Go on.").unwrap();
    // The held one isn't lost: it comes along.
    let got = ear.join().unwrap();
    assert!(
        got.contains("> Thanks!") && got.contains("> Go on."),
        "{got}"
    );
}

#[test]
fn a_chat_reads_the_same_text_once() {
    use inline_core::StartPart::{All, Main, Rest};
    let w = World::new();
    let v = waking(&w, "chat-a");
    v.wakes_by_itself();
    let hook = |part, source| v.hook_start(part, Some(source)).unwrap().0;
    let (main, rest) = (hook(Main, "startup"), hook(Rest, "startup"));
    assert!(main.contains("# Main\n") && !main.contains("# Your name"));
    assert!(rest.contains("# Your name") && !rest.contains("# Main\n"));
    assert!(rest.contains("come to you by themselves"));
    // Together they give what one hook gives.
    let all = v.start().unwrap().text;
    for line in all.lines().filter(|l| !l.is_empty()) {
        assert!(main.contains(line) || rest.contains(line), "{line}");
    }
    // Opened again, it still has all of that.
    assert_eq!(hook(Main, "resume"), "");
    assert_eq!(hook(Rest, "resume"), "");
    // A name taken in the meantime is the only news.
    v.start_agent("fix", "Fixing").unwrap();
    let news = hook(Rest, "resume");
    assert!(news.contains("You're FIX-1") && !news.contains("# Main"));

    // A profile: whole, then a line, then whole again when asked, changed or forgotten.
    let load = |again| v.load_for_chat("ui", &[], again).unwrap();
    let whole = load(false);
    assert!(whole.starts_with("# "));
    assert!(load(false).contains("earlier in this chat"));
    assert_eq!(load(true), whole);
    v.clone()
        .with_agent("you")
        .add_rule(inline_core::AddRule {
            profile: "ui".into(),
            text: "Round the corners.".into(),
            level: inline_core::Level::Always,
            why: None,
            user_said: Some("round the corners".into()),
            screenshot: None,
        })
        .unwrap();
    assert!(load(false).contains("Round the corners."));
    assert!(load(false).contains("earlier in this chat"));
    let main = hook(Main, "compact");
    assert!(main.starts_with("This chat was just compacted") && main.contains("# Main\n"));
    assert!(hook(Rest, "compact").contains("You're FIX-1"));
    assert!(load(false).starts_with("# "));
    // Connected the old way, with one hook for all of it.
    assert!(hook(All, "compact").contains("# Main\n"));
    assert!(!hook(All, "resume").contains("# Main\n"));
    // Another chat, or one Inline never heard start, reads everything.
    let other = waking(&w, "chat-b");
    for _ in 0..2 {
        assert!(
            other
                .load_for_chat("ui", &[], false)
                .unwrap()
                .starts_with("# ")
        );
    }
}
