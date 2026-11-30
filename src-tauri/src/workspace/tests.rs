//! The workspace's commands, through the same IPC the interface uses: the
//! five steps and the next one, opening folders, checking and repairing a
//! recording's files, Transcript so far, and the saved layout. No command
//! sends a path to the interface.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use ss_core::json::{Object, Value};
use ss_core::{ProjectId, SermonMetadata, Stage};
use ss_pipeline::checkpoints::{CheckpointStore, artifact_receipt, stage_record};
use ss_pipeline::queue::JobCancel;
use ss_pipeline::queue::recording::StoreRef;
use ss_pipeline::queue::relink::Located;
use ss_pipeline::stages::{AudioSource, MemoryAudio, PipelineError, ServiceAudio};
use ss_store::{Change, Durability, Line, NewCut, NewProject, SourceFile, Store};
use tauri::Manager;
use tauri::test::MockRuntime;
use tauri_specta::Event;

use super::*;
use crate::jobs::tests::Counting;
use crate::jobs::{JobFailed, JobFinished};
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

/// A sermon whose recording is `source` (11 bytes, hashed) and whose files
/// go in `folder`.
fn add(app: &tauri::App<MockRuntime>, source: &Path, folder: &Path) -> String {
    let (identity, sha) = ss_media::hash::sha256_file(source, &Cancel::new()).unwrap();
    let id = ProjectId::generate().as_str().to_owned();
    apply(
        app,
        vec![Change::AddProject {
            project: NewProject {
                id: id.clone(),
                folder: folder.to_string_lossy().into_owned(),
                source: SourceFile {
                    path: source.to_string_lossy().into_owned(),
                    size: identity.size,
                    mtime_ns: identity.mtime_ns,
                    sha256: Some(sha),
                },
                duration_ms: Some(600_000),
                metadata: SermonMetadata {
                    title: "Synthetic title".into(),
                    preacher: "Synthetic Preacher".into(),
                    service_date: "2026-11-29".into(),
                    ..SermonMetadata::default()
                },
            },
        }],
    );
    id
}

/// A temporary folder with a recording in it.
fn recording(dir: &Path) -> PathBuf {
    let source = dir.join("recordings").join("service.mp4");
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    std::fs::write(&source, b"not a video").unwrap();
    source
}

fn open_view(main: &tauri::WebviewWindow<MockRuntime>, id: &str) -> WorkspaceView {
    serde_json::from_value(invoke(main, "workspace_open", json!({ "id": id })).unwrap()).unwrap()
}

fn states(view: &WorkspaceView) -> Vec<StepState> {
    view.steps.iter().map(|s| s.state).collect()
}

// --- The steps ------------------------------------------------------------

#[test]
fn the_five_steps_follow_1_1_1() {
    use StepState::{Current, Done, ToDo};
    let names: Vec<_> = steps(Progress::default())
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        names,
        [
            "Prepare audio",
            "Analyse the service",
            "Boundaries",
            "Transcript",
            "Publish"
        ]
    );
    let of = |p: Progress| -> Vec<StepState> { steps(p).iter().map(|s| s.state).collect() };
    let locks =
        |p: Progress| -> Vec<bool> { steps(p).iter().map(|s| s.locked.is_some()).collect() };

    // Nothing made yet.
    let fresh = Progress {
        stage: Some(Stage::Queued),
        ..Progress::default()
    };
    assert_eq!(of(fresh), [Current, ToDo, ToDo, ToDo, ToDo]);
    assert_eq!(locks(fresh), [false, false, true, true, true]);
    assert_eq!(next_page(fresh), None);

    // Audio made, the service being listened to.
    let audio = Progress {
        stage: Some(Stage::AnalyzingService),
        audio: true,
        ..Progress::default()
    };
    assert_eq!(of(audio), [Done, Current, ToDo, ToDo, ToDo]);
    // Still preparing: the audio step is not done.
    let preparing = Progress {
        stage: Some(Stage::PreparingAudio),
        ..audio
    };
    assert_eq!(of(preparing)[0], Current);

    // Analysed: Boundaries is next and open; the rest wait for it.
    let analysed = Progress {
        stage: Some(Stage::AwaitingCutApproval),
        audio: true,
        analysed: true,
        ..Progress::default()
    };
    assert_eq!(of(analysed), [Done, Done, Current, ToDo, ToDo]);
    assert_eq!(locks(analysed), [false, false, false, true, true]);
    assert_eq!(next_page(analysed), Some(Page::Boundaries));
    let reason = steps(analysed)[3].locked.clone().unwrap();
    assert!(reason.starts_with("Check the boundaries first"), "{reason}");

    // Approved, its transcript still being written: Transcript opens (and
    // shows the transcript so far); Publish waits for the words.
    let approved = Progress {
        stage: Some(Stage::TranscribingSermon),
        approved: true,
        ..analysed
    };
    assert!(writing(approved));
    assert!(!writing(analysed));
    assert_eq!(locks(approved), [false, false, false, false, true]);
    assert_eq!(next_page(approved), Some(Page::Transcript));
    let reason = steps(approved)[4].locked.clone().unwrap();
    assert!(
        reason.starts_with("The transcript is being written"),
        "{reason}"
    );

    // Approved with a transcript to review.
    let review = Progress {
        stage: Some(Stage::AwaitingTextReview),
        approved: true,
        transcript: true,
        ..analysed
    };
    assert_eq!(of(review), [Done, Done, Done, Current, ToDo]);
    assert_eq!(locks(review), [false; 5]);
    assert_eq!(next_page(review), Some(Page::Transcript));
    assert!(!writing(review));

    // Reviewed, being made into files.
    let exporting = Progress {
        stage: Some(Stage::Exporting),
        ..review
    };
    assert_eq!(of(exporting), [Done, Done, Done, Done, Current]);

    // Published: everything done, Publish opens.
    let published = Progress {
        stage: Some(Stage::Completed),
        ..review
    };
    assert_eq!(of(published), [Done; 5]);
    assert_eq!(next_page(published), Some(Page::Publish));
}

#[test]
fn a_sermon_opens_at_its_next_step() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let source = recording(dir.path());
    let id = add(&app, &source, &dir.path().join("output").join("one"));

    let fresh = open_view(&main, &id);
    assert_eq!(fresh.next, None);
    assert_eq!(fresh.sermon.status, "Not processed yet");
    assert_eq!(states(&fresh)[0], StepState::Current);

    // The service analysed, with its first section: Boundaries.
    apply(
        &app,
        vec![
            Change::SetServiceLines {
                project: id.clone(),
                lines: vec![Line {
                    start_ms: 0,
                    end_ms: 4_000,
                    text: "Welcome, everyone.".into(),
                }],
                duration_ms: Some(600_000),
            },
            Change::SetProposals {
                project: id.clone(),
                proposals: Value::Array(Vec::new()),
                first_cut: Some(NewCut {
                    id: "cut_1".into(),
                    name: "Sermon".into(),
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
    let analysed = open_view(&main, &id);
    assert_eq!(analysed.next, Some(Page::Boundaries));
    assert_eq!(analysed.sermon.status, "Boundaries to check");
    assert_eq!(
        states(&analysed),
        [
            StepState::Done,
            StepState::Done,
            StepState::Current,
            StepState::ToDo,
            StepState::ToDo
        ]
    );

    // Published: Publish.
    apply(
        &app,
        vec![Change::SetJobStage {
            project: id.clone(),
            stage: Stage::Completed,
            resume_stage: None,
            error_message: None,
        }],
    );
    assert_eq!(open_view(&main, &id).next, Some(Page::Publish));

    let error = invoke(&main, "workspace_open", json!({ "id": "nobody" })).unwrap_err();
    let error: LibraryError = serde_json::from_value(error).unwrap();
    assert_eq!(error.to_string(), "This sermon is not in the library.");
}

/// Opening a sermon stays well inside the 200 ms budget for opening at the
/// next step, with 1,000 sermons in the library. The browser test times the
/// whole way from the key press to the page.
#[test]
fn opening_at_the_next_step_is_fast_with_a_thousand_sermons() {
    let dir = tempfile::tempdir().unwrap();
    crate::testing::make_library(&dir.path().join(crate::LIBRARY_FILE), 1_000).unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let page: crate::library::LibraryPage = serde_json::from_value(
        invoke(
            &main,
            "library_list",
            json!({ "filter": "all", "query": "", "sort": "newest", "after": null, "limit": 200 }),
        )
        .unwrap(),
    )
    .unwrap();
    let mut times = Vec::new();
    for item in &page.items {
        let started = Instant::now();
        let view = open_view(&main, &item.id);
        times.push(started.elapsed());
        assert_eq!(view.sermon.id, item.id);
        assert_eq!(view.steps.len(), 5);
    }
    times.sort();
    let p95 = times[times.len() * 95 / 100];
    println!(
        "open at the next step: median {:?}, p95 {p95:?}, worst {:?}",
        times[times.len() / 2],
        times.last().unwrap()
    );
    assert!(p95 < Duration::from_millis(50), "p95 {p95:?}");
}

// --- Folders --------------------------------------------------------------

fn opened_with(app: &tauri::App<MockRuntime>) -> Arc<Mutex<Vec<Show>>> {
    let shown = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&shown);
    app.state::<Folders>().set(Arc::new(move |what| {
        seen.lock().unwrap().push(what);
        Ok(())
    }));
    shown
}

#[test]
fn the_core_opens_folders_and_no_path_reaches_the_interface() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let shown = opened_with(&app);
    let source = recording(dir.path());
    let folder = dir.path().join("output").join("2026-11-29 service");
    let id = add(&app, &source, &folder);

    // Not made yet: said plainly, nothing opened.
    let reply = invoke(&main, "project_open_folder", json!({ "id": id })).unwrap();
    let outcome: FolderOutcome = serde_json::from_value(reply.clone()).unwrap();
    assert!(!outcome.opened);
    assert!(shown.lock().unwrap().is_empty());

    std::fs::create_dir_all(&folder).unwrap();
    let reply = invoke(&main, "project_open_folder", json!({ "id": id })).unwrap();
    assert_eq!(reply, json!({ "opened": true, "message": null }));
    let reply2 = invoke(&main, "output_open_folder", json!({})).unwrap();
    assert_eq!(reply2, json!({ "opened": true, "message": null }));
    assert_eq!(
        *shown.lock().unwrap(),
        [
            Show::Folder(folder.clone()),
            Show::Folder(app.state::<Setup>().usual_output().to_owned())
        ]
    );

    // The settings' output folder, when one is chosen.
    let chosen = dir.path().join("Chosen output");
    let mut settings = crate::settings::Settings::default();
    settings.files.output_folder = chosen.to_string_lossy().into_owned();
    invoke(&main, "settings_set", json!({ "settings": settings })).unwrap();
    invoke(&main, "output_open_folder", json!({})).unwrap();
    assert_eq!(shown.lock().unwrap().last(), Some(&Show::Folder(chosen)));

    // File Explorer failed: a plain message, no path.
    app.state::<Folders>().set(Arc::new(|_| {
        Err(format!("{} failed", "C:\\Users\\Someone"))
    }));
    let failed = invoke(&main, "project_open_folder", json!({ "id": id })).unwrap();
    assert_no_path(&failed, dir.path());
    assert_eq!(failed["opened"], json!(false));
}

/// No reply names a folder or file under `dir`, or any folder at all.
fn assert_no_path(reply: &serde_json::Value, dir: &Path) {
    let text = reply.to_string();
    let dir = dir.to_string_lossy();
    assert!(
        !text.contains(dir.as_ref()),
        "a path reached the interface: {text}"
    );
    for needle in [
        "\\\\",
        ":\\\\",
        "/tmp",
        "/home",
        "recordings",
        "output/",
        "Users",
    ] {
        assert!(
            !text.contains(needle),
            "{needle} reached the interface: {text}"
        );
    }
}

#[test]
fn no_workspace_command_sends_a_path() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    opened_with(&app);
    let source = recording(dir.path());
    let folder = dir.path().join("output").join("2026-11-29 service");
    let id = add(&app, &source, &folder);
    make_working_files(&app, &id, &folder, &source);
    for (command, args) in [
        ("workspace_open", json!({ "id": id })),
        ("workspace_check_files", json!({ "id": id })),
        ("workspace_so_far", json!({ "id": id })),
        ("project_open_folder", json!({ "id": id })),
        ("output_open_folder", json!({})),
        ("layout_get", json!({})),
    ] {
        let reply = invoke(&main, command, args).unwrap();
        assert_no_path(&reply, dir.path());
    }
    // Missing files and a missing original: still no path.
    std::fs::remove_file(folder.join("full_service.mp3")).unwrap();
    std::fs::remove_file(&source).unwrap();
    let reply = invoke(&main, "workspace_check_files", json!({ "id": id })).unwrap();
    assert_no_path(&reply, dir.path());
    let reply = invoke(&main, "workspace_repair_files", json!({ "id": id })).unwrap();
    assert_no_path(&reply, dir.path());

    // The types themselves carry no path or folder field.
    let bindings = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/lib/bindings.ts"),
    )
    .unwrap();
    for name in [
        "WorkspaceView",
        "Step",
        "FileCheck",
        "FileResult",
        "FolderOutcome",
        "RepairOutcome",
        "SoFar",
        "SoFarLine",
        "Layout",
    ] {
        let start = bindings
            .find(&format!("export type {name} = "))
            .unwrap_or_else(|| panic!("{name} missing from the bindings"));
        let body = &bindings[start..];
        let body = &body[..body.find("\n").unwrap()];
        for field in ["path", "folder", "Path", "Folder"] {
            assert!(
                !body.contains(&format!("{field}:")) && !body.contains(&format!("{field}?:")),
                "{name} has a {field} field: {body}"
            );
        }
    }
}

// --- Check this recording's files -----------------------------------------

/// Writes working audio and peaks for `id` in `folder`, with receipts as
/// the pipeline writes them.
fn make_working_files(app: &tauri::App<MockRuntime>, id: &str, folder: &Path, source: &Path) {
    let store = store(app);
    let mut checkpoints = StoreCheckpoints::new(store.store(), id).unwrap();
    write_working_files(&mut checkpoints, folder, source, b"working audio");
}

fn write_working_files(
    checkpoints: &mut dyn CheckpointStore,
    folder: &Path,
    source: &Path,
    audio_bytes: &[u8],
) {
    let cancel = Cancel::new();
    std::fs::create_dir_all(folder).unwrap();
    let audio = folder.join("full_service.mp3");
    let peaks = folder.join("waveform_peaks.npy");
    std::fs::write(&audio, audio_bytes).unwrap();
    std::fs::write(&peaks, b"peaks").unwrap();
    let (_, source_sha) = ss_media::hash::sha256_file(source, &cancel).unwrap();
    let audio_receipt = artifact_receipt(folder, &audio, source, &cancel).unwrap();
    let audio_sha = audio_receipt
        .get("sha256")
        .and_then(Value::as_str)
        .unwrap()
        .to_owned();
    let mut inputs = Object::new();
    inputs.insert("algorithm", ss_media::decode::REVIEW_AUDIO_ALGORITHM);
    inputs.insert("source_sha256", source_sha);
    let record = stage_record(&Value::Object(inputs), vec![audio_receipt], None, false).unwrap();
    checkpoints.save(keys::SERVICE_AUDIO, &record).unwrap();
    let mut inputs = Object::new();
    inputs.insert("algorithm", PEAKS_ALGORITHM);
    inputs.insert("audio_sha256", audio_sha);
    let peaks_receipt = artifact_receipt(folder, &peaks, source, &cancel).unwrap();
    let record = stage_record(&Value::Object(inputs), vec![peaks_receipt], None, false).unwrap();
    checkpoints.save(keys::SERVICE_WAVEFORM, &record).unwrap();
}

fn check(main: &tauri::WebviewWindow<MockRuntime>, id: &str) -> FileCheck {
    serde_json::from_value(invoke(main, "workspace_check_files", json!({ "id": id })).unwrap())
        .unwrap()
}

fn file_states(check: &FileCheck) -> Vec<FileState> {
    check.files.iter().map(|f| f.state).collect()
}

#[test]
fn the_check_finds_missing_and_changed_files() {
    use FileState::{Changed, Good, Missing, NotMade};
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let source = recording(dir.path());
    let folder = dir.path().join("output").join("one");
    let id = add(&app, &source, &folder);

    let none = check(&main, &id);
    assert_eq!(file_states(&none), [Good, NotMade, NotMade]);
    assert!(!none.needs_repair);

    make_working_files(&app, &id, &folder, &source);
    let good = check(&main, &id);
    assert_eq!(file_states(&good), [Good, Good, Good]);
    assert_eq!(
        good.summary,
        "Every saved file was checked. Nothing needs repair."
    );

    // Same size, other bytes: changed. The peaks, made from the audio, are
    // still the peaks their receipt describes.
    std::fs::write(folder.join("full_service.mp3"), b"WORKING AUDIO").unwrap();
    let changed = check(&main, &id);
    assert_eq!(file_states(&changed), [Good, Changed, Good]);
    assert!(changed.needs_repair && changed.can_repair);

    std::fs::remove_file(folder.join("waveform_peaks.npy")).unwrap();
    assert_eq!(file_states(&check(&main, &id)), [Good, Changed, Missing]);

    // Without the original, repair cannot start.
    std::fs::remove_file(&source).unwrap();
    let lost = check(&main, &id);
    assert_eq!(file_states(&lost), [Missing, Changed, Missing]);
    assert!(lost.needs_repair && !lost.can_repair);
}

/// Media that makes the working files as the pipeline would, counting runs.
struct FakeMedia {
    made: Arc<Mutex<u32>>,
}

impl Media for FakeMedia {
    fn working_audio(
        &self,
        _store: &Store,
        checkpoints: &mut dyn CheckpointStore,
        files: &ProjectFiles,
        source: &Located,
        _source_identity: &Value,
        duration: Option<Millis>,
        _cancel: &JobCancel,
        progress: &dyn Fn(f64),
    ) -> Result<ServiceAudio, PipelineError> {
        assert_eq!(files.source, source.path);
        progress(0.5);
        write_working_files(checkpoints, &files.folder, &files.source, b"working audio");
        *self.made.lock().unwrap() += 1;
        Ok(ServiceAudio {
            sha256: String::new(),
            duration: duration.unwrap_or(Millis::ZERO),
            peaks: Vec::new(),
        })
    }

    fn samples<'a>(&'a self, _: &ProjectFiles, _: &JobCancel) -> Box<dyn AudioSource + 'a> {
        Box::new(MemoryAudio::default())
    }
}

#[test]
fn repair_makes_the_files_again_from_the_original_and_changes_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let source = recording(dir.path());
    let original = std::fs::read(&source).unwrap();
    let folder = dir.path().join("output").join("one");
    let id = add(&app, &source, &folder);
    make_working_files(&app, &id, &folder, &source);
    apply(
        &app,
        vec![Change::SetJobStage {
            project: id.clone(),
            stage: Stage::Completed,
            resume_stage: None,
            error_message: None,
        }],
    );

    // The app's runner, with a processing job that must not run.
    let processing = Counting::new(1, 1);
    let made = Arc::new(Mutex::new(0));
    let runner = RepairingRunner::with_media(
        Arc::clone(&processing) as Arc<dyn Runner>,
        app.state::<Repairs>().inner().clone(),
        Arc::new(app.state::<Library>().handle()),
        FakeMedia {
            made: Arc::clone(&made),
        },
    );
    app.state::<Jobs>()
        .install(app.handle(), Arc::new(runner))
        .unwrap();
    let (sender, heard) = mpsc::channel();
    let s = sender.clone();
    JobFinished::listen(&app, move |e| {
        let _ = s.send(format!("finished {}", e.payload.status));
    });
    JobFailed::listen(&app, move |e| {
        let _ = sender.send(format!("failed {}", e.payload.message));
    });

    // Nothing to repair: nothing is started.
    let outcome: RepairOutcome = serde_json::from_value(
        invoke(&main, "workspace_repair_files", json!({ "id": id })).unwrap(),
    )
    .unwrap();
    assert!(!outcome.started, "{outcome:?}");

    std::fs::remove_file(folder.join("full_service.mp3")).unwrap();
    let outcome: RepairOutcome = serde_json::from_value(
        invoke(&main, "workspace_repair_files", json!({ "id": id })).unwrap(),
    )
    .unwrap();
    assert!(outcome.started, "{outcome:?}");
    let event = heard.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(event, "finished Published");
    assert_eq!(*made.lock().unwrap(), 1);
    assert!(processing.runs.lock().unwrap().is_empty());
    assert!(!app.state::<Repairs>().has(&id));

    // The files are good again; the sermon is as it was; the original was
    // only read; the repair is not kept for the next start.
    assert!(
        check(&main, &id)
            .files
            .iter()
            .all(|f| f.state == FileState::Good)
    );
    let reader = store(&app).store().reader().unwrap();
    let record = reader.project_record(&id).unwrap().unwrap();
    assert_eq!(record.stage, Stage::Completed);
    assert!(!record.requested);
    assert_eq!(std::fs::read(&source).unwrap(), original);

    // Another recording still goes to processing.
    invoke(&main, "job_start", json!({ "ids": ["other"] })).unwrap();
    let event = heard.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(event.starts_with("finished"), "{event}");
    assert_eq!(*processing.runs.lock().unwrap(), ["other"]);
}

#[test]
fn a_1_1_1_folder_is_never_repaired_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let source = recording(dir.path());
    let folder = dir.path().join("old output").join("one");
    let id = add(&app, &source, &folder);
    make_working_files(&app, &id, &folder, &source);
    std::fs::remove_file(folder.join("full_service.mp3")).unwrap();
    // Made by 1.1.1, as an import marks it.
    let conn = rusqlite::Connection::open(dir.path().join(crate::LIBRARY_FILE)).unwrap();
    conn.execute(
        "UPDATE projects SET origin = 'legacy' WHERE id = ?1",
        rusqlite::params![id],
    )
    .unwrap();
    let found = check(&main, &id);
    assert!(found.needs_repair && !found.can_repair, "{found:?}");
    let outcome: RepairOutcome = serde_json::from_value(
        invoke(&main, "workspace_repair_files", json!({ "id": id })).unwrap(),
    )
    .unwrap();
    assert!(!outcome.started);
    assert!(!folder.join("full_service.mp3").exists());
}

// --- Transcript so far ----------------------------------------------------

#[test]
fn transcript_so_far_reads_the_chunks_saved_so_far() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    let source = recording(dir.path());
    let id = add(&app, &source, &dir.path().join("output").join("one"));

    let empty = invoke(&main, "workspace_so_far", json!({ "id": id })).unwrap();
    assert_eq!(empty, json!({ "lines": [], "partsDone": 0 }));

    // This build's chunks (times in ms) and 1.1.1's (seconds), out of order.
    let record = ss_core::json::parse(
        r#"{"status": "completed", "chunks": [
            {"start_ms": 300000, "end_ms": 600000, "segments": [
                {"start_ms": 301000, "end_ms": 304000, "text": " Turn with me to John 6."}]},
            {"start": 0.0, "end": 300.0, "segments": [
                {"start": 1.5, "end": 4.0, "text": " Welcome, everyone."},
                {"start": 5.0, "end": 6.0, "text": "  "}]}
        ]}"#,
    )
    .unwrap();
    apply(
        &app,
        vec![Change::SetReceipt {
            project: id.clone(),
            key: keys::SERVICE_CHUNKS.into(),
            record,
        }],
    );
    let so_far: SoFar =
        serde_json::from_value(invoke(&main, "workspace_so_far", json!({ "id": id })).unwrap())
            .unwrap();
    assert_eq!(so_far.parts_done, 2);
    let lines: Vec<_> = so_far
        .lines
        .iter()
        .map(|l| (l.time.as_str(), l.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            ("0:01", "Welcome, everyone."),
            ("5:01", "Turn with me to John 6.")
        ]
    );
}

// --- Layout and window ----------------------------------------------------

#[test]
fn the_layout_is_kept_one_row_each_beside_1_1_1_values() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    // 1.1.1 kept the transcript splitter and its disclosures here.
    apply(
        &app,
        vec![
            Change::SetSetting {
                key: PANEL_SIZES.into(),
                value: ss_core::json::parse(r#"{"transcript": [600, 300]}"#).unwrap(),
            },
            Change::SetSetting {
                key: TOOL_DISCLOSURES.into(),
                value: ss_core::json::parse(r#"{"library": true}"#).unwrap(),
            },
        ],
    );
    let usual: Layout =
        serde_json::from_value(invoke(&main, "layout_get", json!({})).unwrap()).unwrap();
    assert_eq!(usual, Layout::default());

    let wanted = Layout {
        side_width: 999,
        side_open: false,
        steps_open: false,
        files_open: true,
    };
    invoke(&main, "layout_set", json!({ "layout": wanted })).unwrap();
    let saved: Layout =
        serde_json::from_value(invoke(&main, "layout_get", json!({})).unwrap()).unwrap();
    assert_eq!(
        saved,
        Layout {
            side_width: SIDE_MAX,
            ..wanted
        }
    );
    let reader = store(&app).store().reader().unwrap();
    assert_eq!(
        reader.setting(PANEL_SIZES).unwrap().unwrap(),
        ss_core::json::parse(r#"{"transcript": [600, 300], "workspace_side": [640]}"#).unwrap()
    );
    assert_eq!(
        reader
            .setting(TOOL_DISCLOSURES)
            .unwrap()
            .unwrap()
            .get("library")
            .and_then(Value::as_bool),
        Some(true)
    );
    // Saving the same layout again writes nothing.
    assert!(layout_changes(&reader, &saved).unwrap().is_empty());
    let narrower = Layout {
        side_width: 300,
        ..saved
    };
    let changes = layout_changes(&reader, &narrower).unwrap();
    assert_eq!(changes.len(), 1, "only the sizes row changes: {changes:?}");
}

#[test]
fn the_window_size_is_saved_as_1_1_1_saves_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    window(&app, "main");
    let open = store(&app);
    assert_eq!(saved_window(&open.store().reader().unwrap()).unwrap(), None);
    open.store()
        .apply(window_changes((1400, 900), true), Durability::Normal)
        .unwrap();
    let reader = open.store().reader().unwrap();
    assert_eq!(
        reader.setting(WINDOW_SIZE).unwrap().unwrap(),
        ss_core::json::parse("[1400, 900]").unwrap()
    );
    assert_eq!(saved_window(&reader).unwrap(), Some(((1400, 900), true)));
    // Too small is made the smallest; nonsense is ignored.
    for (value, want) in [
        ("[200, 100]", Some(((960, 600), true))),
        ("[0, 900]", None),
        ("\"big\"", None),
        ("[1100]", None),
    ] {
        open.store()
            .apply(
                vec![Change::SetSetting {
                    key: WINDOW_SIZE.into(),
                    value: ss_core::json::parse(value).unwrap(),
                }],
                Durability::Normal,
            )
            .unwrap();
        let reader = open.store().reader().unwrap();
        assert_eq!(saved_window(&reader).unwrap(), want, "{value}");
    }
    // Putting it back does not fail on a window that cannot be resized.
    restore_window(app.handle());
}
