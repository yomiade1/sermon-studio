//! Recognising the service once: chunk joins on the golden set, resuming
//! after a kill at every checkpoint, progress, and 1.1.1 receipts.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use common::{
    FIXTURES, FailingStore, Misalignment, ScriptedRecognizer, Truth, WindowAudio, read_json, t,
    texts_of, words_of,
};
use ss_core::Millis;
use ss_core::json::{self, Value};
use ss_pipeline::chunks::{self, Span};
use ss_pipeline::stages::{
    self, ProjectFiles, Recognition, ServiceAudio, ServiceTranscript, keys, no_progress,
    recognition_inputs,
};
use ss_pipeline::{CheckpointStore, MemoryCheckpoints, PipelineError, ProgressReport};
use ss_speech::{CancelFlag, Recognizer, TranscribeOptions};

struct Project {
    _dir: tempfile::TempDir,
    files: ProjectFiles,
}

fn project() -> Project {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("service_flac");
    std::fs::create_dir_all(&folder).unwrap();
    let source = dir.path().join("service.flac");
    std::fs::write(&source, b"original").unwrap();
    Project {
        files: ProjectFiles { folder, source },
        _dir: dir,
    }
}

fn audio_of(truth: &Truth, peaks: bool) -> ServiceAudio {
    ServiceAudio {
        sha256: "a".repeat(64),
        duration: truth.duration,
        peaks: if peaks { truth.peaks() } else { Vec::new() },
    }
}

fn run(
    store: &mut dyn CheckpointStore,
    project: &Project,
    audio: &ServiceAudio,
    recognizer: &mut ScriptedRecognizer,
    window: &mut WindowAudio,
) -> Result<ServiceTranscript, PipelineError> {
    run_with(
        store,
        project,
        audio,
        recognizer,
        window,
        &TranscribeOptions::default(),
        &no_progress(),
    )
}

fn run_with(
    store: &mut dyn CheckpointStore,
    project: &Project,
    audio: &ServiceAudio,
    recognizer: &mut ScriptedRecognizer,
    window: &mut WindowAudio,
    options: &TranscribeOptions,
    progress: &ss_pipeline::Progress,
) -> Result<ServiceTranscript, PipelineError> {
    let inputs = recognition_inputs(recognizer.model(), options);
    stages::transcribe_service(
        store,
        &project.files,
        audio,
        window,
        Recognition {
            recognizer,
            options,
            inputs,
        },
        None,
        progress,
        &CancelFlag::new(),
    )
}

/// Words lost or doubled: the transcript's words against the truth, in
/// order, and each word's time within `slack` of the truth.
fn assert_exact(fixture: &str, truth: &Truth, segments: &[ss_speech::Segment], slack: i64) {
    let words = words_of(segments);
    assert_eq!(
        texts_of(&words),
        truth.texts(),
        "{fixture}: words lost or doubled"
    );
    for (got, want) in words.iter().zip(&truth.words) {
        assert!(
            (got.start.as_millis() - want.start.as_millis()).abs() <= slack,
            "{fixture}: {got:?} against {want:?}"
        );
    }
    for pair in words.windows(2) {
        assert!(pair[0].start <= pair[1].start, "{fixture}: out of order");
    }
}

#[test]
fn no_word_is_lost_or_doubled_across_joins_on_the_golden_set() {
    for fixture in FIXTURES {
        let truth = Arc::new(Truth::of(fixture));
        // With the peaks (chunks end in silence) and without (chunks end at
        // exactly five minutes, often in the middle of a line), and with
        // each chunk's lines split and timed differently.
        for (peaks, misalignment) in [
            (true, Misalignment::ROUGH),
            (false, Misalignment::ROUGH),
            (false, Misalignment::NONE),
        ] {
            let project = project();
            let audio = audio_of(&truth, peaks);
            let mut window = WindowAudio::new();
            let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
            recognizer.misalignment = misalignment;
            let mut store = MemoryCheckpoints::new();
            let out = run(&mut store, &project, &audio, &mut recognizer, &mut window).unwrap();
            assert_exact(fixture, &truth, &out.segments, 40);
            let expected_chunks = match fixture {
                "service-a" => 6,
                "service-b" => 7,
                _ => 1,
            };
            assert_eq!(out.recognised, expected_chunks, "{fixture}");
            // Each chunk heard its own five seconds either side.
            let calls = recognizer.calls.lock().unwrap().clone();
            for pair in calls.windows(2) {
                assert_eq!(pair[0].end.as_millis() - pair[1].start.as_millis(), 10_000);
            }
            if !peaks && fixture == "service-a" {
                assert_eq!(calls[1], Span::new(t(295_000), t(605_000)));
            }
        }
    }
}

#[test]
fn chunks_end_in_silence_when_there_are_peaks() {
    let truth = Arc::new(Truth::of("service-a"));
    let project = project();
    let audio = audio_of(&truth, true);
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    let mut store = MemoryCheckpoints::new();
    run(&mut store, &project, &audio, &mut recognizer, &mut window).unwrap();
    let record = store.record(keys::SERVICE_CHUNKS).unwrap().unwrap();
    let saved = chunks::saved_chunks(
        &record,
        Millis::ZERO,
        Span::new(Millis::ZERO, truth.duration),
    );
    assert_eq!(saved.len(), 6);
    for chunk in &saved[..5] {
        let end = chunk.span.end;
        assert!(
            !truth.words.iter().any(|w| w.start <= end && end <= w.end),
            "a chunk ends inside a word at {end:?}"
        );
        let len = chunk.span.len().as_millis();
        assert!((280_000..=320_000).contains(&len), "{len}");
    }
}

/// The reference result for service-a, and how many chunks it has.
fn reference(truth: &Arc<Truth>, audio: &ServiceAudio) -> (Vec<ss_speech::Segment>, usize) {
    let project = project();
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(truth), &window);
    let mut store = MemoryCheckpoints::new();
    let out = run(&mut store, &project, audio, &mut recognizer, &mut window).unwrap();
    (out.segments, out.recognised)
}

fn assert_at_most_one_repeat(calls: &[Span], chunks: usize, what: &str) {
    assert!(
        calls.len() <= chunks + 1,
        "{what}: {} recognitions for {chunks} chunks",
        calls.len()
    );
    let mut counts: HashMap<(i64, i64), usize> = HashMap::new();
    for c in calls {
        *counts
            .entry((c.start.as_millis(), c.end.as_millis()))
            .or_default() += 1;
    }
    assert!(
        counts.values().filter(|&&n| n > 1).count() <= 1 && counts.values().all(|&n| n <= 2),
        "{what}: {counts:?}"
    );
}

#[test]
fn a_kill_at_any_checkpoint_repeats_at_most_one_chunk() {
    let truth = Arc::new(Truth::of("service-a"));
    let audio = audio_of(&truth, true);
    let (expected, chunks) = reference(&truth, &audio);
    // Six chunk saves and the transcript's receipt.
    let saves = chunks + 1;
    for fail_at in 1..=saves {
        for after in [false, true] {
            let what = format!("save {fail_at}, after: {after}");
            let project = project();
            let mut window = WindowAudio::new();
            let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
            let mut store = FailingStore {
                fail_at: Some(fail_at),
                after,
                ..FailingStore::default()
            };
            let killed = run(&mut store, &project, &audio, &mut recognizer, &mut window);
            assert!(matches!(killed, Err(PipelineError::Store(_))), "{what}");
            // Start again, with what was saved.
            store.fail_at = None;
            let mut resumed = ScriptedRecognizer::new(Arc::clone(&truth), &window);
            let out = run(&mut store, &project, &audio, &mut resumed, &mut window).unwrap();
            assert_eq!(out.segments, expected, "{what}");
            let mut calls = recognizer.calls.lock().unwrap().clone();
            calls.extend(resumed.calls.lock().unwrap().iter().copied());
            assert_at_most_one_repeat(&calls, chunks, &what);
            if after || fail_at == saves {
                // The chunk was saved before the kill (or only the final
                // receipt was lost): nothing is recognised twice.
                assert_eq!(calls.len(), chunks, "{what}");
            }
        }
    }
}

#[test]
fn a_kill_during_recognition_repeats_only_that_chunk() {
    let truth = Arc::new(Truth::of("service-b"));
    let audio = audio_of(&truth, true);
    let (expected, chunks) = reference(&truth, &audio);
    for fail_on in 1..=chunks {
        let project = project();
        let mut window = WindowAudio::new();
        let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
        recognizer.fail_on_call = Some(fail_on);
        let mut store = MemoryCheckpoints::new();
        let killed = run(&mut store, &project, &audio, &mut recognizer, &mut window);
        assert!(matches!(killed, Err(PipelineError::Speech(_))));
        let mut resumed = ScriptedRecognizer::new(Arc::clone(&truth), &window);
        let out = run(&mut store, &project, &audio, &mut resumed, &mut window).unwrap();
        assert_eq!(out.segments, expected);
        let mut calls = recognizer.calls.lock().unwrap().clone();
        calls.extend(resumed.calls.lock().unwrap().iter().copied());
        assert_eq!(calls.len(), chunks + 1, "call {fail_on}");
        assert_at_most_one_repeat(&calls, chunks, &format!("call {fail_on}"));
    }
}

#[test]
fn a_finished_service_is_not_recognised_again() {
    let truth = Arc::new(Truth::of("service-a"));
    let audio = audio_of(&truth, true);
    let project = project();
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    let mut store = MemoryCheckpoints::new();
    let first = run(&mut store, &project, &audio, &mut recognizer, &mut window).unwrap();
    let saves = store.saves();
    let options = TranscribeOptions::default();

    // Its lines and receipt still hold: nothing at all is done.
    let mut again = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    let inputs = recognition_inputs(again.model(), &options);
    let out = stages::transcribe_service(
        &mut store,
        &project.files,
        &audio,
        &mut window,
        Recognition {
            recognizer: &mut again,
            options: &options,
            inputs,
        },
        Some(&first.segments),
        &no_progress(),
        &CancelFlag::new(),
    )
    .unwrap();
    assert!(out.reused);
    assert_eq!(again.call_count(), 0);
    assert_eq!(store.saves(), saves);

    // Without the lines (they were lost), the chunks are reused.
    let out = run(&mut store, &project, &audio, &mut again, &mut window).unwrap();
    assert_eq!(out.recognised, 0);
    assert_eq!(out.segments, first.segments);
    assert_eq!(again.call_count(), 0);

    // Other recognition settings recognise again.
    let other = TranscribeOptions {
        initial_prompt: Some("Galatians".into()),
        ..TranscribeOptions::default()
    };
    let out = run_with(
        &mut store,
        &project,
        &audio,
        &mut again,
        &mut window,
        &other,
        &no_progress(),
    )
    .unwrap();
    assert_eq!(out.recognised, 6);
}

#[test]
fn progress_has_an_estimate_and_never_reaches_the_store() {
    let truth = Arc::new(Truth::of("service-a"));
    let audio = audio_of(&truth, true);
    let project = project();
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    let mut store = MemoryCheckpoints::new();
    let reports: Arc<Mutex<Vec<ProgressReport>>> = Arc::default();
    let sink = Arc::clone(&reports);
    let progress: ss_pipeline::Progress = Arc::new(move |r: &ProgressReport| {
        sink.lock().unwrap().push(r.clone());
    });
    let out = run_with(
        &mut store,
        &project,
        &audio,
        &mut recognizer,
        &mut window,
        &TranscribeOptions::default(),
        &progress,
    )
    .unwrap();
    let reports = reports.lock().unwrap();
    assert_eq!(reports.first().unwrap().fraction, 0.0);
    assert_eq!(reports.first().unwrap().eta, None);
    let last = reports.last().unwrap();
    assert_eq!((last.fraction, last.chunk, last.chunks), (1.0, 6, 6));
    assert!(last.eta.is_some());
    // Reports inside a chunk come from the recognizer's own progress.
    assert!(
        reports
            .iter()
            .any(|r| r.fraction > 0.0 && r.fraction < 1.0 / 6.0)
    );
    for pair in reports.windows(2) {
        assert!(pair[0].fraction <= pair[1].fraction);
    }
    // One save per chunk and one for the transcript: no progress saved.
    assert_eq!(store.saves(), out.recognised + 1);
    let keys: Vec<&str> = store.records().keys().collect();
    assert_eq!(keys, [keys::SERVICE_CHUNKS, keys::SERVICE_TRANSCRIPT]);
}

#[test]
fn the_transcript_receipt_and_file_match_1_1_1() {
    let truth = Arc::new(Truth::of("service-a"));
    let audio = audio_of(&truth, true);
    let project = project();
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    recognizer.misalignment = Misalignment::NONE;
    let mut store = MemoryCheckpoints::new();
    let out = run(&mut store, &project, &audio, &mut recognizer, &mut window).unwrap();
    let record = store.record(keys::SERVICE_TRANSCRIPT).unwrap().unwrap();
    let lines =
        std::fs::read_to_string(project.files.folder.join("service_timestamps.txt")).unwrap();
    assert_eq!(lines, stages::service_lines(&out.segments));
    assert!(lines.starts_with("[00:00:45] ♪ Morning light is breaking over every hill ♪\n"));
    let artifacts = record.get("artifacts").unwrap().as_array().unwrap();
    assert_eq!(
        artifacts[0].get("path").unwrap().as_str(),
        Some("service_timestamps.txt")
    );
    let dicts = Value::Array(out.segments.iter().map(stages::segment_dict).collect());
    assert_eq!(
        record.get("data_fingerprint").unwrap().as_str().unwrap(),
        json::fingerprint(&dicts).unwrap()
    );
    let cancel = ss_media::Cancel::new();
    assert!(
        ss_pipeline::checkpoints::stage_valid(
            Some(&record),
            &project.files.folder,
            record.get("inputs"),
            Some(&dicts),
            true,
            &cancel
        )
        .unwrap()
    );
}

/// Every receipt in the golden manifests: this build computes the same
/// fingerprints from the same inputs and data, byte for byte.
#[test]
fn golden_receipt_fingerprints_are_reproduced() {
    let mut checked = 0;
    for fixture in ["service-a", "service-b"] {
        let manifest = read_json(&format!(
            "golden/{fixture}/job_manifest/04-after-transcription.json"
        ));
        let records = manifest
            .get("processing_records")
            .unwrap()
            .as_object()
            .unwrap();
        for (key, record) in records.iter() {
            if let Some(inputs) = record.get("inputs") {
                assert_eq!(
                    record.get("input_fingerprint").unwrap().as_str().unwrap(),
                    json::fingerprint(inputs).unwrap(),
                    "{fixture} {key}"
                );
                let rebuilt = ss_pipeline::checkpoints::stage_record(
                    inputs,
                    record.get("artifacts").unwrap().as_array().unwrap().clone(),
                    None,
                    false,
                )
                .unwrap();
                assert_eq!(
                    rebuilt.get("input_fingerprint"),
                    record.get("input_fingerprint")
                );
                checked += 1;
            }
            for chunk in record
                .get("chunks")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice)
            {
                assert_eq!(
                    chunk.get("digest").unwrap().as_str().unwrap(),
                    json::fingerprint(chunk.get("segments").unwrap()).unwrap(),
                    "{fixture} {key}"
                );
                checked += 1;
            }
        }
        let service = records.get("service/transcript").unwrap();
        assert_eq!(
            service.get("data_fingerprint").unwrap().as_str().unwrap(),
            json::fingerprint(manifest.get("service_segments").unwrap()).unwrap()
        );
        let proposals = records.get("service/proposals").unwrap();
        assert_eq!(
            proposals.get("data_fingerprint").unwrap().as_str().unwrap(),
            json::fingerprint(manifest.get("proposals").unwrap()).unwrap()
        );
    }
    assert!(checked > 20);
}

/// 1.1.1's own chunk records, joined by this build, give 1.1.1's service
/// lines (to the millisecond).
#[test]
fn a_1_1_1_chunk_record_joins_to_1_1_1_lines() {
    for fixture in ["service-a", "service-b", "short-clip", "speech-clip"] {
        let manifest = read_json(&format!(
            "golden/{fixture}/job_manifest/04-after-transcription.json"
        ));
        let record = manifest
            .get("processing_records")
            .unwrap()
            .get("service/chunks")
            .unwrap();
        let duration =
            Millis::from_secs_f64(manifest.get("duration").unwrap().as_f64().unwrap()).unwrap();
        let saved = chunks::saved_chunks(record, Millis::ZERO, Span::new(Millis::ZERO, duration));
        let joined = chunks::join(&saved);
        let golden = read_json(&format!("golden/{fixture}/service_segments.json"));
        let golden = golden.as_array().unwrap();
        assert_eq!(joined.len(), golden.len(), "{fixture}");
        for (got, want) in joined.iter().zip(golden) {
            let at =
                |k: &str| Millis::from_secs_f64(want.get(k).unwrap().as_f64().unwrap()).unwrap();
            assert_eq!(
                (got.start, got.end, got.text.as_str()),
                (
                    at("start"),
                    at("end"),
                    want.get("text").unwrap().as_str().unwrap()
                ),
                "{fixture}"
            );
        }
    }
}

#[test]
fn proposals_use_the_working_audio_length() {
    let manifest = read_json("golden/service-a/job_manifest/04-after-transcription.json");
    let lines: Vec<ss_speech::Segment> = manifest
        .get("service_segments")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let at = |k: &str| Millis::from_secs_f64(s.get(k).unwrap().as_f64().unwrap()).unwrap();
            ss_speech::Segment {
                start: at("start"),
                end: at("end"),
                text: s.get("text").unwrap().as_str().unwrap().to_owned(),
                words: vec![],
            }
        })
        .collect();
    let mut store = MemoryCheckpoints::new();
    let proposals = stages::propose_boundaries(&mut store, &lines, t(1_800_000)).unwrap();
    // Lines are kept in whole milliseconds (DIFFERENCES.md, P1-04 entry 5),
    // so 1.1.1's float drift (371.40999999999997) is gone from the evidence
    // times; to the millisecond, the proposals are 1.1.1's.
    assert_eq!(
        to_millis(&json::to_value(&proposals).unwrap()),
        to_millis(manifest.get("proposals").unwrap())
    );
    let record = store.record(keys::SERVICE_PROPOSALS).unwrap().unwrap();
    let golden = manifest
        .get("processing_records")
        .unwrap()
        .get("service/proposals")
        .unwrap();
    assert_eq!(
        record.get("inputs").unwrap().get("duration"),
        golden.get("inputs").unwrap().get("duration")
    );
    assert_eq!(
        record.get("inputs").unwrap().get("algorithm"),
        golden.get("inputs").unwrap().get("algorithm")
    );
    assert_eq!(
        record.get("data_fingerprint").unwrap().as_str().unwrap(),
        json::fingerprint(&json::to_value(&proposals).unwrap()).unwrap()
    );
    // A shorter working audio is the authority: nothing ends after it.
    let short = stages::propose_boundaries(&mut store, &lines, t(1_700_000)).unwrap();
    assert!(short.iter().all(|p| p.end <= 1700.0));
}

#[test]
fn a_cancelled_run_stops_before_the_next_chunk() {
    let truth = Arc::new(Truth::of("service-a"));
    let audio = audio_of(&truth, true);
    let project = project();
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    let mut store = MemoryCheckpoints::new();
    let cancel = CancelFlag::new();
    let stop = cancel.clone();
    let progress: ss_pipeline::Progress = Arc::new(move |r: &ProgressReport| {
        if r.chunk == 2 {
            stop.cancel();
        }
    });
    let options = TranscribeOptions::default();
    let inputs = recognition_inputs(recognizer.model(), &options);
    let out = stages::transcribe_service(
        &mut store,
        &project.files,
        &audio,
        &mut window,
        Recognition {
            recognizer: &mut recognizer,
            options: &options,
            inputs,
        },
        None,
        &progress,
        &cancel,
    );
    assert!(matches!(out, Err(PipelineError::Cancelled)));
    assert_eq!(recognizer.call_count(), 2);
    let record = store.record(keys::SERVICE_CHUNKS).unwrap().unwrap();
    assert_eq!(record.get("chunks").unwrap().as_array().unwrap().len(), 2);
}

/// Every float rounded to the millisecond, for comparing times.
fn to_millis(value: &Value) -> Value {
    match value {
        Value::Float(f) => Value::Float((f * 1000.0).round() / 1000.0),
        Value::Array(items) => Value::Array(items.iter().map(to_millis).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k, to_millis(v))).collect()),
        other => other.clone(),
    }
}
