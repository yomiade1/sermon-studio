//! One error type for callers that handle any core error the same way.
//! Each module also has its own error type; their messages are written for
//! volunteers and leave out paths.

use crate::atomic::WriteError;
use crate::ids::IdError;
use crate::json::JsonError;
use crate::metadata::MetadataError;
use crate::stage::UnknownStage;
use crate::time::TimeError;

/// Any error from `ss-core`.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Json(#[from] JsonError),
    #[error(transparent)]
    Time(#[from] TimeError),
    #[error(transparent)]
    Write(#[from] WriteError),
    #[error(transparent)]
    Id(#[from] IdError),
    #[error(transparent)]
    Metadata(#[from] MetadataError),
    #[error(transparent)]
    Stage(#[from] UnknownStage),
}

/// A result with [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_pass_through() {
        let error = Error::from(TimeError::Negative);
        assert_eq!(error.to_string(), "Times cannot be negative");
        let error = Error::from(JsonError::NotFinite);
        assert!(error.to_string().contains("not a real number"));
    }
}
