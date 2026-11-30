//! The job queue running the real recording runner against a library on
//! disk, with a scripted, slow recognizer and no FFmpeg: speed while
//! another sermon is edited, pause and resume, stopping, closing and
//! starting again, a moved recording, results row by row, and 1.1.1
//! projects whose folders are only read.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{ScriptedRecognizer, Truth, WindowAudio, fixtures};
use ss_core::json::Value;
use ss_core::{Millis, ProjectId, SermonMetadata, Stage};
use ss_pipeline::chunks::Span;
use ss_pipeline::queue::recording::{
    Layout, Media, RecordingRunner, Speech, StoreSource, to_resume,
};
use ss_pipeline::queue::relink::Located;
use ss_pipeline::queue::{Backoff, JobCancel, JobEvent, JobEventKind, Queue, QueueConfig, Runner};
use ss_pipeline::stages::{AudioSource, ProjectFiles, ServiceAudio};
use ss_pipeline::{CheckpointStore, PipelineError};
use ss_speech::Recognizer;
use ss_store::legacy::LegacySource;
use ss_store::{Change, Durability, NewProject, SourceFile, Store};

/// The clean 1.1.1 library's service-a: approved, edited, 72 lines.
const LEGACY_SERVICE: &str = "job_ab8e81d755a8455fadd372ae5c8f54e2";
/// The clean 1.1.1 library's short clip.
const LEGACY_CLIP: &str = "job_300699b0808241d392359716956c6bda";
/// Chunks in service-a and service-b (30 minutes each).
const CHUNKS: usize = 6;

/// Working audio from a fixture's truth, made without FFmpeg. Counts how
/// often it was asked for.
struct FakeMedia {
    truth: Arc<Truth>,
    audio: WindowAudio,
    made: Arc<AtomicUsize>,
}

impl Media for FakeMedia {
    fn working_audio(
        &self,
        _store: &Store,
        _checkpoints: &mut dyn CheckpointStore,
        files: &ProjectFiles,
        _source: &Located,
        _source_identity: &Value,
        _duration: Option<Millis>,
        _cancel: &JobCancel,
        progress: &dyn Fn(f64),
    ) -> Result<ServiceAudio, PipelineError> {
        self.made.fetch_add(1, Ordering::SeqCst);
        let file = files.folder.join("full_service.mp3");
        if !file.exists() {
            std::fs::write(file, b"working audio")
                .map_err(|e| PipelineError::Store(e.to_string()))?;
        }
        progress(1.0);
        Ok(ServiceAudio {
            sha256: "b".repeat(64),
            duration: self.truth.duration,
            peaks: self.truth.peaks(),
        })
    }

    fn samples<'a>(
        &'a self,
        _files: &ProjectFiles,
        _cancel: &JobCancel,
    ) -> Box<dyn AudioSource + 'a> {
        Box::new(self.audio.clone())
    }
}

/// The scripted recognizer, one at a time.
struct FakeSpeech(Mutex<ScriptedRecognizer>);

impl Speech for FakeSpeech {
    fn with_recognizer(
        &self,
        work: &mut dyn FnMut(&mut dyn Recognizer) -> Result<(), PipelineError>,
    ) -> Result<(), PipelineError> {
        let mut recognizer = self.0.lock().unwrap();
        work(&mut *recognizer)
    }
}

/// A library on disk with the clean 1.1.1 library imported.
struct Lab {
    dir: tempfile::TempDir,
    store: Arc<Store>,
}

impl Lab {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // A copy, so nothing can touch the fixtures themselves.
        let legacy = dir.path().join("legacy");
        copy_tree(&fixtures().join("legacy/clean"), &legacy);
        let media = dir.path().join("media");
        copy_tree(&fixtures().join("media"), &media);
        let store = Store::open(&dir.path().join("library.sqlite3")).unwrap();
        let source = LegacySource::new(legacy.join("app"))
            .moved("/tmp/ss-legacy-fixtures/clean", &legacy)
            .moved("/tmp/ss-legacy-fixtures/media", &media);
        store.import_legacy(&source).unwrap();
        Self {
            dir,
            store: Arc::new(store),
        }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    /// Adds a new project for a copy of `fixture`, as an import does.
    fn add(&self, fixture: &str) -> String {
        let source = self.path(&format!("in/{fixture}.flac"));
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::copy(fixtures().join(format!("media/{fixture}.flac")), &source).unwrap();
        let reader = self.store.reader().unwrap();
        let sha256 = self.store.file_sha256(&reader, &source).unwrap();
        let identity = ss_store::hash::identity(&source).unwrap();
        let id = ProjectId::generate().as_str().to_owned();
        let folder = self.path(&format!("output/{fixture}_flac"));
        std::fs::create_dir_all(&folder).unwrap();
        self.store
            .apply(
                vec![Change::AddProject {
                    project: NewProject {
                        id: id.clone(),
                        folder: folder.to_string_lossy().into_owned(),
                        source: SourceFile {
                            path: source.to_string_lossy().into_owned(),
                            size: identity.size,
                            mtime_ns: identity.mtime_ns,
                            sha256: Some(sha256),
                        },
                        duration_ms: None,
                        metadata: SermonMetadata {
                            title: format!("Test {fixture}"),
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

    fn record(&self, project: &str) -> ss_store::ProjectRecord {
        self.store
            .reader()
            .unwrap()
            .project_record(project)
            .unwrap()
            .unwrap()
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// Every file under `folder`, with its bytes.
fn snapshot(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            out.extend(snapshot(&entry.path()));
        } else {
            out.insert(entry.path(), std::fs::read(entry.path()).unwrap());
        }
    }
    out
}

/// A queue with the recording runner for `fixture`'s truth, its recognizer
/// waiting `delay` per chunk.
struct Rig {
    queue: Queue,
    events: Receiver<JobEvent>,
    calls: Arc<Mutex<Vec<Span>>>,
    media: Arc<AtomicUsize>,
}

fn rig(lab: &Lab, fixture: &str, delay: Duration, search: Vec<PathBuf>) -> Rig {
    let truth = Arc::new(Truth::of(fixture));
    let audio = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &audio);
    recognizer.delay = delay;
    let calls = Arc::clone(&recognizer.calls);
    let made = Arc::new(AtomicUsize::new(0));
    let media = FakeMedia {
        truth,
        audio,
        made: Arc::clone(&made),
    };
    let library: Arc<dyn StoreSource> = Arc::new(Arc::clone(&lab.store));
    let runner = RecordingRunner::new(
        library,
        media,
        FakeSpeech(Mutex::new(recognizer)),
        Layout {
            output: lab.path("rebuild-output"),
            search,
        },
    );
    let (sender, events) = mpsc::channel();
    let sender = Mutex::new(sender);
    let queue = Queue::new(
        Arc::new(runner) as Arc<dyn Runner>,
        Arc::new(move |event: &JobEvent| {
            let _ = sender.lock().unwrap().send(event.clone());
        }),
        QueueConfig {
            light_workers: 1,
            retry: Backoff {
                attempts: 3,
                first: Duration::from_millis(50),
                max: Duration::from_millis(200),
            },
        },
    )
    .unwrap();
    Rig {
        queue,
        events,
        calls,
        media: made,
    }
}

/// Events until one for `project` ends its run, failing after 30 s.
fn until_ended(events: &Receiver<JobEvent>, project: &str) -> Vec<JobEvent> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut seen = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = events.recv_timeout(left).expect("timed out waiting");
        let end = event.project == project
            && matches!(
                event.kind,
                JobEventKind::Finished { .. }
                    | JobEventKind::Failed { .. }
                    | JobEventKind::Cancelled
                    | JobEventKind::Paused
                    | JobEventKind::Interrupted
            );
        seen.push(event);
        if end {
            return seen;
        }
    }
}

fn wait_for(mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn service_lines(lab: &Lab, project: &str) -> Vec<(i64, i64, String)> {
    lab.store
        .reader()
        .unwrap()
        .service_lines(project)
        .unwrap()
        .into_iter()
        .map(|l| (l.start_ms, l.end_ms, l.text))
        .collect()
}

/// What one run that is never stopped gives for `fixture`.
fn reference(fixture: &str) -> Vec<(i64, i64, String)> {
    let lab = Lab::new();
    let project = lab.add(fixture);
    let rig = rig(&lab, fixture, Duration::ZERO, Vec::new());
    rig.queue.start(&project).unwrap();
    let seen = until_ended(&rig.events, &project);
    assert!(
        matches!(
            seen.last().unwrap().kind,
            JobEventKind::Finished {
                stage: Stage::AwaitingCutApproval
            }
        ),
        "{seen:?}"
    );
    assert_eq!(rig.calls.lock().unwrap().len(), CHUNKS);
    service_lines(&lab, &project)
}

fn p95(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[(times.len() * 95).div_ceil(100) - 1]
}

#[test]
fn editing_another_sermon_while_one_processes_stays_within_the_budgets() {
    let lab = Lab::new();
    let project = lab.add("service-b");
    // Slow: about 3 seconds of recognition.
    let rig = rig(&lab, "service-b", Duration::from_millis(500), Vec::new());
    rig.queue.start(&project).unwrap();
    wait_for(|| !rig.calls.lock().unwrap().is_empty());

    // The other sermon: the 1.1.1 service, its lines edited one at a time.
    let reader = lab.store.reader().unwrap();
    let cut = reader.cuts(LEGACY_SERVICE).unwrap()[0].key;
    let cues = reader.cues(cut).unwrap();
    assert!(cues.len() > 50);
    let mut saves = Vec::new();
    let mut reads = Vec::new();
    for (i, cue) in cues.iter().cycle().take(200).enumerate() {
        let started = Instant::now();
        lab.store
            .apply(
                vec![Change::SetCueText {
                    cue: cue.id,
                    text: format!("{} edit {i}", cue.text),
                }],
                Durability::Normal,
            )
            .unwrap();
        saves.push(started.elapsed());
        let started = Instant::now();
        let read = reader.cues(cut).unwrap();
        reads.push(started.elapsed());
        assert_eq!(read.len(), cues.len());
        std::thread::sleep(Duration::from_millis(5));
    }
    // The job was working the whole time.
    assert!(!rig.queue.status().is_empty(), "the job ended too soon");
    let (save, read) = (p95(saves), p95(reads));
    println!("while processing: save p95 {save:?}, read p95 {read:?}");
    assert!(save < Duration::from_millis(5), "save p95 {save:?}");
    assert!(read < Duration::from_millis(50), "read p95 {read:?}");

    let seen = until_ended(&rig.events, &project);
    assert!(matches!(
        seen.last().unwrap().kind,
        JobEventKind::Finished { .. }
    ));
    // Progress stayed out of the change log; only the edits are there.
    assert!(
        lab.store
            .reader()
            .unwrap()
            .changes(&project, 0, 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn results_are_saved_row_by_row_and_edits_are_kept() {
    let lab = Lab::new();
    let project = lab.add("service-a");
    let rig = rig(&lab, "service-a", Duration::ZERO, Vec::new());
    rig.queue.start(&project).unwrap();
    until_ended(&rig.events, &project);

    // The service's lines, the proposals and a first cut to check.
    let record = lab.record(&project);
    assert_eq!(record.stage, Stage::AwaitingCutApproval);
    assert!(record.service_analysis_complete);
    assert!(!record.requested);
    assert_eq!(record.duration_ms, Some(1_800_000));
    assert!(!service_lines(&lab, &project).is_empty());
    let reader = lab.store.reader().unwrap();
    let cuts = reader.cut_states(&project).unwrap();
    assert_eq!(cuts.len(), 1);
    assert!(!cuts[0].approved);
    let manifest = reader.legacy_manifest(&project).unwrap();
    assert!(
        manifest
            .get("proposals")
            .and_then(Value::as_array)
            .is_some_and(|p| !p.is_empty())
    );
    // Nothing recognised went into the change log.
    assert!(reader.changes(&project, 0, 10).unwrap().is_empty());

    // Approve the boundaries (the Boundaries page does this in Phase 3).
    let conn = rusqlite::Connection::open(lab.path("library.sqlite3")).unwrap();
    conn.execute(
        "UPDATE cuts SET approved = 1 WHERE project = ?1",
        [project.as_str()],
    )
    .unwrap();
    rig.queue.start(&project).unwrap();
    let seen = until_ended(&rig.events, &project);
    assert!(
        matches!(
            seen.last().unwrap().kind,
            JobEventKind::Finished {
                stage: Stage::AwaitingTextReview
            }
        ),
        "{seen:?}"
    );
    // The sermon is the service's words: nothing recognised again.
    assert_eq!(rig.calls.lock().unwrap().len(), CHUNKS);
    let cut = reader.cuts(&project).unwrap()[0].key;
    let cues = reader.cues(cut).unwrap();
    assert!(cues.len() > 10);
    for cue in &cues {
        // The words as first recognised are kept beside the text.
        assert_eq!(cue.heard_text.as_deref(), Some(cue.text.as_str()));
        assert!(!reader.words(cue.id).unwrap().is_empty());
    }

    // A person edits a line; another run never replaces it.
    lab.store
        .apply(
            vec![Change::SetCueText {
                cue: cues[0].id,
                text: "Edited by a person.".into(),
            }],
            Durability::Normal,
        )
        .unwrap();
    conn.execute(
        "UPDATE cuts SET transcription_complete = 0 WHERE project = ?1",
        [project.as_str()],
    )
    .unwrap();
    rig.queue.start(&project).unwrap();
    until_ended(&rig.events, &project);
    let after = reader.cues(cut).unwrap();
    assert_eq!(after[0].text, "Edited by a person.");
    assert_eq!(after[0].heard_text, cues[0].heard_text);
    assert_eq!(after.len(), cues.len());
}

#[test]
fn pause_and_resume_keep_finished_chunks() {
    let expected = reference("service-a");
    let lab = Lab::new();
    let project = lab.add("service-a");
    let rig = rig(&lab, "service-a", Duration::from_millis(120), Vec::new());
    rig.queue.start(&project).unwrap();
    wait_for(|| rig.calls.lock().unwrap().len() >= 3);
    rig.queue.pause(&project).unwrap();
    let seen = until_ended(&rig.events, &project);
    assert!(matches!(seen.last().unwrap().kind, JobEventKind::Paused));
    let before = rig.calls.lock().unwrap().clone();
    let record = lab.record(&project);
    assert_eq!(record.stage, Stage::Paused);
    assert_eq!(record.resume_stage, Some(Stage::AnalyzingService));
    // Paused: not carried on at the next start.
    assert!(!record.requested);
    assert!(to_resume(&lab.store.reader().unwrap()).unwrap().is_empty());

    rig.queue.resume(&project).unwrap();
    let seen = until_ended(&rig.events, &project);
    assert!(matches!(
        seen.last().unwrap().kind,
        JobEventKind::Finished { .. }
    ));
    let all = rig.calls.lock().unwrap().clone();
    let again = &all[before.len()..];
    // Only the chunk that was being recognised is heard again.
    for done in &before[..before.len() - 1] {
        assert!(!again.contains(done), "{done:?} was recognised twice");
    }
    assert!(again.len() <= CHUNKS - (before.len() - 1));
    assert_eq!(service_lines(&lab, &project), expected);
    assert_eq!(lab.record(&project).stage, Stage::AwaitingCutApproval);
}

#[test]
fn stopping_returns_within_a_second() {
    let lab = Lab::new();
    let project = lab.add("service-a");
    let rig = rig(&lab, "service-a", Duration::from_millis(400), Vec::new());
    rig.queue.start(&project).unwrap();
    wait_for(|| rig.calls.lock().unwrap().len() >= 2);
    let asked = Instant::now();
    rig.queue.cancel(&project).unwrap();
    let seen = until_ended(&rig.events, &project);
    let took = asked.elapsed();
    println!("stopped in {took:?}");
    assert!(matches!(seen.last().unwrap().kind, JobEventKind::Cancelled));
    assert!(took < Duration::from_secs(1), "took {took:?}");
    let record = lab.record(&project);
    assert_eq!(record.stage, Stage::Cancelled);
    assert!(!record.requested);
}

#[test]
fn closing_and_starting_again_carries_on_without_redoing_chunks() {
    let expected = reference("service-a");
    let lab = Lab::new();
    let project = lab.add("service-a");
    let waiting = lab.add("service-b");
    let first = rig(&lab, "service-a", Duration::from_millis(120), Vec::new());
    first.queue.start(&project).unwrap();
    first.queue.start(&waiting).unwrap();
    wait_for(|| first.calls.lock().unwrap().len() >= 3);
    // The app closes.
    assert!(first.queue.shutdown(Duration::from_secs(5)));
    let before = first.calls.lock().unwrap().clone();
    drop(first);
    let record = lab.record(&project);
    assert_eq!(record.stage, Stage::AnalyzingService);
    assert!(record.requested);
    let reader = lab.store.reader().unwrap();
    // Both carry on at the next start, in the order they were asked for.
    assert_eq!(
        to_resume(&reader).unwrap(),
        [project.clone(), waiting.clone()]
    );

    // The next start, one at a time so the calls can be told apart.
    let second = rig(&lab, "service-a", Duration::ZERO, Vec::new());
    second.queue.start(&project).unwrap();
    until_ended(&second.events, &project);
    let again = second.calls.lock().unwrap().clone();
    for done in &before[..before.len() - 1] {
        assert!(!again.contains(done), "{done:?} was recognised twice");
    }
    assert!(again.len() <= CHUNKS - (before.len() - 1), "{again:?}");
    assert_eq!(service_lines(&lab, &project), expected);
    second.queue.start(&waiting).unwrap();
    until_ended(&second.events, &waiting);
    assert!(to_resume(&reader).unwrap().is_empty());
}

#[test]
fn a_moved_recording_is_found_by_its_contents() {
    let lab = Lab::new();
    let project = lab.add("service-a");
    let old = PathBuf::from(lab.record(&project).source_path);
    let moved = lab.path("moved/renamed service.flac");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&old, &moved).unwrap();
    // A different recording of the same size beside it is not taken.
    let original = std::fs::read(&moved).unwrap();
    let mut other = original.clone();
    let last = other.len() - 1;
    other[last] ^= 0xff;
    std::fs::write(lab.path("moved/a decoy.flac"), &other).unwrap();

    let rig = rig(&lab, "service-a", Duration::ZERO, vec![lab.path("moved")]);
    rig.queue.start(&project).unwrap();
    let seen = until_ended(&rig.events, &project);
    assert!(
        matches!(seen.last().unwrap().kind, JobEventKind::Finished { .. }),
        "{seen:?}"
    );
    let record = lab.record(&project);
    assert_eq!(PathBuf::from(&record.source_path), moved);
    // The recording was only read.
    assert_eq!(std::fs::read(&moved).unwrap(), original);

    // Gone altogether: a plain message, and the recording is not lost.
    std::fs::remove_file(&moved).unwrap();
    std::fs::rename(lab.path("moved/a decoy.flac"), lab.path("decoy.flac")).unwrap();
    lab.store
        .apply(
            vec![Change::SetJobStage {
                project: project.clone(),
                stage: Stage::Queued,
                resume_stage: None,
                error_message: None,
            }],
            Durability::Normal,
        )
        .unwrap();
    rig.queue.start(&project).unwrap();
    let seen = until_ended(&rig.events, &project);
    match &seen.last().unwrap().kind {
        JobEventKind::Failed { message } => {
            assert!(message.contains("cannot find the recording"), "{message}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(lab.record(&project).stage, Stage::Failed);
    let manifest = lab
        .store
        .reader()
        .unwrap()
        .legacy_manifest(&project)
        .unwrap();
    assert!(
        manifest
            .get("error_message")
            .and_then(Value::as_str)
            .is_some_and(|m| m.contains("cannot find the recording"))
    );
}

#[test]
fn a_continued_1_1_1_project_never_writes_to_its_folder() {
    let lab = Lab::new();
    let legacy_folder = lab.path("legacy/output/short-clip_wav");
    // 1.1.1 had made the working audio; give it one to copy.
    std::fs::write(
        legacy_folder.join("full_service.mp3"),
        b"1.1.1 working audio",
    )
    .unwrap();
    // The library keeps the folder 1.1.1 recorded; here that is the copy.
    rusqlite::Connection::open(lab.path("library.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE projects SET folder = ?2 WHERE id = ?1",
            [LEGACY_CLIP, &legacy_folder.to_string_lossy()],
        )
        .unwrap();
    let before = snapshot(&lab.path("legacy"));
    // Part way through processing when 1.1.1 closed. The output folder the
    // import brought from 1.1.1's settings is moved into the test's folder.
    lab.store
        .apply(
            vec![
                Change::SetSetting {
                    key: "output_dir".into(),
                    value: Value::from(lab.path("rebuild-output").to_string_lossy().as_ref()),
                },
                Change::SetJobStage {
                    project: LEGACY_CLIP.into(),
                    stage: Stage::AnalyzingService,
                    resume_stage: None,
                    error_message: None,
                },
            ],
            Durability::Normal,
        )
        .unwrap();
    // The library kept 1.1.1's path; the recording is found by its contents.
    let rig = rig(&lab, "short-clip", Duration::ZERO, vec![lab.path("media")]);
    rig.queue.start(LEGACY_CLIP).unwrap();
    let seen = until_ended(&rig.events, LEGACY_CLIP);
    assert!(
        matches!(seen.last().unwrap().kind, JobEventKind::Finished { .. }),
        "{seen:?}"
    );
    // The 1.1.1 folder and library are exactly as they were.
    assert_eq!(snapshot(&lab.path("legacy")), before);
    // New files went to a folder of its own in this build's output.
    let record = lab.record(LEGACY_CLIP);
    let work = PathBuf::from(record.work_folder.unwrap());
    assert_eq!(work.parent().unwrap(), lab.path("rebuild-output"));
    // 1.1.1's working audio was copied there, not made again.
    assert_eq!(
        std::fs::read(work.join("full_service.mp3")).unwrap(),
        b"1.1.1 working audio"
    );
    assert!(!legacy_folder.join("service_timestamps.txt").exists());
    assert_eq!(record.folder, legacy_folder.to_string_lossy());

    // Starting a finished sermon again does nothing.
    let made = rig.media.load(Ordering::SeqCst);
    rig.queue.start(LEGACY_SERVICE).unwrap();
    let seen = until_ended(&rig.events, LEGACY_SERVICE);
    assert!(matches!(
        seen.last().unwrap().kind,
        JobEventKind::Finished {
            stage: Stage::Completed
        }
    ));
    assert_eq!(rig.media.load(Ordering::SeqCst), made);
    assert!(lab.record(LEGACY_SERVICE).work_folder.is_none());
}

/// Everything about a sermon's lines: those shown with their words and
/// times, and those hidden outside its bounds.
type Lines = (
    Vec<ss_store::Cue>,
    Vec<i64>,
    Vec<(i64, ss_store::StoredWord)>,
);

fn lines(lab: &Lab, project: &str) -> Lines {
    let reader = lab.store.reader().unwrap();
    let cut = reader.cuts(project).unwrap()[0].key;
    (
        reader.cues(cut).unwrap(),
        reader.hidden_cues(cut).unwrap(),
        reader.cut_words(cut).unwrap(),
    )
}

/// Moves cut_1 to `start`..`end`, approves it and runs the job, as the
/// Boundaries page does.
fn move_and_approve(lab: &Lab, rig: &Rig, project: &str, start: i64, end: i64) {
    lab.store
        .apply(
            vec![
                Change::SetCutBounds {
                    project: project.into(),
                    cut: "cut_1".into(),
                    start_ms: start,
                    end_ms: end,
                },
                Change::SetCutApproved {
                    project: project.into(),
                    cut: "cut_1".into(),
                    approved: true,
                },
            ],
            Durability::Normal,
        )
        .unwrap();
    rig.queue.start(project).unwrap();
    let seen = until_ended(&rig.events, project);
    assert!(
        matches!(
            seen.last().unwrap().kind,
            JobEventKind::Finished {
                stage: Stage::AwaitingTextReview
            }
        ),
        "{seen:?}"
    );
}

#[test]
fn nudging_a_boundary_and_back_leaves_the_transcript_identical() {
    let lab = Lab::new();
    let project = lab.add("service-a");
    let rig = rig(&lab, "service-a", Duration::ZERO, Vec::new());
    rig.queue.start(&project).unwrap();
    until_ended(&rig.events, &project);
    let cut = lab.store.reader().unwrap().cut_states(&project).unwrap()[0].clone();
    let (start, end) = (cut.start_ms, cut.end_ms);
    move_and_approve(&lab, &rig, &project, start, end);
    // A person's edit is part of what must come back.
    let first = lines(&lab, &project).0[0].clone();
    lab.store
        .apply(
            vec![Change::SetCueText {
                cue: first.id,
                text: "Edited by a person.".into(),
            }],
            Durability::Normal,
        )
        .unwrap();
    let before = lines(&lab, &project);
    let calls = rig.calls.lock().unwrap().len();

    // Later by the length of the first line: that line is hidden, not lost.
    let later = start + first.end_ms;
    move_and_approve(&lab, &rig, &project, later, end);
    let (shown, hidden, _) = lines(&lab, &project);
    assert_eq!(hidden, [first.id]);
    assert_eq!(shown.len(), before.0.len() - 1);
    assert_eq!(shown[0].id, before.0[1].id);
    assert_eq!(shown[0].start_ms, before.0[1].start_ms - first.end_ms);

    // And back: the same lines, words and times, the edit included.
    move_and_approve(&lab, &rig, &project, start, end);
    assert_eq!(lines(&lab, &project), before);
    // Then one second and back.
    move_and_approve(&lab, &rig, &project, start + 1_000, end - 1_000);
    move_and_approve(&lab, &rig, &project, start, end);
    assert_eq!(lines(&lab, &project), before);
    // Nothing was recognised again for any of it.
    assert_eq!(rig.calls.lock().unwrap().len(), calls);

    // A version kept the text as it was before each change.
    let reader = lab.store.reader().unwrap();
    let versions = reader.versions(cut.key).unwrap();
    assert_eq!(versions.len(), 4);
    assert!(
        versions[0]
            .name
            .starts_with("Before the boundaries changed ("),
        "{}",
        versions[0].name
    );
    // The section is still the person's: their edit stays theirs.
    assert!(reader.cut_states(&project).unwrap()[0].human_edited);
}

#[test]
fn moving_a_boundary_out_adds_lines_only_for_the_new_audio() {
    let lab = Lab::new();
    let project = lab.add("service-a");
    let rig = rig(&lab, "service-a", Duration::ZERO, Vec::new());
    rig.queue.start(&project).unwrap();
    until_ended(&rig.events, &project);
    let cut = lab.store.reader().unwrap().cut_states(&project).unwrap()[0].clone();
    let (start, end) = (cut.start_ms, cut.end_ms);
    move_and_approve(&lab, &rig, &project, start, end);
    let (before, _, _) = lines(&lab, &project);
    let calls = rig.calls.lock().unwrap().len();

    move_and_approve(&lab, &rig, &project, start - 60_000, end);
    let (after, hidden, words) = lines(&lab, &project);
    assert!(hidden.is_empty());
    let added = after.len() - before.len();
    assert!(added > 0, "the new minute has lines");
    // Every old line is the same row, a minute later from the new start.
    for (now, was) in after[added..].iter().zip(&before) {
        assert_eq!((now.id, &now.text), (was.id, &was.text));
        assert_eq!(now.start_ms, was.start_ms + 60_000);
    }
    // The new lines are the service's words in that minute, before the
    // old ones.
    assert!(after[..added].iter().all(|c| c.end_ms <= 61_000));
    assert!(words.windows(2).all(|w| w[0].1.start_ms <= w[1].1.start_ms));
    assert_eq!(rig.calls.lock().unwrap().len(), calls);
}
