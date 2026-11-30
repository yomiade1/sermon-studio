//! A recording's sections on the Boundaries page: moving, approving,
//! adding, renaming and deleting them, each logged; and bringing a
//! section's text up to date with new bounds without losing a line.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use ss_core::Stage;
use ss_core::json::{self, Value};
use ss_store::legacy::project::ProjectRows;
use ss_store::{
    Change, Cue, Durability, MergeText, NewCut, RecognisedCue, RecognisedWord, Store, StoreError,
};

const PROJECT: &str = "p-new";

/// A store with one analysed project 600 s long and one cut, 100 s to 400 s.
fn store(dir: &Path) -> Store {
    let path = dir.join("library.sqlite3");
    Store::open(&path).unwrap().close().unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let manifest = json::parse(
        r#"{"id": "p-new", "source_path": "/in/service.mp4", "folder": "/out/service_mp4",
            "stage": "awaiting_cut_approval", "created_at": 1, "updated_at": 1, "duration": 600.0,
            "service_analysis_complete": true,
            "cuts": [{"id": "cut_1", "name": "Main Sermon", "start": 100.0, "end": 400.0}]}"#,
    )
    .unwrap();
    ProjectRows::from_legacy(&manifest, "new")
        .unwrap()
        .insert(&conn)
        .unwrap();
    drop(conn);
    Store::open(&path).unwrap()
}

fn apply(store: &Store, change: Change) -> Result<(), StoreError> {
    store.apply(vec![change], Durability::Normal).map(|_| ())
}

fn cue(start: i64, end: i64, text: &str) -> RecognisedCue {
    RecognisedCue {
        start_ms: start,
        end_ms: end,
        text: text.into(),
        words: vec![RecognisedWord {
            start_ms: start,
            end_ms: end,
            text: text.into(),
            probability: 0.9,
        }],
    }
}

fn bounds(store: &Store, start_ms: i64, end_ms: i64) -> Result<(), StoreError> {
    apply(
        store,
        Change::SetCutBounds {
            project: PROJECT.into(),
            cut: "cut_1".into(),
            start_ms,
            end_ms,
        },
    )
}

fn merge(store: &Store, bounds: (i64, i64), held: (i64, i64), cues: Vec<RecognisedCue>) {
    apply(
        store,
        Change::MergeCutText {
            project: PROJECT.into(),
            cut: "cut_1".into(),
            merge: MergeText {
                bounds,
                held,
                cues,
                version: Some("Before the boundaries changed".into()),
            },
        },
    )
    .unwrap();
}

/// Everything about a cut's lines: shown, hidden, words and times.
fn snapshot(store: &Store) -> (Vec<Cue>, Vec<i64>, Vec<(i64, ss_store::StoredWord)>) {
    let reader = store.reader().unwrap();
    let key = reader.cuts(PROJECT).unwrap()[0].key;
    (
        reader.cues(key).unwrap(),
        reader.hidden_cues(key).unwrap(),
        reader.cut_words(key).unwrap(),
    )
}

/// The cut's bounds and text in `job_manifest.json`.
fn text_in_manifest(store: &Store) -> Vec<Option<Value>> {
    let manifest = store.reader().unwrap().legacy_manifest(PROJECT).unwrap();
    let cut = manifest
        .get("cuts")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .cloned()
        .unwrap();
    ["start", "end", "segments", "audio_bounds"]
        .iter()
        .map(|k| cut.get(k).cloned())
        .collect()
}

/// cut_1 with three lines, as recognised for 100 s to 400 s.
fn transcribed(store: &Store) {
    apply(
        store,
        Change::SetCutTranscript {
            project: PROJECT.into(),
            cut: "cut_1".into(),
            text_bounds: (100_000, 400_000),
            cues: vec![
                cue(0, 1_500, " Open your Bibles."),
                cue(1_500, 4_000, " Grace and peace."),
                cue(296_000, 299_500, " Let us pray."),
            ],
        },
    )
    .unwrap();
}

#[test]
fn moving_a_boundary_is_logged_and_leaves_the_section_not_approved() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    apply(
        &store,
        Change::SetCutApproved {
            project: PROJECT.into(),
            cut: "cut_1".into(),
            approved: true,
        },
    )
    .unwrap();
    bounds(&store, 101_000, 400_000).unwrap();
    let reader = store.reader().unwrap();
    let cut = &reader.cut_details(PROJECT).unwrap()[0];
    assert_eq!((cut.start_ms, cut.end_ms), (101_000, 400_000));
    assert!(!cut.approved);
    let kinds: Vec<String> = reader
        .changes(PROJECT, 0, 10)
        .unwrap()
        .into_iter()
        .map(|c| c.kind)
        .collect();
    assert_eq!(kinds, ["cut.approved", "cut.bounds"]);

    // The same bounds again change nothing and log nothing.
    bounds(&store, 101_000, 400_000).unwrap();
    assert_eq!(reader.changes(PROJECT, 0, 10).unwrap().len(), 2);
}

#[test]
fn bounds_that_cannot_be_used_are_refused_with_a_reason() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    for (start, end, words) in [
        (
            -1,
            100_000,
            "The start must be at or after the start of the recording.",
        ),
        (200_000, 200_000, "The end must come after the start."),
        (
            200_000,
            200_500,
            "A section must be at least 1 second long.",
        ),
        (
            100_000,
            600_001,
            "The end must be before the recording ends.",
        ),
    ] {
        let error = bounds(&store, start, end).unwrap_err();
        assert_eq!(error.to_string(), words);
    }
    let reader = store.reader().unwrap();
    assert_eq!(
        reader.cut_details(PROJECT).unwrap()[0].start_ms,
        100_000,
        "nothing changed"
    );
}

#[test]
fn sections_can_be_added_renamed_and_deleted_but_not_the_last() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let reader = store.reader().unwrap();
    assert_eq!(reader.free_cut_id(PROJECT).unwrap(), "cut_2");
    apply(
        &store,
        Change::AddCut {
            project: PROJECT.into(),
            cut: NewCut {
                id: "cut_2".into(),
                name: "Section 2".into(),
                start_ms: 0,
                end_ms: 600_000,
            },
        },
    )
    .unwrap();
    apply(
        &store,
        Change::RenameCut {
            project: PROJECT.into(),
            cut: "cut_2".into(),
            name: "  Evening sermon ".into(),
        },
    )
    .unwrap();
    let names: Vec<String> = reader
        .cut_details(PROJECT)
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["Main Sermon", "Evening sermon"]);
    let error = apply(
        &store,
        Change::RenameCut {
            project: PROJECT.into(),
            cut: "cut_2".into(),
            name: "   ".into(),
        },
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Use a section name between 1 and 200 characters."
    );

    // A receipt for cut_3 keeps its id from being used again.
    apply(
        &store,
        Change::SetReceipt {
            project: PROJECT.into(),
            key: "cut_3/transcript".into(),
            record: json::parse(r#"{"status": "complete"}"#).unwrap(),
        },
    )
    .unwrap();
    assert_eq!(reader.free_cut_id(PROJECT).unwrap(), "cut_4");

    apply(
        &store,
        Change::DeleteCut {
            project: PROJECT.into(),
            cut: "cut_1".into(),
        },
    )
    .unwrap();
    let error = apply(
        &store,
        Change::DeleteCut {
            project: PROJECT.into(),
            cut: "cut_2".into(),
        },
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "A recording needs at least one section. Move this one instead."
    );
    let kinds: Vec<String> = reader
        .changes(PROJECT, 0, 10)
        .unwrap()
        .into_iter()
        .map(|c| c.kind)
        .collect();
    assert_eq!(kinds, ["cut.add", "cut.name", "cut.delete"]);
}

#[test]
fn an_unapproved_section_puts_the_recording_back_at_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    apply(
        &store,
        Change::SetJobStage {
            project: PROJECT.into(),
            stage: Stage::AwaitingTextReview,
            resume_stage: None,
            error_message: None,
        },
    )
    .unwrap();
    apply(
        &store,
        Change::SetCutApproved {
            project: PROJECT.into(),
            cut: "cut_1".into(),
            approved: true,
        },
    )
    .unwrap();
    let reader = store.reader().unwrap();
    assert_eq!(
        reader.project_record(PROJECT).unwrap().unwrap().stage,
        Stage::AwaitingTextReview
    );
    bounds(&store, 100_000, 399_000).unwrap();
    assert_eq!(
        reader.project_record(PROJECT).unwrap().unwrap().stage,
        Stage::AwaitingCutApproval
    );
}

#[test]
fn moving_the_bounds_never_touches_the_lines() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    transcribed(&store);
    let before = snapshot(&store);
    bounds(&store, 101_000, 400_000).unwrap();
    bounds(&store, 50_000, 450_000).unwrap();
    assert_eq!(snapshot(&store), before);
    let cut = &store.reader().unwrap().cut_states(PROJECT).unwrap()[0];
    assert_eq!(cut.text_bounds, Some((100_000, 400_000)));
}

#[test]
fn nudging_a_boundary_and_back_leaves_the_transcript_identical() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    transcribed(&store);
    // A person's edit is part of what must come back.
    let first = snapshot(&store).0[0].id;
    apply(
        &store,
        Change::SetCueText {
            cue: first,
            text: " Open your Bibles, church.".into(),
        },
    )
    .unwrap();
    let before = snapshot(&store);
    let manifest = text_in_manifest(&store);

    // One second later: the first line's middle is now before the start.
    bounds(&store, 101_000, 400_000).unwrap();
    merge(&store, (101_000, 400_000), (100_000, 400_000), Vec::new());
    let (shown, hidden, _) = snapshot(&store);
    assert_eq!(hidden, [first], "hidden, not deleted");
    assert_eq!(shown.len(), 2);
    assert_eq!((shown[0].start_ms, shown[0].end_ms), (500, 3_000));

    // And back.
    bounds(&store, 100_000, 400_000).unwrap();
    merge(&store, (100_000, 400_000), (100_000, 400_000), Vec::new());
    assert_eq!(snapshot(&store), before);
    let reader = store.reader().unwrap();
    assert_eq!(text_in_manifest(&store), manifest);

    // Each change of the text kept a version of it as it was.
    let key = reader.cuts(PROJECT).unwrap()[0].key;
    let versions = reader.versions(key).unwrap();
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0].name, "Before the boundaries changed");
}

#[test]
fn new_audio_gets_new_lines_and_old_lines_keep_their_words() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    transcribed(&store);
    let (old, _, _) = snapshot(&store);
    // Ten seconds earlier: only those ten seconds are new.
    bounds(&store, 90_000, 400_000).unwrap();
    merge(
        &store,
        (90_000, 400_000),
        (90_000, 400_000),
        vec![cue(1_000, 9_000, " Welcome.")],
    );
    let (shown, hidden, words) = snapshot(&store);
    assert!(hidden.is_empty());
    let texts: Vec<&str> = shown.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            " Welcome.",
            " Open your Bibles.",
            " Grace and peace.",
            " Let us pray."
        ]
    );
    // The old lines are the same rows, ten seconds later from the new start.
    for (now, was) in shown[1..].iter().zip(&old) {
        assert_eq!(now.id, was.id);
        assert_eq!(now.start_ms, was.start_ms + 10_000);
        assert_eq!(now.heard_text, was.heard_text);
    }
    assert_eq!(words.len(), 4);
    assert_eq!(words[1].1.start_ms, 10_000);
    let cut = &store.reader().unwrap().cut_states(PROJECT).unwrap()[0];
    assert_eq!(cut.text_bounds, Some((90_000, 400_000)));
    assert_eq!(cut.held, Some((90_000, 400_000)));
    assert!(cut.transcription_complete);
}

#[test]
fn hidden_lines_are_left_out_of_search_and_the_1_1_1_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    transcribed(&store);
    bounds(&store, 100_000, 200_000).unwrap();
    merge(&store, (100_000, 200_000), (100_000, 400_000), Vec::new());
    let reader = store.reader().unwrap();
    let manifest = reader.legacy_manifest(PROJECT).unwrap();
    let segments = manifest
        .get("cuts")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("segments"))
        .and_then(Value::as_array)
        .unwrap();
    assert_eq!(segments.len(), 2);
    let summary = &reader.cuts(PROJECT).unwrap()[0];
    assert_eq!(summary.cue_count, 2);
    assert_eq!(reader.hidden_cues(summary.key).unwrap().len(), 1);
}
