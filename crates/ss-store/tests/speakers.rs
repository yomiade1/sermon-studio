//! Who is speaking: names, parts and the preacher saved row by row as one
//! undo step on a sermon's history, and a 1.1.1 project's `speakers`
//! written back to its manifest exactly (legacy `test_speakers.py`
//! `test_manual_overlap_unknown_and_preacher_roundtrip`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use ss_core::json::{self, Value};
use ss_store::legacy::project::ProjectRows;
use ss_store::{
    Change, Durability, SpeakerLabel, SpeakerTurn, SpeakerWrite, Store, StoreError, TurnValues,
};

const PROJECT: &str = "p-speakers";

/// A store with one project 600 s long, one cut, and `speakers` as given
/// (or none).
fn store(dir: &Path, speakers: Option<&str>) -> (Store, i64) {
    let path = dir.join("library.sqlite3");
    Store::open(&path).unwrap().close().unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let speakers = speakers.map_or(String::new(), |s| format!(r#", "speakers": {s}"#));
    let manifest = json::parse(&format!(
        r#"{{"id": "{PROJECT}", "source_path": "/in/service.mp4", "folder": "/out/service_mp4",
            "stage": "awaiting_cut_approval", "created_at": 1, "updated_at": 1, "duration": 600.0,
            "cuts": [{{"id": "cut_1", "name": "Main Sermon", "start": 100.0, "end": 400.0}}]{speakers}}}"#
    ))
    .unwrap();
    ProjectRows::from_legacy(&manifest, "new")
        .unwrap()
        .insert(&conn)
        .unwrap();
    drop(conn);
    let store = Store::open(&path).unwrap();
    let cut = store.reader().unwrap().cuts(PROJECT).unwrap()[0].key;
    (store, cut)
}

fn write(store: &Store, cut: i64, writes: Vec<SpeakerWrite>) -> Result<(), StoreError> {
    store
        .apply(
            vec![Change::Speakers {
                cut,
                kind: "speakers".into(),
                writes,
            }],
            Durability::Normal,
        )
        .map(|_| ())
}

fn undo(store: &Store, cut: i64) {
    store
        .apply(vec![Change::UndoEdit { cut }], Durability::Normal)
        .unwrap();
}

fn redo(store: &Store, cut: i64) {
    store
        .apply(vec![Change::RedoEdit { cut }], Durability::Normal)
        .unwrap();
}

fn manifest_speakers(store: &Store) -> Option<Value> {
    store
        .reader()
        .unwrap()
        .legacy_manifest(PROJECT)
        .unwrap()
        .get("speakers")
        .cloned()
}

fn text(value: &Option<Value>) -> String {
    value
        .as_ref()
        .map_or("absent".into(), |v| json::canonical_json(v).unwrap())
}

fn turn(start: i64, end: i64, speaker: &str) -> TurnValues {
    TurnValues {
        start_ms: start,
        end_ms: end,
        speaker: speaker.into(),
        overlap: false,
        verified: false,
        exact: None,
    }
}

const LEGACY: &str = r#"{"labels": {"speaker_1": "Pastor"}, "preacher": "speaker_1",
    "turns": [{"start": 0.0, "end": 3.0, "speaker": "speaker_1", "overlap": true, "verified": true},
              {"start": 1.0, "end": 2.0, "speaker": "", "overlap": true, "verified": true}]}"#;

#[test]
fn a_legacy_project_reads_and_writes_back_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store(dir.path(), Some(LEGACY));
    let original = manifest_speakers(&store);
    assert_eq!(text(&original), text(&Some(json::parse(LEGACY).unwrap())));
    let rows = store.reader().unwrap().speakers(PROJECT).unwrap();
    assert_eq!(
        rows.labels,
        [SpeakerLabel {
            key: "speaker_1".into(),
            name: "Pastor".into()
        }]
    );
    assert_eq!(rows.preacher, "speaker_1");
    assert_eq!(
        rows.turns,
        [
            SpeakerTurn {
                ord: 0,
                start_ms: 0,
                end_ms: 3_000,
                speaker: "speaker_1".into(),
                overlap: true,
                verified: true
            },
            SpeakerTurn {
                ord: 1,
                start_ms: 1_000,
                end_ms: 2_000,
                speaker: String::new(),
                overlap: true,
                verified: true
            }
        ]
    );

    // Rename, change a part and choose no preacher: one undo step.
    write(
        &store,
        cut,
        vec![
            SpeakerWrite::Label {
                key: "speaker_1".into(),
                name: "  Guest  ".into(),
            },
            SpeakerWrite::Turn {
                ord: Some(1),
                values: TurnValues {
                    verified: false,
                    ..turn(1_000, 2_500, "speaker_1")
                },
            },
            SpeakerWrite::Preacher { key: String::new() },
        ],
    )
    .unwrap();
    let changed = manifest_speakers(&store).unwrap();
    assert_eq!(
        json::canonical_json(&changed).unwrap(),
        json::canonical_json(
            &json::parse(
                r#"{"labels": {"speaker_1": "Guest"}, "preacher": "",
                    "turns": [{"start": 0.0, "end": 3.0, "speaker": "speaker_1", "overlap": true, "verified": true},
                              {"start": 1.0, "end": 2.5, "speaker": "speaker_1", "overlap": false, "verified": false}]}"#
            )
            .unwrap()
        )
        .unwrap()
    );
    let history = store.reader().unwrap().history_state(cut).unwrap();
    assert_eq!(history.undo.unwrap().kind, "speakers");

    // Undo puts the manifest back byte for byte; Redo again.
    undo(&store, cut);
    assert_eq!(manifest_speakers(&store), original);
    redo(&store, cut);
    assert_eq!(manifest_speakers(&store), Some(changed));
}

#[test]
fn a_new_project_gets_names_parts_and_a_preacher() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store(dir.path(), None);
    let original = manifest_speakers(&store);
    write(
        &store,
        cut,
        vec![SpeakerWrite::Label {
            key: "speaker_1".into(),
            name: "Ann".into(),
        }],
    )
    .unwrap();
    write(
        &store,
        cut,
        vec![
            SpeakerWrite::Turn {
                ord: None,
                values: turn(5_000, 7_000, "speaker_1"),
            },
            SpeakerWrite::Turn {
                ord: None,
                values: turn(1_000, 2_000, ""),
            },
            SpeakerWrite::Preacher {
                key: "speaker_1".into(),
            },
        ],
    )
    .unwrap();
    let rows = store.reader().unwrap().speakers(PROJECT).unwrap();
    // In time order; each part keeps its identity.
    let order: Vec<_> = rows.turns.iter().map(|t| (t.ord, t.start_ms)).collect();
    assert_eq!(order, [(1, 1_000), (0, 5_000)]);
    assert_eq!(
        json::canonical_json(&manifest_speakers(&store).unwrap()).unwrap(),
        json::canonical_json(
            &json::parse(
                r#"{"labels": {"speaker_1": "Ann"}, "preacher": "speaker_1",
                    "turns": [{"start": 1.0, "end": 2.0, "speaker": "", "overlap": false, "verified": false},
                              {"start": 5.0, "end": 7.0, "speaker": "speaker_1", "overlap": false, "verified": false}]}"#
            )
            .unwrap()
        )
        .unwrap()
    );
    write(&store, cut, vec![SpeakerWrite::RemoveTurn { ord: 1 }]).unwrap();
    assert_eq!(
        store
            .reader()
            .unwrap()
            .speakers(PROJECT)
            .unwrap()
            .turns
            .len(),
        1
    );
    undo(&store, cut);
    undo(&store, cut);
    undo(&store, cut);
    assert_eq!(text(&manifest_speakers(&store)), text(&original));
    assert_eq!(
        store.reader().unwrap().speakers(PROJECT).unwrap(),
        ss_store::SpeakerRows::default()
    );
}

#[test]
fn an_empty_legacy_speakers_object_comes_back_empty() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store(dir.path(), Some("{}"));
    assert_eq!(text(&manifest_speakers(&store)), "{}");
    write(
        &store,
        cut,
        vec![SpeakerWrite::Label {
            key: "speaker_1".into(),
            name: "Ann".into(),
        }],
    )
    .unwrap();
    assert_eq!(
        text(&manifest_speakers(&store)),
        r#"{"labels":{"speaker_1":"Ann"},"turns":[]}"#
    );
    write(
        &store,
        cut,
        vec![SpeakerWrite::Preacher {
            key: "speaker_1".into(),
        }],
    )
    .unwrap();
    undo(&store, cut);
    undo(&store, cut);
    assert_eq!(text(&manifest_speakers(&store)), "{}");
}

#[test]
fn a_guess_replaces_everything_and_undoes_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store(dir.path(), Some(LEGACY));
    let original = manifest_speakers(&store);
    write(
        &store,
        cut,
        vec![SpeakerWrite::Replace {
            labels: vec![
                SpeakerLabel {
                    key: "speaker_1".into(),
                    name: "Speaker 1".into(),
                },
                SpeakerLabel {
                    key: "speaker_2".into(),
                    name: "Speaker 2".into(),
                },
            ],
            turns: vec![
                TurnValues {
                    exact: Some((0.0, 2.0)),
                    ..turn(0, 2_000, "speaker_1")
                },
                TurnValues {
                    exact: Some((2.0, 3.4099999999999997)),
                    ..turn(2_000, 3_410, "speaker_2")
                },
                TurnValues {
                    exact: Some((4.0, 5.0)),
                    ..turn(4_000, 5_000, "")
                },
            ],
            method: "cepstral-clusters-v1".into(),
        }],
    )
    .unwrap();
    let guessed = manifest_speakers(&store).unwrap();
    // The times are written as the guess worked them out.
    assert_eq!(
        json::python_indented_json(&guessed, 0),
        json::python_indented_json(
            &json::parse(
                r#"{"labels": {"speaker_1": "Speaker 1", "speaker_2": "Speaker 2"},
                    "turns": [{"start": 0.0, "end": 2.0, "speaker": "speaker_1", "overlap": false, "verified": false},
                              {"start": 2.0, "end": 3.4099999999999997, "speaker": "speaker_2", "overlap": false, "verified": false},
                              {"start": 4.0, "end": 5.0, "speaker": "", "overlap": false, "verified": false}],
                    "preacher": "", "method": "cepstral-clusters-v1", "experimental": true}"#
            )
            .unwrap(),
            0
        )
    );
    undo(&store, cut);
    assert_eq!(manifest_speakers(&store), original);
}

#[test]
fn bad_writes_are_refused_and_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store(dir.path(), Some(LEGACY));
    let original = manifest_speakers(&store);
    let refused = |writes: Vec<SpeakerWrite>| {
        let result = write(&store, cut, writes);
        assert!(
            matches!(
                result,
                Err(StoreError::Refused(_) | StoreError::NotFound { .. })
            ),
            "{result:?}"
        );
    };
    refused(vec![
        SpeakerWrite::Label {
            key: "speaker_1".into(),
            name: "Changed".into(),
        },
        SpeakerWrite::Turn {
            ord: None,
            values: turn(1_000, 1_000, ""),
        },
    ]);
    refused(vec![SpeakerWrite::Turn {
        ord: None,
        values: turn(1_000, 2_000, "speaker_9"),
    }]);
    refused(vec![SpeakerWrite::Label {
        key: "speaker_2".into(),
        name: "   ".into(),
    }]);
    refused(vec![SpeakerWrite::Label {
        key: "speaker_2".into(),
        name: "x".repeat(201),
    }]);
    refused(vec![SpeakerWrite::Preacher {
        key: "speaker_9".into(),
    }]);
    refused(vec![SpeakerWrite::RemoveTurn { ord: 7 }]);
    assert_eq!(manifest_speakers(&store), original);
    assert!(
        store
            .reader()
            .unwrap()
            .history_state(cut)
            .unwrap()
            .undo
            .is_none()
    );
    // Writing what is already there makes no undo step.
    write(
        &store,
        cut,
        vec![SpeakerWrite::Label {
            key: "speaker_1".into(),
            name: "Pastor".into(),
        }],
    )
    .unwrap();
    assert!(
        store
            .reader()
            .unwrap()
            .history_state(cut)
            .unwrap()
            .undo
            .is_none()
    );
}
