//! FFmpeg child process, peaks and the hash cache.
//!
//! Part of Sermon Studio. See `docs/PLAN.md`, section 3.2, for what belongs here.
//!
//! - [`ffmpeg`]: the bundled FFmpeg, hash-checked before every run, restricted
//!   to local files of the accepted kinds, contained so it never outlives the
//!   app, and stoppable at any moment (P2-01).
//! - [`decode`]: the working audio, `full_service.mp3`, its peaks and the
//!   original's SHA-256 in one streaming pass, and samples for the speech
//!   engine (P2-02).
//! - [`master`]: the sermon's sound for a package: `sermon.wav`,
//!   `untreated.wav` and the podcast `sermon.mp3`, cut from the original on
//!   the pinned stream and timeline, optionally improved, and Compare before
//!   and after (P4-03).
//! - [`peaks`]: waveform peaks at several zoom levels, and 1.1.1's
//!   `waveform_peaks.npy`.
//! - [`hash`]: file checksums and the hash-cache interface.
#![forbid(unsafe_code)]

pub mod decode;
pub mod ffmpeg;
pub mod hash;
pub mod master;
pub mod peaks;

pub use decode::{SampleSink, WorkingAudio, WorkingAudioPaths};
pub use ffmpeg::{Cancel, Ffmpeg, MediaError, MediaInfo, Watchdog};
pub use hash::{FileIdentity, HashCache, MemoryHashCache, NoHashCache};
