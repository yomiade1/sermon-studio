//! Finding a recording that has moved, by what is in it.
//!
//! A recording is known by its SHA-256 (the project's `source_sha256`, or
//! the one the `service/audio` receipt was made from). When it is not at
//! its path, or the file there is not the same, it is looked for:
//!
//! 1. among files whose checksum the library remembers ([`Reader::files_with_hash`]),
//!    still with the size and modified time they had;
//! 2. in the folder it was in, and in the folders given, among files of the
//!    same size that Sermon Studio can open, hashed (and remembered) one by
//!    one.
//!
//! A file found is never written; the project's path is updated
//! ([`Change::SetSource`]).

use std::path::{Path, PathBuf};

use ss_core::json::Value;
use ss_media::Cancel;
use ss_store::{Change, Durability, ProjectRecord, Reader, Store};

use crate::queue::JobError;
use crate::stages::keys;

/// The recording, where it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub path: PathBuf,
    pub size: i64,
    pub mtime_ns: i64,
    pub sha256: String,
    /// It was not at its recorded path, and the project now points here.
    pub moved: bool,
}

fn missing() -> JobError {
    JobError::lasting(
        "Sermon Studio cannot find the recording. Put it back where it was, or into the same folder, and try again.",
    )
}

fn changed() -> JobError {
    JobError::lasting(
        "The recording has changed since it was added. Add it again as a new recording; your work on this one is kept.",
    )
}

fn store_error(error: impl std::fmt::Display) -> JobError {
    JobError::lasting(format!("The library could not be read or saved: {error}"))
}

/// The SHA-256 the project's recording must have, if one is known.
fn expected_sha256(reader: &Reader, record: &ProjectRecord) -> Result<Option<String>, JobError> {
    if let Some(sha) = record.source_sha256.as_ref().filter(|s| !s.is_empty()) {
        return Ok(Some(sha.clone()));
    }
    let receipt = reader
        .receipt(&record.id, keys::SERVICE_AUDIO)
        .map_err(store_error)?;
    Ok(receipt
        .as_ref()
        .and_then(|r| r.get("inputs"))
        .and_then(|i| i.get("source_sha256"))
        .and_then(Value::as_str)
        .map(str::to_owned))
}

fn identity(path: &Path) -> Option<(i64, i64)> {
    // Symbolic links are not followed into: a recording is a plain file.
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    ss_media::hash::identity(path)
        .ok()
        .map(|id| (id.size, id.mtime_ns))
}

/// Where `record`'s recording is. Hashes only when the recorded identity
/// no longer matches, and remembers every checksum it makes.
///
/// # Errors
///
/// A plain message when the recording cannot be found or has changed, or
/// a transient error when a file could not be read for a moment.
pub fn locate(
    store: &Store,
    reader: &Reader,
    record: &ProjectRecord,
    search: &[PathBuf],
    cancel: &Cancel,
) -> Result<Located, JobError> {
    let recorded = PathBuf::from(&record.source_path);
    let expected = expected_sha256(reader, record)?;
    let hash = |path: &Path| -> Result<String, JobError> {
        if cancel.is_cancelled() {
            return Err(JobError::lasting("Stopped."));
        }
        store.file_sha256(reader, path).map_err(|error| match error {
            ss_store::StoreError::Io { source, .. } if super::io_is_transient(&source) => {
                JobError::transient(format!("The recording could not be read just now ({source})."))
            }
            ss_store::StoreError::FileChanged { .. } => JobError::transient(
                "The recording changed while Sermon Studio was reading it. Trying again when it has finished copying.",
            ),
            other => store_error(other),
        })
    };

    if let Some((size, mtime_ns)) = identity(&recorded) {
        let unchanged =
            record.source_size == Some(size) && record.source_mtime_ns == Some(mtime_ns);
        if let (true, Some(sha)) = (unchanged, &expected) {
            // As it was: trusted without reading it again (1.1.1
            // `source_still_matches`).
            return Ok(Located {
                path: recorded,
                size,
                mtime_ns,
                sha256: sha.clone(),
                moved: false,
            });
        }
        let sha = hash(&recorded)?;
        match &expected {
            Some(want) if *want != sha => {
                if unchanged {
                    // The same size and time, but other contents: never
                    // guess; ask for it again.
                    return Err(changed());
                }
                // Another file in its place: the recording may be elsewhere.
            }
            _ => {
                if !unchanged {
                    save_source(store, record, &recorded, size, mtime_ns)?;
                }
                return Ok(Located {
                    path: recorded,
                    size,
                    mtime_ns,
                    sha256: sha,
                    moved: false,
                });
            }
        }
    }

    let Some(want) = expected else {
        return Err(missing());
    };
    // 1. A file the library has already hashed.
    for known in reader.files_with_hash(&want).map_err(store_error)? {
        let path = PathBuf::from(&known.path);
        if path == recorded {
            continue;
        }
        if identity(&path) == Some((known.size, known.mtime_ns)) {
            return found(store, record, path, known.size, known.mtime_ns, want);
        }
    }
    // 2. Files of the same size in the recording's folder and the folders given.
    let mut folders: Vec<PathBuf> = recorded.parent().map(Path::to_owned).into_iter().collect();
    folders.extend(search.iter().cloned());
    folders.dedup();
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        let mut candidates: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| *p != recorded && ss_core::names::is_supported(p))
            .collect();
        candidates.sort();
        for path in candidates {
            let Some((size, mtime_ns)) = identity(&path) else {
                continue;
            };
            if record.source_size.is_some_and(|s| s != size) {
                continue;
            }
            if hash(&path)? == want {
                return found(store, record, path, size, mtime_ns, want);
            }
        }
    }
    Err(missing())
}

fn found(
    store: &Store,
    record: &ProjectRecord,
    path: PathBuf,
    size: i64,
    mtime_ns: i64,
    sha256: String,
) -> Result<Located, JobError> {
    tracing::info!("a moved recording was found by its contents");
    save_source(store, record, &path, size, mtime_ns)?;
    Ok(Located {
        path,
        size,
        mtime_ns,
        sha256,
        moved: true,
    })
}

fn save_source(
    store: &Store,
    record: &ProjectRecord,
    path: &Path,
    size: i64,
    mtime_ns: i64,
) -> Result<(), JobError> {
    store
        .apply(
            vec![Change::SetSource {
                project: record.id.clone(),
                path: path.to_string_lossy().into_owned(),
                size,
                mtime_ns,
            }],
            Durability::Normal,
        )
        .map(|_| ())
        .map_err(store_error)
}
