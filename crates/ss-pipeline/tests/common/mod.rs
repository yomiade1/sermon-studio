//! Test helpers: a scripted recognizer that "hears" the golden fixtures'
//! stored lines with word times, audio that tells it which window it was
//! given, and a checkpoint store that fails on purpose.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ss_core::Millis;
use ss_core::json::{self, Value};
use ss_pipeline::chunks::Span;
use ss_pipeline::stages::AudioSource;
use ss_pipeline::{CheckpointStore, MemoryCheckpoints, PipelineError};
use ss_speech::models::{PinnedModel, TINY_EN_Q5_1};
use ss_speech::{
    CancelFlag, Device, LoadOptions, Progress, Recognizer, SampleRange, Segment, SpeechError,
    TranscribeOptions, Transcript, Word,
};

pub const FIXTURES: [&str; 4] = ["service-a", "service-b", "short-clip", "speech-clip"];

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

pub fn read_json(relative: &str) -> Value {
    json::parse_slice(&std::fs::read(fixtures().join(relative)).unwrap()).unwrap()
}

pub fn t(ms: i64) -> Millis {
    Millis::from_millis(ms)
}

/// Python's `str.split()` for the fixtures' text (ASCII spaces only).
fn split(text: &str) -> Vec<&str> {
    text.split_whitespace().collect()
}

/// What was "said" in a fixture: every word of its stored lines, spread
/// evenly over its line, each taking 80% of its share (at most 0.6 s) so
/// there is a short pause between words and a longer one between lines.
#[derive(Debug, Clone)]
pub struct Truth {
    pub words: Vec<Word>,
    pub duration: Millis,
}

impl Truth {
    pub fn of(fixture: &str) -> Self {
        let lines = read_json(&format!("media/{fixture}.segments.json"));
        let probe = read_json(&format!("golden/{fixture}/probe.json"));
        let seconds = probe.get("job_duration").unwrap().as_f64().unwrap();
        let mut words = Vec::new();
        for line in lines.as_array().unwrap() {
            let start =
                Millis::from_secs_f64(line.get("start").unwrap().as_f64().unwrap()).unwrap();
            let end = Millis::from_secs_f64(line.get("end").unwrap().as_f64().unwrap()).unwrap();
            let text = line.get("text").unwrap().as_str().unwrap();
            let parts = split(text);
            let n = i64::try_from(parts.len()).unwrap();
            let share = (end.as_millis() - start.as_millis()) / n.max(1);
            for (i, part) in parts.iter().enumerate() {
                let i = i64::try_from(i).unwrap();
                let at = start.as_millis() + i * share;
                words.push(Word {
                    start: t(at),
                    // Spoken words are short, whatever the line's length.
                    end: t(at + (share * 8 / 10).min(600)),
                    text: format!(" {part}"),
                    probability: 0.9,
                });
            }
        }
        Self {
            words,
            duration: Millis::from_secs_f64(seconds).unwrap(),
        }
    }

    pub fn texts(&self) -> Vec<&str> {
        self.words.iter().map(|w| w.text.as_str()).collect()
    }

    /// Peaks at 10 a second: loud while a word is spoken, quiet between.
    pub fn peaks(&self) -> Vec<f32> {
        let bins = usize::try_from(self.duration.as_millis() / 100 + 1).unwrap();
        let mut peaks = vec![0.01_f32; bins];
        for w in &self.words {
            let a = usize::try_from(w.start.as_millis() / 100).unwrap();
            let b = usize::try_from(w.end.as_millis() / 100).unwrap();
            for p in peaks.iter_mut().take(b + 1).skip(a) {
                *p = 0.6;
            }
        }
        peaks
    }
}

fn splitmix(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A number from -`limit` to `limit`.
fn jitter(seed: &mut u64, limit: i64) -> i64 {
    if limit == 0 {
        return 0;
    }
    let span = u64::try_from(2 * limit + 1).unwrap();
    i64::try_from(splitmix(seed) % span).unwrap() - limit
}

/// The window the pipeline last asked the audio for.
pub type WindowCell = Arc<Mutex<Option<Span>>>;

/// Audio that only remembers which window was read.
#[derive(Debug, Clone)]
pub struct WindowAudio {
    pub window: WindowCell,
}

impl WindowAudio {
    pub fn new() -> Self {
        Self {
            window: Arc::new(Mutex::new(None)),
        }
    }
}

impl AudioSource for WindowAudio {
    fn samples(&mut self, start: Millis, end: Millis) -> Result<Vec<f32>, PipelineError> {
        *self.window.lock().unwrap() = Some(Span::new(start, end));
        // The scripted recognizer does not listen; a few samples are enough.
        Ok(vec![0.0; 16])
    }
}

/// How far each chunk's hearing is off.
#[derive(Debug, Clone, Copy)]
pub struct Misalignment {
    /// Each word's start and end move by up to this much.
    pub word_ms: i64,
    /// Every word of a chunk moves by up to this much more, the same way.
    pub chunk_ms: i64,
    /// Lines are re-split at random, differently in every chunk.
    pub resplit: bool,
}

impl Misalignment {
    pub const NONE: Self = Self {
        word_ms: 0,
        chunk_ms: 0,
        resplit: false,
    };
    pub const ROUGH: Self = Self {
        word_ms: 15,
        chunk_ms: 25,
        resplit: true,
    };
}

/// A recognizer that hears the truth inside the window it is given,
/// slightly off, the way an engine does: words cut by the window's edge
/// are garbled, times move, and lines split differently in every chunk.
pub struct ScriptedRecognizer {
    truth: Arc<Truth>,
    window: WindowCell,
    pub misalignment: Misalignment,
    /// Windows recognised, in order.
    pub calls: Arc<Mutex<Vec<Span>>>,
    /// Fail on this call (1-based), as if the process were killed.
    pub fail_on_call: Option<usize>,
    /// Wait this long per chunk (for the real-process kill test).
    pub delay: Duration,
    /// Append each window to this file before recognising it.
    pub log: Option<PathBuf>,
    device: Device,
}

impl ScriptedRecognizer {
    pub fn new(truth: Arc<Truth>, audio: &WindowAudio) -> Self {
        Self {
            truth,
            window: Arc::clone(&audio.window),
            misalignment: Misalignment::ROUGH,
            calls: Arc::new(Mutex::new(Vec::new())),
            fail_on_call: None,
            delay: Duration::ZERO,
            log: None,
            device: Device::Cpu { threads: 1 },
        }
    }

    pub fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl Recognizer for ScriptedRecognizer {
    fn load(_: &LoadOptions) -> Result<Self, SpeechError> {
        Err(SpeechError::LoadFailed("scripted".into()))
    }

    fn transcribe(
        &mut self,
        _audio: &[f32],
        _range: SampleRange,
        _options: &TranscribeOptions,
        cancel: &CancelFlag,
        progress: &Progress,
    ) -> Result<Transcript, SpeechError> {
        let window = self.window.lock().unwrap().expect("audio read first");
        if let Some(log) = &self.log {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)
                .unwrap();
            writeln!(
                file,
                "{} {}",
                window.start.as_millis(),
                window.end.as_millis()
            )
            .unwrap();
            file.sync_all().unwrap();
        }
        let call = {
            let mut calls = self.calls.lock().unwrap();
            calls.push(window);
            calls.len()
        };
        progress(0.5);
        if !self.delay.is_zero() {
            std::thread::sleep(self.delay);
        }
        if self.fail_on_call == Some(call) {
            return Err(SpeechError::EngineFailed("killed on purpose".into()));
        }
        if cancel.is_cancelled() {
            return Err(SpeechError::Cancelled);
        }
        let seed0 = u64::try_from(window.start.as_millis()).unwrap() ^ 0x5eed;
        let mut seed = seed0;
        let m = self.misalignment;
        let shift = jitter(&mut seed, m.chunk_ms);
        let mut heard: Vec<Word> = Vec::new();
        for w in &self.truth.words {
            if w.end <= window.start || w.start >= window.end {
                continue;
            }
            if w.start < window.start || w.end > window.end {
                // Cut by the window's edge: the engine hears a fragment.
                heard.push(Word {
                    start: w.start.max(window.start),
                    end: w.end.min(window.end),
                    text: " ~".to_owned(),
                    probability: 0.2,
                });
                continue;
            }
            let start = w.start.as_millis() + shift + jitter(&mut seed, m.word_ms);
            let end = w.end.as_millis() + shift + jitter(&mut seed, m.word_ms);
            heard.push(Word {
                start: t(start.max(window.start.as_millis())),
                end: t(end.max(start).min(window.end.as_millis())),
                ..w.clone()
            });
        }
        // Times are from the start of the audio given, as an engine gives them.
        let rel = |x: Millis| x.saturating_sub(window.start);
        let mut segments: Vec<Segment> = Vec::new();
        let mut current: Vec<Word> = Vec::new();
        let mut limit = 0_u64;
        let mut previous_end: Option<Millis> = None;
        for word in heard {
            let new_line = if m.resplit {
                current.len() as u64 >= limit
            } else {
                previous_end.is_some_and(|e| word.start.as_millis() - e.as_millis() >= 300)
            };
            if new_line && !current.is_empty() {
                segments.push(segment_of(std::mem::take(&mut current)));
                limit = 2 + splitmix(&mut seed) % 11;
            }
            if limit == 0 {
                limit = 2 + splitmix(&mut seed) % 11;
            }
            previous_end = Some(word.end);
            current.push(Word {
                start: rel(word.start),
                end: rel(word.end),
                ..word
            });
        }
        if !current.is_empty() {
            segments.push(segment_of(current));
        }
        progress(1.0);
        Ok(Transcript { segments })
    }

    fn device(&self) -> &Device {
        &self.device
    }

    fn model(&self) -> &'static PinnedModel {
        &TINY_EN_Q5_1
    }
}

fn segment_of(words: Vec<Word>) -> Segment {
    Segment {
        start: words[0].start,
        end: words[words.len() - 1].end,
        text: words.iter().map(|w| w.text.as_str()).collect(),
        words,
    }
}

/// A checkpoint store that fails one save, as if the process were killed
/// just before (`after == false`) or just after (`after == true`) it.
#[derive(Debug, Default)]
pub struct FailingStore {
    pub inner: MemoryCheckpoints,
    pub fail_at: Option<usize>,
    pub after: bool,
    pub saves: usize,
}

impl CheckpointStore for FailingStore {
    fn record(&self, key: &str) -> Result<Option<Value>, PipelineError> {
        self.inner.record(key)
    }

    fn save(&mut self, key: &str, record: &Value) -> Result<(), PipelineError> {
        self.saves += 1;
        if self.fail_at == Some(self.saves) {
            if self.after {
                self.inner.save(key, record)?;
            }
            return Err(PipelineError::Store("killed on purpose".into()));
        }
        self.inner.save(key, record)
    }
}

/// Every word of a transcript, in order.
pub fn words_of(segments: &[Segment]) -> Vec<Word> {
    segments
        .iter()
        .flat_map(|s| s.words.iter().cloned())
        .collect()
}

pub fn texts_of(words: &[Word]) -> Vec<&str> {
    words.iter().map(|w| w.text.as_str()).collect()
}
