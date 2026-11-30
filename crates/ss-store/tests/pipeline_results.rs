//! What the pipeline writes: row-level, never logged, and never over text
//! a person edited.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use ss_core::Stage;
use ss_core::json::{self, Value};
use ss_store::legacy::project::ProjectRows;
use ss_store::{
    Change, Durability, JobChoice, Line, NewCut, RecognisedCue, RecognisedWord, Store, StoreError,
};

const PROJECT: &str = "p-new";

/// A store with one new project that has not been processed.
fn store(dir: &Path) -> Store {
    let path = dir.join("library.sqlite3");
    Store::open(&path).unwrap().close().unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let manifest = json::parse(
        r#"{"id": "p-new", "source_path": "/in/service.mp4", "folder": "/out/service_mp4",
            "stage": "queued", "created_at": 1, "updated_at": 1, "cuts": []}"#,
    )
    .unwrap();
    ProjectRows::from_legacy(&manifest, "new")
        .unwrap()
        .insert(&conn)
        .unwrap();
    drop(conn);
    Store::open(&path).unwrap()
}

fn cue(start: i64, end: i64, text: &str) -> RecognisedCue {
    RecognisedCue {
        start_ms: start,
        end_ms: end,
        text: text.into(),
        words: text
            .split_inclusive(' ')
            .enumerate()
            .map(|(i, w)| RecognisedWord {
                start_ms: start + i as i64 * 100,
                end_ms: start + i as i64 * 100 + 80,
                text: w.into(),
                probability: 0.75,
            })
            .collect(),
    }
}

fn apply(store: &Store, change: Change) -> Result<(), StoreError> {
    store.apply(vec![change], Durability::Normal).map(|_| ())
}

#[test]
fn service_lines_proposals_and_stage_are_saved_without_logging() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    apply(
        &store,
        Change::SetJobStage {
            project: PROJECT.into(),
            stage: Stage::AnalyzingService,
            resume_stage: None,
            error_message: None,
        },
    )
    .unwrap();
    let lines = vec![
        Line {
            start_ms: 0,
            end_ms: 1_500,
            text: " Good morning.".into(),
        },
        Line {
            start_ms: 1_500,
            end_ms: 4_000,
            text: " Turn with me to Luke.".into(),
        },
    ];
    apply(
        &store,
        Change::SetServiceLines {
            project: PROJECT.into(),
            lines: lines.clone(),
            duration_ms: Some(4_200),
        },
    )
    .unwrap();
    let proposals = json::parse(r#"[{"start": 1.5, "end": 4.0, "score": 0.9}]"#).unwrap();
    let first = NewCut {
        id: "cut_1".into(),
        name: "Main Sermon".into(),
        start_ms: 1_500,
        end_ms: 4_000,
    };
    apply(
        &store,
        Change::SetProposals {
            project: PROJECT.into(),
            proposals: proposals.clone(),
            first_cut: Some(first.clone()),
        },
    )
    .unwrap();
    // A second run never adds or replaces a cut.
    apply(
        &store,
        Change::SetProposals {
            project: PROJECT.into(),
            proposals: proposals.clone(),
            first_cut: Some(NewCut {
                start_ms: 0,
                ..first
            }),
        },
    )
    .unwrap();

    let reader = store.reader().unwrap();
    assert_eq!(reader.service_lines(PROJECT).unwrap(), lines);
    let record = reader.project_record(PROJECT).unwrap().unwrap();
    assert_eq!(record.stage, Stage::AnalyzingService);
    assert!(record.service_analysis_complete);
    assert_eq!(record.duration_ms, Some(4_200));
    let cuts = reader.cut_states(PROJECT).unwrap();
    assert_eq!(cuts.len(), 1);
    assert_eq!((cuts[0].start_ms, cuts[0].approved), (1_500, false));
    // Nothing the pipeline wrote is in the change log.
    assert!(reader.changes(PROJECT, 0, 10).unwrap().is_empty());
    // The 1.1.1 manifest carries all of it.
    let manifest = reader.legacy_manifest(PROJECT).unwrap();
    assert_eq!(manifest.get("proposals"), Some(&proposals));
    assert_eq!(
        manifest.get("stage").and_then(Value::as_str),
        Some("analyzing_service")
    );
    assert_eq!(
        manifest
            .get("service_segments")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(
        manifest.get("service_analysis_complete"),
        Some(&Value::Bool(true))
    );
}

#[test]
fn a_cut_transcript_keeps_the_heard_words_and_never_replaces_an_edit() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    apply(
        &store,
        Change::SetProposals {
            project: PROJECT.into(),
            proposals: Value::Array(vec![]),
            first_cut: Some(NewCut {
                id: "cut_1".into(),
                name: "Sermon".into(),
                start_ms: 0,
                end_ms: 60_000,
            }),
        },
    )
    .unwrap();
    let transcript = |cues| Change::SetCutTranscript {
        project: PROJECT.into(),
        cut: "cut_1".into(),
        text_bounds: (0, 60_000),
        cues,
    };
    apply(
        &store,
        transcript(vec![
            cue(0, 900, "Grace and peace "),
            cue(900, 2_000, "to you."),
        ]),
    )
    .unwrap();
    let reader = store.reader().unwrap();
    let cut = reader.cut_states(PROJECT).unwrap()[0].clone();
    assert!(cut.transcription_complete);
    assert_eq!(cut.text_bounds, Some((0, 60_000)));
    let cues = reader.cues(cut.key).unwrap();
    assert_eq!(cues.len(), 2);
    assert_eq!(cues[0].heard_text.as_deref(), Some("Grace and peace "));
    let words = reader.words(cues[0].id).unwrap();
    assert_eq!(words.len(), 3);
    assert_eq!(words[1].text, "and ");
    assert_eq!(words[1].probability, Some(0.75));

    // Recognised again before anyone edits: replaced.
    apply(&store, transcript(vec![cue(0, 800, "Grace and peace.")])).unwrap();
    let cues = reader.cues(cut.key).unwrap();
    assert_eq!(cues.len(), 1);

    // A person edits one line; recognition may no longer replace any.
    apply(
        &store,
        Change::SetCueText {
            cue: cues[0].id,
            text: "Grace and peace to you all.".into(),
        },
    )
    .unwrap();
    let error = apply(&store, transcript(vec![cue(0, 500, "Something else.")])).unwrap_err();
    assert!(matches!(error, StoreError::EditedText), "{error}");
    let after = reader.cues(cut.key).unwrap();
    assert_eq!(after[0].text, "Grace and peace to you all.");
    // The words as first recognised are still there.
    assert_eq!(after[0].heard_text.as_deref(), Some("Grace and peace."));
    assert_eq!(reader.words(after[0].id).unwrap().len(), 3);
    assert!(reader.cut_states(PROJECT).unwrap()[0].human_edited);
}

#[test]
fn a_relinked_recording_and_work_folder_are_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    apply(
        &store,
        Change::RememberHash {
            path: "/moved/service.mp4".into(),
            size: 10,
            mtime_ns: 20,
            sha256: "ab".repeat(32),
        },
    )
    .unwrap();
    apply(
        &store,
        Change::SetSource {
            project: PROJECT.into(),
            path: "/moved/service.mp4".into(),
            size: 10,
            mtime_ns: 20,
        },
    )
    .unwrap();
    apply(
        &store,
        Change::SetWorkFolder {
            project: PROJECT.into(),
            folder: "/rebuild/output/service_mp4".into(),
        },
    )
    .unwrap();
    let reader = store.reader().unwrap();
    let record = reader.project_record(PROJECT).unwrap().unwrap();
    assert_eq!(record.source_path, "/moved/service.mp4");
    assert_eq!(record.source_size, Some(10));
    assert_eq!(
        record.work_folder.as_deref(),
        Some("/rebuild/output/service_mp4")
    );
    // The project folder as recorded is unchanged.
    assert_eq!(record.folder, "/out/service_mp4");
    let found = reader.files_with_hash(&"ab".repeat(32)).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, "/moved/service.mp4");
    assert!(reader.changes(PROJECT, 0, 10).unwrap().is_empty());
    assert_eq!(
        reader.projects_at(&[Stage::Queued]).unwrap(),
        vec![PROJECT.to_owned()]
    );
    let manifest = reader.legacy_manifest(PROJECT).unwrap();
    assert_eq!(
        manifest.get("source_path").and_then(Value::as_str),
        Some("/moved/service.mp4")
    );
}

#[test]
fn the_job_line_and_choices_survive_closing_and_are_not_logged() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let other = "p-other";
    {
        let conn = rusqlite::Connection::open(dir.path().join("library.sqlite3")).unwrap();
        let manifest = json::parse(
            r#"{"id": "p-other", "source_path": "/in/other.mp4", "folder": "/out/other_mp4",
                "stage": "queued", "created_at": 1, "updated_at": 1, "cuts": []}"#,
        )
        .unwrap();
        ProjectRows::from_legacy(&manifest, "new")
            .unwrap()
            .insert(&conn)
            .unwrap();
    }
    let request = |project: &str, requested: bool| Change::RequestJob {
        project: project.into(),
        requested,
    };
    store
        .apply(
            vec![
                Change::SetJobChoice {
                    project: other.into(),
                    choice: JobChoice {
                        language: "yo".into(),
                        speed: "faster".into(),
                    },
                },
                request(other, true),
                request(PROJECT, true),
                // Asking again keeps its place.
                request(other, true),
            ],
            Durability::Full,
        )
        .unwrap();
    store.close().unwrap();

    let store = Store::open(&dir.path().join("library.sqlite3")).unwrap();
    let reader = store.reader().unwrap();
    assert_eq!(
        reader.requested_jobs().unwrap(),
        [other.to_owned(), PROJECT.to_owned()]
    );
    let record = reader.project_record(other).unwrap().unwrap();
    assert!(record.requested);
    assert_eq!(
        record.choice,
        Some(JobChoice {
            language: "yo".into(),
            speed: "faster".into(),
        })
    );
    assert_eq!(
        reader.project_record(PROJECT).unwrap().unwrap().choice,
        None
    );

    // Done or paused: out of the line; asked again, at the back.
    apply(&store, request(other, false)).unwrap();
    assert_eq!(reader.requested_jobs().unwrap(), [PROJECT.to_owned()]);
    apply(&store, request(other, true)).unwrap();
    assert_eq!(
        reader.requested_jobs().unwrap(),
        [PROJECT.to_owned(), other.to_owned()]
    );
    // The choice stays for the next run.
    assert!(
        reader
            .project_record(other)
            .unwrap()
            .unwrap()
            .choice
            .is_some()
    );
    assert!(reader.changes(other, 0, 10).unwrap().is_empty());
    assert!(matches!(
        apply(&store, request("nobody", true)),
        Err(StoreError::NotFound { .. })
    ));
}
