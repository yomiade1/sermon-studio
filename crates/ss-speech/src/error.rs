//! Errors from loading a speech model and recognising speech.

/// Why a model could not be loaded or a range could not be recognised.
///
/// The messages are shown to volunteers, so they say what to do, not how the
/// engine works. Details for the log go through `tracing`.
#[derive(Debug, thiserror::Error)]
pub enum SpeechError {
    #[error("The speech model file is missing. Download the speech model again.")]
    ModelMissing,
    #[error("The speech model file could not be read. Check the disk, then try again.")]
    ModelUnreadable(#[source] std::io::Error),
    #[error(
        "The speech model file is not the one Sermon Studio expects. Download the speech model again."
    )]
    ModelMismatch {
        /// The pinned model's id, for the log.
        model: &'static str,
        /// The SHA-256 the file has, in hex, for the log.
        actual: String,
    },
    #[error("This speech model is not known to Sermon Studio.")]
    UnknownModel,
    #[error("The speech model could not be loaded. Download the speech model again.")]
    LoadFailed(String),
    #[error(
        "The speech engine stopped with an error. Try again; if it keeps happening, send a support report."
    )]
    EngineFailed(String),
    #[error("That part of the recording is outside the recording.")]
    RangeOutOfBounds,
    #[error("Recognition was cancelled.")]
    Cancelled,
    #[error("This speech model cannot recognise that language. Choose another language or model.")]
    LanguageNotSupported(String),
    #[error("This computer's processor is too old for the speech engine.")]
    ProcessorNotSupported,
}
