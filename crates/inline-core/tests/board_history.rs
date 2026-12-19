//! A busy board's history stops growing: Inline keeps the
//! newest `BOARD_HISTORY_KEEP` earlier copies of a board. Its own test binary, since history
//! is trimmed on every 20th board write counted across the process.

use std::fs;

use inline_core::{BOARD_HISTORY_KEEP, BoardEdit, NewNode, Vault, What};

fn copies(root: &std::path::Path, slug: &str) -> usize {
    let Ok(ops) = fs::read_dir(root.join(".inline/history")) else {
        return 0;
    };
    ops.flatten()
        .filter(|op| op.path().join(format!("boards/{slug}.canvas")).is_file())
        .count()
}

#[test]
fn a_busy_board_keeps_its_recent_history_and_no_more() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("app");
    let b = v.new_board("Busy", None, None).unwrap();
    let added = v
        .edit_board(
            &b.slug,
            vec![BoardEdit::Add(NewNode::new(What::Text("Move me".into())))],
        )
        .unwrap();
    let id = added.ids[0].clone().unwrap();
    let mut ops = Vec::new();
    for i in 0..(BOARD_HISTORY_KEEP + 40) {
        let done = v
            .edit_board(
                &b.slug,
                vec![BoardEdit::Place {
                    id: id.clone(),
                    x: Some(i as f64 + 1.0),
                    y: None,
                    w: None,
                    h: None,
                }],
            )
            .unwrap();
        ops.push(done.op.unwrap());
    }
    let kept = copies(tmp.path(), &b.slug);
    assert!(
        (BOARD_HISTORY_KEEP..BOARD_HISTORY_KEEP + 20).contains(&kept),
        "{kept} copies"
    );

    // The oldest copies went, the newest are there.
    let hist = |op: &str| {
        tmp.path()
            .join(format!(".inline/history/{op}/boards/{}.canvas", b.slug))
    };
    assert!(!hist(&ops[0]).exists());
    assert!(hist(ops.last().unwrap()).exists());
    // The newest change still undoes, and the board is as it was before it.
    v.undo(Some(ops.last().unwrap())).unwrap();
    let (board, _) = v.board_for_caller(&b.slug).unwrap();
    assert_eq!(board.node(&id).unwrap().x, BOARD_HISTORY_KEEP as i64 + 39);
    // An old one is refused, as it already was: later moves changed the board since.
    assert!(v.undo(Some(&ops[0])).is_err());
}
