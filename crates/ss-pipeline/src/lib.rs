//! Stages, checkpoints, job queue, chunking, structure, detector and Bible references.
//!
//! Part of Sermon Studio. See `docs/PLAN.md`, section 3.2, for what belongs here.
//!
//! - [`bibleref`]: Bible references in a line of text.
//! - [`detector`]: spoken cues and sermon boundary proposals.
//! - [`structure`]: section labels for each 30 seconds of a service.
#![forbid(unsafe_code)]

pub mod bibleref;
pub mod detector;
pub mod structure;

mod pytext;
