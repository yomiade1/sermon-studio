//! Speech smoke test: the chosen engine recognises `fixtures/media/speech-clip.flac`,
//! a changed model is refused, the engine falls back to the processor when a
//! (pretend) graphics card fails, the language option and vocabulary hints
//! reach the engine, and one model stays loaded for every job.
//!
//! Needs the `whisper` feature and two model files, pointed to by:
//!
//! - `SS_SPEECH_SMOKE_MODEL`: `ggml-tiny.en-q5_1.bin` (32 MB)
//! - `SS_SPEECH_SMOKE_VAD`: `ggml-silero-v6.2.0.bin` (0.9 MB)
//!
//! CI downloads and caches them (see `.github/workflows/ci.yml`). Without the
//! variables the tests are skipped, unless `SS_SPEECH_SMOKE_REQUIRED` is set,
//! as it is in CI, where a missing model fails the run.
#![cfg(feature = "whisper")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ss_core::Millis;
use ss_speech::models::{SILERO_V6_2_0, TINY_EN_Q5_1};
use ss_speech::{
    CancelFlag, Device, DeviceFallback, DevicePreference, Engine, EngineFactory, LoadOptions,
    ModelCache, Recognizer, SampleRange, SpeechError, TranscribeOptions, WhisperEngine,
    WhisperFactory, WhisperRecognizer, no_progress,
};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/media")
}

/// The model paths, or None to skip.
fn models() -> Option<(PathBuf, PathBuf)> {
    let model = std::env::var_os("SS_SPEECH_SMOKE_MODEL");
    let vad = std::env::var_os("SS_SPEECH_SMOKE_VAD");
    match (model, vad) {
        (Some(m), Some(v)) => Some((m.into(), v.into())),
        _ => {
            assert!(
                std::env::var_os("SS_SPEECH_SMOKE_REQUIRED").is_none(),
                "SS_SPEECH_SMOKE_MODEL and SS_SPEECH_SMOKE_VAD must be set"
            );
            eprintln!("skipped: set SS_SPEECH_SMOKE_MODEL and SS_SPEECH_SMOKE_VAD to run");
            None
        }
    }
}

fn options(model: &Path, vad: Option<&Path>) -> LoadOptions {
    LoadOptions {
        model_path: model.to_owned(),
        model: &TINY_EN_Q5_1,
        vad: vad.map(|v| (v.to_owned(), &SILERO_V6_2_0)),
        device: DevicePreference::Cpu,
        threads: 2,
        flash_attention: false,
    }
}

fn load(model: &Path, vad: Option<&Path>) -> Result<WhisperRecognizer, SpeechError> {
    WhisperRecognizer::load(&options(model, vad))
}

/// The clip as 16 kHz mono samples.
fn clip() -> Vec<f32> {
    let mut reader = claxon::FlacReader::open(fixtures().join("speech-clip.flac")).unwrap();
    let info = reader.streaminfo();
    assert_eq!(
        (info.sample_rate, info.channels, info.bits_per_sample),
        (16_000, 1, 16)
    );
    reader
        .samples()
        .map(|s| s.unwrap() as f32 / 32768.0)
        .collect()
}

/// Lower case, letters and digits only, small numbers as words.
fn normalise(text: &str) -> Vec<String> {
    const NUMBERS: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    text.split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .map(|w| {
            w.parse::<usize>()
                .ok()
                .and_then(|n| NUMBERS.get(n))
                .map_or(w, |n| (*n).to_owned())
        })
        .collect()
}

/// Word-level edit distance.
fn distance(a: &[String], b: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (prev + usize::from(x != y))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

#[test]
fn the_clip_is_recognised_with_word_times_and_probabilities() {
    let Some((model, vad)) = models() else { return };
    let audio = clip();
    let expected: Vec<serde_json::Value> = serde_json::from_str(
        &std::fs::read_to_string(fixtures().join("speech-clip.segments.json")).unwrap(),
    )
    .unwrap();
    let expected_text: String = expected
        .iter()
        .map(|s| s["text"].as_str().unwrap())
        .collect();
    let expected_words = normalise(&expected_text);

    let mut recognizer = load(&model, Some(&vad)).unwrap();
    assert_eq!(recognizer.model().id, "ggml-tiny.en-q5_1");
    assert!(matches!(
        recognizer.device(),
        ss_speech::Device::Cpu { threads } if *threads == ss_speech::threads::cap_threads(2)
    ));

    let transcript = recognizer
        .transcribe(
            &audio,
            SampleRange {
                start: 0,
                end: audio.len(),
            },
            &TranscribeOptions::default(),
            &CancelFlag::new(),
            &no_progress(),
        )
        .unwrap();
    let heard: String = transcript
        .segments
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    let heard_words = normalise(&heard);
    let errors = distance(&expected_words, &heard_words);
    eprintln!(
        "heard: {heard:?} ({errors} word errors of {})",
        expected_words.len()
    );
    // 14 words; the tiny model may miss at most two.
    assert!(errors <= 2, "heard {heard:?}, expected {expected_text:?}");

    let words: Vec<_> = transcript.words().collect();
    assert!(words.len() >= 10);
    let clip_end = Millis::from_millis(i64::try_from(audio.len() / 16).unwrap());
    for pair in words.windows(2) {
        assert!(pair[0].start <= pair[1].start, "{pair:?}");
    }
    for word in &words {
        assert!(word.start <= word.end && word.end <= clip_end, "{word:?}");
        assert!(
            word.probability > 0.0 && word.probability <= 1.0,
            "{word:?}"
        );
    }
    // Speech starts 0.5 s in and the second sentence 5.03 s in (the segment
    // file); voice-activity detection must not shift times.
    let first = words.first().unwrap();
    assert!((first.start.as_millis() - 500).abs() <= 400, "{first:?}");
    let pray = words
        .iter()
        .find(|w| normalise(&w.text) == ["pray"])
        .unwrap();
    assert!(
        pray.start.as_millis() > 5_030 && pray.start.as_millis() < 6_400,
        "{pray:?}"
    );
}

#[test]
fn a_range_is_recognised_in_recording_time() {
    let Some((model, vad)) = models() else { return };
    let audio = clip();
    let mut recognizer = load(&model, Some(&vad)).unwrap();
    // Only the second sentence, which starts at 5.03 s.
    let range = SampleRange::from_millis(Millis::from_millis(4_800), Millis::from_millis(6_900));
    let transcript = recognizer
        .transcribe(
            &audio,
            range,
            &TranscribeOptions::default(),
            &CancelFlag::new(),
            &no_progress(),
        )
        .unwrap();
    let heard: String = transcript
        .segments
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    assert_eq!(
        normalise(&heard),
        ["let", "us", "pray", "together"],
        "{heard:?}"
    );
    let first = transcript.words().next().unwrap();
    assert!(
        first.start.as_millis() >= 4_800 && first.start.as_millis() < 5_500,
        "{first:?}"
    );
}

#[test]
fn recognition_stops_when_cancelled() {
    let Some((model, _)) = models() else { return };
    let mut recognizer = load(&model, None).unwrap();
    let whole = |audio: &[f32]| SampleRange {
        start: 0,
        end: audio.len(),
    };

    // Cancelled before it starts.
    let audio = clip();
    let cancel = CancelFlag::new();
    cancel.cancel();
    let result = recognizer.transcribe(
        &audio,
        whole(&audio),
        &TranscribeOptions::default(),
        &cancel,
        &no_progress(),
    );
    assert!(matches!(result, Err(SpeechError::Cancelled)), "{result:?}");

    // Cancelled while it runs: about 42 s of audio is two 30 s windows, and
    // the first progress report cancels before the second window is encoded.
    let long: Vec<f32> = std::iter::repeat_n(clip(), 6).flatten().collect();
    let cancel = CancelFlag::new();
    let flag = cancel.clone();
    let progress: ss_speech::Progress = std::sync::Arc::new(move |_| flag.cancel());
    let result = recognizer.transcribe(
        &long,
        whole(&long),
        &TranscribeOptions::default(),
        &cancel,
        &progress,
    );
    assert!(matches!(result, Err(SpeechError::Cancelled)), "{result:?}");

    // And it still works afterwards.
    let result = recognizer.transcribe(
        &audio,
        whole(&audio),
        &TranscribeOptions::default(),
        &CancelFlag::new(),
        &no_progress(),
    );
    assert!(result.unwrap().words().count() >= 10);
}

#[test]
fn a_changed_model_file_is_refused_before_it_is_loaded() {
    let Some((model, _)) = models() else { return };
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("ggml-tiny.en-q5_1.bin");
    let mut bytes = std::fs::read(&model).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    std::fs::write(&copy, &bytes).unwrap();
    assert!(matches!(
        load(&copy, None),
        Err(SpeechError::ModelMismatch { .. })
    ));
    assert!(matches!(
        load(&dir.path().join("missing.bin"), None),
        Err(SpeechError::ModelMissing)
    ));

    // A changed voice-activity model too.
    let Some((model, vad)) = models() else { return };
    let vad_copy = dir.path().join("ggml-silero-v6.2.0.bin");
    let mut bytes = std::fs::read(&vad).unwrap();
    bytes[100] ^= 1;
    std::fs::write(&vad_copy, &bytes).unwrap();
    assert!(matches!(
        load(&model, Some(&vad_copy)),
        Err(SpeechError::ModelMismatch { .. })
    ));
}

/// A whisper.cpp factory with a pretend graphics card that fails, to check
/// the fall-back without a card. With `FAILS_TO_START` the card cannot start;
/// otherwise it starts (on the processor underneath) and its first range
/// fails, as a lost device would.
struct PretendCard<const FAILS_TO_START: bool>(WhisperFactory);

enum PretendEngine {
    Real(WhisperEngine),
    /// Started (and holding its memory), but every range fails.
    LosesDevice {
        _started: WhisperEngine,
    },
}

fn pretend() -> Device {
    Device::Gpu {
        backend: "pretend".to_owned(),
        index: 0,
    }
}

impl<const FAILS_TO_START: bool> EngineFactory for PretendCard<FAILS_TO_START> {
    type Engine = PretendEngine;
    fn new(options: &LoadOptions) -> Result<Self, SpeechError> {
        WhisperFactory::new(options).map(Self)
    }
    fn model(&self) -> &'static ss_speech::models::PinnedModel {
        self.0.model()
    }
    fn gpus(&mut self) -> Vec<Device> {
        vec![pretend()]
    }
    fn start(&mut self, device: &Device) -> Result<PretendEngine, SpeechError> {
        match device {
            Device::Gpu { .. } if FAILS_TO_START => Err(SpeechError::LoadFailed(
                "pretend card: out of memory".to_owned(),
            )),
            Device::Gpu { .. } => self
                .0
                .start(&Device::Cpu { threads: 1 })
                .map(|_started| PretendEngine::LosesDevice { _started }),
            Device::Cpu { .. } => self.0.start(device).map(PretendEngine::Real),
        }
    }
}

impl Engine for PretendEngine {
    fn transcribe(
        &mut self,
        audio: &[f32],
        range: SampleRange,
        options: &TranscribeOptions,
        cancel: &CancelFlag,
        progress: &ss_speech::Progress,
    ) -> Result<ss_speech::Transcript, SpeechError> {
        match self {
            Self::Real(engine) => engine.transcribe(audio, range, options, cancel, progress),
            Self::LosesDevice { .. } => Err(SpeechError::EngineFailed(
                "pretend card: device lost".to_owned(),
            )),
        }
    }
}

fn recognise_clip<R: Recognizer>(recognizer: &mut R) -> Vec<String> {
    let audio = clip();
    let transcript = recognizer
        .transcribe(
            &audio,
            SampleRange {
                start: 0,
                end: audio.len(),
            },
            &TranscribeOptions::default(),
            &CancelFlag::new(),
            &no_progress(),
        )
        .unwrap();
    let heard: String = transcript
        .segments
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    normalise(&heard)
}

#[test]
fn a_graphics_card_that_cannot_start_falls_back_to_the_processor() {
    let Some((model, vad)) = models() else { return };
    let mut options = options(&model, Some(&vad));
    options.device = DevicePreference::Auto;
    let mut recognizer = DeviceFallback::<PretendCard<true>>::load(&options).unwrap();
    assert!(matches!(recognizer.device(), Device::Cpu { .. }));
    let words = recognise_clip(&mut recognizer);
    assert!(words.len() >= 12, "{words:?}");
}

#[test]
fn a_graphics_card_that_fails_mid_run_falls_back_and_the_range_is_recognised() {
    let Some((model, vad)) = models() else { return };
    let mut options = options(&model, Some(&vad));
    options.device = DevicePreference::Auto;
    let mut recognizer = DeviceFallback::<PretendCard<false>>::load(&options).unwrap();
    assert_eq!(recognizer.device(), &pretend());
    let words = recognise_clip(&mut recognizer);
    assert!(words.len() >= 12, "{words:?}");
    assert!(matches!(recognizer.device(), Device::Cpu { .. }));
    // The processor is kept.
    assert!(recognise_clip(&mut recognizer).len() >= 12);
}

#[test]
fn the_language_option_is_checked() {
    let Some((model, _)) = models() else { return };
    let mut recognizer = load(&model, None).unwrap();
    let audio = clip();
    let range = SampleRange {
        start: 0,
        end: audio.len(),
    };
    // The English-only smoke model refuses French; nobody's model knows
    // "xx"; a NUL never reaches whisper-rs (which would panic).
    for language in ["fr", "xx", "e\0", "English"] {
        let options = TranscribeOptions {
            language: language.to_owned(),
            ..TranscribeOptions::default()
        };
        let result =
            recognizer.transcribe(&audio, range, &options, &CancelFlag::new(), &no_progress());
        assert!(
            matches!(result, Err(SpeechError::LanguageNotSupported(_))),
            "{language:?}: {result:?}"
        );
    }
}

#[test]
fn vocabulary_hints_reach_the_engine() {
    let Some((model, vad)) = models() else { return };
    let mut recognizer = load(&model, Some(&vad)).unwrap();
    let audio = clip();
    let prompt = ss_speech::hints::initial_prompt(["Melchizedek", "Habakkuk", "a\0b"]);
    assert_eq!(prompt.as_deref(), Some("Melchizedek, Habakkuk, a\0b"));
    let transcript = recognizer
        .transcribe(
            &audio,
            SampleRange {
                start: 0,
                end: audio.len(),
            },
            &TranscribeOptions {
                initial_prompt: prompt,
                ..TranscribeOptions::default()
            },
            &CancelFlag::new(),
            &no_progress(),
        )
        .unwrap();
    // The prompt steers spelling; it is not part of what was heard.
    let heard: String = transcript
        .segments
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    assert!(!heard.contains("Melchizedek"), "{heard:?}");
    assert!(transcript.words().count() >= 10);
}

#[test]
fn one_model_is_kept_loaded_for_every_job() {
    let Some((model, vad)) = models() else { return };
    let cache = std::sync::Arc::new(ModelCache::<WhisperRecognizer>::new());
    let options = options(&model, Some(&vad));
    let jobs: Vec<_> = (0..2)
        .map(|_| {
            let cache = cache.clone();
            let options = options.clone();
            ss_speech::threads::spawn_recognition_thread("ss-test-job", move || {
                cache.with(&options, recognise_clip).unwrap()
            })
            .unwrap()
        })
        .collect();
    for job in jobs {
        assert!(job.join().unwrap().len() >= 12);
    }
    let (pin, device) = cache.loaded().unwrap();
    assert_eq!(pin.id, TINY_EN_Q5_1.id);
    assert!(matches!(device, Device::Cpu { .. }));
}
