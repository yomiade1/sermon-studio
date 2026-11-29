//! The [`Recognizer`] trait and the types it speaks in.
//!
//! The pipeline decodes a recording to 16 kHz mono samples (through FFmpeg in
//! `ss-media`), loads one recognizer and keeps it loaded, and asks it for one
//! [`SampleRange`] at a time: a chunk that it can checkpoint. The recognizer
//! returns every word with its start, end and probability, so chunk joins can
//! be merged by word times and unsure words can be marked. Recognition never
//! goes online; a recognizer only ever reads a hash-checked local model.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use ss_core::Millis;

use crate::error::SpeechError;
use crate::models::PinnedModel;

/// Samples per second of the audio every recognizer takes: mono, `f32`,
/// -1.0 to 1.0.
pub const SAMPLE_RATE: u32 = 16_000;

/// Samples in one millisecond at [`SAMPLE_RATE`].
const SAMPLES_PER_MS: usize = (SAMPLE_RATE / 1000) as usize;

/// A part of the decoded audio, in samples from the start of the slice given
/// to [`Recognizer::transcribe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleRange {
    pub start: usize,
    pub end: usize,
}

impl SampleRange {
    /// The range between two times, in whole milliseconds.
    pub fn from_millis(start: Millis, end: Millis) -> Self {
        let to_samples = |t: Millis| usize::try_from(t.as_millis()).unwrap_or(0) * SAMPLES_PER_MS;
        Self {
            start: to_samples(start),
            end: to_samples(end),
        }
    }

    /// The time of the range's first sample.
    pub fn start_time(&self) -> Millis {
        samples_to_millis(self.start)
    }

    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The time of a sample offset, rounded down to the millisecond.
pub fn samples_to_millis(samples: usize) -> Millis {
    Millis::from_millis(i64::try_from(samples / SAMPLES_PER_MS).unwrap_or(i64::MAX))
}

/// One recognised word. Times are from the start of the audio slice, not of
/// the range, so words from different chunks can be compared directly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub start: Millis,
    pub end: Millis,
    /// The word as recognised, with its leading space and any punctuation the
    /// engine attached (" Lord,").
    pub text: String,
    /// The engine's confidence, 0 to 1: the mean of the word's token
    /// probabilities.
    pub probability: f32,
}

/// A run of words the engine produced together: a line of speech.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start: Millis,
    pub end: Millis,
    /// The text as the engine gave it, with a leading space, as 1.1.1 stores it.
    pub text: String,
    pub words: Vec<Word>,
}

/// What a recognizer heard in one range.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Transcript {
    pub segments: Vec<Segment>,
}

impl Transcript {
    pub fn words(&self) -> impl Iterator<Item = &Word> {
        self.segments.iter().flat_map(|s| s.words.iter())
    }
}

/// Where recognition runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Device {
    /// The processor, with this many threads.
    Cpu { threads: usize },
    /// A graphics card through the named backend ("vulkan", "cuda").
    Gpu { backend: String, index: usize },
}

/// What a recognizer should try to use. A request for a graphics card falls
/// back to the processor when none can be used; [`Recognizer::device`] says
/// what was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DevicePreference {
    #[default]
    Auto,
    Cpu,
}

/// How to load a recognizer.
#[derive(Debug, Clone)]
pub struct LoadOptions {
    /// The model file. It is hash-checked against [`LoadOptions::model`]
    /// before it is used.
    pub model_path: std::path::PathBuf,
    /// Which pinned model the file must be.
    pub model: &'static PinnedModel,
    /// An optional voice-activity model, also hash-checked. With one, only
    /// the parts with speech are recognised, as 1.1.1 does.
    pub vad: Option<(std::path::PathBuf, &'static PinnedModel)>,
    pub device: DevicePreference,
    /// Threads for the processor. PLAN section 3.3: at most cores minus one.
    pub threads: usize,
    /// Use the engine's fused attention kernels where it has them. Faster;
    /// the words can differ slightly from the plain kernels.
    pub flash_attention: bool,
}

/// How to recognise one range. The defaults are the 1.1.1 settings:
/// English, beam search with 5 beams.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscribeOptions {
    /// An ISO 639-1 code. 1.1.1 only recognises English.
    pub language: String,
    pub beam_size: u8,
    /// Words to steer spelling (the vocabulary list), as 1.1.1's
    /// `initial_prompt`.
    pub initial_prompt: Option<String>,
    /// Carry the text of the previous range into this one, as one long
    /// recognition would.
    pub carry_context: bool,
}

impl Default for TranscribeOptions {
    fn default() -> Self {
        Self {
            language: "en".to_owned(),
            beam_size: 5,
            initial_prompt: None,
            carry_context: true,
        }
    }
}

/// A flag another thread sets to stop recognition at the next checkpoint the
/// engine offers. Cheap to clone; all clones share the flag.
#[derive(Debug, Clone, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Where a recognizer reports progress: the fraction of the range done, from
/// 0 to 1. It is called on the recognition thread, so it must be quick: send
/// the value to a channel or store it in an atomic.
pub type Progress = Arc<dyn Fn(f32) + Send + Sync>;

/// A [`Progress`] that ignores every report.
pub fn no_progress() -> Progress {
    Arc::new(|_| {})
}

/// A loaded speech engine. It stays loaded between ranges and recordings.
pub trait Recognizer: Send {
    /// Check the model files against their pinned hashes and load them.
    fn load(options: &LoadOptions) -> Result<Self, SpeechError>
    where
        Self: Sized;

    /// Recognise `range` of `audio` (16 kHz mono). Word and segment times are
    /// from the start of `audio`. `progress` gets the fraction of the range
    /// done. Returns
    /// [`SpeechError::Cancelled`] soon after `cancel` is set.
    fn transcribe(
        &mut self,
        audio: &[f32],
        range: SampleRange,
        options: &TranscribeOptions,
        cancel: &CancelFlag,
        progress: &Progress,
    ) -> Result<Transcript, SpeechError>;

    /// Where recognition is running.
    fn device(&self) -> &Device;

    /// The model that is loaded.
    fn model(&self) -> &'static PinnedModel;
}
