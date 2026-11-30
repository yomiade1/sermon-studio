//! Domain types, ids, time, canonical JSON, fingerprints and errors.
//!
//! Part of Sermon Studio. See `docs/PLAN.md`, section 3.2, for what belongs
//! here. This crate depends on no other Sermon Studio crate.
//!
//! - [`json`]: reading 1.1.1 JSON exactly, canonical JSON and fingerprints.
//! - [`time`]: [`time::Millis`] and the 1.1.1 time parsing and formatting.
//! - [`names`]: safe file and folder names.
//! - [`atomic`]: atomic file writes that wait out busy files.
//! - [`guess`]: a new recording's title and date, read from its file name.
//! - [`ids`], [`stage`], [`metadata`]: project and cut ids, stages, details.
//! - [`Error`]: any of the above errors.
#![forbid(unsafe_code)]

pub mod atomic;
mod bignat;
mod error;
pub mod guess;
pub mod ids;
pub mod json;
pub mod metadata;
pub mod names;
pub mod stage;
pub mod time;

pub use error::{Error, Result};
pub use ids::{CutId, ProjectId};
pub use metadata::SermonMetadata;
pub use stage::Stage;
pub use time::Millis;
