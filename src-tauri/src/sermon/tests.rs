//! The sermon page's commands, the details sheet, the failure view's
//! actions, and Settings' setup checks, through the same IPC the interface
//! uses.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::json;
use ss_core::{ProjectId, SermonMetadata, Stage};
use ss_pipeline::queue::Runner;
use ss_store::{Change, Durability, Line, NewProject, SourceFile};
use tauri::Manager;
use tauri::test::MockRuntime;

use super::*;
use crate::jobs::tests::Counting;
use crate::setup::{Readiness, SetupStatus};
use crate::tests::{app, invoke, window};

fn store(app: &tauri::App<MockRuntime>) -> Arc<dyn ss_pipeline::queue::recording::StoreRef> {
    use ss_pipeline::queue::recording::StoreSource;
    app.state::<Library>().handle().open().unwrap()
}

/// Adds a sermon whose recording is `source`, and returns its id.
fn add(
    app: &tauri::App<MockRuntime>,
    source: &Path,
    sha256: Option<String>,
    folder: &Path,
) -> String {
    let id = ProjectId::generate().as_str().to_owned();
    store(app)
        .store()
        .apply(
            vec![Change::AddProject {
                project: NewProject {
                    id: id.clone(),
                    folder: folder.to_string_lossy().into_owned(),
                    source: SourceFile {
                        path: source.to_string_lossy().into_owned(),
                        size: 11,
                        mtime_ns: 1,
                        sha256,
                    },
                    duration_ms: Some(5_400_000),
                    metadata: SermonMetadata {
                        title: "Private title".into(),
                        preacher: "Private Preacher".into(),
                        service_date: "2026-11-29".into(),
                        ..SermonMetadata::default()
                    },
                },
            }],
            Durability::Full,
        )
        .unwrap();
    id
}

fn fail(app: &tauri::App<MockRuntime>, id: &str, message: &str) {
    store(app)
        .store()
        .apply(
            vec![Change::SetJobStage {
                project: id.into(),
                stage: Stage::Failed,
                resume_stage: Some(Stage::AnalyzingService),
                error_message: Some(message.into()),
            }],
            Durability::Full,
        )
        .unwrap();
}

/// The person answers each picker with the next of `answers`.
fn answer_with(
    app: &tauri::App<MockRuntime>,
    answers: Vec<Option<PathBuf>>,
) -> Arc<Mutex<Vec<Ask>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    let answers = Mutex::new(answers.into_iter());
    app.state::<Chooser>().set(Arc::new(move |what| {
        seen.lock().unwrap().push(what);
        answers.lock().unwrap().next().flatten()
    }));
    asked
}

#[test]
fn opening_settings_does_no_hashing() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    // A speech model of the right size, but not the model.
    let model =
        ss_speech::pack::installed_path(&dir.path().join("models"), &ss_speech::models::SMALL_Q8_0);
    std::fs::create_dir_all(model.parent().unwrap()).unwrap();
    std::fs::File::create(&model)
        .unwrap()
        .set_len(ss_speech::models::SMALL_Q8_0.bytes)
        .unwrap();
    let bundled = app.state::<Setup>().bundled();

    // What the settings sheet asks for when it opens, twice over.
    for _ in 0..2 {
        invoke(&main, "settings_get", json!({})).unwrap();
        let status: SetupStatus =
            serde_json::from_value(invoke(&main, "setup_status", json!({})).unwrap()).unwrap();
        assert_eq!(status.model.readiness, Readiness::Found);
        assert!(status.most_threads >= 1);
        assert!(!status.usual_output_folder.is_empty());
    }
    assert_eq!(bundled.hashes(), 0, "opening Settings hashed a file");

    // Check the files: now it hashes, and finds the model is not the one.
    let checked: SetupStatus =
        serde_json::from_value(invoke(&main, "setup_check", json!({})).unwrap()).unwrap();
    assert_eq!(checked.model.readiness, Readiness::Changed);
    assert!(bundled.hashes() >= 1);
}

#[test]
fn an_unsigned_model_pack_is_refused_and_cancelling_does_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let pack = dir.path().join("speech.ssmodel");
    std::fs::write(&pack, b"not a pack").unwrap();
    let asked = answer_with(&app, vec![None, Some(pack)]);
    assert_eq!(
        invoke(&main, "model_import_pack", json!({})).unwrap(),
        json!(null)
    );
    let outcome: crate::setup::PackOutcome =
        serde_json::from_value(invoke(&main, "model_import_pack", json!({})).unwrap()).unwrap();
    assert!(!outcome.installed);
    assert_eq!(
        outcome.message,
        "This file is not a Sermon Studio model pack."
    );
    assert_eq!(*asked.lock().unwrap(), [Ask::ModelPack, Ask::ModelPack]);
    assert!(!dir.path().join("models").join("ggml-small-q8_0").exists());
}

#[test]
fn the_output_folder_is_chosen_by_the_core() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    answer_with(&app, vec![Some(dir.path().join("Sermons"))]);
    let chosen = invoke(&main, "settings_choose_output", json!({})).unwrap();
    assert_eq!(chosen, json!(dir.path().join("Sermons").to_string_lossy()));
    assert_eq!(
        invoke(&main, "settings_choose_output", json!({})).unwrap(),
        json!(null)
    );
}

#[test]
fn details_heard_in_the_service_are_offered_and_used_only_when_chosen() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    invoke(&main, "library_count", json!({})).unwrap();
    let id = add(&app, &dir.path().join("a.mp3"), None, &dir.path().join("a"));
    store(&app)
        .store()
        .apply(
            vec![Change::SetServiceLines {
                project: id.clone(),
                lines: vec![
                    Line {
                        start_ms: 60_000,
                        end_ms: 64_000,
                        text: "Good morning, church.".into(),
                    },
                    Line {
                        start_ms: 754_000,
                        end_ms: 760_000,
                        text: "Our sermon is titled Bread for the journey. Turn to John 6:35."
                            .into(),
                    },
                ],
                duration_ms: Some(5_400_000),
            }],
            Durability::Normal,
        )
        .unwrap();

    let got: SermonDetails =
        serde_json::from_value(invoke(&main, "details_get", json!({ "id": id })).unwrap()).unwrap();
    assert_eq!(got.details.title, "Private title");
    let heard: Vec<(DetailField, &str, &str)> = got
        .heard
        .iter()
        .map(|h| (h.field, h.value.as_str(), h.time.as_str()))
        .collect();
    assert_eq!(
        heard,
        [
            (DetailField::Title, "Bread for the journey", "12:34"),
            (DetailField::Passage, "John 6:35", "12:34"),
        ]
    );
    assert_eq!(got.heard[0].spoken_time, "12 minutes 34 seconds");
    // Nothing heard is saved by looking.
    let summary = store(&app)
        .store()
        .reader()
        .unwrap()
        .project(&id)
        .unwrap()
        .unwrap();
    assert_eq!(summary.passage, "");

    // The date is required.
    let mut details = got.details.clone();
    details.service_date = " ".into();
    let refused = invoke(
        &main,
        "details_set",
        json!({ "id": id, "details": details, "used": [] }),
    )
    .unwrap_err();
    assert_eq!(
        serde_json::from_value::<LibraryError>(refused).unwrap(),
        LibraryError::Unavailable {
            message: "Enter the date of the service.".into()
        }
    );

    // The passage from what was heard, the preacher typed.
    let mut details = got.details.clone();
    details.passage = "John 6:35".into();
    details.preacher = "  Guest Speaker ".into();
    let saved: Details = serde_json::from_value(
        invoke(
            &main,
            "details_set",
            json!({ "id": id, "details": details, "used": [got.heard[1].id] }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(saved.preacher, "Guest Speaker");
    let reader = store(&app).store().reader().unwrap();
    let summary = reader.project(&id).unwrap().unwrap();
    assert_eq!(
        (summary.passage.as_str(), summary.preacher.as_str()),
        ("John 6:35", "Guest Speaker")
    );
    let evidence = reader.metadata_evidence(&id).unwrap();
    let status = |field: &str| {
        evidence
            .get(field)
            .and_then(|e| e.get("status"))
            .and_then(|s| s.as_str())
            .map(str::to_owned)
    };
    assert_eq!(status("passage").as_deref(), Some("approved inference"));
    assert_eq!(status("preacher").as_deref(), Some("manual"));
    assert_eq!(status("title"), None, "an unchanged detail keeps no record");
    assert_eq!(
        evidence
            .get("passage")
            .and_then(|e| e.get("candidate"))
            .and_then(|c| c.get("start"))
            .and_then(|s| s.as_f64()),
        Some(754.0)
    );
    // One details change, in the change log, for Undo later.
    let log = reader.changes(&id, 0, 10).unwrap();
    assert_eq!(
        log.iter().filter(|c| c.kind == "project.metadata").count(),
        1
    );
}

#[test]
fn a_failed_sermon_says_why_and_whether_its_recording_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    invoke(&main, "library_count", json!({})).unwrap();
    let gone = dir.path().join("2026-10-25 Harvest.mp4");
    let id = add(&app, &gone, None, &dir.path().join("h"));
    let view: SermonView =
        serde_json::from_value(invoke(&main, "project_view", json!({ "id": id })).unwrap())
            .unwrap();
    assert_eq!(view.title, "Private title");
    assert_eq!(view.status, "Not processed yet");
    assert!(view.failure.is_none());

    fail(&app, &id, "Sermon Studio cannot find the recording.");
    let view: SermonView =
        serde_json::from_value(invoke(&main, "project_view", json!({ "id": id })).unwrap())
            .unwrap();
    let failure = view.failure.unwrap();
    assert_eq!(view.status, "Needs retry");
    assert_eq!(failure.message, "Sermon Studio cannot find the recording.");
    assert!(failure.recording_missing);
    assert_eq!(failure.recording_name, "2026-10-25 Harvest.mp4");

    std::fs::write(&gone, b"recording!!").unwrap();
    let view: SermonView =
        serde_json::from_value(invoke(&main, "project_view", json!({ "id": id })).unwrap())
            .unwrap();
    assert!(!view.failure.unwrap().recording_missing);
    assert!(invoke(&main, "project_view", json!({ "id": "nobody" })).is_err());
}

#[test]
fn find_the_recording_takes_only_the_same_recording_and_carries_on() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    invoke(&main, "library_count", json!({})).unwrap();
    let runner = Counting::new(1, 1);
    app.state::<Jobs>()
        .install(app.handle(), Arc::clone(&runner) as Arc<dyn Runner>)
        .unwrap();
    let moved = dir.path().join("moved.mp3");
    let other = dir.path().join("other.mp3");
    std::fs::write(&moved, b"recording!!").unwrap();
    std::fs::write(&other, b"different!!").unwrap();
    let sha = ss_media::hash::sha256_file(&moved, &Cancel::new())
        .unwrap()
        .1;
    let id = add(
        &app,
        &dir.path().join("gone.mp3"),
        Some(sha),
        &dir.path().join("p"),
    );
    fail(&app, &id, "Sermon Studio cannot find the recording.");

    let asked = answer_with(&app, vec![None, Some(other), Some(moved.clone())]);
    let find = || invoke(&main, "project_find_recording", json!({ "id": id })).unwrap();
    assert_eq!(find(), json!(null));
    let wrong: FindOutcome = serde_json::from_value(find()).unwrap();
    assert!(!wrong.found);
    let record = store(&app)
        .store()
        .reader()
        .unwrap()
        .project_record(&id)
        .unwrap()
        .unwrap();
    assert!(
        record.source_path.ends_with("gone.mp3"),
        "a different file was taken"
    );

    let right: FindOutcome = serde_json::from_value(find()).unwrap();
    assert!(right.found, "{}", right.message);
    let record = store(&app)
        .store()
        .reader()
        .unwrap()
        .project_record(&id)
        .unwrap()
        .unwrap();
    assert_eq!(Path::new(&record.source_path), moved);
    assert_eq!(asked.lock().unwrap().len(), 3);
    // Processing carried on.
    let started = std::time::Instant::now();
    while runner.runs.lock().unwrap().is_empty() {
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(*runner.runs.lock().unwrap(), [id]);
}

#[test]
fn a_report_names_no_file_folder_title_or_words_and_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    invoke(&main, "library_count", json!({})).unwrap();
    let folder = dir.path().join("PrivateFolder");
    let id = add(
        &app,
        &dir.path().join("PrivateFolder").join("private-name.mp3"),
        None,
        &folder,
    );
    fail(
        &app,
        &id,
        r"Could not open C:\Users\Sam\PrivateFolder\private-name.mp3 or /home/sam/private-name.mp3 today.",
    );
    // Somewhere of the person's own, not beside the library.
    let elsewhere = tempfile::tempdir().unwrap();
    let reports = elsewhere.path().to_owned();
    let report = reports.join("sermon-studio-report.json");
    let taken = reports.join("taken.json");
    std::fs::write(&taken, b"keep me").unwrap();
    answer_with(
        &app,
        vec![
            None,
            Some(taken.clone()),
            Some(folder.join("report.json")),
            Some(dir.path().join("report.json")),
            Some(report.clone()),
        ],
    );
    let save = || invoke(&main, "project_save_report", json!({ "id": id }));
    assert_eq!(save().unwrap(), json!(null));
    assert!(save().is_err(), "an existing file was overwritten");
    assert_eq!(std::fs::read(&taken).unwrap(), b"keep me");
    assert!(save().is_err(), "a report went into the sermon's folder");
    assert!(save().is_err(), "a report went beside the library");
    let saved: ReportSaved = serde_json::from_value(save().unwrap().clone()).unwrap();
    assert_eq!(saved.file_name, "sermon-studio-report.json");

    let text = std::fs::read_to_string(&report).unwrap();
    for private in [
        "Private",
        "private-name",
        "Sam",
        "PrivateFolder",
        "/home",
        "C:",
    ] {
        assert!(
            !text.contains(private),
            "{private} is in the report:\n{text}"
        );
    }
    let body: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["format"], "sermon-studio-report-v1");
    assert_eq!(body["recording"]["stage"], "failed");
    assert_eq!(body["recording"]["recording_found"], false);
    assert_eq!(body["recording"]["length_seconds"], 5400.0);
    assert!(
        body["recording"]["message"]
            .as_str()
            .unwrap()
            .starts_with("Could not open <path>")
    );
}
