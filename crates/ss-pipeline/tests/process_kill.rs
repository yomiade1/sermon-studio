//! A real process killed while it processes a recording: the next run
//! carries on, repeats at most the one chunk that was being recognised,
//! and finishes with the same results as a run that was never stopped.
//!
//! - `a_killed_process_resumes_repeating_at_most_one_chunk`: the
//!   recognition stage alone, killed after 1, 3 and 5 saved chunks.
//! - `the_app_killed_at_five_random_points_resumes_and_finishes_the_same`
//!   (Phase 2 gate, item 3): the whole job as the app runs it, killed at
//!   five seeded random points in decoding, recognition and proposals.
//!
//! Each parent test starts this test binary again, running an ignored
//! worker test against a library on disk, kills it, and starts it again.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
#[path = "common/tone.rs"]
mod tone;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{ScriptedRecognizer, Truth, WindowAudio, fixtures};
use ss_core::json::Value;
use ss_core::{SermonMetadata, Stage};
use ss_pipeline::queue::recording::{
    FfmpegMedia, Layout, RecordingRunner, Speech, StoreSource, to_resume,
};
use ss_pipeline::queue::{JobEvent, JobEventKind, Queue, QueueConfig, Runner};
use ss_pipeline::stages::{
    self, ProjectFiles, Recognition, ServiceAudio, keys, no_progress, recognition_inputs,
};
use ss_pipeline::{MemoryCheckpoints, PipelineError, StoreCheckpoints};
use ss_speech::{CancelFlag, Recognizer, Segment, TranscribeOptions};
use ss_store::legacy::LegacySource;
use ss_store::{Change, Durability, NewProject, Reader, SourceFile, Store};

const DIR_VAR: &str = "SS_PIPELINE_KILL_DIR";
/// service-a in the `clean` fixture library.
const PROJECT: &str = "job_ab8e81d755a8455fadd372ae5c8f54e2";
const CHUNKS: usize = 6;

fn audio(truth: &Truth) -> ServiceAudio {
    ServiceAudio {
        // Not the audio 1.1.1 recognised, so its chunks are not kept.
        sha256: "b".repeat(64),
        duration: truth.duration,
        peaks: truth.peaks(),
    }
}

fn files(dir: &Path) -> ProjectFiles {
    let folder = dir.join("output/service-a_flac");
    std::fs::create_dir_all(&folder).unwrap();
    ProjectFiles {
        folder,
        source: fixtures().join("media/service-a.flac"),
    }
}

/// Recognise service-a with `store`, logging each window to `log`.
fn recognise(
    store: &mut dyn ss_pipeline::CheckpointStore,
    dir: &Path,
    delay: Duration,
    log: Option<PathBuf>,
) -> (Vec<Segment>, usize) {
    let truth = Arc::new(Truth::of("service-a"));
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    recognizer.delay = delay;
    recognizer.log = log;
    let options = TranscribeOptions::default();
    let inputs = recognition_inputs(recognizer.model(), &options);
    let out = stages::transcribe_service(
        store,
        &files(dir),
        &audio(&truth),
        &mut window,
        Recognition {
            recognizer: &mut recognizer,
            options: &options,
            inputs,
        },
        None,
        &no_progress(),
        &CancelFlag::new(),
    )
    .unwrap();
    (out.segments, recognizer.call_count())
}

/// Runs only in the child process.
#[test]
#[ignore = "started by a_killed_process_resumes_repeating_at_most_one_chunk"]
fn kill_worker() {
    let Some(dir) = std::env::var_os(DIR_VAR) else {
        return;
    };
    let dir = PathBuf::from(dir);
    let store = Store::open(&dir.join("library.sqlite3")).unwrap();
    let mut checkpoints = StoreCheckpoints::new(&store, PROJECT).unwrap();
    recognise(
        &mut checkpoints,
        &dir,
        Duration::from_millis(150),
        Some(dir.join("recognised.log")),
    );
}

fn saved_chunks(reader: &Reader, project: &str) -> usize {
    reader
        .receipt(project, keys::SERVICE_CHUNKS)
        .ok()
        .flatten()
        .filter(|r| r.get("algorithm").and_then(Value::as_str) == Some("word-time-join-v1"))
        .and_then(|r| r.get("chunks").and_then(Value::as_array).map(Vec::len))
        .unwrap_or(0)
}

#[test]
fn a_killed_process_resumes_repeating_at_most_one_chunk() {
    // What a run that is never stopped gives.
    let reference_dir = tempfile::tempdir().unwrap();
    let (expected, _) = recognise(
        &mut MemoryCheckpoints::new(),
        reference_dir.path(),
        Duration::ZERO,
        None,
    );

    // Kill after a different number of saved chunks each time.
    for kill_after in [1, 3, 5] {
        let dir = tempfile::tempdir().unwrap();
        let legacy = fixtures().join("legacy/clean");
        let store = Store::open(&dir.path().join("library.sqlite3")).unwrap();
        let source = LegacySource::new(legacy.join("app"))
            .moved("/tmp/ss-legacy-fixtures/clean", &legacy)
            .moved("/tmp/ss-legacy-fixtures/media", fixtures().join("media"));
        store.import_legacy(&source).unwrap();
        store.close().unwrap();

        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["kill_worker", "--exact", "--ignored", "--nocapture"])
            .env(DIR_VAR, dir.path())
            .spawn()
            .unwrap();
        let reader = Reader::open(&dir.path().join("library.sqlite3")).unwrap();
        let started = Instant::now();
        loop {
            if saved_chunks(&reader, PROJECT) >= kill_after {
                break;
            }
            assert!(
                child.try_wait().unwrap().is_none(),
                "the worker finished before it could be killed"
            );
            assert!(
                started.elapsed() < Duration::from_secs(120),
                "worker stalled"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        // Part-way through the next chunk.
        std::thread::sleep(Duration::from_millis(60));
        child.kill().unwrap();
        child.wait().unwrap();
        // Killed part-way: some chunks saved, not all.
        let saved = saved_chunks(&reader, PROJECT);
        assert!((kill_after..CHUNKS).contains(&saved), "{saved} saved");
        drop(reader);

        // Every recognition the worker started, finished or not.
        let log = std::fs::read_to_string(dir.path().join("recognised.log")).unwrap_or_default();
        let before_kill = log.lines().count();

        let store = Store::open(&dir.path().join("library.sqlite3")).unwrap();
        let mut checkpoints = StoreCheckpoints::new(&store, PROJECT).unwrap();
        let (segments, after_kill) = recognise(&mut checkpoints, dir.path(), Duration::ZERO, None);
        assert_eq!(segments, expected, "kill after {kill_after}");
        assert!(
            before_kill + after_kill <= CHUNKS + 1,
            "kill after {kill_after}: {before_kill} + {after_kill} recognitions"
        );
        store.close().unwrap();
    }
}

// ---------------------------------------------------------------------------
// Phase 2 gate, item 3: the app killed at five random points
// ---------------------------------------------------------------------------
//
// "The app" here is the app's job path without its window: the job queue
// running the recording runner with the bundled FFmpeg (`FfmpegMedia`, as
// `ss-app`'s `app_runner` builds it) on a library on disk, and at the next
// start carrying on with what `to_resume` lists, as the app's
// `resume_requested` does. Only the speech engine is replaced, by
// `tone::ToneRecognizer`, which measures the real decoded audio. The app
// binary itself needs a window and Windows, so it cannot be the worker here.

const GATE_DIR: &str = "SS_GATE_KILL_DIR";
const GATE_FFMPEG: &str = "SS_GATE_KILL_FFMPEG";
const GATE_MODE: &str = "SS_GATE_KILL_MODE";
/// The recording's length; `SS_GATE_KILL_MINUTES` makes it longer locally.
const GATE_MINUTES: u64 = 20;
const GATE_PROJECT: &str = "job_9a7e00000000400080000000000000c1";
/// Each chunk takes at least this long to recognise, as a real engine
/// would take longer, so a kill can land inside one.
const GATE_CHUNK_DELAY: Duration = Duration::from_millis(400);
/// Each step starts this much later, as on a busy computer. Proposing the
/// boundaries takes only tens of milliseconds, too short to aim a kill at
/// reliably; with this, a kill aimed at it lands in it, either before the
/// proposals are worked out or while they are.
const GATE_STEP_HOLD: Duration = Duration::from_millis(250);
const GATE_FILES: [&str; 3] = [
    "full_service.mp3",
    "waveform_peaks.npy",
    "service_timestamps.txt",
];

/// The tone recognizer, one chunk at a time.
struct ToneSpeech(Mutex<tone::ToneRecognizer>);

impl Speech for ToneSpeech {
    fn with_recognizer(
        &self,
        work: &mut dyn FnMut(&mut dyn Recognizer) -> Result<(), PipelineError>,
    ) -> Result<(), PipelineError> {
        let mut recognizer = self.0.lock().unwrap();
        work(&mut *recognizer)
    }
}

/// Runs only in the child process: the app's job path, started or carried
/// on, until the recording is processed.
#[test]
#[ignore = "started by the_app_killed_at_five_random_points_resumes_and_finishes_the_same"]
fn gate_worker() {
    let Some(dir) = std::env::var_os(GATE_DIR) else {
        return;
    };
    let dir = PathBuf::from(dir);
    let ffmpeg = PathBuf::from(std::env::var_os(GATE_FFMPEG).unwrap());
    let resume = std::env::var(GATE_MODE).unwrap() == "resume";
    let store = Arc::new(Store::open(&dir.join("library.sqlite3")).unwrap());
    let mut recognizer = tone::ToneRecognizer::new();
    recognizer.delay = GATE_CHUNK_DELAY;
    recognizer.log = Some(dir.join("recognised.log"));
    let runner = RecordingRunner::new(
        Arc::new(Arc::clone(&store)) as Arc<dyn StoreSource>,
        FfmpegMedia::new(Box::new(move || {
            ss_media::Ffmpeg::in_folder(ffmpeg.clone())
        })),
        ToneSpeech(Mutex::new(recognizer)),
        Layout {
            output: dir.join("output"),
            search: Vec::new(),
        },
    );

    // Each step, as it starts, goes to `events.log` for the parent.
    let started = Instant::now();
    let log = Mutex::new(
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("events.log"))
            .unwrap(),
    );
    let step = Mutex::new(None::<Stage>);
    let (sender, events) = mpsc::channel();
    let sender = Mutex::new(sender);
    let queue = Queue::new(
        Arc::new(runner) as Arc<dyn Runner>,
        Arc::new(move |event: &JobEvent| {
            let line = match &event.kind {
                JobEventKind::Started { .. } => Some("started".to_owned()),
                JobEventKind::Progress(p) => {
                    let mut step = step.lock().unwrap();
                    (*step != Some(p.stage)).then(|| {
                        *step = Some(p.stage);
                        format!("stage {:?}", p.stage)
                    })
                }
                JobEventKind::Finished { stage } => Some(format!("finished {stage:?}")),
                JobEventKind::Failed { message } => Some(format!("failed {message}")),
                _ => None,
            };
            if let Some(line) = line {
                let mut log = log.lock().unwrap();
                writeln!(log, "{} {line}", started.elapsed().as_millis()).unwrap();
                drop(log);
                if line.starts_with("stage") {
                    std::thread::sleep(GATE_STEP_HOLD);
                }
            }
            let _ = sender.lock().unwrap().send(event.clone());
        }),
        QueueConfig::default(),
    )
    .unwrap();

    if resume {
        // As the app does at start-up: carry on with what was asked for.
        let ids = to_resume(&store.reader().unwrap()).unwrap();
        assert_eq!(ids, [GATE_PROJECT], "the killed job is not carried on");
        for id in ids {
            queue.start(&id).unwrap();
        }
    } else {
        queue.start(GATE_PROJECT).unwrap();
    }
    loop {
        let event = events.recv_timeout(Duration::from_secs(300)).unwrap();
        match event.kind {
            JobEventKind::Finished { .. } => break,
            JobEventKind::Progress(_)
            | JobEventKind::Started { .. }
            | JobEventKind::Queued
            | JobEventKind::Retrying { .. } => {}
            other => panic!("{other:?}"),
        }
    }
    assert!(queue.shutdown(Duration::from_secs(5)));
}

/// A library with the recording at `source` added, as an import does.
fn gate_library(dir: &Path, source: &Path) {
    let store = Store::open(&dir.join("library.sqlite3")).unwrap();
    let reader = store.reader().unwrap();
    let sha256 = store.file_sha256(&reader, source).unwrap();
    let identity = ss_store::hash::identity(source).unwrap();
    let folder = dir.join("output/gate-service_flac");
    std::fs::create_dir_all(&folder).unwrap();
    store
        .apply(
            vec![Change::AddProject {
                project: NewProject {
                    id: GATE_PROJECT.into(),
                    folder: folder.to_string_lossy().into_owned(),
                    source: SourceFile {
                        path: source.to_string_lossy().into_owned(),
                        size: identity.size,
                        mtime_ns: identity.mtime_ns,
                        sha256: Some(sha256),
                    },
                    duration_ms: None,
                    metadata: SermonMetadata {
                        title: "Gate service".into(),
                        service_date: "2026-11-29".into(),
                        ..SermonMetadata::default()
                    },
                },
            }],
            Durability::Full,
        )
        .unwrap();
    drop(reader);
    store.close().unwrap();
}

fn spawn_gate_worker(dir: &Path, ffmpeg: &Path, mode: &str) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["gate_worker", "--exact", "--ignored", "--nocapture"])
        .env(GATE_DIR, dir)
        .env(GATE_FFMPEG, ffmpeg)
        .env(GATE_MODE, mode)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

fn wait_for_exit(child: &mut Child, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "{what}: the worker failed ({status})");
            return;
        }
        assert!(Instant::now() < deadline, "{what}: the worker stalled");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The worker's steps so far, as (milliseconds, what).
fn gate_events(dir: &Path) -> Vec<(u64, String)> {
    std::fs::read_to_string(dir.join("events.log"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (ms, what) = l.split_once(' ')?;
            Some((ms.parse().ok()?, what.to_owned()))
        })
        .collect()
}

fn recognitions(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("recognised.log"))
        .unwrap_or_default()
        .lines()
        .count()
}

/// Drops every `mtime_ns`: a file made again after a kill has a new time
/// but the same bytes, which its `sha256` and `size` still check.
fn without_times(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            map.remove("mtime_ns");
            map.values_mut().for_each(without_times);
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(without_times),
        _ => {}
    }
}

/// Everything processing left: the job's state, the service's lines, the
/// proposals and first cut, every receipt and the files it made.
fn gate_results(dir: &Path) -> Vec<String> {
    let reader = Reader::open(&dir.join("library.sqlite3")).unwrap();
    let record = reader.project_record(GATE_PROJECT).unwrap().unwrap();
    let mut out = vec![format!(
        "stage {:?}, resume {:?}, duration {:?}, analysed {}, requested {}",
        record.stage,
        record.resume_stage,
        record.duration_ms,
        record.service_analysis_complete,
        record.requested
    )];
    let lines: Vec<_> = reader
        .service_lines(GATE_PROJECT)
        .unwrap()
        .into_iter()
        .map(|l| (l.start_ms, l.end_ms, l.text))
        .collect();
    out.push(format!("{} lines: {lines:?}", lines.len()));
    let manifest = reader.legacy_manifest(GATE_PROJECT).unwrap();
    out.push(format!("proposals: {:?}", manifest.get("proposals")));
    out.push(format!(
        "cuts: {:?}",
        reader.cut_states(GATE_PROJECT).unwrap()
    ));
    for key in [
        keys::SERVICE_AUDIO,
        keys::SERVICE_WAVEFORM,
        keys::SERVICE_CHUNKS,
        keys::SERVICE_TRANSCRIPT,
        keys::SERVICE_PROPOSALS,
    ] {
        let receipt = reader.receipt(GATE_PROJECT, key).unwrap();
        let mut receipt = receipt
            .map(|r| ss_core::json::to_serde_json(&r).unwrap())
            .unwrap_or_default();
        without_times(&mut receipt);
        out.push(format!("receipt {key}: {receipt}"));
    }
    let folder = dir.join("output/gate-service_flac");
    for file in GATE_FILES {
        let bytes = std::fs::read(folder.join(file)).unwrap();
        out.push(format!(
            "{file}: {} bytes, {}",
            bytes.len(),
            ss_core::json::sha256_hex(&bytes)
        ));
    }
    out
}

/// Where a kill is aimed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Aim {
    /// Making the working audio: decoding, peaks and hashing.
    Decoding,
    /// Recognising the service, at any point in a chunk.
    Recognition,
    /// Proposing the boundaries.
    Proposals,
    /// Anywhere from the job's start to its end.
    Anywhere,
}

impl Aim {
    /// The step it starts from, and the step that ends it.
    fn steps(self) -> (&'static str, &'static str) {
        match self {
            Self::Decoding => ("stage PreparingAudio", "stage AnalyzingService"),
            Self::Recognition => ("stage AnalyzingService", "stage ProposingCuts"),
            Self::Proposals => ("stage ProposingCuts", "finished"),
            Self::Anywhere => ("started", "finished"),
        }
    }
}

fn splitmix(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// When `first` and the step that starts with `last` happened.
fn span(events: &[(u64, String)], first: &str, last: &str) -> (u64, u64) {
    let at = |what: &str| {
        events
            .iter()
            .find(|(_, w)| w.starts_with(what))
            .unwrap_or_else(|| panic!("no {what:?} in {events:?}"))
            .0
    };
    (at(first), at(last))
}

#[test]
fn the_app_killed_at_five_random_points_resumes_and_finishes_the_same() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let Some(ffmpeg) = tone::ffmpeg_dir(&root) else {
        return;
    };
    let minutes = std::env::var("SS_GATE_KILL_MINUTES")
        .ok()
        .and_then(|m| m.parse().ok())
        .unwrap_or(GATE_MINUTES);
    let seed = std::env::var("SS_GATE_KILL_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            u64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
                    % 1_000_000_007,
            )
            .unwrap()
        });
    println!("seed {seed} (set SS_GATE_KILL_SEED={seed} to repeat), {minutes}-minute recording");

    // The recording, read by every run and never written.
    let work = tempfile::tempdir().unwrap();
    let source = work.path().join("in/Gate service.flac");
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    let made = Instant::now();
    tone::write_recording(
        &tone::ffmpeg_program(&ffmpeg),
        &tone::plan(minutes),
        &source,
    );
    let original = ss_core::json::sha256_hex(&std::fs::read(&source).unwrap());
    println!("recording made in {:?}", made.elapsed());

    // A run that is never stopped.
    let reference = work.path().join("reference");
    std::fs::create_dir_all(&reference).unwrap();
    gate_library(&reference, &source);
    let mut child = spawn_gate_worker(&reference, &ffmpeg, "start");
    wait_for_exit(&mut child, "reference");
    let timeline = gate_events(&reference);
    println!("uninterrupted run: {timeline:?}");
    let expected = gate_results(&reference);
    let chunks = recognitions(&reference);
    assert!(chunks >= 3, "{chunks} chunks");
    assert!(
        expected[0].starts_with("stage AwaitingCutApproval"),
        "{}",
        expected[0]
    );
    // What was recognised, through FFmpeg's decode and the chunk joins, is
    // what the recording says, and a proposal found the sermon.
    let plan = tone::plan(minutes);
    let said: Vec<&str> = plan.tones.iter().map(|t| t.word).collect();
    let lines = Reader::open(&reference.join("library.sqlite3"))
        .unwrap()
        .service_lines(GATE_PROJECT)
        .unwrap();
    let heard: Vec<String> = lines
        .iter()
        .flat_map(|l| l.text.split_whitespace().map(str::to_owned))
        .collect();
    assert_eq!(heard, said, "the recognizer did not hear the recording");
    println!("{} lines, {} words heard as said", lines.len(), heard.len());
    println!("{}…", expected[2].chars().take(240).collect::<String>());
    assert!(
        expected[2].contains("romans") || expected[2].contains("Romans"),
        "no proposal: {}",
        expected[2]
    );

    // Five points: one in each stage, in a random order, and two anywhere.
    let mut seed_state = seed;
    let mut aims = [
        Aim::Decoding,
        Aim::Recognition,
        Aim::Proposals,
        Aim::Anywhere,
        Aim::Anywhere,
    ];
    for i in (1..3).rev() {
        let j = usize::try_from(splitmix(&mut seed_state) % (i as u64 + 1)).unwrap();
        aims.swap(i, j);
    }
    for (k, aim) in aims.into_iter().enumerate() {
        let (first, last) = aim.steps();
        let (from, to) = span(&timeline, first, last);
        // Somewhere inside the step, not at its very edges.
        let fraction = 0.05 + 0.85 * (splitmix(&mut seed_state) % 10_000) as f64 / 10_000.0;
        // Recognition is aimed by chunk, not by the clock: part way through
        // chunk `chunk`, while the recognizer is working on it.
        let chunk = 1 + usize::try_from(splitmix(&mut seed_state)).unwrap() % chunks;
        let mut attempt = 0;
        loop {
            attempt += 1;
            // A run can be quicker than the uninterrupted one was (that one
            // may have shared the computer with other tests), so a point
            // aimed by the clock can fall after its step. Then it is a kill
            // somewhere else, checked all the same, and it is aimed again,
            // earlier in the step.
            let scale = 0.5_f64.powi(attempt - 1);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let offset = if aim == Aim::Recognition {
                Duration::from_millis(
                    (GATE_CHUNK_DELAY.as_millis() as f64 * fraction * scale) as u64,
                )
            } else {
                Duration::from_millis(((to - from) as f64 * fraction * scale) as u64)
            };
            let landed = gate_kill_and_resume(
                &format!("kill {k}"),
                &work.path().join(format!("kill-{k}-{attempt}")),
                &source,
                &ffmpeg,
                if aim == Aim::Recognition {
                    Anchor::Chunk(chunk)
                } else {
                    Anchor::Step(first)
                },
                offset,
                &expected,
                chunks,
            );
            println!(
                "kill {k}: aimed at {aim:?}{} + {offset:?} ({:.0}% of it); landed in {landed:?}",
                if aim == Aim::Recognition {
                    format!(" (chunk {chunk})")
                } else {
                    String::new()
                },
                fraction * scale * 100.0
            );
            if aim == Aim::Anywhere || landed == first {
                break;
            }
            assert!(attempt < 4, "kill {k}: could not land in {aim:?}");
        }
    }

    // The original was only read.
    assert_eq!(
        ss_core::json::sha256_hex(&std::fs::read(&source).unwrap()),
        original
    );
}

/// Where a kill's delay is counted from.
#[derive(Debug, Clone, Copy)]
enum Anchor {
    /// The step whose line starts with this.
    Step(&'static str),
    /// The start of recognising this chunk (1-based).
    Chunk(usize),
}

/// Starts the worker on a new library in `dir`, kills it `offset` after
/// `anchor`, starts it again and checks it finishes with `expected`,
/// hearing at most one chunk again. Returns the step the kill landed in,
/// or "finished" when the job ended before the kill.
#[allow(clippy::too_many_arguments)]
fn gate_kill_and_resume(
    name: &str,
    dir: &Path,
    source: &Path,
    ffmpeg: &Path,
    anchor: Anchor,
    offset: Duration,
    expected: &[String],
    chunks: usize,
) -> String {
    std::fs::create_dir_all(dir).unwrap();
    gate_library(dir, source);
    let mut child = spawn_gate_worker(dir, ffmpeg, "start");
    let deadline = Instant::now() + Duration::from_secs(240);
    let seen = loop {
        let reached = match anchor {
            Anchor::Step(first) => gate_events(dir).iter().any(|(_, w)| w.starts_with(first)),
            Anchor::Chunk(n) => recognitions(dir) >= n,
        };
        if reached {
            break Instant::now();
        }
        assert!(
            child.try_wait().unwrap().is_none(),
            "{name}: the worker ended before {anchor:?}"
        );
        assert!(Instant::now() < deadline, "{name}: worker stalled");
        std::thread::sleep(Duration::from_millis(1));
    };
    while seen.elapsed() < offset && child.try_wait().unwrap().is_none() {
        std::thread::sleep(Duration::from_millis(1));
    }
    if let Some(status) = child.try_wait().unwrap() {
        assert!(status.success(), "{name}: the worker failed ({status})");
        assert_eq!(gate_results(dir), expected, "{name}: results differ");
        return "finished".to_owned();
    }
    child.kill().unwrap();
    child.wait().unwrap();
    let steps = gate_events(dir);
    if steps.iter().any(|(_, w)| w.starts_with("finished")) {
        // Killed as it was ending: nothing is left to carry on.
        assert_eq!(gate_results(dir), expected, "{name}: results differ");
        return "finished".to_owned();
    }
    let landed = steps
        .iter()
        .rev()
        .find(|(_, w)| w.starts_with("stage") || w == "started")
        .map_or("before the job started", |(_, w)| w.as_str())
        .to_owned();
    let heard = recognitions(dir);
    // What the killed run had saved.
    let saved = {
        let reader = Reader::open(&dir.join("library.sqlite3")).unwrap();
        let has = |key| {
            reader
                .receipt(GATE_PROJECT, key)
                .unwrap()
                .is_some_and(|r| r.get("status").and_then(Value::as_str) == Some("completed"))
        };
        format!(
            "working audio {}, {} chunk(s), transcript {}, proposals {}",
            has(keys::SERVICE_AUDIO),
            saved_chunks(&reader, GATE_PROJECT),
            has(keys::SERVICE_TRANSCRIPT),
            has(keys::SERVICE_PROPOSALS)
        )
    };

    // The next start carries on and finishes.
    let mut child = spawn_gate_worker(dir, ffmpeg, "resume");
    wait_for_exit(&mut child, &format!("{name}, restart"));
    let results = gate_results(dir);
    for (got, want) in results.iter().zip(expected) {
        assert_eq!(got, want, "{name} (in {landed}): results differ");
    }
    assert_eq!(results.len(), expected.len());
    // At most the chunk that was being recognised is heard again.
    let all = recognitions(dir);
    println!(
        "{name}: killed in {landed:?} after {heard} chunk(s) started; saved: {saved}; \
         the restart heard {} chunk(s), {all} in all for {chunks}, and finished the same",
        all - heard
    );
    assert!(
        all <= chunks + 1,
        "{name}: {all} recognitions for {chunks} chunks"
    );
    landed
}
