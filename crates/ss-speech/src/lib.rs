//! The Recognizer trait, speech engines and model verification.
//!
//! Part of Sermon Studio. See `docs/PLAN.md`, section 3.2, for what belongs
//! here, and `docs/reference/ENGINE_DECISION.md` for why the engine is
//! whisper.cpp.
//!
//! - [`Recognizer`]: load a model, recognise a range of samples with word
//!   times and probabilities, cancel, report the device.
//! - [`models`]: the model files the app accepts, pinned by SHA-256 and
//!   checked before every load.
//! - [`ModelCache`]: one model kept loaded for the session, shared by every
//!   recognition job.
//! - [`DeviceFallback`]: the graphics card when there is one, the processor
//!   when it cannot start or fails mid-run.
//! - [`pack`]: signed model packs, installed without going online.
//! - [`hints`]: the language option and vocabulary hints.
//! - [`threads`]: at most `cores − 1` threads, below normal priority.
//! - [`WhisperRecognizer`] (feature `whisper`): whisper.cpp through
//!   `whisper-rs`.
//!
//! Recognition never goes online. Nothing here downloads or opens a socket;
//! a model is a local file whose hash is compiled in.
#![forbid(unsafe_code)]

mod cache;
mod device;
mod error;
pub mod hints;
pub mod models;
pub mod pack;
mod recognizer;
pub mod speech_map;
pub mod threads;
#[cfg(feature = "whisper")]
mod whisper;
pub mod words;

pub use cache::ModelCache;
pub use device::{DeviceFallback, Engine, EngineFactory};
pub use error::SpeechError;
pub use recognizer::{
    CancelFlag, Device, DevicePreference, LoadOptions, Progress, Recognizer, SAMPLE_RATE,
    SampleRange, Segment, TranscribeOptions, Transcript, Word, no_progress, samples_to_millis,
};
#[cfg(feature = "whisper")]
pub use whisper::{WhisperEngine, WhisperFactory, WhisperRecognizer};
