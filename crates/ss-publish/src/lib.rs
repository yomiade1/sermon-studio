//! Text, caption, Word and PDF exports, publication packages, presets and WordPress.
//!
//! Part of Sermon Studio. See `docs/PLAN.md`, section 3.2, for what belongs here.
#![forbid(unsafe_code)]

// P4-01: text and caption exports.
pub mod srt;
pub mod text;
pub mod vtt;

pub use text::{CaptionOptions, CaptionSplit, ExportError, TimedLine};

// P4-02 Word and PDF.
pub mod docx;
pub mod pdf;
