//! SHA-256 of files, and the hash cache that lets a second run skip it.
//!
//! A file's identity is its size and modified time in nanoseconds, as 1.1.1
//! records them (`core/fileutil.py` `file_identity`) and as `ss-store` keeps
//! them in its `hash_cache` table. This crate does not depend on `ss-store`
//! (PLAN section 3.2): the cache is the [`HashCache`] trait, which the app
//! implements over `Reader::cached_hash` and `Change::RememberHash`, with the
//! same key: the path as text, the size and the modified time.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};

use crate::ffmpeg::{Cancel, MediaError, Result};

/// A file's size and modified time, as 1.1.1 records them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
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
    let meta = std::fs::metadata(path).map_err(|e| MediaError::io(path, e))?;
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

/// What a hash is remembered under.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HashKey {
    /// The path as text, as `ss-store` keys it (`to_string_lossy`).
    pub path: String,
    pub identity: FileIdentity,
}

impl HashKey {
    pub fn new(path: &Path, identity: FileIdentity) -> Self {
        Self {
            path: path.to_string_lossy().into_owned(),
            identity,
        }
    }
}

/// Why a cache could not answer. The cache is only a shortcut, so callers
/// hash the file instead and log this.
pub type CacheError = Box<dyn std::error::Error + Send + Sync>;

/// Where checksums are remembered between runs.
pub trait HashCache: Send + Sync {
    /// The SHA-256 remembered for exactly this path, size and modified time.
    ///
    /// # Errors
    ///
    /// The cache could not be read.
    fn lookup(&self, key: &HashKey) -> std::result::Result<Option<String>, CacheError>;

    /// Remember a SHA-256 (lower-case hex) for this path, size and time,
    /// replacing what was remembered for the path.
    ///
    /// # Errors
    ///
    /// The cache could not be written.
    fn remember(&self, key: &HashKey, sha256: &str) -> std::result::Result<(), CacheError>;
}

/// A cache that remembers nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoHashCache;

impl HashCache for NoHashCache {
    fn lookup(&self, _: &HashKey) -> std::result::Result<Option<String>, CacheError> {
        Ok(None)
    }
    fn remember(&self, _: &HashKey, _: &str) -> std::result::Result<(), CacheError> {
        Ok(())
    }
}

/// A cache in memory, for tests and for tools without a library.
#[derive(Debug, Default)]
pub struct MemoryHashCache {
    entries: Mutex<HashMap<String, (FileIdentity, String)>>,
}

impl MemoryHashCache {
    pub fn new() -> Self {
        Self::default()
    }
}

impl HashCache for MemoryHashCache {
    fn lookup(&self, key: &HashKey) -> std::result::Result<Option<String>, CacheError> {
        let entries = self
            .entries
            .lock()
            .map_err(|_| "hash cache lock poisoned")?;
        Ok(entries
            .get(&key.path)
            .filter(|(identity, _)| *identity == key.identity)
            .map(|(_, sha)| sha.clone()))
    }

    fn remember(&self, key: &HashKey, sha256: &str) -> std::result::Result<(), CacheError> {
        let mut entries = self
            .entries
            .lock()
            .map_err(|_| "hash cache lock poisoned")?;
        entries.insert(key.path.clone(), (key.identity, sha256.to_owned()));
        Ok(())
    }
}

/// A file's checksum and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHash {
    pub identity: FileIdentity,
    /// Lower-case hex.
    pub sha256: String,
    /// The checksum came from the cache; the file was not read.
    pub from_cache: bool,
}

/// The remembered checksum for `path`, if its size and time still match.
/// A cache error is logged and treated as a miss.
pub fn cached(cache: &dyn HashCache, path: &Path) -> Result<(HashKey, Option<String>)> {
    let key = HashKey::new(path, identity(path)?);
    let hit = cache.lookup(&key).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "hash cache could not be read; hashing the file");
        None
    });
    Ok((key, hit.filter(|h| is_sha256_hex(h))))
}

/// Remember a checksum; a cache error is logged and ignored.
pub fn remember(cache: &dyn HashCache, key: &HashKey, sha256: &str) {
    if let Err(e) = cache.remember(key, sha256) {
        tracing::warn!(error = %e, "hash cache could not be written");
    }
}

/// The SHA-256 of `path`, from `cache` when its size and modified time are
/// unchanged; otherwise read in 1 MiB blocks and remembered.
///
/// # Errors
///
/// The file cannot be read, it changed while being read
/// ([`MediaError::FileChanged`]), or [`MediaError::Cancelled`].
pub fn sha256_cached(cache: &dyn HashCache, path: &Path, cancel: &Cancel) -> Result<FileHash> {
    let (key, hit) = cached(cache, path)?;
    if let Some(sha256) = hit {
        return Ok(FileHash {
            identity: key.identity,
            sha256,
            from_cache: true,
        });
    }
    let (identity, sha256) = sha256_file(path, cancel)?;
    remember(cache, &HashKey::new(path, identity), &sha256);
    Ok(FileHash {
        identity,
        sha256,
        from_cache: false,
    })
}

/// The SHA-256 of a file, read in 1 MiB blocks, and its identity. The
/// identity is checked again afterwards, so a file still being copied is not
/// given a checksum (as 1.1.1 `core/checkpoints.py` `file_checksum`).
///
/// # Errors
///
/// The file cannot be read, [`MediaError::FileChanged`], or
/// [`MediaError::Cancelled`].
pub fn sha256_file(path: &Path, cancel: &Cancel) -> Result<(FileIdentity, String)> {
    let before = identity(path)?;
    let mut file = std::fs::File::open(path).map_err(|e| MediaError::io(path, e))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1 << 20];
    loop {
        if cancel.is_cancelled() {
            return Err(MediaError::Cancelled);
        }
        let n = file
            .read(&mut buffer)
            .map_err(|e| MediaError::io(path, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    if identity(path)? != before {
        return Err(MediaError::FileChanged {
            path: path.to_owned(),
        });
    }
    Ok((before, hex(&hasher.finalize())))
}

/// Lower-case hex of bytes.
pub fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Counts what the cache is asked.
    #[derive(Default)]
    struct Counting {
        inner: MemoryHashCache,
        remembered: AtomicUsize,
    }

    impl HashCache for Counting {
        fn lookup(&self, key: &HashKey) -> std::result::Result<Option<String>, CacheError> {
            self.inner.lookup(key)
        }
        fn remember(&self, key: &HashKey, sha: &str) -> std::result::Result<(), CacheError> {
            self.remembered.fetch_add(1, Ordering::Relaxed);
            self.inner.remember(key, sha)
        }
    }

    #[test]
    fn hashes_like_sha256sum() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        std::fs::write(&path, b"abc").unwrap();
        let (id, sha) = sha256_file(&path, &Cancel::new()).unwrap();
        assert_eq!(id.size, 3);
        assert_eq!(
            sha,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn a_second_run_reads_the_cache_not_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        std::fs::write(&path, vec![7_u8; 3 << 20]).unwrap();
        let cache = Counting::default();
        let first = sha256_cached(&cache, &path, &Cancel::new()).unwrap();
        assert!(!first.from_cache);
        let second = sha256_cached(&cache, &path, &Cancel::new()).unwrap();
        assert!(second.from_cache);
        assert_eq!(first.sha256, second.sha256);
        assert_eq!(cache.remembered.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_changed_file_is_hashed_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        std::fs::write(&path, b"one").unwrap();
        let cache = MemoryHashCache::new();
        let first = sha256_cached(&cache, &path, &Cancel::new()).unwrap();
        std::fs::write(&path, b"three").unwrap();
        let second = sha256_cached(&cache, &path, &Cancel::new()).unwrap();
        assert!(!second.from_cache);
        assert_ne!(first.sha256, second.sha256);
    }

    #[test]
    fn a_damaged_cache_entry_is_not_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        std::fs::write(&path, b"abc").unwrap();
        let cache = MemoryHashCache::new();
        let key = HashKey::new(&path, identity(&path).unwrap());
        cache.remember(&key, "not a checksum").unwrap();
        assert!(
            !sha256_cached(&cache, &path, &Cancel::new())
                .unwrap()
                .from_cache
        );
    }

    #[test]
    fn hashing_stops_when_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        std::fs::write(&path, b"abc").unwrap();
        let cancel = Cancel::new();
        cancel.cancel();
        assert!(matches!(
            sha256_file(&path, &cancel),
            Err(MediaError::Cancelled)
        ));
    }
}
