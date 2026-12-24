//! Previews: an agent shows the user its work on the project's board, version by
//! version; the user's words and marks come back to the agent as a message.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use inline_core::{
    BoardEdit, GitEnv, Mark, MarkKind, NewNode, NewPreview, PreviewState, Target, Vault, What,
};

/// A 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// Another 1x1 PNG (black).
const PNG_B: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x60, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x01, 0xE5, 0x27, 0xDE, 0xFC, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

struct World {
    _tmp: tempfile::TempDir,
    vault: PathBuf,
    market: PathBuf,
    loose: PathBuf,
    home: PathBuf,
}

fn write(p: &Path, bytes: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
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
        fs::create_dir_all(&w.loose).unwrap();
        fs::create_dir_all(&w.home).unwrap();
        fs::create_dir_all(&w.market).unwrap();
        write(
            &w.vault.join("projects/market.md"),
            format!(
                "---\ntitle: Night market\nfolders:\n  - {}\ntests: cargo test\ndata: none\n---\n",
                w.market.display()
            )
            .as_bytes(),
        );
        write(&w.market.join("arch.png"), PNG);
        write(&w.market.join("arch-2.png"), PNG_B);
        write(&w.market.join("notes.txt"), b"not a picture");
        w
    }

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

    fn publish(&self, who: &str, file: &str, of: Option<&str>) -> inline_core::Published {
        self.agent(who)
            .publish_preview(NewPreview {
                file: self.market.join(file),
                title: Some("The arch at dusk".into()),
                of: of.map(str::to_owned),
                ..NewPreview::default()
            })
            .unwrap()
    }

    fn market_board(&self) -> inline_core::Board {
        self.user()
            .place_board(&Target::Project("market".into()))
            .unwrap()
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

#[test]
fn a_new_version_takes_the_old_ones_place_on_the_projects_board() {
    let w = World::new();
    let p1 = w.publish("claude-code", "arch.png", None);
    assert_eq!(p1.version, 1);
    assert_eq!(p1.project, "market", "the project comes from the folder");
    assert!(p1.path.starts_with(w.vault.join("activity/previews")));
    assert_eq!(fs::read(&p1.path).unwrap(), PNG, "a copy of the file");
    assert!(p1.message.contains(&p1.path.display().to_string()));

    // The user hears of it, and the app puts it on the board, once.
    let convs = w.user().conversations();
    assert!(
        convs[0].waiting,
        "a preview ready for review waits for the user"
    );
    assert_eq!(
        convs[0].thread, p1.id,
        "a preview's id is its conversation's"
    );
    assert_eq!(w.user().place_previews().unwrap(), 1);
    assert_eq!(w.user().place_previews().unwrap(), 0);
    let board = w.market_board();
    let nodes: Vec<_> = board.nodes.iter().filter(|n| n.preview.is_some()).collect();
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].by.as_deref(), Some("claude-code"));
    assert!(nodes[0].file.as_deref().unwrap().ends_with("/v1.png"));

    // Version 2 shows in its place, without another node.
    let p2 = w.publish("claude-code", "arch-2.png", Some(&p1.id[..8]));
    assert_eq!((p2.id.as_str(), p2.version), (p1.id.as_str(), 2));
    assert_eq!(w.user().place_previews().unwrap(), 0);
    let board = w.market_board();
    let nodes: Vec<_> = board.nodes.iter().filter(|n| n.preview.is_some()).collect();
    assert_eq!(nodes.len(), 1, "the new version takes the old one's place");
    assert!(nodes[0].file.as_deref().unwrap().ends_with("/v2.png"));
    assert_eq!(
        fs::read(&p1.path).unwrap(),
        PNG,
        "version 1 stays as it was"
    );
    let p = w.user().preview(&p1.id).unwrap();
    assert_eq!(p.versions.len(), 2);
    assert_eq!(p.sentence(), "Version 2 from claude-code, ready for you.");

    // The board's summary has the new version as its newest, for the tab's dot.
    let summary = w
        .user()
        .boards()
        .into_iter()
        .find(|b| b.slug == board.slug)
        .unwrap();
    assert!(summary.newest.is_some());

    // Taken off by the user, it doesn't come back, even when the board is opened again.
    let id = nodes[0].id.clone();
    w.user()
        .edit_board(&board.slug, vec![BoardEdit::Remove { id }])
        .unwrap();
    w.market_board();
    assert_eq!(w.user().place_previews().unwrap(), 0);
    assert!(
        w.market_board().nodes.iter().all(|n| n.preview.is_none()),
        "a preview the user took off stays off"
    );
}

#[test]
fn only_the_agent_that_published_a_preview_adds_versions_to_it() {
    let w = World::new();
    let p = w.publish("claude-code", "arch.png", None);
    let err = w
        .agent("codex")
        .publish_preview(NewPreview {
            file: w.market.join("arch-2.png"),
            of: Some(p.id.clone()),
            ..NewPreview::default()
        })
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("There's no preview"),
        "another agent doesn't even see it: {err}"
    );
    assert!(w.agent("codex").previews().is_empty());
    assert_eq!(w.agent("claude-code").previews().len(), 1);
    assert_eq!(w.user().previews().len(), 1);
}

#[test]
fn what_a_preview_refuses() {
    let w = World::new();
    let user = w.user().publish_preview(NewPreview {
        file: w.market.join("arch.png"),
        project: Some("market".into()),
        ..NewPreview::default()
    });
    assert!(user.unwrap_err().to_string().contains("agents show you"));
    let text = w.agent("claude-code").publish_preview(NewPreview {
        file: w.market.join("notes.txt"),
        ..NewPreview::default()
    });
    assert!(text.unwrap_err().to_string().contains("is a picture"));
    let nowhere = w
        .as_in("claude-code", &w.loose)
        .publish_preview(NewPreview {
            file: w.market.join("arch.png"),
            ..NewPreview::default()
        });
    assert!(nowhere.unwrap_err().to_string().contains("--project"));
    let missing = w.agent("claude-code").publish_preview(NewPreview {
        file: w.market.join("gone.png"),
        ..NewPreview::default()
    });
    assert!(missing.unwrap_err().to_string().contains("no file"));

    // Agents never put a preview on a board themselves.
    let p = w.publish("claude-code", "arch.png", None);
    let board = w.market_board();
    let err = w
        .agent("claude-code")
        .edit_board(
            &board.slug,
            vec![BoardEdit::Add(NewNode::new(What::Preview(p.id)))],
        )
        .unwrap_err();
    assert!(err.to_string().contains("no board") || err.to_string().contains("by itself"));
}

#[test]
fn feedback_with_marks_comes_back_to_the_agents_wait_and_the_version_never_changes() {
    let w = World::new();
    let p = w.publish("claude-code", "arch.png", None);
    let circle = Mark {
        kind: MarkKind::Circle,
        x1: 0.0,
        y1: 0.0,
        x2: 1.0,
        y2: 1.0,
        colour: inline_core::MARK_RED.into(),
        width: 4.0,
        text: None,
    };
    let sent = w
        .user()
        .preview_feedback(&p.id, Some(1), "The lamp is too bright.", &[circle])
        .unwrap();
    assert_eq!(sent.to, "claude-code");
    assert_eq!(
        fs::read(&p.path).unwrap(),
        PNG,
        "marks never go on the copy"
    );

    let agent = w.agent("claude-code");
    let heard = agent
        .wait_messages(Some(Duration::from_secs(0)), None)
        .unwrap();
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].preview.as_deref(), Some(p.id.as_str()));
    assert_eq!(heard[0].version, Some(1));
    let text = inline_core::messages_text(&agent, &heard, "claude-code", false);
    assert!(
        text.contains("About version 1 of “The arch at dusk”"),
        "{text}"
    );
    assert!(text.contains("marked it in red: a circle"), "{text}");
    let drawn = w
        .user()
        .feedback_of(&p.id, &sent.id)
        .unwrap()
        .picture
        .unwrap();
    assert!(drawn.is_file());
    assert!(text.contains(&drawn.display().to_string()), "{text}");

    // The next version answers the feedback, so it stops waiting for the agent.
    w.publish("claude-code", "arch-2.png", Some(&p.id));
    assert!(
        agent
            .wait_messages(Some(Duration::from_secs(0)), None)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn work_in_progress_waits_for_nobody_and_looks_right_finishes_it() {
    let w = World::new();
    let p = w
        .agent("claude-code")
        .publish_preview(NewPreview {
            file: w.market.join("arch.png"),
            state: Some(PreviewState::Wip),
            caption: Some("Blocking out the arch.".into()),
            tags: vec!["lighting".into()],
            ..NewPreview::default()
        })
        .unwrap();
    assert!(!w.user().conversations()[0].waiting);
    let pv = w.user().preview(&p.id).unwrap();
    assert_eq!(pv.state(), PreviewState::Wip);
    assert_eq!(pv.versions[0].tags, vec!["lighting".to_string()]);
    assert_eq!(pv.title, "arch", "the title defaults to the file's name");
    assert_eq!(
        w.user().conversation(&p.id).unwrap().messages[0].text,
        "Blocking out the arch."
    );

    w.publish("claude-code", "arch-2.png", Some(&p.id));
    assert!(w.user().conversations()[0].waiting);
    w.user().finish_preview(&p.id, None).unwrap();
    let pv = w.user().preview(&p.id).unwrap();
    assert_eq!(pv.state(), PreviewState::Done);
    assert_eq!(pv.sentence(), "Finished. Version 2 from claude-code.");
    let heard = w
        .agent("claude-code")
        .wait_messages(Some(Duration::from_secs(0)), None)
        .unwrap();
    assert!(
        heard[0].text.starts_with("Looks right"),
        "{}",
        heard[0].text
    );
    assert!(
        w.user().finish_preview(&p.id, None).is_err(),
        "finished once"
    );
    assert!(
        w.agent("claude-code").finish_preview(&p.id, None).is_err(),
        "only the user finishes a preview"
    );

    // A newer version is ready for you again, and can be finished in its turn; it may rename it.
    w.agent("claude-code")
        .publish_preview(NewPreview {
            file: w.market.join("arch.png"),
            of: Some(p.id.clone()),
            title: Some("The arch at night".into()),
            ..NewPreview::default()
        })
        .unwrap();
    let pv = w.user().preview(&p.id).unwrap();
    assert_eq!(pv.state(), PreviewState::Review);
    assert_eq!(pv.title, "The arch at night", "the newest version's title");
    w.user().finish_preview(&p.id, Some(3)).unwrap();
    assert_eq!(w.user().preview(&p.id).unwrap().state(), PreviewState::Done);
}

#[test]
fn a_kept_preview_outlives_the_clearing_and_the_others_go_with_their_board_nodes() {
    let w = World::new();
    let kept = w.publish("claude-code", "arch.png", None);
    let gone = w.publish("claude-code", "arch-2.png", None);
    let user = w.user();
    user.place_previews().unwrap();
    for c in user.conversations() {
        user.ack_message(&c.last().id).unwrap();
    }
    let item = user.keep_preview(&kept.id, None).unwrap();
    assert_eq!(
        user.keep_preview(&kept.id, None).unwrap(),
        item,
        "kept once"
    );
    let saved = user
        .saved_items()
        .into_iter()
        .find(|n| n.id == item)
        .expect("kept as a saved picture");
    assert_eq!(
        saved.doc.get_str("about").as_deref(),
        Some("project:market"),
        "of the project"
    );
    assert!(saved.is_shared(), "a reference is one agents see");

    let month = 31 * 24 * 60 * 60 * 1000;
    user.clear_old_messages(now_ms() + month).unwrap();
    assert!(user.read_preview_exists(&kept.id));
    assert!(
        !w.vault
            .join(format!("activity/previews/{}", gone.id))
            .join("v1.png")
            .exists()
    );
    let on_board: Vec<String> = w
        .market_board()
        .nodes
        .iter()
        .filter_map(|n| n.preview.clone())
        .collect();
    assert_eq!(
        on_board,
        vec![kept.id.clone()],
        "the cleared one came off the board"
    );
}

trait Exists {
    fn read_preview_exists(&self, id: &str) -> bool;
}
impl Exists for Vault {
    fn read_preview_exists(&self, id: &str) -> bool {
        self.preview(id).is_ok()
    }
}
