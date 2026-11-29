//! Atomic file writes (1.1.1 `core/fileutil.py` `atomic_write_bytes`), with
//! retries for Windows.
//!
//! The data goes to a new temporary file in the same folder, is flushed to
//! disk, and the temporary file is then renamed over the target. If the
//! computer stops half-way, the target holds either the old file or the new
//! one, never part of one.
//!
//! On Windows, backup, sync, indexing and antivirus programs often hold a
//! file open for a moment, and the rename then fails with a sharing
//! violation. Those failures are retried with a growing pause; anything
//! else fails at once.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Why a file could not be saved. The path is kept for the caller; the
/// message leaves it out so it can be shown or logged without revealing
/// folder names.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// Another program kept the file busy through every retry.
    #[error(
        "Another program is using a file Sermon Studio needs to save, such as a backup, sync or virus checker. Wait a moment and try again."
    )]
    Busy { path: PathBuf, source: io::Error },
    /// Any other failure, such as a full disk or a folder without permission.
    #[error("Sermon Studio could not save a file: {source}")]
    Io { path: PathBuf, source: io::Error },
    /// The path names a folder or nothing at all, not a file.
    #[error("Sermon Studio could not save a file because no file name was given.")]
    NoFileName { path: PathBuf },
}

impl WriteError {
    /// The file that could not be saved.
    #[must_use]
    pub fn path(&self) -> &Path {
        match self {
            Self::Busy { path, .. } | Self::Io { path, .. } | Self::NoFileName { path } => path,
        }
    }
}

/// How often and how long to retry a write another program is blocking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Tries in all, including the first. At least one is always made.
    pub attempts: u32,
    /// The pause after the first failure; each later pause doubles.
    pub first_delay: Duration,
    /// The longest single pause.
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    /// Eight tries over about one second.
    fn default() -> Self {
        Self {
            attempts: 8,
            first_delay: Duration::from_millis(10),
            max_delay: Duration::from_millis(400),
        }
    }
}

impl RetryPolicy {
    /// One try, no retries.
    pub const NONE: Self = Self {
        attempts: 1,
        first_delay: Duration::ZERO,
        max_delay: Duration::ZERO,
    };
}

/// Whether an error is the kind another program causes for a moment.
///
/// On Windows: access denied (5, which a pending delete or a virus checker
/// gives), sharing violation (32), lock violation (33) and a file mapped by
/// another program (1224). Elsewhere: only an interrupted call.
#[must_use]
pub fn is_transient(error: &io::Error) -> bool {
    if error.kind() == io::ErrorKind::Interrupted {
        return true;
    }
    if cfg!(windows) {
        matches!(error.raw_os_error(), Some(5 | 32 | 33 | 1224))
    } else {
        false
    }
}

/// Runs `operation`, pausing and trying again while it fails with a
/// transient error. Gives the value, or the last error and whether it was
/// still transient when the tries ran out.
pub(crate) fn retry<T>(
    policy: &RetryPolicy,
    transient: impl Fn(&io::Error) -> bool,
    mut pause: impl FnMut(Duration),
    mut operation: impl FnMut() -> io::Result<T>,
) -> Result<T, (io::Error, bool)> {
    let mut delay = policy.first_delay;
    let mut attempt = 1;
    loop {
        match operation() {
            Ok(value) => return Ok(value),
            Err(error) => {
                let is_transient = transient(&error);
                if !is_transient || attempt >= policy.attempts.max(1) {
                    return Err((error, is_transient));
                }
                tracing::debug!(attempt, kind = ?error.kind(), "file busy, retrying");
                pause(delay);
                delay = (delay * 2).min(policy.max_delay);
                attempt += 1;
            }
        }
    }
}

/// Longest file name, in bytes. NTFS allows 255 UTF-16 units and most Linux
/// file systems 255 bytes; a UTF-8 length of 255 fits both.
const MAX_NAME_BYTES: usize = 255;

fn temp_name(target: &str, counter: u64) -> String {
    let tail = format!(".{}-{counter}.tmp", std::process::id());
    let room = MAX_NAME_BYTES.saturating_sub(tail.len() + 1);
    let mut end = target.len().min(room);
    while !target.is_char_boundary(end) {
        end -= 1;
    }
    format!(".{}{tail}", &target[..end])
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `data` to `path` atomically with the default [`RetryPolicy`],
/// creating missing folders. See the module notes.
///
/// # Errors
///
/// [`WriteError`]; the temporary file is removed on failure.
pub fn atomic_write(path: &Path, data: &[u8]) -> Result<(), WriteError> {
    atomic_write_with(path, data, &RetryPolicy::default())
}

/// [`atomic_write`] for UTF-8 text.
///
/// # Errors
///
/// As [`atomic_write`].
pub fn atomic_write_text(path: &Path, text: &str) -> Result<(), WriteError> {
    atomic_write(path, text.as_bytes())
}

/// [`atomic_write`] with a chosen retry policy.
///
/// # Errors
///
/// As [`atomic_write`].
pub fn atomic_write_with(path: &Path, data: &[u8], policy: &RetryPolicy) -> Result<(), WriteError> {
    let io_error = |source: io::Error| WriteError::Io {
        path: path.to_owned(),
        source,
    };
    let fail = |(source, busy): (io::Error, bool)| {
        if busy {
            WriteError::Busy {
                path: path.to_owned(),
                source,
            }
        } else {
            io_error(source)
        }
    };
    let Some(file_name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return Err(WriteError::NoFileName {
            path: path.to_owned(),
        });
    };
    let folder = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_owned(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&folder).map_err(io_error)?;

    let (temp_path, file) = retry(policy, is_transient, std::thread::sleep, || {
        create_temp(&folder, &file_name)
    })
    .map_err(fail)?;

    let result = write_and_sync(file, data).map_err(io_error).and_then(|()| {
        retry(policy, is_transient, std::thread::sleep, || {
            fs::rename(&temp_path, path)
        })
        .map_err(fail)
    });
    if let Err(error) = result {
        if let Err(cleanup) = fs::remove_file(&temp_path) {
            tracing::warn!(kind = ?cleanup.kind(), "could not remove a temporary file");
        }
        return Err(error);
    }
    sync_folder(&folder);
    Ok(())
}

fn create_temp(folder: &Path, file_name: &str) -> io::Result<(PathBuf, File)> {
    loop {
        let candidate = folder.join(temp_name(
            file_name,
            COUNTER.fetch_add(1, Ordering::Relaxed),
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

fn write_and_sync(mut file: File, data: &[u8]) -> io::Result<()> {
    file.write_all(data)?;
    file.flush()?;
    file.sync_all()
    // The file closes here, before the rename: Windows will not rename an
    // open file.
}

/// Makes the rename itself durable. Windows has no folder sync (and does
/// not need one); a failure elsewhere is logged, since the new file is
/// already in place.
fn sync_folder(folder: &Path) {
    if cfg!(windows) {
        return;
    }
    if let Err(error) = File::open(folder).and_then(|f| f.sync_all()) {
        tracing::warn!(kind = ?error.kind(), "could not flush a folder after saving");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn busy() -> io::Error {
        io::Error::other("busy")
    }

    fn is_busy(e: &io::Error) -> bool {
        e.to_string() == "busy"
    }

    #[test]
    fn retries_with_doubling_pauses() {
        let calls = Cell::new(0);
        let pauses = RefCell::new(Vec::new());
        let policy = RetryPolicy::default();
        let result = retry(
            &policy,
            is_busy,
            |d| pauses.borrow_mut().push(d),
            || {
                calls.set(calls.get() + 1);
                if calls.get() < 4 { Err(busy()) } else { Ok(7) }
            },
        );
        assert_eq!(result.map_err(|(e, _)| e.to_string()), Ok(7));
        assert_eq!(calls.get(), 4);
        let ms: Vec<u128> = pauses.borrow().iter().map(Duration::as_millis).collect();
        assert_eq!(ms, [10, 20, 40]);
    }

    #[test]
    fn gives_up_after_the_last_try() {
        let calls = Cell::new(0);
        let pauses = RefCell::new(Vec::new());
        let result: Result<(), _> = retry(
            &RetryPolicy::default(),
            is_busy,
            |d| pauses.borrow_mut().push(d.as_millis()),
            || {
                calls.set(calls.get() + 1);
                Err(busy())
            },
        );
        assert!(matches!(result, Err((_, true))));
        assert_eq!(calls.get(), 8);
        assert_eq!(*pauses.borrow(), [10, 20, 40, 80, 160, 320, 400]);
    }

    #[test]
    fn other_errors_fail_at_once() {
        let calls = Cell::new(0);
        let result: Result<(), _> = retry(
            &RetryPolicy::default(),
            is_busy,
            |_| panic!("must not pause"),
            || {
                calls.set(calls.get() + 1);
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            },
        );
        assert!(matches!(result, Err((_, false))));
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn no_retry_policy_tries_once() {
        let calls = Cell::new(0);
        let _ = retry(
            &RetryPolicy::NONE,
            is_busy,
            |_| {},
            || -> io::Result<()> {
                calls.set(calls.get() + 1);
                Err(busy())
            },
        );
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn windows_sharing_violation_is_transient() {
        let sharing = io::Error::from_raw_os_error(32);
        assert_eq!(is_transient(&sharing), cfg!(windows));
        assert!(is_transient(&io::Error::from(io::ErrorKind::Interrupted)));
        assert!(!is_transient(&io::Error::from(io::ErrorKind::NotFound)));
    }

    #[test]
    fn temp_names_fit_any_file_system() {
        let long = "é".repeat(200);
        let name = temp_name(&long, 12);
        assert!(name.len() <= MAX_NAME_BYTES);
        assert!(name.starts_with(".é"));
        assert!(name.ends_with("-12.tmp"));
        assert_eq!(
            temp_name("a.json", 3),
            format!(".a.json.{}-3.tmp", std::process::id())
        );
    }
}
