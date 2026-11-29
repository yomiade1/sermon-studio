//! Sermon Studio 1.1.1 data: reading it exactly, importing it, and writing
//! it back in the legacy shape.
//!
//! - [`import`]: [`crate::Store::import_legacy`] and its report.
//! - [`project`]: a `job_manifest.json` as version 3 rows, and back.
//! - [`settings`]: `settings.json` as rows, and back.
//! - [`shape`]: how members with no column are kept.

pub mod import;
pub mod project;
pub mod settings;
pub mod shape;

pub use import::{ImportReport, Kept, LegacySource, Level, Notice};
