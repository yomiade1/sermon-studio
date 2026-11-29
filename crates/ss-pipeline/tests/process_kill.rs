//! A real process killed while it recognises the service: the next run
//! repeats at most the one chunk that was being recognised, and finishes
//! with the same transcript as a run that was never stopped.
//!
//! The parent test starts this test binary again, running
//! `kill_worker` (ignored, so it only runs when asked for) against a
//! library on disk, kills it once some chunks are saved, and resumes.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{ScriptedRecognizer, Truth, WindowAudio, fixtures};
use ss_core::json::Value;
use ss_pipeline::stages::{
    self, ProjectFiles, Recognition, ServiceAudio, keys, no_progress, recognition_inputs,
};
use ss_pipeline::{MemoryCheckpoints, StoreCheckpoints};
use ss_speech::{CancelFlag, Recognizer, Segment, TranscribeOptions};
use ss_store::legacy::LegacySource;
use ss_store::{Reader, Store};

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

fn saved_chunks(reader: &Reader) -> usize {
    reader
        .receipt(PROJECT, keys::SERVICE_CHUNKS)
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
            if saved_chunks(&reader) >= kill_after {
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
        let saved = saved_chunks(&reader);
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
