//! The Boundaries page's commands, through the same IPC the interface
//! uses: what the page shows, moving a section (asking first when a person
//! corrected it, and never touching its lines), approving with a reason
//! when it cannot, and several sections with names.

use std::sync::Arc;

use serde_json::json;
use ss_core::json;
use ss_core::{ProjectId, SermonMetadata, Stage};
use ss_pipeline::detector::CueKind;
use ss_pipeline::detector::{Evidence, Level, Proposal};
use ss_pipeline::queue::recording::{StoreRef, StoreSource as _};
use ss_store::{
    Change, Durability, Line, NewCut, NewProject, RecognisedCue, RecognisedWord, SourceFile,
};
use tauri::Manager;
use tauri::test::MockRuntime;

use super::*;
use crate::tests::{app, invoke, window};

fn store(app: &tauri::App<MockRuntime>) -> Arc<dyn StoreRef> {
    assert!(tauri::async_runtime::block_on(
        app.state::<Library>().warm()
    ));
    app.state::<Library>().handle().open().unwrap()
}

fn apply(app: &tauri::App<MockRuntime>, changes: Vec<Change>) {
    store(app).store().apply(changes, Durability::Full).unwrap();
}

fn evidence(time: f64, label: &str, kind: CueKind, text: &str) -> Evidence {
    Evidence {
        time,
        label: label.into(),
        kind,
        text: text.into(),
    }
}

/// A sermon 600 s long whose service was analysed, with a suggestion and
/// its first section, 60 s to 540 s, not approved.
fn analysed(app: &tauri::App<MockRuntime>, analysed: bool) -> String {
    let id = ProjectId::generate().as_str().to_owned();
    apply(
        app,
        vec![Change::AddProject {
            project: NewProject {
                id: id.clone(),
                folder: format!("/out/{id}"),
                source: SourceFile {
                    path: format!("/in/{id}.mp4"),
                    size: 11,
                    mtime_ns: 0,
                    sha256: None,
                },
                duration_ms: Some(600_000),
                metadata: SermonMetadata {
                    title: "Synthetic title".into(),
                    service_date: "2026-11-29".into(),
                    ..SermonMetadata::default()
                },
            },
        }],
    );
    if !analysed {
        return id;
    }
    let proposal = Proposal {
        start: 60.0,
        end: 540.0,
        confidence: 0.82,
        level: Level::High,
        reasons: vec!["A Bible passage was announced.".into()],
        evidence: vec![evidence(
            60.0,
            "Sermon start",
            CueKind::Start,
            "Open your Bibles to Ruth.",
        )],
        start_alternatives: vec![evidence(30.0, "Reading", CueKind::Scripture, "Ruth 1.")],
        end_alternatives: vec![],
        run_start: 60.0,
        run_end: 540.0,
    };
    apply(
        app,
        vec![
            Change::SetServiceLines {
                project: id.clone(),
                lines: vec![
                    Line {
                        start_ms: 0,
                        end_ms: 4_000,
                        text: " Let us sing.".into(),
                    },
                    Line {
                        start_ms: 60_000,
                        end_ms: 64_000,
                        text: " Open your Bibles to Ruth.".into(),
                    },
                ],
                duration_ms: Some(600_000),
            },
            Change::SetProposals {
                project: id.clone(),
                proposals: json::to_value(&vec![proposal]).unwrap(),
                first_cut: Some(NewCut {
                    id: "cut_1".into(),
                    name: "Main Sermon".into(),
                    start_ms: 60_000,
                    end_ms: 540_000,
                }),
            },
            Change::SetJobStage {
                project: id.clone(),
                stage: Stage::AwaitingCutApproval,
                resume_stage: None,
                error_message: None,
            },
        ],
    );
    id
}

fn answer(value: Result<serde_json::Value, serde_json::Value>) -> SectionChange {
    serde_json::from_value(value.unwrap()).unwrap()
}

#[test]
fn the_page_reads_the_suggestion_parts_lines_and_sections() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let id = analysed(&app, true);
    let page: Boundaries =
        serde_json::from_value(invoke(&main, "boundaries_open", json!({ "id": id })).unwrap())
            .unwrap();
    assert_eq!(page.duration_ms, 600_000);
    let suggestion = page.suggestion.unwrap();
    assert_eq!((suggestion.start_ms, suggestion.end_ms), (60_000, 540_000));
    assert_eq!(suggestion.sure, Sureness::High);
    assert_eq!(suggestion.reasons, ["A Bible passage was announced."]);
    assert_eq!(suggestion.heard[0].text, "Open your Bibles to Ruth.");
    assert_eq!(suggestion.other_starts[0].time_ms, 30_000);
    assert_eq!(page.lines.len(), 2);
    assert_eq!(page.lines[1].text, "Open your Bibles to Ruth.");
    // Twenty 30-second guesses, joined into runs for the waveform.
    assert_eq!(page.guesses.len(), 20);
    assert!(!page.parts.is_empty());
    assert_eq!(page.parts.last().unwrap().end_ms, 600_000);
    assert_eq!(page.sections.len(), 1);
    assert_eq!(page.open, "cut_1");
    assert!(!page.sections[0].text_to_update);
}

#[test]
fn moving_a_corrected_section_asks_first_and_never_touches_its_lines() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let id = analysed(&app, true);
    let words = |start: i64, text: &str| RecognisedCue {
        start_ms: start,
        end_ms: start + 2_000,
        text: text.into(),
        words: vec![RecognisedWord {
            start_ms: start,
            end_ms: start + 2_000,
            text: text.into(),
            probability: 0.9,
        }],
    };
    apply(
        &app,
        vec![Change::SetCutTranscript {
            project: id.clone(),
            cut: "cut_1".into(),
            text_bounds: (60_000, 540_000),
            cues: vec![words(0, " Open your Bibles."), words(2_000, " Ruth one.")],
        }],
    );
    let shared = store(&app);
    let reader = shared.store().reader().unwrap();
    let key = reader.cuts(&id).unwrap()[0].key;
    let first = reader.cues(key).unwrap()[0].id;
    apply(
        &app,
        vec![Change::SetCueText {
            cue: first,
            text: " Open your Bibles, church.".into(),
        }],
    );
    let before = reader.cues(key).unwrap();

    let nudge = |start: u32, confirmed: bool| {
        answer(invoke(
            &main,
            "cut_set_bounds",
            json!({ "id": id, "cut": "cut_1", "startMs": start, "endMs": 540_000, "confirmed": confirmed }),
        ))
    };
    let asked = nudge(61_000, false);
    assert!(!asked.done && asked.ask);
    assert_eq!(asked.message.as_deref(), Some(ASK_MOVE));
    assert_eq!(asked.sections[0].start_ms, 60_000, "nothing moved");

    let moved = nudge(61_000, true);
    assert!(moved.done, "{moved:?}");
    assert_eq!(moved.sections[0].start_ms, 61_000);
    assert!(moved.sections[0].text_to_update);
    assert!(!moved.sections[0].approved);
    assert_eq!(reader.cues(key).unwrap(), before, "lines untouched");
    // And back: exactly as it was.
    let back = nudge(60_000, true);
    assert!(!back.sections[0].text_to_update);
    assert_eq!(reader.cues(key).unwrap(), before);
}

#[test]
fn times_that_cannot_be_used_say_why() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let id = analysed(&app, true);
    let refused = answer(invoke(
        &main,
        "cut_set_bounds",
        json!({ "id": id, "cut": "cut_1", "startMs": 60_000, "endMs": 700_000, "confirmed": false }),
    ));
    assert!(!refused.done && !refused.ask);
    assert_eq!(
        refused.message.as_deref(),
        Some("The end must be before the recording ends.")
    );
}

#[test]
fn approve_says_why_it_cannot_proceed() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    // Not analysed yet: no section to approve.
    let fresh = analysed(&app, false);
    let shared = store(&app);
    shared
        .store()
        .apply(
            vec![Change::AddCut {
                project: fresh.clone(),
                cut: NewCut {
                    id: "cut_1".into(),
                    name: "Sermon".into(),
                    start_ms: 0,
                    end_ms: 600_000,
                },
            }],
            Durability::Full,
        )
        .unwrap();
    let refused = answer(invoke(
        &main,
        "cut_approve",
        json!({ "id": fresh, "cut": "cut_1" }),
    ));
    assert!(!refused.done);
    assert_eq!(
        refused.message.as_deref(),
        Some(
            "Sermon Studio has not finished listening to the service. Process the recording first."
        )
    );
    assert!(!refused.sections[0].approved);

    // A section that is gone.
    let id = analysed(&app, true);
    let gone = invoke(&main, "cut_approve", json!({ "id": id, "cut": "cut_9" })).unwrap_err();
    assert_eq!(
        gone["message"],
        "That section is not in this sermon any more."
    );

    // Bounds the recording no longer has room for (its length was found
    // to be shorter).
    shared
        .store()
        .apply(
            vec![Change::SetDuration {
                project: id.clone(),
                duration_ms: 500_000,
            }],
            Durability::Full,
        )
        .unwrap();
    let refused = answer(invoke(
        &main,
        "cut_approve",
        json!({ "id": id, "cut": "cut_1" }),
    ));
    assert!(!refused.done);
    assert_eq!(
        refused.message.as_deref(),
        Some("The end must be before the recording ends.")
    );
}

#[test]
fn approving_starts_the_job_that_writes_the_transcript() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let id = analysed(&app, true);
    let approved = answer(invoke(
        &main,
        "cut_approve",
        json!({ "id": id, "cut": "cut_1" }),
    ));
    assert!(approved.done, "{approved:?}");
    assert!(approved.sections[0].approved);
    let record = store(&app)
        .store()
        .reader()
        .unwrap()
        .project_record(&id)
        .unwrap()
        .unwrap();
    assert!(record.requested, "the job was asked for");
}

#[test]
fn sections_are_added_renamed_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let id = analysed(&app, true);
    let added = answer(invoke(&main, "cut_add", json!({ "id": id })));
    assert!(added.done);
    let second = &added.sections[1];
    assert_eq!(
        (second.id.as_str(), second.name.as_str()),
        ("cut_2", "Section 2")
    );
    assert_eq!((second.start_ms, second.end_ms), (0, 600_000));

    let renamed = answer(invoke(
        &main,
        "cut_rename",
        json!({ "id": id, "cut": "cut_2", "name": "Evening sermon" }),
    ));
    assert_eq!(renamed.sections[1].name, "Evening sermon");
    let empty = answer(invoke(
        &main,
        "cut_rename",
        json!({ "id": id, "cut": "cut_2", "name": " " }),
    ));
    assert!(!empty.done);
    assert_eq!(
        empty.message.as_deref(),
        Some("Use a section name between 1 and 200 characters.")
    );

    // Put back with its name and times, as Undo does.
    let deleted = answer(invoke(
        &main,
        "cut_delete",
        json!({ "id": id, "cut": "cut_2", "confirmed": false }),
    ));
    assert!(deleted.done, "a section with no text is deleted at once");
    assert_eq!(deleted.sections.len(), 1);
    let again = answer(invoke(
        &main,
        "cut_add",
        json!({ "id": id, "name": "Evening sermon", "startMs": 1_000, "endMs": 9_000 }),
    ));
    assert_eq!(again.sections[1].name, "Evening sermon");
    assert_eq!(again.sections[1].start_ms, 1_000);

    let last = answer(invoke(
        &main,
        "cut_delete",
        json!({ "id": id, "cut": "cut_1", "confirmed": false }),
    ));
    assert!(last.done);
    let only = answer(invoke(
        &main,
        "cut_delete",
        json!({ "id": id, "cut": again.sections[1].id, "confirmed": true }),
    ));
    assert!(!only.done);
    assert_eq!(
        only.message.as_deref(),
        Some("A recording needs at least one section. Move this one instead.")
    );
}

#[test]
fn a_section_with_a_transcript_asks_before_it_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let id = analysed(&app, true);
    answer(invoke(&main, "cut_add", json!({ "id": id })));
    apply(
        &app,
        vec![Change::SetCutTranscript {
            project: id.clone(),
            cut: "cut_2".into(),
            text_bounds: (0, 600_000),
            cues: vec![RecognisedCue {
                start_ms: 0,
                end_ms: 1_000,
                text: " Hello.".into(),
                words: Vec::new(),
            }],
        }],
    );
    let asked = answer(invoke(
        &main,
        "cut_delete",
        json!({ "id": id, "cut": "cut_2", "confirmed": false }),
    ));
    assert!(asked.ask && !asked.done);
    assert_eq!(asked.message.as_deref(), Some(ASK_DELETE));
    let deleted = answer(invoke(
        &main,
        "cut_delete",
        json!({ "id": id, "cut": "cut_2", "confirmed": true }),
    ));
    assert!(deleted.done);
}
