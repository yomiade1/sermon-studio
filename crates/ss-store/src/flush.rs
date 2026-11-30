//! The flusher thread: makes [`Durability::Full`] commits safe from a power
//! cut, and folds the WAL into the main file, without holding up the writer.
//!
//! # Why a separate thread
//!
//! A full sync costs tens of milliseconds on some disks (about 50 ms on the
//! Windows CI runners). When the writer thread itself committed with
//! `synchronous = FULL`, every request batched with a [`Durability::Full`]
//! request, or queued behind one, waited for that sync: a person's one-line
//! save took 50 ms or more while a recording was processed and its receipts
//! were saved. Checkpoints on the writer thread cost two more syncs.
//!
//! Now the writer commits every batch with `synchronous = NORMAL` and
//! answers the [`Durability::Normal`] requests at once. The answers to the
//! [`Durability::Full`] requests come here, and are sent only after the
//! `-wal` file has been synced ([`File::sync_data`]).
//!
//! # Why this is as durable as `synchronous = FULL`
//!
//! See <https://sqlite.org/wal.html> and
//! <https://sqlite.org/pragma.html#pragma_synchronous>. In WAL mode a commit
//! appends the transaction's frames, the last one marked as a commit, to the
//! `-wal` file with ordinary writes (SQLite keeps no buffer of its own
//! across a commit). `FULL` adds one step: it syncs the `-wal` file before
//! the commit returns. Here that same sync runs after the commit returns and
//! before the answer is sent, so when a [`Durability::Full`] requester hears
//! back, its frames are on the disk exactly as `FULL` would have left them:
//!
//! - **The sync covers the commit.** The flusher receives the answer only
//!   after the commit returned, and it opens and syncs the file after
//!   receiving it. A sync that starts after a write returned covers that
//!   write. One sync covers every answer received before it started, so
//!   answers that arrive together share it.
//! - **The same file.** The sync goes to the `-wal` file through a handle of
//!   its own. `fsync`/`fdatasync` (Linux, macOS) and `FlushFileBuffers`
//!   (Windows) flush the file's cached data whichever handle wrote it.
//!   `sync_data` is `fdatasync` on Linux, as SQLite uses, and
//!   `FlushFileBuffers` on Windows, as SQLite uses. The handle is opened for
//!   each sync and closed straight after, so it never keeps the file from
//!   being deleted when the library closes.
//! - **The header.** The frames are valid only under the WAL header with the
//!   same salts. SQLite writes a header only into an empty or restarted WAL,
//!   and with `synchronous = NORMAL` it syncs the header at once, before the
//!   commit returns. If not, this sync covers it too.
//! - **Checkpoints and restarts.** A checkpoint copies frames into the main
//!   file; with `NORMAL` it syncs the `-wal` file first, and syncs the main
//!   file before it records that every frame was copied. Only after that can
//!   a writer restart the WAL and write over old frames. So if the frames of
//!   a commit were written over before this sync ran, they were already
//!   synced, in the WAL and then in the main file. Checkpoints run here, on
//!   this thread, between syncs, with the writer's automatic checkpoint as a
//!   ceiling for long bursts; closing truncates the WAL only after this
//!   thread has finished.
//! - **Padding.** With `FULL` SQLite pads the last frame to a sector
//!   boundary only on a device without power-safe overwrite. The bundled
//!   SQLite assumes power-safe overwrite (`SQLITE_POWERSAFE_OVERWRITE=1`),
//!   so `FULL` writes nothing more than `NORMAL` does.
//!
//! A commit that fails, or a request refused in its savepoint, is answered
//! at once: there is nothing to make durable. A sync that fails is answered
//! with the error, though the change is committed.
//!
//! # What still syncs on the writer thread
//!
//! With `NORMAL`, SQLite syncs the WAL header when the first commit after a
//! checkpoint starts the WAL again from the beginning. That cannot be moved
//! off the writing connection. The writer does that restart itself while it
//! has nothing to do, after this thread's idle checkpoint, so a save does
//! not usually pay for it; one that arrives during it, or the first commit
//! after a checkpoint during a long burst, waits for that one sync. Imports
//! and backups ([`super::writer`]'s tasks) and closing still sync on the
//! writer thread; their callers wait for them anyway.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use rusqlite::Connection;

use crate::error::{Result, StoreError};
use crate::writer::Applied;

/// How often the flusher looks for a checkpoint to do while it waits.
const TICK: Duration = Duration::from_millis(250);

/// Longest time between checkpoints while commits keep coming, so the WAL
/// stays small during a long job with no pause in it.
const BUSY_CHECKPOINT: Duration = Duration::from_secs(10);

/// An answer to send once the WAL is on the disk.
pub(crate) type Waiting = (SyncSender<Result<Applied>>, Applied);

/// Work for the flusher.
pub(crate) enum Job {
    /// Sync the WAL, then send these answers.
    Answer(Vec<Waiting>),
    /// The writer has had nothing to do for a while: checkpoint now.
    Idle,
}

/// What the writer and the flusher share.
#[derive(Default)]
pub(crate) struct Shared {
    /// Batches committed by the writer.
    pub(crate) commits: AtomicU64,
    /// A checkpoint copied the whole WAL: the next commit restarts it.
    pub(crate) restart_wanted: AtomicBool,
}

/// The `-wal` file beside a library.
pub(crate) fn wal_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push("-wal");
    PathBuf::from(name)
}

/// Syncs the `-wal` file, after `delay` (a stand-in for a slow disk in
/// tests; zero otherwise).
pub(crate) fn sync_wal(wal: &Path, delay: Duration) -> Result<()> {
    if !delay.is_zero() {
        std::thread::sleep(delay);
    }
    let file: File = OpenOptions::new()
        .write(true)
        .open(wal)
        .map_err(|e| StoreError::io(wal, e))?;
    file.sync_data().map_err(|e| StoreError::io(wal, e))
}

/// Sends answers after a sync, or the sync's error.
pub(crate) fn answer(waiting: Vec<Waiting>, synced: &Result<()>) {
    if let Err(error) = synced {
        tracing::warn!(error = %error, "a stage boundary was saved but not synced");
    }
    for (reply, applied) in waiting {
        let result = match synced {
            Ok(()) => Ok(applied),
            Err(error) => Err(StoreError::Refused(error.to_string())),
        };
        let _ = reply.send(result);
    }
}

/// The flusher thread's loop. Returns when the writer drops its sender,
/// after answering everything it was sent.
pub(crate) fn run(
    conn: &Connection,
    rx: &Receiver<Job>,
    wal: &Path,
    delay: Duration,
    shared: &Shared,
) {
    let mut checkpointed_at = shared.commits.load(Ordering::Acquire);
    let mut last_checkpoint = Instant::now();
    loop {
        let mut waiting = Vec::new();
        let mut idle = false;
        match rx.recv_timeout(TICK) {
            Ok(job) => {
                let mut take = |job| match job {
                    Job::Answer(more) => waiting.extend(more),
                    Job::Idle => idle = true,
                };
                take(job);
                // Everything already sent shares one sync.
                while let Ok(job) = rx.try_recv() {
                    take(job);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if !waiting.is_empty() {
            answer(waiting, &sync_wal(wal, delay));
        }
        let commits = shared.commits.load(Ordering::Acquire);
        if commits != checkpointed_at && (idle || last_checkpoint.elapsed() >= BUSY_CHECKPOINT) {
            checkpointed_at = commits;
            last_checkpoint = Instant::now();
            checkpoint(conn, shared);
        }
    }
}

/// Copies what it can of the WAL into the main file, without waiting for
/// readers or the writer (`PASSIVE`). With `synchronous = NORMAL` on this
/// connection SQLite syncs the WAL before copying and the main file after.
fn checkpoint(conn: &Connection, shared: &Shared) {
    let done = conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
        ))
    });
    match done {
        Ok((0, frames, copied)) if frames > 0 && frames == copied => {
            shared.restart_wanted.store(true, Ordering::Release);
        }
        Ok(_) => {}
        Err(error) => tracing::debug!(error = %error, "checkpoint skipped"),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn the_wal_is_beside_the_library() {
        assert_eq!(
            wal_path(Path::new("/a/library.sqlite3")),
            PathBuf::from("/a/library.sqlite3-wal")
        );
    }

    #[test]
    fn a_missing_wal_is_an_error_not_a_reply() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let synced = sync_wal(&dir.path().join("none-wal"), Duration::ZERO);
        assert!(synced.is_err());
        answer(vec![(tx, Applied::default())], &synced);
        assert!(rx.recv().unwrap().is_err());
    }
}
