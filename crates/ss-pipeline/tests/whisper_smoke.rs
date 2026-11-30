//! Pipeline smoke test with the real engine: whisper.cpp recognises
//! `fixtures/media/speech-clip.flac` through the service stage, the words
//! have times inside the recording, the chunk is saved with them, a second
//! run recognises nothing, and the sermon is the service's words.
//!
//! Needs the `whisper` feature and `SS_SPEECH_SMOKE_MODEL` pointing at
//! `ggml-tiny.en-q5_1.bin` (see `crates/ss-speech/tests/smoke.sh`). Skipped
//! without it, unless `SS_SPEECH_SMOKE_REQUIRED` is set.
#![cfg(feature = "whisper")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ss_core::Millis;
use ss_pipeline::stages::{
    self, CutInput, MemoryAudio, ProjectFiles, Recognition, SermonOutcome, ServiceAudio, keys,
    no_progress, recognition_inputs,
};
use ss_pipeline::{CheckpointStore, MemoryCheckpoints};
use ss_speech::models::TINY_EN_Q5_1;
use ss_speech::{
    CancelFlag, DevicePreference, LoadOptions, Recognizer, TranscribeOptions, WhisperRecognizer,
};

fn media() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/media")
}

fn model() -> Option<PathBuf> {
    match std::env::var_os("SS_SPEECH_SMOKE_MODEL") {
        Some(path) => Some(path.into()),
        None => {
            assert!(
                std::env::var_os("SS_SPEECH_SMOKE_REQUIRED").is_none(),
                "SS_SPEECH_SMOKE_MODEL must be set"
            );
            eprintln!("skipped: set SS_SPEECH_SMOKE_MODEL to run");
            None
        }
    }
}

fn clip() -> Vec<f32> {
    let mut reader = claxon::FlacReader::open(media().join("speech-clip.flac")).unwrap();
    reader
        .samples()
        .map(|s| s.unwrap() as f32 / 32768.0)
        .collect()
}

#[test]
fn the_real_engine_runs_through_the_service_and_sermon_stages() {
    let Some(model) = model() else {
        return;
    };
    let mut recognizer = WhisperRecognizer::load(&LoadOptions {
        model_path: model,
        model: &TINY_EN_Q5_1,
        vad: None,
        device: DevicePreference::Cpu,
        threads: 2,
        flash_attention: false,
    })
    .unwrap();
    let samples = clip();
    let duration = Millis::from_millis(i64::try_from(samples.len() / 16).unwrap());
    let audio = ServiceAudio {
        sha256: "c".repeat(64),
        duration,
        peaks: Vec::new(),
    };
    let dir = tempfile::tempdir().unwrap();
    let files = ProjectFiles {
        folder: dir.path().to_owned(),
        source: media().join("speech-clip.flac"),
    };
    let options = TranscribeOptions::default();
    let mut store = MemoryCheckpoints::new();
    let mut source = MemoryAudio(samples);
    for round in 0..2 {
        let inputs = recognition_inputs(recognizer.model(), &options);
        let out = stages::transcribe_service(
            &mut store,
            &files,
            &audio,
            &mut source,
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
        assert_eq!(out.recognised, if round == 0 { 1 } else { 0 });
        let words: Vec<_> = out.segments.iter().flat_map(|s| &s.words).collect();
        assert!(words.len() >= 5, "{:?}", out.segments);
        assert!(words.iter().all(|w| w.start <= w.end && w.end <= duration));
    }
    let record = store.record(keys::SERVICE_CHUNKS).unwrap().unwrap();
    assert_eq!(record.get("chunks").unwrap().as_array().unwrap().len(), 1);

    let inputs = recognition_inputs(recognizer.model(), &options);
    let sermon = stages::sermon_transcript(
        &mut store,
        &CutInput {
            id: "cut_1".into(),
            start: Millis::ZERO,
            end: duration,
            human_edited: false,
            text_bounds: None,
        },
        &audio,
        &mut source,
        Recognition {
            recognizer: &mut recognizer,
            options: &options,
            inputs,
        },
        &no_progress(),
        &CancelFlag::new(),
    )
    .unwrap();
    let SermonOutcome::New(sermon) = sermon else {
        panic!("kept")
    };
    assert!(sermon.sliced);
    assert!(!sermon.segments.is_empty());
}
