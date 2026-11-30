//! Errors from FFmpeg, decoding and hashing.

use std::path::PathBuf;
use std::time::Duration;

/// Why a media step could not be done.
///
/// The messages are shown to volunteers, so they say what happened and what
/// to do, in plain words. They never include a path or FFmpeg's own output,
/// which can hold folder and file names; those stay in the fields for a caller
/// that has the person's permission to show or send them.
#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    /// This build of Sermon Studio has no FFmpeg for this kind of computer.
    #[error("Sermon Studio cannot work with recordings on this kind of computer.")]
    NoBundleForPlatform,
    /// A file of the bundled FFmpeg is not there.
    #[error("Part of Sermon Studio is missing. Install Sermon Studio again.")]
    FfmpegMissing { file: PathBuf },
    /// A file of the bundled FFmpeg is not the one Sermon Studio trusts.
    #[error(
        "Part of Sermon Studio has been changed, so it will not be used. Install Sermon Studio again."
    )]
    FfmpegChanged {
        /// The file name inside the bundle folder.
        file: &'static str,
        /// What the file is, in hex, for the log.
        actual_sha256: String,
    },
    /// FFmpeg could not be started.
    #[error("Sermon Studio could not start its audio tool. Restart the computer and try again.")]
    Spawn(#[source] std::io::Error),
    /// The person stopped the step.
    #[error("Stopped.")]
    Cancelled,
    /// FFmpeg made no progress for too long, so it was stopped.
    #[error(
        "Reading the recording stopped for too long, so Sermon Studio gave up. Check that the recording is on this computer, then try again."
    )]
    Stalled { after: Duration },
    /// FFmpeg ran longer than the step may take, so it was stopped.
    #[error("This step took far too long, so Sermon Studio stopped it. Try again.")]
    TimedOut { after: Duration },
    /// FFmpeg finished with an error.
    #[error("Sermon Studio could not finish working with this recording. It may be damaged.")]
    Failed {
        /// FFmpeg's exit code, if it exited.
        code: Option<i32>,
        /// The end of what FFmpeg wrote to its error output. It may hold
        /// paths: never log it or show it without permission.
        detail: String,
    },
    /// The file is not one of the kinds Sermon Studio reads.
    #[error(
        "Sermon Studio cannot read this kind of file. Use an MP4, MOV, MKV, MP3, M4A, WAV or FLAC file."
    )]
    NotSupported {
        /// What FFmpeg found, if anything, for the log.
        found: Option<String>,
    },
    /// The file has no sound.
    #[error("This recording has no sound in it.")]
    NoAudio,
    /// The file could not be read as media at all.
    #[error("Sermon Studio could not read this recording. It may be damaged.")]
    Unreadable { detail: String },
    /// A step would have written over the original recording. It was stopped
    /// before anything was written.
    #[error("Sermon Studio stopped so that it would not change the original recording.")]
    WouldOverwriteSource { path: PathBuf },
    /// The file changed while it was being read.
    #[error(
        "The recording changed while Sermon Studio was reading it. Try again when it has finished copying."
    )]
    FileChanged { path: PathBuf },
    /// A file could not be read or written.
    #[error("Sermon Studio could not use a file: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// A saved waveform file is not one Sermon Studio wrote.
    #[error("A saved waveform file is damaged. It will be made again.")]
    BadPeaksFile { path: PathBuf },
    /// Writing a file failed; the message says why.
    #[error(transparent)]
    Write(#[from] ss_core::atomic::WriteError),
}

impl MediaError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

/// Results in this crate.
pub type Result<T, E = MediaError> = std::result::Result<T, E>;
