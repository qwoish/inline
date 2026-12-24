//! Boards: the file, small edits, who may do what, and undo.

use std::fs;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Instant;

use inline_core::{
    Align, BoardEdit, Dash, End, Fill, Font, ImageInput, Ink, NewNode, NewSaved, NodeKind, Target,
    TextSize, Vault, What, Width,
};

/// A 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn user(root: &std::path::Path) -> Vault {
    Vault::open(root).unwrap().with_agent("app")
}

fn agent(root: &std::path::Path) -> Vault {
    Vault::open(root).unwrap().with_agent("claude-code")
}

fn picture(v: &Vault, title: &str, share: bool) -> String {
    v.save_item(NewSaved {
        title: Some(title.into()),
        image: Some(ImageInput::Bytes(PNG.to_vec())),
        share: Some(share),
        ..Default::default()
    })
    .unwrap()
    .id
}

fn add(v: &Vault, board: &str, what: What, x: f64, y: f64) -> String {
    let r = v
        .edit_board(board, vec![BoardEdit::Add(NewNode::new(what).at(x, y))])
        .unwrap();
    r.ids[0].clone().unwrap()
}

fn place(id: &str, x: f64, y: f64) -> BoardEdit {
    BoardEdit::Place {
        id: id.into(),
        x: Some(x),
        y: Some(y),
        w: None,
        h: None,
    }
}

#[test]
fn a_board_is_a_json_canvas_file_with_whole_numbers() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let b = v.new_board("Mood board", None, None).unwrap();
    assert_eq!(b.rel, "boards/mood-board.canvas");
    assert!(!b.shared, "a loose board starts private");
    let pic = picture(&v, "Neon sign", false);
    let p = add(&v, "mood-board", What::Item(pic.clone()), 10.4, 20.6);
    let t = add(&v, "mood-board", What::Text("Moodier".into()), 400.0, 20.0);
    let r = v
        .edit_board(
            "mood-board",
            vec![BoardEdit::Connect {
                from: End::Node(t.clone()),
                to: End::Node(p.clone()),
                label: Some("this one".into()),
                ink: None,
            }],
        )
        .unwrap();
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(tmp.path().join(&b.rel)).unwrap()).unwrap();
    let node = &raw["nodes"][0];
    assert_eq!(node["type"], "file");
    assert_eq!(node["x"], 10);
    assert_eq!(node["y"], 21);
    assert!(node["width"].is_i64() && node["height"].is_i64());
    assert_eq!(node["inline"]["item"], pic.as_str());
    assert!(
        node["file"].as_str().unwrap().starts_with("notes/"),
        "{node}"
    );
    let edge = &raw["edges"][0];
    assert_eq!(edge["fromNode"], t.as_str());
    assert_eq!(edge["toNode"], p.as_str());
    assert_eq!(edge["label"], "this one");
    assert_eq!(r.board.edges.len(), 1);
    assert_eq!(r.board.nodes[0].kind, NodeKind::Picture);

    // A board about a place starts shared, and frames sit under everything.
    fs::create_dir_all(tmp.path().join("projects")).unwrap();
    fs::write(
        tmp.path().join("projects/night-market.md"),
        "---
title: Night market
purpose: A game.
---
",
    )
    .unwrap();
    let shared = v
        .new_board("Night market", Some("project:night-market"), None)
        .unwrap();
    assert!(shared.shared);
    add(&v, &shared.slug, What::Text("a".into()), 0.0, 0.0);
    add(
        &v,
        &shared.slug,
        What::Frame("Lighting".into()),
        -20.0,
        -20.0,
    );
    let b = v.find_board("Night market").unwrap();
    assert_eq!(b.nodes[0].kind, NodeKind::Frame);
    assert!(b.nodes[0].holds(&b.nodes[1]) || b.nodes[0].w > 0);
}

#[test]
fn two_writers_editing_different_items_both_keep_their_work() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let v = user(&root);
    v.new_board("Shared", None, Some(true)).unwrap();
    let a = add(&v, "shared", What::Text("A".into()), 0.0, 0.0);
    let b = add(&v, "shared", What::Text("B".into()), 500.0, 0.0);
    let pics: Vec<String> = (0..10)
        .map(|i| picture(&v, &format!("p{i}"), true))
        .collect();

    let rounds = 25;
    let barrier = Arc::new(Barrier::new(3));
    let mut handles = Vec::new();
    for (id, dx) in [(a.clone(), 0.0), (b.clone(), 500.0)] {
        let (root, barrier) = (root.clone(), Arc::clone(&barrier));
        handles.push(thread::spawn(move || {
            let v = user(&root);
            barrier.wait();
            for i in 0..rounds {
                v.edit_board("shared", vec![place(&id, dx + i as f64, i as f64 * 2.0)])
                    .unwrap();
            }
        }));
    }
    {
        let (root, barrier) = (root.clone(), Arc::clone(&barrier));
        handles.push(thread::spawn(move || {
            let v = agent(&root);
            barrier.wait();
            for p in pics {
                v.edit_board("shared", vec![BoardEdit::Add(NewNode::new(What::Item(p)))])
                    .unwrap();
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let board = v.find_board("shared").unwrap();
    let last = (rounds - 1) as i64;
    let na = board.node(&a).unwrap();
    let nb = board.node(&b).unwrap();
    assert_eq!((na.x, na.y), (last, last * 2));
    assert_eq!((nb.x, nb.y), (500 + last, last * 2));
    assert_eq!(
        board.tray.len(),
        10,
        "every agent addition waits in To place"
    );
    assert_eq!(
        board.nodes.len(),
        2,
        "nothing of the agent's landed on the board"
    );
}

#[test]
fn an_agent_never_touches_the_users_things() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("Refs", None, Some(true)).unwrap();
    let mine = add(&v, "refs", What::Text("Mine".into()), 0.0, 0.0);
    let other = add(&v, "refs", What::Box("Box".into()), 300.0, 0.0);
    let ag = agent(tmp.path());

    let refused = [
        place(&mine, 50.0, 50.0),
        BoardEdit::Place {
            id: mine.clone(),
            x: None,
            y: None,
            w: Some(900.0),
            h: None,
        },
        BoardEdit::Words {
            id: mine.clone(),
            text: "Changed".into(),
        },
        BoardEdit::Style {
            id: mine.clone(),
            big: Some(true),
            color: None,
        },
        BoardEdit::Remove { id: mine.clone() },
        BoardEdit::Add(NewNode::new(What::Text("loose words".into()))),
        BoardEdit::Connect {
            from: End::Node(mine.clone()),
            to: End::Point(900, 900),
            label: None,
            ink: None,
        },
    ];
    for e in refused {
        let err = ag.edit_board("refs", vec![e.clone()]);
        assert!(err.is_err(), "{e:?} should be refused");
    }
    // A refused edit in a batch stops the whole batch.
    let pic = picture(&v, "shared pic", true);
    assert!(
        ag.edit_board(
            "refs",
            vec![
                BoardEdit::Add(NewNode::new(What::Item(pic.clone()))),
                BoardEdit::Remove { id: other.clone() },
            ],
        )
        .is_err()
    );
    assert!(v.find_board("refs").unwrap().tray.is_empty());

    // What an agent may do: add to To place, make a frame, and fill and move its own frame.
    let r = ag
        .edit_board(
            "refs",
            vec![BoardEdit::Add(NewNode::new(What::Item(pic.clone())))],
        )
        .unwrap();
    assert_eq!(r.to_place, 1);
    let r = ag
        .edit_board(
            "refs",
            vec![BoardEdit::Add(
                NewNode::new(What::Frame("Claude's picks".into())).at(0.0, 0.0),
            )],
        )
        .unwrap();
    let frame = r.ids[0].clone().unwrap();
    let f = r.board.node(&frame).unwrap().clone();
    let b = r.board.clone();
    let user_right = b
        .nodes
        .iter()
        .filter(|n| n.by.is_none())
        .map(|n| n.right())
        .max()
        .unwrap();
    assert!(
        f.x > user_right,
        "an agent's frame lands clear of the user's things"
    );
    let mut inside = NewNode::new(What::Text("Why these".into()));
    inside.frame = Some(frame.clone());
    let r = ag.edit_board("refs", vec![BoardEdit::Add(inside)]).unwrap();
    let words = r.ids[0].clone().unwrap();
    let f = r.board.node(&frame).unwrap();
    assert!(f.holds(r.board.node(&words).unwrap()));
    assert_eq!(
        r.board.node(&words).unwrap().by.as_deref(),
        Some("claude-code")
    );
    ag.edit_board(
        "refs",
        vec![place(&frame, 2000.0, 0.0), place(&words, 2030.0, 60.0)],
    )
    .unwrap();
    ag.edit_board(
        "refs",
        vec![BoardEdit::Connect {
            from: End::Node(words.clone()),
            to: End::Node(mine.clone()),
            label: Some("see".into()),
            ink: None,
        }],
    )
    .unwrap();

    let after = v.find_board("refs").unwrap();
    let m = after.node(&mine).unwrap();
    assert_eq!((m.x, m.y, m.text.as_str(), m.big), (0, 0, "Mine", false));
    assert!(after.node(&other).is_some());
    // Another agent can't touch the first agent's frame either.
    let other_agent = Vault::open(tmp.path()).unwrap().with_agent("codex");
    assert!(
        other_agent
            .edit_board("refs", vec![BoardEdit::Remove { id: frame }])
            .is_err()
    );
}

#[test]
fn keys_inline_doesnt_know_survive_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    fs::create_dir_all(tmp.path().join("boards")).unwrap();
    let file = tmp.path().join("boards/from-elsewhere.canvas");
    fs::write(
        &file,
        r#"{
  "nodes": [
    {"id":"a","type":"text","text":"Hello","x":0,"y":0,"width":200,"height":60,"color":"4","styleAttributes":{"shape":"pill"},"inline":{"mood":"warm"}},
    {"id":"b","type":"text","text":"There","x":300,"y":0,"width":200,"height":60}
  ],
  "edges": [{"id":"e","fromNode":"a","toNode":"b","fromSide":"right","toSide":"left","toEnd":"arrow","weight":3}],
  "metadata": {"version":"1.0-1.0","frontmatter":{}},
  "inline": {"title":"From elsewhere","share":"private","theme":"x"}
}"#,
    )
    .unwrap();
    v.edit_board(
        "from-elsewhere",
        vec![
            place("a", 40.0, 40.0),
            BoardEdit::Words {
                id: "a".into(),
                text: "Hello again".into(),
            },
            BoardEdit::Flip { id: "e".into() },
            BoardEdit::Add(NewNode::new(What::Text("New".into())).at(0.0, 300.0)),
        ],
    )
    .unwrap();
    let raw: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(raw["metadata"]["version"], "1.0-1.0");
    assert_eq!(raw["inline"]["theme"], "x");
    let a = &raw["nodes"][0];
    assert_eq!(a["styleAttributes"]["shape"], "pill");
    assert_eq!(a["color"], "4");
    assert_eq!(a["inline"]["mood"], "warm");
    assert_eq!(
        (a["x"].as_i64(), a["text"].as_str()),
        (Some(40), Some("Hello again"))
    );
    let e = &raw["edges"][0];
    assert_eq!(e["weight"], 3);
    assert_eq!(e["toEnd"], "arrow");
    assert_eq!(
        (e["fromNode"].as_str(), e["fromSide"].as_str()),
        (Some("b"), Some("left"))
    );
    // Key order stays too, so the file diffs cleanly.
    let keys: Vec<&String> = raw.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["nodes", "edges", "metadata", "inline"]);
}

#[test]
fn private_items_never_show_in_what_agents_read() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("Moods", None, Some(true)).unwrap();
    let secret = picture(&v, "Holiday photo", false);
    let open = picture(&v, "Poster", true);
    let s = add(&v, "moods", What::Item(secret.clone()), 0.0, 0.0);
    let o = add(&v, "moods", What::Item(open.clone()), 400.0, 0.0);
    v.edit_board(
        "moods",
        vec![
            BoardEdit::Connect {
                from: End::Node(o.clone()),
                to: End::Node(s.clone()),
                label: Some("like the holiday".into()),
                ink: None,
            },
            BoardEdit::Connect {
                from: End::Node(s.clone()),
                to: End::Point(900, 900),
                label: Some("loose".into()),
                ink: None,
            },
        ],
    )
    .unwrap();
    v.new_board("Diary", None, None).unwrap();
    add(&v, "diary", What::Text("Just mine".into()), 0.0, 0.0);

    let ag = agent(tmp.path());
    let text = ag.board_text("moods").unwrap();
    assert!(text.contains("Poster") && text.contains(&open), "{text}");
    for leak in [
        secret.as_str(),
        "Holiday",
        s.as_str(),
        "like the holiday",
        "loose",
    ] {
        assert!(!text.contains(leak), "agent text shows {leak}:\n{text}");
    }
    let (b, things) = ag.board_for_caller("moods").unwrap();
    assert_eq!(b.nodes.len(), 1);
    assert!(b.edges.is_empty());
    assert!(!things.keys().any(|k| k.eq_ignore_ascii_case(&secret)));
    let json = serde_json::to_string(&b).unwrap();
    assert!(!json.contains(&secret) && !json.contains("Holiday"));
    // A hidden item can't be probed by editing it either.
    let r = ag.edit_board("moods", vec![place(&s, 1.0, 1.0)]).unwrap();
    assert_eq!(r.skipped.len(), 1);
    assert!(
        ag.edit_board(
            "moods",
            vec![BoardEdit::Add(NewNode::new(What::Item(secret.clone())))]
        )
        .is_err()
    );

    // A private board doesn't exist for agents.
    assert!(ag.find_board("diary").is_err());
    assert!(ag.board_text("diary").is_err());
    assert!(ag.boards().iter().all(|b| b.slug != "diary"));
    assert!(v.boards().iter().any(|b| b.slug == "diary"));
}

#[test]
fn undo_reverses_only_your_own_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("Plan", None, Some(true)).unwrap();
    let a = add(&v, "plan", What::Text("A".into()), 0.0, 0.0);
    let b = add(&v, "plan", What::Circle("B".into()), 400.0, 0.0);
    v.edit_board(
        "plan",
        vec![BoardEdit::Connect {
            from: End::Node(a.clone()),
            to: End::Node(b.clone()),
            label: None,
            ink: None,
        }],
    )
    .unwrap();
    let loose = v
        .edit_board(
            "plan",
            vec![BoardEdit::Connect {
                from: End::Node(b.clone()),
                to: End::Point(700, 300),
                label: Some("out".into()),
                ink: None,
            }],
        )
        .unwrap()
        .ids[0]
        .clone()
        .unwrap();
    let start = v.find_board("plan").unwrap();

    let mut undo = Vec::new();
    for edits in [
        vec![place(&a, 90.0, 90.0), place(&b, 500.0, 40.0)],
        vec![BoardEdit::Words {
            id: a.clone(),
            text: "A, renamed".into(),
        }],
        vec![BoardEdit::Style {
            id: a.clone(),
            big: Some(true),
            color: Some(Some("1".into())),
        }],
        vec![BoardEdit::Remove { id: b.clone() }],
        vec![BoardEdit::Add(
            NewNode::new(What::Box("new".into())).at(0.0, 400.0),
        )],
    ] {
        undo.push(v.edit_board("plan", edits).unwrap().undo);
    }
    let mid = v.find_board("plan").unwrap();
    assert!(mid.node(&b).is_none() && mid.edges.is_empty());
    let arrow = mid.node(&loose).unwrap();
    assert!(matches!(
        arrow.ends,
        Some((End::Point(..), End::Point(700, 300)))
    ));

    // An agent adds something meanwhile.
    let pic = picture(&v, "Ref", true);
    agent(tmp.path())
        .edit_board("plan", vec![BoardEdit::Add(NewNode::new(What::Item(pic)))])
        .unwrap();

    while let Some(step) = undo.pop() {
        v.edit_board("plan", step).unwrap();
    }
    let end = v.find_board("plan").unwrap();
    assert_eq!(end.nodes, start.nodes);
    assert_eq!(end.edges, start.edges);
    assert_eq!(end.tray.len(), 1, "undo keeps what the agent added");
}

#[test]
fn an_edit_to_something_removed_does_nothing_and_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("Gone", None, None).unwrap();
    let a = add(&v, "gone", What::Text("A".into()), 0.0, 0.0);
    v.edit_board("gone", vec![BoardEdit::Remove { id: a.clone() }])
        .unwrap();
    let r = v.edit_board("gone", vec![place(&a, 5.0, 5.0)]).unwrap();
    assert_eq!(r.skipped, [format!("{a} was already removed.")]);
    assert!(r.op.is_none(), "nothing was written");
}

/// Writes down how long a 200-picture board takes to read and edit.
#[test]
fn a_200_picture_board_reads_and_edits_quickly() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("Big", None, Some(true)).unwrap();
    let pics: Vec<String> = (0..200)
        .map(|i| picture(&v, &format!("Picture {i}"), true))
        .collect();
    let adds = pics
        .iter()
        .enumerate()
        .map(|(i, p)| {
            BoardEdit::Add(
                NewNode::new(What::Item(p.clone()))
                    .at((i % 20) as f64 * 360.0, (i / 20) as f64 * 280.0)
                    .size(340.0, 255.0),
            )
        })
        .collect();
    let t = Instant::now();
    let r = v.edit_board("big", adds).unwrap();
    let add_all = t.elapsed();
    let ids: Vec<String> = r.ids.into_iter().flatten().collect();
    assert_eq!(ids.len(), 200);

    let t = Instant::now();
    let b = v.find_board("big").unwrap();
    let read = t.elapsed();
    let t = Instant::now();
    let things = v.board_things(&b);
    let resolve = t.elapsed();
    assert_eq!(things.len(), 200);
    let t = Instant::now();
    v.edit_board("big", vec![place(&ids[7], 9.0, 9.0)]).unwrap();
    let one = t.elapsed();
    let t = Instant::now();
    v.edit_board("big", ids.iter().map(|i| place(i, 1.0, 1.0)).collect())
        .unwrap();
    let all = t.elapsed();
    let bytes = fs::metadata(tmp.path().join("boards/big.canvas"))
        .unwrap()
        .len();
    eprintln!(
        "200-picture board: {bytes} bytes; add all {add_all:?}; read {read:?}; find the pictures {resolve:?}; move one {one:?}; move all 200 at once {all:?}"
    );
    // Generous, so a busy machine doesn't fail it; the figures go in the report.
    assert!(read.as_millis() < 500 && one.as_millis() < 2000 && all.as_millis() < 5000);
}

#[test]
fn what_waits_in_to_place_goes_on_at_its_own_size_and_selects_by_its_id() {
    let dir = tempfile::tempdir().unwrap();
    let v = user(dir.path());
    let ag = agent(dir.path());
    let b = v.new_board("Refs", None, Some(true)).unwrap();
    let pic = picture(&v, "shared pic", true);
    ag.edit_board(
        &b.slug,
        vec![BoardEdit::Add(NewNode::new(What::Item(pic.clone())))],
    )
    .unwrap();
    assert_eq!(v.find_board(&b.slug).unwrap().tray.len(), 1);

    // No size given: the picture's own, as when it's added straight on.
    let r = v
        .edit_board(
            &b.slug,
            vec![BoardEdit::FromTray {
                item: pic.clone(),
                x: 100.0,
                y: 50.0,
                w: 0.0,
                h: 0.0,
            }],
        )
        .unwrap();
    let id = r.ids[0]
        .clone()
        .expect("the new node's id, for the app to select");
    let n = r.board.node(&id).unwrap().clone();
    assert_eq!((n.x, n.y), (100, 50));
    assert!(n.w > 0 && n.h > 0, "a size of its own: {}x{}", n.w, n.h);
    assert!(r.board.tray.is_empty());
    assert_eq!(n.kind, NodeKind::Picture);
    assert!(NodeKind::Text.takes_words() && !NodeKind::Picture.takes_words());
}

#[test]
fn undoing_a_place_from_to_place_puts_it_back_there() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let ag = agent(tmp.path());
    v.new_board("Refs", None, Some(true)).unwrap();
    let pic = picture(&v, "Shared pic", true);
    ag.edit_board(
        "refs",
        vec![BoardEdit::Add(NewNode::new(What::Item(pic.clone())))],
    )
    .unwrap();
    let placed = v
        .edit_board(
            "refs",
            vec![BoardEdit::FromTray {
                item: pic.clone(),
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            }],
        )
        .unwrap();
    assert!(placed.board.tray.is_empty());
    let back = v.edit_board("refs", placed.undo).unwrap();
    assert!(back.board.nodes.is_empty(), "off the board again");
    assert_eq!(
        back.board.tray.len(),
        1,
        "and waiting in To place, not lost"
    );
    assert_eq!(back.board.tray[0].by, "claude-code", "still the agent's");
}

#[test]
fn something_gone_from_inline_leaves_to_place_when_picked() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let ag = agent(tmp.path());
    v.new_board("Refs", None, Some(true)).unwrap();
    let pic = picture(&v, "Soon gone", true);
    ag.edit_board(
        "refs",
        vec![BoardEdit::Add(NewNode::new(What::Item(pic.clone())))],
    )
    .unwrap();
    // Deleted outside Inline, as from Explorer.
    fs::remove_file(tmp.path().join("notes").join("soon-gone.md")).unwrap();
    let r = v
        .edit_board(
            "refs",
            vec![BoardEdit::FromTray {
                item: pic.clone(),
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            }],
        )
        .unwrap();
    assert!(r.board.tray.is_empty(), "it no longer waits for ever");
    assert!(r.board.nodes.is_empty());
    assert_eq!(r.skipped.len(), 1, "{:?}", r.skipped);
}

#[test]
fn a_hidden_arrow_answers_like_a_removed_one() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("Moods", None, Some(true)).unwrap();
    let secret = picture(&v, "Holiday photo", false);
    let open = picture(&v, "Poster", true);
    let s = add(&v, "moods", What::Item(secret), 0.0, 0.0);
    let o = add(&v, "moods", What::Item(open), 400.0, 0.0);
    let r = v
        .edit_board(
            "moods",
            vec![
                BoardEdit::Connect {
                    from: End::Node(o.clone()),
                    to: End::Node(s.clone()),
                    label: None,
                    ink: None,
                },
                BoardEdit::Connect {
                    from: End::Node(s.clone()),
                    to: End::Point(900, 900),
                    label: None,
                    ink: None,
                },
            ],
        )
        .unwrap();
    let ag = agent(tmp.path());
    for id in r.ids.into_iter().flatten() {
        for e in [
            BoardEdit::Remove { id: id.clone() },
            BoardEdit::Words {
                id: id.clone(),
                text: "probe".into(),
            },
            BoardEdit::Flip { id: id.clone() },
        ] {
            let done = ag.edit_board("moods", vec![e]).unwrap();
            assert!(
                done.skipped.iter().all(|m| m.contains("already removed")),
                "{:?}",
                done.skipped
            );
        }
    }
}

#[test]
fn a_refused_batch_saves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("Refs", None, Some(true)).unwrap();
    let ag = agent(tmp.path());
    let before = v.saved_items().len();
    let refused = ag.edit_board(
        "refs",
        vec![
            BoardEdit::Add(NewNode::new(What::Image(ImageInput::Bytes(PNG.to_vec())))),
            // Agents write only inside a frame they made: this stops the batch.
            BoardEdit::Add(NewNode::new(What::Text("hi".into()))),
        ],
    );
    assert!(refused.is_err());
    assert_eq!(
        v.saved_items().len(),
        before,
        "no picture was saved on the way"
    );
}

#[test]
fn a_file_already_in_inline_goes_on_as_its_item_and_keeps_its_privacy() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("Moods", None, Some(true)).unwrap();
    let secret = picture(&v, "Holiday photo", false);
    let image = fs::read_dir(tmp.path().join("notes").join("holiday-photo"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    let rel = format!("notes/holiday-photo/{}", image.to_string_lossy());
    let id = add(&v, "moods", What::File(rel), 0.0, 0.0);
    let b = v.find_board("moods").unwrap();
    let n = b.node(&id).unwrap();
    assert_eq!(
        n.item.as_deref().map(str::to_ascii_uppercase),
        Some(secret.to_ascii_uppercase())
    );
    let text = agent(tmp.path()).board_text("moods").unwrap();
    assert!(!text.contains("Holiday") && !text.contains(&id), "{text}");
}

#[test]
fn the_user_renames_shares_and_removes_a_board_and_undo_brings_it_back() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let pic = picture(&v, "Lamp", true);
    let b = v.new_board("New board", None, None).unwrap();
    assert!(!b.shared);
    add(&v, &b.slug, What::Item(pic.clone()), 0.0, 0.0);

    let renamed = v.set_board(&b.slug, Some("Lamps"), Some(true)).unwrap();
    assert_eq!((renamed.title.as_str(), renamed.shared), ("Lamps", true));
    assert_eq!(
        renamed.slug, b.slug,
        "the file keeps its name, so tabs still find it"
    );

    // Agents may neither rename nor remove it.
    let a = agent(tmp.path());
    assert!(a.set_board(&b.slug, Some("Mine"), None).is_err());
    assert!(a.remove_board(&b.slug).is_err());

    let (gone, op) = v.remove_board("Lamps").unwrap();
    assert_eq!(gone.title, "Lamps");
    assert!(v.find_board(&b.slug).is_err());
    assert!(v.boards().is_empty());
    assert!(
        v.saved_items()
            .iter()
            .any(|n| n.id.eq_ignore_ascii_case(&pic)),
        "its pictures stay in Inline"
    );

    v.undo(Some(&op)).unwrap();
    let back = v.find_board(&b.slug).unwrap();
    assert_eq!((back.title.as_str(), back.nodes.len()), ("Lamps", 1));
}

#[test]
fn a_free_spot_is_clear_of_everything_and_near_where_you_look() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let b = v.new_board("Spots", None, None).unwrap();
    let w = add(&v, &b.slug, What::Box(String::new()), 0.0, 0.0);
    let b = v.find_board(&b.slug).unwrap();
    let n = b.node(&w).unwrap().clone();
    // An empty board: right where you look.
    assert_eq!(inline_core::free_spot(&[], (500, 500), 100, 50), (450, 475));
    // Over a box: beside it, never on it, and not far.
    let (x, y) = inline_core::free_spot(&b.nodes, (n.x + n.w / 2, n.y + n.h / 2), 100, 50);
    let clear = x >= n.right() || x + 100 <= n.x || y >= n.bottom() || y + 50 <= n.y;
    assert!(
        clear,
        "({x}, {y}) is on the box at {:?}",
        (n.x, n.y, n.w, n.h)
    );
    assert!((x - n.x).abs() < 600 && (y - n.y).abs() < 600);
}

fn dir_bytes(p: &std::path::Path) -> (u64, usize) {
    let mut total = (0, 0);
    if let Ok(entries) = fs::read_dir(p) {
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() {
                let (b, n) = dir_bytes(&path);
                total = (total.0 + b, total.1 + n);
            } else if let Ok(m) = e.metadata() {
                total = (total.0 + m.len(), total.1 + 1);
            }
        }
    }
    total
}

/// What history adds over a long session on a big board: 500 single moves, as a user
/// dragging things about for an afternoon. Run with
/// `cargo test -p inline-core --test boards -- --ignored --nocapture`.
#[test]
#[ignore]
fn what_history_adds_over_a_long_session() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("Big", None, Some(true)).unwrap();
    let pics: Vec<String> = (0..200)
        .map(|i| picture(&v, &format!("Picture {i}"), true))
        .collect();
    let adds = pics
        .iter()
        .enumerate()
        .map(|(i, p)| {
            BoardEdit::Add(
                NewNode::new(What::Item(p.clone()))
                    .at((i % 20) as f64 * 360.0, (i / 20) as f64 * 280.0)
                    .size(340.0, 255.0),
            )
        })
        .collect();
    let ids: Vec<String> = v
        .edit_board("big", adds)
        .unwrap()
        .ids
        .into_iter()
        .flatten()
        .collect();
    let inline = tmp.path().join(".inline");
    let (h0, n0) = dir_bytes(&inline.join("history"));
    let log0 = fs::metadata(inline.join("log.jsonl")).map_or(0, |m| m.len());
    let (all0, _) = dir_bytes(&inline);
    let board = fs::metadata(tmp.path().join("boards/big.canvas"))
        .unwrap()
        .len();
    let t = Instant::now();
    for i in 0..500 {
        let id = &ids[(i * 37) % ids.len()];
        v.edit_board("big", vec![place(id, (i * 3) as f64, (i * 2) as f64)])
            .unwrap();
    }
    let took = t.elapsed();
    let (h1, n1) = dir_bytes(&inline.join("history"));
    let log1 = fs::metadata(inline.join("log.jsonl")).map_or(0, |m| m.len());
    let (all1, _) = dir_bytes(&inline);
    eprintln!(
        "500 moves on a {board}-byte board in {took:?}: history +{} bytes in +{} files, log +{} bytes, .inline +{} bytes in all",
        h1 - h0,
        n1 - n0,
        log1 - log0,
        all1 - all0
    );
}

#[test]
fn how_a_shape_is_drawn_is_kept_in_the_file_only_where_it_differs() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let b = v.new_board("Sketch", None, None).unwrap();
    // A plain shape writes nothing new: existing boards stay as they were.
    let plain = add(&v, "sketch", What::Box("plain".into()), 0.0, 0.0);
    let ink = Ink {
        color: Some("4".into()),
        bg: Some("#ffd8a8".into()),
        fill: Fill::Cross,
        width: Width::Extra,
        dash: Dash::Dotted,
        rough: 2,
        round: false,
        font: Font::Code,
        size: TextSize::Xl,
        align: Align::Right,
        head: true,
        highlight: false,
    };
    let r = v
        .edit_board(
            "sketch",
            vec![BoardEdit::Add(
                NewNode::new(What::Diamond("styled".into()))
                    .at(300.0, 0.0)
                    .ink(ink.clone()),
            )],
        )
        .unwrap();
    let styled = r.ids[0].clone().unwrap();
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(tmp.path().join(&b.rel)).unwrap()).unwrap();
    let plain_raw = &raw["nodes"][0];
    assert!(plain_raw["inline"].get("ink").is_none(), "{plain_raw}");
    assert!(plain_raw.get("color").is_none());
    let node = &raw["nodes"][1];
    assert_eq!(node["inline"]["shape"], "diamond");
    assert_eq!(node["color"], "4", "the stroke is JSON Canvas's own colour");
    assert_eq!(node["inline"]["size"], "xl");
    let i = &node["inline"]["ink"];
    assert_eq!(i["bg"], "#ffd8a8");
    assert_eq!(i["fill"], "cross");
    assert_eq!(i["width"], "extra");
    assert_eq!(i["dash"], "dotted");
    assert_eq!(i["rough"], 2);
    assert_eq!(i["round"], false);
    assert_eq!(i["font"], "code");
    assert_eq!(i["align"], "right");
    assert!(i.get("head").is_none());

    let board = v.find_board("sketch").unwrap();
    let n = board.nodes.iter().find(|n| n.id == styled).unwrap();
    assert_eq!(n.kind, NodeKind::Diamond);
    assert_eq!(n.ink, ink);
    assert!(n.big, "XL counts as large for older readers");
    let p = board.nodes.iter().find(|n| n.id == plain).unwrap();
    assert!(p.ink.is_default());
    assert_eq!(
        p.ink.font,
        Font::Hand,
        "words are hand-drawn unless picked otherwise"
    );

    // Changing the ink is one edit with its own undo, and it can go back to plain.
    let r = v
        .edit_board(
            "sketch",
            vec![BoardEdit::Ink {
                id: styled.clone(),
                ink: Ink::default(),
            }],
        )
        .unwrap();
    let n = r.board.nodes.iter().find(|n| n.id == styled).unwrap();
    assert!(n.ink.is_default());
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(tmp.path().join(&b.rel)).unwrap()).unwrap();
    assert!(raw["nodes"][1].get("color").is_none());
    assert!(raw["nodes"][1]["inline"].get("ink").is_none());
    assert!(raw["nodes"][1]["inline"].get("size").is_none());
    let back = v.edit_board("sketch", r.undo).unwrap();
    let n = back.board.nodes.iter().find(|n| n.id == styled).unwrap();
    assert_eq!(n.ink, ink);
}

#[test]
fn a_line_is_an_arrow_without_a_head_and_an_edge_says_so_in_json_canvas() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let b = v.new_board("Lines", None, None).unwrap();
    let a = add(&v, "lines", What::Box("A".into()), 0.0, 0.0);
    let z = add(&v, "lines", What::Circle("Z".into()), 400.0, 0.0);
    let line = Ink {
        head: false,
        dash: Dash::Dashed,
        ..Ink::default()
    };
    let r = v
        .edit_board(
            "lines",
            vec![
                BoardEdit::Connect {
                    from: End::Node(a.clone()),
                    to: End::Node(z.clone()),
                    label: None,
                    ink: Some(line.clone()),
                },
                BoardEdit::Connect {
                    from: End::Point(0, 300),
                    to: End::Point(200, 400),
                    label: None,
                    ink: Some(line.clone()),
                },
            ],
        )
        .unwrap();
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(tmp.path().join(&b.rel)).unwrap()).unwrap();
    assert_eq!(raw["edges"][0]["toEnd"], "none");
    assert_eq!(raw["edges"][0]["inline"]["ink"]["dash"], "dashed");
    let loose = raw["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["inline"]["shape"] == "arrow")
        .unwrap();
    assert_eq!(loose["inline"]["ink"]["head"], false);
    assert_eq!(r.board.edges[0].ink, line);
    let loose = r
        .board
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Arrow)
        .unwrap();
    assert!(!loose.ink.head);
    // An edge's ink changes like a node's.
    let id = r.board.edges[0].id.clone();
    let r = v
        .edit_board(
            "lines",
            vec![BoardEdit::Ink {
                id,
                ink: Ink::default(),
            }],
        )
        .unwrap();
    assert!(r.board.edges[0].ink.head);
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(tmp.path().join(&b.rel)).unwrap()).unwrap();
    assert!(raw["edges"][0].get("toEnd").is_none());
}

#[test]
fn a_pen_stroke_keeps_its_points_round_its_own_corner_and_agents_cant_draw() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let b = v.new_board("Pen", None, Some(true)).unwrap();
    let points = vec![(100.0, 50.0), (130.25, 80.0), (160.0, 55.5), (190.0, 90.0)];
    let r = v
        .edit_board(
            "pen",
            vec![BoardEdit::Add(NewNode::new(What::Drawing(points)))],
        )
        .unwrap();
    let id = r.ids[0].clone().unwrap();
    let n = r.board.nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(n.kind, NodeKind::Drawing);
    assert_eq!((n.x, n.y, n.w, n.h), (100, 50, 90, 40));
    assert_eq!(n.points[0], (0.0, 0.0));
    assert_eq!(n.points[1], (30.3, 30.0), "one decimal is kept");
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(tmp.path().join(&b.rel)).unwrap()).unwrap();
    assert_eq!(
        raw["nodes"][0]["type"], "text",
        "other JSON Canvas apps see a node"
    );
    assert_eq!(raw["nodes"][0]["inline"]["shape"], "draw");
    assert_eq!(
        raw["nodes"][0]["inline"]["points"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    // Agents see the stroke, without its points, and can't add one.
    let a = agent(tmp.path());
    let seen = serde_json::to_value(a.find_board("pen").unwrap()).unwrap();
    assert!(seen["nodes"][0].get("points").is_none());
    assert!(
        a.edit_board(
            "pen",
            vec![BoardEdit::Add(NewNode::new(What::Drawing(vec![(
                0.0, 0.0
            )])))],
        )
        .is_err()
    );
    // Undo takes it off.
    let back = v.edit_board("pen", r.undo).unwrap();
    assert!(back.board.nodes.is_empty());
}

#[test]
fn the_next_shapes_start_is_kept_with_the_board_and_only_the_app_sets_it() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("Next", None, Some(true)).unwrap();
    assert!(v.find_board("next").unwrap().next.is_default());
    let pick = Ink {
        color: Some("5".into()),
        width: Width::Bold,
        font: Font::Normal,
        ..Ink::default()
    };
    v.edit_board("next", vec![BoardEdit::Next { ink: pick.clone() }])
        .unwrap();
    assert_eq!(v.find_board("next").unwrap().next, pick);
    assert!(
        agent(tmp.path())
            .edit_board(
                "next",
                vec![BoardEdit::Next {
                    ink: Ink::default()
                }]
            )
            .is_err()
    );
}

/// Words can be any size: the four names stay names, a number is a number, and a frame's
/// name has its own usual size.
#[test]
fn words_take_a_number_for_their_size() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let b = v.new_board("Big", None, None).unwrap();
    let t = add(&v, "big", What::Text("large".into()), 0.0, 0.0);
    let f = add(&v, "big", What::Frame("Lighting".into()), 400.0, 0.0);
    let sized = |id: &str, size| {
        let ink = v.find_board("big").unwrap().node(id).unwrap().ink.clone();
        BoardEdit::Ink {
            id: id.into(),
            ink: Ink { size, ..ink },
        }
    };
    let raw = || -> serde_json::Value {
        serde_json::from_slice(&fs::read(tmp.path().join(&b.rel)).unwrap()).unwrap()
    };
    let size_of = |id: &str| {
        raw()["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == id)
            .unwrap()["inline"]["size"]
            .clone()
    };
    assert!(size_of(&f).is_null(), "a new frame says nothing");
    assert_eq!(
        v.find_board("big")
            .unwrap()
            .node(&f)
            .unwrap()
            .ink
            .size
            .units(),
        17.0
    );

    let r = v
        .edit_board(
            "big",
            vec![
                sized(&t, TextSize::of(100.0)),
                sized(&f, TextSize::of(20.0)),
            ],
        )
        .unwrap();
    assert_eq!(size_of(&t), 100);
    assert_eq!(size_of(&f), "m", "a frame says it when its name is M");
    assert_eq!(r.board.node(&f).unwrap().ink.size, TextSize::M);
    assert!(r.board.node(&t).unwrap().big);
    // Back again, from the edit's own undo.
    v.edit_board("big", r.undo).unwrap();
    assert!(size_of(&t).is_null() && size_of(&f).is_null());

    // A size with a name keeps it, so an older Inline reads it.
    v.edit_board("big", vec![sized(&t, TextSize::of(28.2))])
        .unwrap();
    assert_eq!(size_of(&t), "l");
    assert_eq!(TextSize::parse("48"), Some(TextSize::Units(48)));
    assert_eq!(TextSize::parse("xl"), Some(TextSize::Xl));
    assert_eq!(TextSize::parse("huge"), None);
    assert_eq!(TextSize::of(1e9).units(), TextSize::MOST as f32);
    // Stepping always moves, up and down.
    let mut s = TextSize::of(6.0);
    for _ in 0..30 {
        let up = s.step(true);
        assert!(up.units() > s.units());
        s = up;
    }
    assert_eq!(TextSize::of(6.0).step(false).units(), 6.0);
}

#[test]
fn things_go_over_and_under_and_undo_puts_the_order_back() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("Stack", None, None).unwrap();
    let ids: Vec<String> = ["a", "b", "c"]
        .into_iter()
        .map(|t| add(&v, "stack", What::Box(t.into()), 0.0, 0.0))
        .collect();
    let f = add(&v, "stack", What::Frame("F".into()), 0.0, 0.0);
    let order = || -> Vec<String> {
        v.find_board("stack")
            .unwrap()
            .nodes
            .into_iter()
            .map(|n| n.id)
            .collect()
    };
    let was = order();
    assert_eq!(was[0], f, "a frame is under everything");
    let r = v
        .edit_board(
            "stack",
            vec![BoardEdit::Order {
                ids: vec![ids[0].clone(), f.clone()],
                front: true,
            }],
        )
        .unwrap();
    assert_eq!(order(), [&f, &ids[1], &ids[2], &ids[0]].map(String::clone));
    let r = v.edit_board("stack", r.undo).unwrap();
    assert_eq!(order(), was);
    v.edit_board("stack", r.undo).unwrap();
    assert_eq!(order().last(), Some(&ids[0]), "and again");
    v.edit_board(
        "stack",
        vec![BoardEdit::Order {
            ids: vec![ids[0].clone()],
            front: false,
        }],
    )
    .unwrap();
    assert_eq!(order()[..2], [f, ids[0].clone()]);
}

#[test]
fn a_crop_and_a_lock_are_kept_and_undone() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let b = v.new_board("Crop", None, Some(true)).unwrap();
    let item = picture(&v, "P", true);
    let p = add(&v, "crop", What::Item(item), 0.0, 0.0);
    let r = v
        .edit_board(
            "crop",
            vec![
                BoardEdit::Crop {
                    id: p.clone(),
                    crop: Some([0.25, 0.1, 0.5, 5.0]),
                },
                BoardEdit::Lock {
                    id: p.clone(),
                    on: true,
                },
            ],
        )
        .unwrap();
    let n = r.board.node(&p).unwrap();
    assert_eq!(
        n.crop,
        Some([0.25, 0.1, 0.5, 0.9]),
        "it stops at the picture's edge"
    );
    assert!(n.locked);
    let said = v.board_text("crop").unwrap();
    assert!(
        said.contains(", locked") && said.contains("50% wide"),
        "{said}"
    );
    let r = v.edit_board("crop", r.undo).unwrap();
    let n = r.board.node(&p).unwrap();
    assert!(!n.locked && n.crop.is_none());
    let raw = fs::read_to_string(tmp.path().join(&b.rel)).unwrap();
    assert!(!raw.contains("crop\"") && !raw.contains("lock"), "{raw}");
    // Only pictures have something to crop.
    let t = add(&v, "crop", What::Text("x".into()), 0.0, 0.0);
    assert!(
        v.edit_board(
            "crop",
            vec![BoardEdit::Crop {
                id: t,
                crop: Some([0.0, 0.0, 0.5, 0.5])
            }]
        )
        .is_err()
    );
}

#[test]
fn copies_go_on_another_board_with_their_arrows_and_come_off_in_one_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("One", None, None).unwrap();
    v.new_board("Two", None, None).unwrap();
    let a = add(&v, "one", What::Box("a".into()), 100.0, 100.0);
    let z = add(&v, "one", What::Text("z".into()), 500.0, 100.0);
    let far = add(&v, "one", What::Circle("far".into()), 900.0, 900.0);
    let f = add(&v, "one", What::Frame("F".into()), 50.0, 50.0);
    let connect = |from, to| BoardEdit::Connect {
        from,
        to,
        label: Some("so".into()),
        ink: None,
    };
    let r = v
        .edit_board(
            "one",
            vec![
                connect(End::Node(a.clone()), End::Node(z.clone())),
                connect(End::Node(a.clone()), End::Node(far.clone())),
                connect(End::Node(a.clone()), End::Point(0, 0)),
            ],
        )
        .unwrap();
    let loose = r.ids[2].clone().unwrap();
    let copy = v.copy_from_board("one", &[a.clone(), z, f, loose]).unwrap();
    assert_eq!(copy.len(), 4);
    // Over something that's there already.
    add(&v, "two", What::Box("under".into()), 0.0, 0.0);
    let r = v
        .edit_board(
            "two",
            vec![BoardEdit::Paste {
                copy: copy.clone(),
                dx: 1000.0,
                dy: -20.0,
            }],
        )
        .unwrap();
    assert_eq!(r.made.len(), 4);
    assert_eq!(r.board.nodes.len(), 5);
    assert_eq!(
        r.board.nodes[0].kind,
        NodeKind::Frame,
        "frames stay under everything"
    );
    assert_eq!(
        r.board.edges.len(),
        1,
        "the arrow to something left behind stays behind"
    );
    let two = &r.board;
    let copied = two.nodes.iter().find(|n| n.text == "a").unwrap();
    assert_eq!((copied.x, copied.y), (1100, 80));
    assert_ne!(copied.id, a);
    assert_eq!(two.edges[0].from, copied.id);
    assert_eq!(two.edges[0].label, "so");
    let arrow = two
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Arrow)
        .unwrap();
    assert_eq!(
        arrow.ends,
        Some((End::Node(copied.id.clone()), End::Point(1000, -20)))
    );
    // One undo takes all of it off, and redo brings it back.
    let r = v.edit_board("two", r.undo).unwrap();
    assert_eq!(r.board.nodes.len(), 1);
    assert!(r.board.edges.is_empty());
    let r = v.edit_board("two", r.undo).unwrap();
    assert_eq!((r.board.nodes.len(), r.board.edges.len()), (5, 1));
    // Agents don't copy the user's things.
    assert!(agent(tmp.path()).copy_from_board("one", &[a]).is_err());
}

#[test]
fn an_agent_changes_locks_and_orders_only_what_it_added() {
    use inline_core::BoardChange;
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_board("Shared", None, Some(true)).unwrap();
    let mine = add(&v, "shared", What::Box("yours".into()), 0.0, 0.0);
    let a = agent(tmp.path());
    let f = a
        .edit_board(
            "shared",
            vec![BoardEdit::Add(NewNode::new(What::Frame("Plan".into())))],
        )
        .unwrap()
        .ids[0]
        .clone()
        .unwrap();
    let r = a
        .change_on_board(
            "shared",
            &f,
            BoardChange {
                text: Some("Plan B".into()),
                text_size: Some("60".into()),
                size: Some((900.0, 700.0)),
                lock: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    let n = r.board.node(&f).unwrap();
    assert_eq!(
        (n.text.as_str(), n.ink.size.units(), n.w),
        ("Plan B", 60.0, 900)
    );
    // Locked: its own agent unlocks it first, and may do both at once.
    let to = |lock| BoardChange {
        at: Some((5.0, 6.0)),
        lock,
        ..Default::default()
    };
    assert!(a.change_on_board("shared", &f, to(None)).is_err());
    assert!(a.change_on_board("shared", &f, to(Some(false))).is_ok());
    for c in [
        BoardChange {
            front: Some(true),
            ..Default::default()
        },
        BoardChange {
            lock: Some(true),
            ..Default::default()
        },
        to(None),
        BoardChange {
            text_size: Some("90".into()),
            ..Default::default()
        },
    ] {
        assert!(
            a.change_on_board("shared", &mine, c).is_err(),
            "it's the user's"
        );
    }
    assert!(
        a.change_on_board("shared", &f, BoardChange::default())
            .is_err()
    );
}

fn reference(v: &Vault, profile: &str, title: &str) -> String {
    let image = Some(ImageInput::Bytes(PNG.to_vec()));
    v.save_reference(profile, title, None, None, image, None)
        .unwrap()
        .id
}

#[test]
fn a_profile_has_boards_beside_the_one_its_pictures_are_on() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_profile("glass", "Glass things.", None, &[]).unwrap();
    let target = Target::Profile("glass".into());
    // Named so it sorts first: it's still not the one the pictures go to.
    let ideas = v.new_board_beside("A first idea", "profile:glass").unwrap();
    assert!(ideas.beside);
    reference(&v, "glass", "A window");
    let own = v.place_board(&target).unwrap();
    assert_ne!(own.slug, ideas.slug);
    assert!(!own.beside);
    assert_eq!(own.item_ids().len(), 1);
    assert_eq!(v.place_board(&target).unwrap().slug, own.slug);
    assert!(v.find_board(&ideas.slug).unwrap().nodes.is_empty());
    assert!(
        agent(tmp.path())
            .new_board_beside("Mine", "profile:glass")
            .is_err()
    );
}

#[test]
fn a_board_is_given_a_place_and_taken_from_it() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    v.new_profile("glass", "Glass things.", None, &[]).unwrap();
    let glass = Some("profile:glass");
    let first = v.new_board("Ideas", None, None).unwrap();
    let second = v.new_board("More", None, None).unwrap();
    let (b, op) = v.link_board(&first.slug, glass).unwrap();
    // The first is the place's own, and it's still only the user's to see.
    assert_eq!(
        (b.about.as_deref(), b.beside, b.shared),
        (glass, false, false)
    );
    let (b, _) = v.link_board(&second.slug, glass).unwrap();
    assert!(b.beside);
    // The same place again changes nothing about which is which.
    assert!(!v.link_board(&first.slug, glass).unwrap().0.beside);
    assert_eq!(v.link_board(&second.slug, None).unwrap().0.about, None);
    v.undo(Some(&op)).unwrap();
    assert!(v.link_board(&first.slug, Some("profile:nothing")).is_err());
    assert!(agent(tmp.path()).link_board(&first.slug, glass).is_err());
}

#[test]
fn a_picture_to_draw_on_goes_on_drawings_once() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    let id = picture(&v, "A door", false);
    let first = v.draw_on_item(&id).unwrap();
    assert_eq!(v.draw_on_item(&id).unwrap(), first);
    let other = v.draw_on_item(&picture(&v, "A wall", false)).unwrap();
    assert_eq!(other.0, first.0);
    assert_ne!(other.1, first.1);
    assert_eq!(v.find_board(&first.0).unwrap().nodes.len(), 2);
    assert!(v.draw_on_item("01NOTHERE").is_err());
}

#[test]
fn picked_things_go_on_a_board_and_away_in_one_undo_each() {
    let tmp = tempfile::tempdir().unwrap();
    let v = user(tmp.path());
    for p in ["glass", "steel"] {
        v.new_profile(p, "Things.", None, &[]).unwrap();
    }
    let refs = [reference(&v, "glass", "One"), reference(&v, "glass", "Two")];
    let saved = picture(&v, "Three", false);
    let shelves = v.shelves();
    let count = |t: &str| {
        shelves
            .iter()
            .find(|s| s.title == t)
            .map(|s| s.things.len())
    };
    assert_eq!(
        (count("Glass references"), count("Steel references")),
        (Some(2), None)
    );
    assert_eq!(count("Saved"), Some(1));
    assert!(agent(tmp.path()).shelves().is_empty());

    let board = v.new_board("Wall", None, None).unwrap().slug;
    let mut ids = refs.to_vec();
    ids.push(saved.clone());
    v.picked_to_board(&ids, &board).unwrap();
    assert_eq!(v.find_board(&board).unwrap().nodes.len(), 3);
    // What's there already isn't put on again.
    let again = v.edits_for_picked(&ids, &board).unwrap();
    assert!(again.is_empty(), "{again:?}");
    v.undo(None).unwrap();
    assert!(v.find_board(&board).unwrap().nodes.is_empty());

    v.move_items(&refs, "steel").unwrap();
    assert_eq!(v.load("steel").unwrap().references.len(), 2);
    v.undo(None).unwrap();
    assert_eq!(v.load("glass").unwrap().references.len(), 2);

    v.remove_picked(std::slice::from_ref(&saved), &refs)
        .unwrap();
    assert!(v.load("glass").unwrap().references.is_empty());
    assert!(v.find_note(&format!("id:{saved}")).unwrap().is_archived());
    v.undo(None).unwrap();
    assert_eq!(v.load("glass").unwrap().references.len(), 2);
    assert!(!v.find_note(&format!("id:{saved}")).unwrap().is_archived());
}
