//! The log: plain text in the app's log folder, a new file each day, the last
//! week kept.
//!
//! Log lines never hold personal paths, names or transcript words. Code that
//! logs says what happened ("library opened") and adds counts and timings,
//! not titles or folders. [`redact`] strips anything path-like from text the
//! app did not write itself, such as a panic message.

use std::path::Path;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Log files kept: one a day for a week.
const KEEP_FILES: usize = 7;

/// The start of each log file's name.
pub const FILE_PREFIX: &str = "sermon-studio";

/// Why logging could not start.
#[derive(Debug, thiserror::Error)]
pub enum LogError {
    /// The log folder or file could not be made.
    #[error("The log file could not be made. {0}")]
    File(#[from] tracing_appender::rolling::InitError),
    /// Logging was already set up.
    #[error("Logging was already started.")]
    AlreadyStarted(#[from] tracing_subscriber::util::TryInitError),
    /// The log folder could not be made.
    #[error("The log folder could not be made. {0}")]
    Folder(#[from] std::io::Error),
}

/// Starts logging to `dir`. Keep the guard until the app exits: dropping it
/// writes out the last lines.
///
/// # Errors
///
/// [`LogError`] if the folder cannot be used or logging already started.
pub fn init(dir: &Path) -> Result<WorkerGuard, LogError> {
    // Made first: the appender looks for old files to remove as it starts.
    std::fs::create_dir_all(dir)?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(FILE_PREFIX)
        .filename_suffix("log")
        .max_log_files(KEEP_FILES)
        .build(dir)?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter = Targets::new()
        .with_default(LevelFilter::WARN)
        .with_target("ss_app", LevelFilter::INFO)
        .with_target("sermon_studio", LevelFilter::INFO)
        .with_target("ss_store", LevelFilter::INFO)
        .with_target("ss_core", LevelFilter::INFO);
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(writer)
                .with_ansi(false)
                .with_target(true)
                .with_thread_names(true),
        )
        .with(filter)
        .try_init()?;
    Ok(guard)
}

/// `text` with every word that looks like a file path or a web address
/// replaced by `<path>`, cut to `max` characters.
#[must_use]
pub fn redact(text: &str, max: usize) -> String {
    let looks_like_path = |word: &str| {
        word.contains('/')
            || word.contains('\\')
            || word.contains("://")
            || (word.len() >= 2
                && word.as_bytes()[1] == b':'
                && word.as_bytes()[0].is_ascii_alphabetic())
    };
    let mut out = String::new();
    for (i, word) in text.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(if looks_like_path(word) {
            "<path>"
        } else {
            word
        });
        if out.chars().count() >= max {
            break;
        }
    }
    if out.chars().count() > max {
        out = out.chars().take(max).collect();
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_addresses_are_hidden() {
        assert_eq!(
            redact(r"could not open C:\Users\Sam\Music\sermon.mp4 today", 200),
            "could not open <path> today"
        );
        assert_eq!(
            redact("read /home/sam/file failed", 200),
            "read <path> failed"
        );
        assert_eq!(redact("see https://example.org", 200), "see <path>");
        assert_eq!(
            redact("index out of bounds: the len is 3", 200),
            "index out of bounds: the len is 3"
        );
    }

    #[test]
    fn long_text_is_cut() {
        let text = "word ".repeat(100);
        let out = redact(&text, 20);
        assert_eq!(out.chars().count(), 21);
        assert!(out.ends_with('…'));
    }

    #[test]
    fn lines_go_to_a_file_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let guard = init(&dir.path().join("logs")).unwrap();
        tracing::info!(target: "ss_app", count = 3, "test line");
        drop(guard);
        let files: Vec<_> = std::fs::read_dir(dir.path().join("logs"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(files.len(), 1, "{files:?}");
        assert!(files[0].starts_with(FILE_PREFIX) && files[0].ends_with(".log"));
        let text = std::fs::read_to_string(dir.path().join("logs").join(&files[0])).unwrap();
        assert!(
            text.contains("test line") && text.contains("count=3"),
            "{text}"
        );
    }
}
