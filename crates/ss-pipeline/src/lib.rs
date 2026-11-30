//! Stages, checkpoints, job queue, chunking, structure, detector and Bible references.
//!
//! Part of Sermon Studio. See `docs/PLAN.md`, section 3.2, for what belongs here.
//!
//! - [`stages`]: recognising the service once, proposing boundaries, and
//!   the sermon transcript as the service's words inside its bounds.
//! - [`checkpoints`]: stage receipts in 1.1.1's shape, and where they are
//!   kept ([`checkpoints::CheckpointStore`]).
//! - [`chunks`]: durable recognition chunks, cut at silences and joined by
//!   word times, honouring 1.1.1 chunk records.
//! - [`queue`]: the job queue (start, pause, resume, stop per recording,
//!   one recognition at a time) and the job that processes a recording.
//! - [`bibleref`]: Bible references in a line of text.
//! - [`detector`]: spoken cues and sermon boundary proposals.
//! - [`structure`]: section labels for each 30 seconds of a service.
#![forbid(unsafe_code)]

pub mod bibleref;
pub mod checkpoints;
pub mod chunks;
pub mod detector;
pub mod heard;
pub mod queue;
pub mod stages;
pub mod structure;

mod pytext;

pub use checkpoints::{CheckpointStore, MemoryCheckpoints, StoreCheckpoints};
pub use stages::{PipelineError, Progress, ProgressReport};
