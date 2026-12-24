//! Requests for review through the usual write path: submit, answer, undo, wait.

use std::fs;
use std::time::{Duration, Instant};

use inline_core::{Error, ReviewKind, ReviewStatus, SubmitReview, Vault};

const BAD_PLAN: &str = "# Stage 3: projects\n1. Parse .git/config with the gix-config crate.\n2. Run the tests.\n3. This should take about two days.\n\nDone when a wrong account warns.\n";

fn plan(v: &Vault) -> inline_core::Submitted {
    v.submit_review(SubmitReview {
        kind: ReviewKind::Plan,
        title: "Stage 3 plan".into(),
        body: BAD_PLAN.into(),
        attach: Vec::new(),
    })
    .unwrap()
}

#[test]
fn submit_answer_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path())
        .unwrap()
        .with_agent("claude-code")
        .with_cwd(tmp.path());
    let s = plan(&v);
    assert_eq!(s.status, ReviewStatus::Pending);
    let labels: Vec<&str> = s.flags.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(labels, ["New crate", "Estimate"]);
    assert!(s.message.contains("flagged two lines"));

    // Stored as a vault file with its flags, by the agent.
    let r = v.review(&s.id[..10]).unwrap();
    assert_eq!(r.by(), "claude-code");
    assert_eq!(r.flags(), s.flags);
    assert_eq!(r.body(), BAD_PLAN);
    assert_eq!(
        v.get_review(&s.id, None).unwrap().status,
        ReviewStatus::Pending
    );

    let op = v
        .clone()
        .with_agent("app")
        .answer_review(&s.id, ReviewStatus::Approved, Some("Go ahead."))
        .unwrap();
    let a = v.get_review(&s.id, None).unwrap();
    assert_eq!(a.status, ReviewStatus::Approved);
    assert_eq!(a.notes.as_deref(), Some("Go ahead."));
    assert!(
        v.answer_review(&s.id, ReviewStatus::SentBack, None)
            .is_err(),
        "an answered request can't be answered again"
    );

    // Undo puts it back to pending, with no notes.
    v.clone().with_agent("app").undo(Some(&op)).unwrap();
    let a = v.get_review(&s.id, None).unwrap();
    assert_eq!(a.status, ReviewStatus::Pending);
    assert_eq!(a.notes, None);
}

#[test]
fn a_wait_returns_the_answer_or_pending() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_cwd(tmp.path());
    let s = plan(&v);

    // Nobody answers: the wait runs out and says pending.
    let t = Instant::now();
    let a = v
        .get_review(&s.id, Some(Duration::from_millis(600)))
        .unwrap();
    assert_eq!(a.status, ReviewStatus::Pending);
    assert!(t.elapsed() >= Duration::from_millis(600));

    // An answer during the wait ends it early.
    let v2 = v.clone();
    let id = s.id.clone();
    let answer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        v2.answer_review(&id, ReviewStatus::SentBack, Some("Drop the estimate."))
            .unwrap();
    });
    let t = Instant::now();
    let a = v.get_review(&s.id, Some(Duration::from_secs(10))).unwrap();
    answer.join().unwrap();
    assert_eq!(a.status, ReviewStatus::SentBack);
    assert!(t.elapsed() < Duration::from_secs(5));
    assert_eq!(a.status.exit_code(), 3);
}

#[test]
fn attachments_and_refusals() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path().join("vault"))
        .unwrap()
        .with_cwd(tmp.path());
    let shot = tmp.path().join("home.png");
    fs::write(&shot, b"\x89PNG\r\n\x1a\nnot really").unwrap();
    let s = v
        .submit_review(SubmitReview {
            kind: ReviewKind::Evidence,
            title: "Stage 3 screenshots".into(),
            body: String::new(),
            attach: vec![shot.clone(), shot.clone()],
        })
        .unwrap();
    assert!(s.flags.is_empty(), "only plans are checked");
    let r = v.review(&s.id).unwrap();
    let files = r.attachments();
    assert_eq!(files.len(), 2);
    assert!(files[1].ends_with("home-2.png"));
    assert!(tmp.path().join("vault").join(&files[0]).is_file());

    // No title, nothing at all, a missing file, and a secret are refused.
    let empty = |title: &str, body: &str| {
        v.submit_review(SubmitReview {
            kind: ReviewKind::Plan,
            title: title.into(),
            body: body.into(),
            attach: Vec::new(),
        })
    };
    assert!(matches!(empty("", "x"), Err(Error::Invalid(_))));
    assert!(matches!(empty("T", "  "), Err(Error::Invalid(_))));
    assert!(matches!(
        empty("T", "Use ghp_0123456789abcdefghijABCDEFGHIJ012345 to push."),
        Err(Error::Secret(_))
    ));
    assert!(matches!(v.review("01ZZZZZZZZ"), Err(Error::NotFound(_))));
}
