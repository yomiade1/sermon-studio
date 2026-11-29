//! File identity and streaming SHA-256 for the hash cache.
//!
//! Kept here until `ss-core` or `ss-media` owns it: identity is the size
//! and modified time in nanoseconds, as 1.1.1 `file_identity` records them.

use std::io::Read;
use std::path::Path;
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};

use crate::error::{Result, StoreError};

/// A file's size and modified time, as 1.1.1 records them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileIdentity {
    pub size: i64,
    pub mtime_ns: i64,
}

/// The size and modified time of the file at `path`.
///
/// # Errors
///
/// The file cannot be read.
pub fn identity(path: &Path) -> Result<FileIdentity> {
    let meta = std::fs::metadata(path).map_err(|e| StoreError::io(path, e))?;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX));
    Ok(FileIdentity {
        size: i64::try_from(meta.len()).unwrap_or(i64::MAX),
        mtime_ns,
    })
}

/// The SHA-256 of a file, read in 1 MiB blocks, and its identity. The
/// identity is checked again afterwards, so a file still being copied is
/// not given a checksum.
///
/// # Errors
///
/// The file cannot be read, or [`StoreError::FileChanged`].
pub fn sha256_file(path: &Path) -> Result<(FileIdentity, String)> {
    let before = identity(path)?;
    let mut file = std::fs::File::open(path).map_err(|e| StoreError::io(path, e))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1 << 20];
    loop {
        let n = file
            .read(&mut buffer)
            .map_err(|e| StoreError::io(path, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    if identity(path)? != before {
        return Err(StoreError::FileChanged {
            path: path.to_owned(),
        });
    }
    Ok((before, hex(&hasher.finalize())))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The SHA-256 of bytes, as 64 lowercase hex digits.
#[must_use]
pub fn sha256_bytes(bytes: &[u8]) -> String {
    ss_core::json::sha256_hex(bytes)
}
