//! Speakers over a real store: each change is one undo step on the
//! sermon's one history, between typing steps, and a guess is saved and
//! undone whole.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{recognised, store_with};
use ss_transcript::speakers::{Guess, GuessTurn, Speakers, SpeakersError, TurnEdit};
use ss_transcript::{EditKind, Editor};

#[test]
fn speaker_changes_share_the_sermons_undo_history() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(
        dir.path(),
        vec![
            recognised(0, 4_000, " Good morning, church."),
            recognised(4_000, 9_000, " Turn with me to Ruth."),
        ],
    );
    let mut editor = Editor::open(&store, cut).unwrap();
    let mut speakers = Speakers::open(&store.reader().unwrap(), cut).unwrap();
    assert_eq!(speakers.duration_ms, Some(10_000));

    // Typing, then a speaker, then a part, then typing again.
    let first = editor.transcript().cues()[0].id;
    editor
        .set_cue_text(&store, first, " Good morning.")
        .unwrap();
    let (key, writes) = speakers.add_speaker("Pastor Ann").unwrap();
    speakers.save(&store, writes).unwrap();
    assert_eq!(editor.undo_state().unwrap().undo, Some(EditKind::Speakers));
    let writes = speakers.add_turn(1_000).unwrap();
    speakers.save(&store, writes).unwrap();
    let ord = speakers.rows.turns[0].ord;
    let writes = speakers
        .set_turn(
            ord,
            &TurnEdit {
                start_ms: 1_000,
                end_ms: 3_000,
                speaker: key.clone(),
                overlap: false,
                verified: true,
            },
        )
        .unwrap();
    speakers.save(&store, writes).unwrap();
    let writes = speakers.choose_preacher(&key).unwrap();
    speakers.save(&store, writes).unwrap();
    assert_eq!(speakers.rows.preacher, key);
    assert_eq!(speakers.rows.turns[0].speaker, key);
    assert!(speakers.rows.turns[0].verified);
    let second = editor.transcript().cues()[1].id;
    editor
        .set_cue_text(&store, second, " Turn with me to Ruth 1.")
        .unwrap();

    // Undo goes back through them in order, whichever page asks.
    editor.undo(&store).unwrap();
    assert_eq!(editor.transcript().cues()[1].text, " Turn with me to Ruth.");
    editor.undo(&store).unwrap();
    speakers = Speakers::open(&store.reader().unwrap(), cut).unwrap();
    assert_eq!(speakers.rows.preacher, "");
    editor.undo(&store).unwrap();
    editor.undo(&store).unwrap();
    speakers = Speakers::open(&store.reader().unwrap(), cut).unwrap();
    assert!(speakers.rows.turns.is_empty());
    assert_eq!(speakers.rows.labels.len(), 1);
    editor.undo(&store).unwrap();
    speakers = Speakers::open(&store.reader().unwrap(), cut).unwrap();
    assert!(speakers.rows.labels.is_empty());
    assert_eq!(editor.undo_state().unwrap().undo, Some(EditKind::Typing));
    editor.undo(&store).unwrap();
    assert_eq!(editor.transcript().cues()[0].text, " Good morning, church.");
    // And Redo brings the speaker back.
    editor.redo(&store).unwrap();
    editor.redo(&store).unwrap();
    speakers = Speakers::open(&store.reader().unwrap(), cut).unwrap();
    assert_eq!(speakers.rows.labels[0].name, "Pastor Ann");
}

#[test]
fn a_guess_is_saved_and_undone_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), vec![recognised(0, 9_000, " Hello.")]);
    let mut speakers = Speakers::open(&store.reader().unwrap(), cut).unwrap();
    let (_, writes) = speakers.add_speaker("Ann").unwrap();
    speakers.save(&store, writes).unwrap();
    let guess = Guess {
        groups: vec![0, 1],
        turns: vec![
            GuessTurn {
                start: 0.0,
                end: 2.0,
                group: Some(1),
            },
            GuessTurn {
                start: 2.0,
                end: 3.4099999999999997,
                group: None,
            },
        ],
        method: "cepstral-clusters-v1".into(),
    };
    speakers.save(&store, Speakers::from_guess(&guess)).unwrap();
    let names: Vec<_> = speakers
        .rows
        .labels
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["Speaker 1", "Speaker 2"]);
    assert_eq!(speakers.rows.turns.len(), 2);
    assert_eq!(speakers.rows.turns[0].speaker, "speaker_2");
    assert_eq!(speakers.rows.turns[1].end_ms, 3_410);
    assert_eq!(
        speakers.rows.method.as_deref(),
        Some("cepstral-clusters-v1")
    );
    let mut editor = Editor::open(&store, cut).unwrap();
    editor.undo(&store).unwrap();
    speakers = Speakers::open(&store.reader().unwrap(), cut).unwrap();
    let names: Vec<_> = speakers
        .rows
        .labels
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["Ann"]);
    assert!(speakers.rows.turns.is_empty());
}

#[test]
fn a_refused_change_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), vec![recognised(0, 9_000, " Hello.")]);
    let speakers = Speakers::open(&store.reader().unwrap(), cut).unwrap();
    let error = speakers
        .add_turn(0)
        .and_then(|_| {
            speakers.set_turn(
                99,
                &TurnEdit {
                    start_ms: 0,
                    end_ms: 1_000,
                    speaker: String::new(),
                    overlap: false,
                    verified: false,
                },
            )
        })
        .unwrap_err();
    assert!(matches!(error, SpeakersError::Refused(_)));
    assert_eq!(
        error.to_string(),
        "That part is not in this recording any more."
    );
}
