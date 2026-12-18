//! Voice memos: a sound file beside the note and a dated entry that points at it, kept when
//! the entry's words are edited.

use inline_core::{NewNote, Vault};

/// A valid, silent 0.1 s WAV: 8 kHz, 8-bit mono.
fn wav() -> Vec<u8> {
    let data = vec![128u8; 800];
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // mono
    w.extend_from_slice(&8000u32.to_le_bytes());
    w.extend_from_slice(&8000u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&8u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(&data);
    w
}

#[test]
fn a_memo_sits_beside_the_note_and_survives_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("app");
    let note = v
        .add_note(NewNote {
            title: Some("Kitchen".into()),
            body: "Ideas for the kitchen.".into(),
            ..NewNote::default()
        })
        .unwrap();
    let saved = v.add_voice_memo(&note.id, wav(), 75).unwrap();
    assert_eq!(saved.message, "Added a voice memo to Kitchen.");

    let n = v.find_note(&note.id).unwrap();
    let parts = v.note_parts(&n);
    assert_eq!(parts.len(), 2);
    let memo = &parts[1];
    assert_eq!(memo.text, "");
    assert_eq!(memo.sounds.len(), 1);
    assert_eq!(memo.sounds[0].label, "Voice memo 1:15");
    assert!(memo.sounds[0].path.is_file());
    assert_eq!(std::fs::read(&memo.sounds[0].path).unwrap(), wav());
    assert!(n.body().contains("[Voice memo 1:15]("));

    // Adding words to the entry keeps the memo.
    v.edit_note_part(&note.id, 1, "Say this to the builder.")
        .unwrap();
    let n = v.find_note(&note.id).unwrap();
    let parts = v.note_parts(&n);
    assert_eq!(parts[1].text, "Say this to the builder.");
    assert_eq!(parts[1].sounds.len(), 1);

    // Clearing the words still keeps the entry, because it holds the memo.
    v.edit_note_part(&note.id, 1, "").unwrap();
    let n = v.find_note(&note.id).unwrap();
    assert_eq!(v.note_parts(&n)[1].sounds.len(), 1);

    // Not a WAV: refused, nothing written.
    let err = v
        .add_voice_memo(&note.id, b"not a sound".to_vec(), 3)
        .unwrap_err();
    assert!(err.to_string().contains("isn't a WAV file"));
}

#[test]
fn a_link_to_a_sound_online_stays_in_the_text() {
    let tmp = tempfile::tempdir().unwrap();
    let v = Vault::open(tmp.path()).unwrap().with_agent("app");
    let note = v
        .add_note(NewNote {
            title: Some("Songs".into()),
            body: "[A demo](https://example.com/demo.mp3)\n[Gone](songs/gone.wav)".into(),
            ..NewNote::default()
        })
        .unwrap();
    let parts = v.note_parts(&v.find_note(&note.id).unwrap());
    assert!(parts[0].sounds.is_empty());
    assert!(parts[0].text.contains("https://example.com/demo.mp3"));
    assert!(parts[0].text.contains("songs/gone.wav"));
}

#[test]
fn a_wav_says_how_long_it_plays() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("a.wav");
    std::fs::write(&f, wav()).unwrap();
    assert_eq!(inline_core::wav_seconds(&f), Some(0.1));
    std::fs::write(&f, &wav()[..30]).unwrap();
    assert_eq!(inline_core::wav_seconds(&f), None);
}
