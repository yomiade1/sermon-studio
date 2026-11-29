//! The sermon transcript: the service's words inside the approved bounds,
//! recognition again only for chunks whose bounds moved past the
//! threshold, edited text never replaced, and 1.1.1 sermon chunks kept.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{ScriptedRecognizer, Truth, WindowAudio, read_json, t, texts_of, words_of};
use ss_core::Millis;
use ss_core::json::{Object, Value};
use ss_pipeline::chunks::Span;
use ss_pipeline::stages::{
    self, CutInput, ProjectFiles, Recognition, SermonOutcome, SermonTranscript, ServiceAudio, keys,
    no_progress, recognition_inputs,
};
use ss_pipeline::{CheckpointStore, MemoryCheckpoints, PipelineError};
use ss_speech::{CancelFlag, Recognizer, Segment, TranscribeOptions, Word};

const SERVICE_A_AUDIO: &str = "11d1588c04d35adfa4e637eb1de9804a559aaae01a9bd1e5c2f043fa57240a47";

fn audio(truth: &Truth) -> ServiceAudio {
    ServiceAudio {
        sha256: SERVICE_A_AUDIO.into(),
        duration: truth.duration,
        peaks: truth.peaks(),
    }
}

fn cut(start: i64, end: i64) -> CutInput {
    CutInput {
        id: "cut_1".into(),
        start: t(start),
        end: t(end),
        human_edited: false,
        text_bounds: None,
    }
}

fn sermon(
    store: &mut dyn CheckpointStore,
    cut: &CutInput,
    audio: &ServiceAudio,
    recognizer: &mut ScriptedRecognizer,
    window: &mut WindowAudio,
) -> Result<SermonOutcome, PipelineError> {
    let options = TranscribeOptions::default();
    let inputs = recognition_inputs(recognizer.model(), &options);
    stages::sermon_transcript(
        store,
        cut,
        audio,
        window,
        Recognition {
            recognizer,
            options: &options,
            inputs,
        },
        &no_progress(),
        &CancelFlag::new(),
    )
}

fn new(outcome: SermonOutcome) -> SermonTranscript {
    match outcome {
        SermonOutcome::New(t) => t,
        SermonOutcome::Kept => panic!("kept"),
    }
}

/// The true words inside `bounds` (by midpoint), moved to the cut start.
fn truth_inside(truth: &Truth, from: i64, to: i64) -> Vec<Word> {
    truth
        .words
        .iter()
        .filter(|w| (2 * from..2 * to).contains(&(w.start.as_millis() + w.end.as_millis())))
        .map(|w| Word {
            start: w.start.saturating_sub(t(from)),
            end: w.end.saturating_sub(t(from)),
            ..w.clone()
        })
        .collect()
}

fn assert_words(got: &[Segment], want: &[Word]) {
    let got = words_of(got);
    assert_eq!(texts_of(&got), texts_of(want));
    for (g, w) in got.iter().zip(want) {
        assert!(
            (g.start.as_millis() - w.start.as_millis()).abs() <= 40,
            "{g:?} {w:?}"
        );
    }
}

/// A store whose service was recognised by this build.
fn recognised_service(truth: &Arc<Truth>) -> MemoryCheckpoints {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("service.flac");
    std::fs::write(&source, b"original").unwrap();
    let files = ProjectFiles {
        folder: dir.path().to_owned(),
        source,
    };
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(truth), &window);
    let options = TranscribeOptions::default();
    let inputs = recognition_inputs(recognizer.model(), &options);
    let mut store = MemoryCheckpoints::new();
    stages::transcribe_service(
        &mut store,
        &files,
        &audio(truth),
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
    store
}

#[test]
fn the_sermon_is_the_service_words_inside_its_bounds() {
    let truth = Arc::new(Truth::of("service-a"));
    let mut store = recognised_service(&truth);
    let audio = audio(&truth);
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    for (start, end) in [
        (568_000, 1_791_600),
        (560_000, 1_795_000),
        (600_000, 1_200_000),
    ] {
        let out = new(sermon(
            &mut store,
            &cut(start, end),
            &audio,
            &mut recognizer,
            &mut window,
        )
        .unwrap());
        assert!(out.sliced);
        assert_eq!(out.recognised, 0);
        assert_words(&out.segments, &truth_inside(&truth, start, end));
        let record = store.record("cut_1/transcript").unwrap().unwrap();
        let inputs = record.get("inputs").unwrap();
        assert_eq!(
            inputs.get("algorithm").unwrap().as_str(),
            Some("sermon-slice-v1")
        );
        assert_eq!(
            inputs.get("start").unwrap().as_f64(),
            Some(t(start).as_secs_f64())
        );
    }
    // One pass over the service; no second pass for the sermon.
    assert_eq!(recognizer.call_count(), 0);
}

#[test]
fn edited_text_is_never_replaced() {
    let truth = Arc::new(Truth::of("service-a"));
    let mut store = recognised_service(&truth);
    let audio = audio(&truth);
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    new(sermon(
        &mut store,
        &cut(568_000, 1_791_600),
        &audio,
        &mut recognizer,
        &mut window,
    )
    .unwrap());
    let before = store.records().clone();

    let mut edited = cut(568_000, 1_791_600);
    edited.human_edited = true;
    let out = sermon(&mut store, &edited, &audio, &mut recognizer, &mut window).unwrap();
    assert_eq!(out, SermonOutcome::Kept);

    edited.end = t(1_700_000);
    let out = sermon(&mut store, &edited, &audio, &mut recognizer, &mut window);
    assert!(matches!(out, Err(PipelineError::EditedTextOtherBounds)));
    assert_eq!(
        out.unwrap_err().to_string(),
        "This section has edited text for other boundaries. Save a new section for the new boundaries; the edited text is kept."
    );

    // A 1.1.1 cut with edited text and no receipt: its audio bounds say
    // which bounds the text belongs to.
    let mut legacy = cut(568_000, 1_791_600);
    legacy.id = "cut_2".into();
    legacy.human_edited = true;
    legacy.text_bounds = Some((t(568_000), t(1_791_600)));
    assert_eq!(
        sermon(&mut store, &legacy, &audio, &mut recognizer, &mut window).unwrap(),
        SermonOutcome::Kept
    );
    assert_eq!(store.records(), &before);
    assert_eq!(recognizer.call_count(), 0);
}

/// The golden service-a receipts after 1.1.1 recognised the service, with
/// the cut's receipts left out or cut short.
fn legacy_records(cut_chunks: Option<usize>) -> MemoryCheckpoints {
    let manifest = read_json("golden/service-a/job_manifest/04-after-transcription.json");
    let mut records = Object::new();
    for (key, record) in manifest
        .get("processing_records")
        .unwrap()
        .as_object()
        .unwrap()
        .iter()
    {
        if key == "cut_1/chunks" {
            if let Some(keep) = cut_chunks {
                let mut record = record.as_object().unwrap().clone();
                let chunks = record.get("chunks").unwrap().as_array().unwrap()[..keep].to_vec();
                record.insert("chunks", Value::Array(chunks));
                records.insert(key, Value::Object(record));
            }
        } else if !key.starts_with("cut_1/") {
            records.insert(key, record.clone());
        }
    }
    MemoryCheckpoints::from_records(records)
}

#[test]
fn without_service_words_only_moved_chunks_are_recognised_again() {
    let truth = Arc::new(Truth::of("service-a"));
    let audio = audio(&truth);
    let mut store = legacy_records(None);
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);

    // 1.1.1 recognised the service without word times: the sermon is
    // recognised in chunks that follow the service's (568 to 900 s, then
    // every 300 s).
    let first = new(sermon(
        &mut store,
        &cut(568_000, 1_791_600),
        &audio,
        &mut recognizer,
        &mut window,
    )
    .unwrap());
    assert!(!first.sliced);
    assert_eq!(first.recognised, 4);
    assert_words(&first.segments, &truth_inside(&truth, 568_000, 1_791_600));
    let windows = recognizer.calls.lock().unwrap().clone();
    // Each heard five seconds either side, beyond the bounds too.
    assert_eq!(windows[0], Span::new(t(563_000), t(905_000)));
    assert_eq!(windows[3], Span::new(t(1_495_000), t(1_796_600)));

    let mut again = |start: i64, end: i64| {
        let before = recognizer.call_count();
        let out = new(sermon(
            &mut store,
            &cut(start, end),
            &audio,
            &mut recognizer,
            &mut window,
        )
        .unwrap());
        assert_words(&out.segments, &truth_inside(&truth, start, end));
        (out.recognised, recognizer.call_count() - before)
    };
    // The end moves out by five and a half seconds: past what the last
    // chunk heard, but within the threshold: nothing is recognised again.
    assert_eq!(again(568_000, 1_797_100), (0, 0));
    // The start moves in by two minutes: the first chunk's words are cut
    // to the new bounds.
    assert_eq!(again(688_000, 1_797_100), (0, 0));
    // The start moves out by more than a minute: only the new first chunk.
    assert_eq!(again(500_000, 1_797_100), (1, 1));
    // The end moves out by eight seconds: only the last chunk.
    assert_eq!(again(500_000, 1_799_600), (1, 1));
}

#[test]
fn finished_1_1_1_sermon_chunks_are_kept() {
    let truth = Arc::new(Truth::of("service-a"));
    let audio = audio(&truth);
    // 1.1.1 finished two of the sermon's five chunks before it stopped.
    let mut store = legacy_records(Some(2));
    let legacy_record = store.record("cut_1/chunks").unwrap().unwrap();
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    let mut input = cut(568_000, 1_791_600);
    input.text_bounds = Some((t(568_000), t(1_791_600)));
    let out = new(sermon(&mut store, &input, &audio, &mut recognizer, &mut window).unwrap());

    // Recognition went on from 1168 s (568 + 600), in the service's chunks.
    let windows = recognizer.calls.lock().unwrap().clone();
    assert_eq!(
        windows,
        [
            Span::new(t(1_163_000), t(1_505_000)),
            Span::new(t(1_495_000), t(1_796_600))
        ]
    );
    assert_eq!(out.recognised, 2);

    // The kept lines are 1.1.1's, as it stored them (times from the cut
    // start), and the words after them are neither lost nor doubled.
    let legacy_lines: Vec<&Value> = legacy_record
        .get("chunks")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c.get("segments").unwrap().as_array().unwrap())
        .collect();
    let kept: Vec<&Segment> = out.segments.iter().filter(|s| s.words.is_empty()).collect();
    assert_eq!(kept.len(), legacy_lines.len());
    for (got, want) in kept.iter().zip(&legacy_lines) {
        assert_eq!(got.text, want.get("text").unwrap().as_str().unwrap());
        assert_eq!(
            got.start,
            Millis::from_secs_f64(want.get("start").unwrap().as_f64().unwrap()).unwrap()
        );
    }
    let last_kept_end = kept.last().unwrap().end.as_millis() + 568_000;
    let join = last_kept_end.max(1_168_000);
    let after: Vec<Word> = words_of(&out.segments);
    assert_eq!(
        texts_of(&after),
        texts_of(&truth_inside(&truth, join, 1_791_600))
    );

    // The record now holds the kept 1.1.1 chunks and the new ones; a second
    // run recognises nothing.
    let record = store.record("cut_1/chunks").unwrap().unwrap();
    assert_eq!(
        record.get("algorithm").unwrap().as_str(),
        Some("word-time-join-v1")
    );
    assert_eq!(record.get("chunks").unwrap().as_array().unwrap().len(), 4);
    let calls = recognizer.call_count();
    let again = new(sermon(&mut store, &input, &audio, &mut recognizer, &mut window).unwrap());
    assert_eq!(again.recognised, 0);
    assert_eq!(recognizer.call_count(), calls);
    assert_eq!(again.segments, out.segments);
}

#[test]
fn bounds_outside_the_recording_are_refused() {
    let truth = Arc::new(Truth::of("service-a"));
    let audio = audio(&truth);
    let mut store = MemoryCheckpoints::new();
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    assert!(matches!(
        sermon(
            &mut store,
            &cut(0, 1_800_001),
            &audio,
            &mut recognizer,
            &mut window
        ),
        Err(PipelineError::BoundsOutside)
    ));
    assert!(matches!(
        sermon(
            &mut store,
            &cut(10, 10),
            &audio,
            &mut recognizer,
            &mut window
        ),
        Err(PipelineError::BoundsOutside)
    ));
    assert!(matches!(
        sermon(
            &mut store,
            &cut(0, 1_000),
            &audio,
            &mut recognizer,
            &mut window
        ),
        Err(PipelineError::ServiceNotRecognised)
    ));
    let _ = keys::SERVICE_CHUNKS;
}
