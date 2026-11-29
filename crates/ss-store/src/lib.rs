//! SQLite schema version 3, migrations, row-level saves, change log and legacy import.
//!
//! Part of Sermon Studio. See `docs/PLAN.md`, sections 3.3 and 3.4.
#![forbid(unsafe_code)]

mod error;
pub mod legacy;
pub mod schema;

pub use error::{Result, StoreError};
pub use schema::SCHEMA_VERSION;
