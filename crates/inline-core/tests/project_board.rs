//! A project's own board, tabs an agent opens for the user, short ids, and keeping several
//! things at once.

use std::fs;
use std::path::PathBuf;

use inline_core::{
    AddRule, BoardEdit, Error, GitEnv, ImageInput, Kind, Level, NewNode, NewSaved, NodeKind,
    PROJECT_FRAMES, Vault, What,
};

/// A 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

struct World {
    tmp: tempfile::TempDir,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("night-market")).unwrap();
        World { tmp }
    }

    fn folder(&self) -> PathBuf {
        self.tmp.path().join("night-market")
    }

    fn by(&self, agent: &str) -> Vault {
        Vault::open(self.tmp.path().join("vault"))
            .unwrap()
            .with_git_env(GitEnv {
                home: Some(self.tmp.path().join("home")),
                git_config_nosystem: true,
                ..GitEnv::default()
            })
            .with_agent(agent)
    }
}

fn rule(v: &Vault, text: &str) -> String {
    v.add_rule(AddRule {
        profile: "ui".into(),
        text: text.into(),
        level: Level::Never,
        why: None,
        user_said: None,
        screenshot: None,
    })
    .unwrap()
    .id
}

#[test]
fn a_new_project_comes_with_a_board_every_agent_may_fill() {
    let w = World::new();
    let first = w.by("claude-code");
    first.draft_project(&w.folder()).unwrap();

    let boards = first.boards();
    assert_eq!(boards.len(), 1);
    let slug = boards[0].slug.clone();
    let board = first.find_board(&slug).unwrap();
    assert_eq!(board.about.as_deref(), Some("project:night-market"));
    assert!(board.shared);
    let frames: Vec<&str> = board.nodes.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(frames, PROJECT_FRAMES);
    assert!(board.nodes.iter().all(|n| n.open && n.by.is_none()));

    // Another agent puts something straight in a frame, by its name.
    let second = w.by("codex");
    let note = NewNode {
        frame: Some("documents".into()),
        ..NewNode::new(What::Text("The plan, in one page".into()))
    };
    let done = second
        .edit_board(&slug, vec![BoardEdit::Add(note)])
        .unwrap();
    let id = done.ids[0].clone().unwrap();
    let board = second.find_board(&slug).unwrap();
    let docs = board.nodes.iter().find(|n| n.text == "Documents").unwrap();
    let card = board.nodes.iter().find(|n| n.id == id).unwrap();
    assert!(card.x >= docs.x && card.x < docs.x + docs.w);
    assert!(card.y >= docs.y && card.y < docs.y + docs.h);

    // The frames stay the user's: no agent removes one, and none opens its own to others.
    let gone = second.edit_board(
        &slug,
        vec![BoardEdit::Remove {
            id: docs.id.clone(),
        }],
    );
    assert!(gone.is_err());
    let mine = NewNode::new(What::Frame("Mine".into())).open();
    second
        .edit_board(&slug, vec![BoardEdit::Add(mine)])
        .unwrap();
    let board = second.find_board(&slug).unwrap();
    let mine = board.nodes.iter().find(|n| n.text == "Mine").unwrap();
    assert_eq!((mine.kind, mine.open), (NodeKind::Frame, false));

    // One board is enough.
    assert_eq!(w.by("app").give_projects_boards(), 0);
}

#[test]
fn a_project_from_before_gets_its_board_when_asked() {
    let w = World::new();
    let v = w.by("app");
    fs::create_dir_all(w.tmp.path().join("vault/projects")).unwrap();
    fs::write(
        w.tmp.path().join("vault/projects/old.md"),
        "---\ntitle: Old one\n---\n",
    )
    .unwrap();
    assert!(v.boards().is_empty());
    assert_eq!(v.give_projects_boards(), 1);
    assert_eq!(v.boards()[0].about.as_deref(), Some("project:old"));
    assert_eq!(v.boards()[0].title, "Old one board");
}

#[test]
fn undoing_a_project_takes_its_empty_board_along() {
    let w = World::new();
    let v = w.by("app");
    let made = v.draft_project(&w.folder()).unwrap();
    v.undo(made.op.as_deref()).unwrap();
    assert!(v.projects().0.is_empty());
    assert!(v.boards().is_empty());

    // With something on it, it stays.
    let made = v.draft_project(&w.folder()).unwrap();
    let slug = v.boards()[0].slug.clone();
    let words = NewNode::new(What::Text("Lanterns first".into()));
    v.edit_board(&slug, vec![BoardEdit::Add(words)]).unwrap();
    v.undo(made.op.as_deref()).unwrap();
    assert_eq!(v.boards().len(), 1);
}

#[test]
fn an_agent_opens_a_tab_once() {
    let w = World::new();
    let agent = w.by("claude-code");
    agent.draft_project(&w.folder()).unwrap();
    let app = w.by("app");
    assert!(app.take_shown().is_empty());

    agent.show_user("project:night-market").unwrap();
    agent.show_user("project:night-market").unwrap();
    agent.show_user("profile:ui").unwrap();
    let asked: Vec<(String, String)> = app.take_shown().into_iter().map(|s| (s.at, s.by)).collect();
    let by = || "claude-code".to_string();
    assert_eq!(
        asked,
        [
            ("project:night-market".to_string(), by()),
            ("profile:ui".to_string(), by())
        ]
    );
    assert!(app.take_shown().is_empty(), "each is given once");

    for nothing in [
        "board:nope",
        "project:nope",
        "profile:nope",
        "plugin:nope",
        "zzzzzzzz",
    ] {
        assert!(agent.show_user(nothing).is_err(), "{nothing}");
    }
    assert!(app.take_shown().is_empty());
}

#[test]
fn a_short_id_finds_its_picture() {
    let w = World::new();
    let app = w.by("app");
    let save = |title: &str, share| {
        app.save_item(NewSaved {
            title: Some(title.into()),
            image: Some(ImageInput::Bytes(PNG.to_vec())),
            share: Some(share),
            ..Default::default()
        })
        .unwrap()
        .id
    };
    let open = save("Loading screen", true);
    let hidden = save("Not for agents", false);
    let agent = w.by("claude-code");
    let short = |id: &str| inline_core::short_code(id);
    assert_eq!(short(&open).len(), 5);

    for asked in [
        short(&open),
        short(&open)[1..].to_string(),
        short(&open).to_uppercase(),
    ] {
        let got = agent.get(&asked).unwrap();
        assert!(got.text.contains("Loading screen"), "{asked}");
    }
    // A private one reads like an id nobody has.
    let no = agent.get(&short(&hidden)).unwrap_err();
    assert!(matches!(no, Error::NotFound(_)), "{no}");
}

#[test]
fn several_are_kept_as_one_change() {
    let w = World::new();
    let agent = w.by("claude-code");
    let ids = [
        rule(&agent, "Tall pills with small text"),
        rule(&agent, "Grey text on grey"),
        rule(&agent, "Three fonts on one page"),
    ];
    let app = w.by("app");
    let waiting = || {
        app.load("ui")
            .unwrap()
            .items()
            .filter(|i| i.kind == Kind::Rule && i.needs_review())
            .count()
    };
    assert_eq!(waiting(), 3);
    // One was already answered, and one id is nobody's.
    app.keep(&ids[0]).unwrap();
    let kept = app
        .keep_these(&[&ids[0], &ids[1], &ids[2], "01ZZZZZZZZZZZZZZZZZZZZZZZZ"])
        .unwrap();
    assert_eq!(waiting(), 0);
    app.undo(kept.op.as_deref()).unwrap();
    assert_eq!(waiting(), 2, "undone whole");
}
