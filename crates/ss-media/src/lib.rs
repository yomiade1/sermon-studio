//! FFmpeg child process, peaks and the hash cache.
//!
//! Part of Sermon Studio. See `docs/PLAN.md`, section 3.2, for what belongs here.
//!
//! - [`ffmpeg`]: the bundled FFmpeg, hash-checked before every run, restricted
//!   to local files of the accepted kinds, contained so it never outlives the
//!   app, and stoppable at any moment (P2-01).
//! - [`hash`]: file checksums and the hash-cache interface.
#![forbid(unsafe_code)]

pub mod ffmpeg;
pub mod hash;

pub use ffmpeg::{Cancel, Ffmpeg, MediaError, MediaInfo, Watchdog};
pub use hash::{FileIdentity, HashCache, MemoryHashCache, NoHashCache};
