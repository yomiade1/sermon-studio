//! [`Store`]: one library file, its writer thread and its readers.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::error::{Result, StoreError};
use crate::read::Reader;
use crate::schema::{self, Opened};
use crate::writer::{self, Applied, Change, Durability, Pending, Request, Task, reply_pair};

/// A version 3 library, open for reading and writing.
///
/// Every write goes through one writer thread; [`Store::submit`] returns at
/// once, and [`Pending::wait`] blocks until the change is committed. Reads
/// use their own connections ([`Store::reader`]), so they never wait for a
/// write. None of this may run on the interface thread.
pub struct Store {
    path: PathBuf,
    opened: Opened,
    sender: Option<Sender<Request>>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("opened", &self.opened)
            .finish_non_exhaustive()
    }
}

impl Store {
    /// Opens or creates the library at `path` and starts its writer thread.
    ///
    /// # Errors
    ///
    /// As [`schema::open_writer`]: a newer, legacy or unknown file is
    /// refused and left unchanged.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with_flush_delay(path, Duration::ZERO)
    }

    /// [`Store::open`], with every sync of a [`Durability::Full`] commit
    /// made `delay` slower: a stand-in for a slow disk in tests.
    ///
    /// # Errors
    ///
    /// As [`Store::open`].
    #[doc(hidden)]
    pub fn open_with_flush_delay(path: &Path, delay: Duration) -> Result<Self> {
        let (conn, opened) = schema::open_writer(path)?;
        let checkpointer = match schema::open_checkpointer(path) {
            Ok(conn) => Some(conn),
            Err(error) => {
                tracing::warn!(error = %error, "no checkpoint connection; saving waits for the disk");
                None
            }
        };
        let (sender, rx) = mpsc::channel::<Request>();
        let thread_path = path.to_owned();
        let setup = writer::Setup {
            checkpointer,
            flush_delay: delay,
        };
        let thread = std::thread::Builder::new()
            .name("ss-store-writer".into())
            .spawn(move || writer::run(conn, &rx, &thread_path, setup))
            .map_err(|e| StoreError::io(path, e))?;
        Ok(Self {
            path: path.to_owned(),
            opened,
            sender: Some(sender),
            thread: Some(thread),
        })
    }

    /// The library file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What opening found (the previous version and any backup made).
    #[must_use]
    pub fn opened(&self) -> &Opened {
        &self.opened
    }

    fn send(&self, request: Request) -> Result<()> {
        self.sender
            .as_ref()
            .ok_or(StoreError::WriterStopped)?
            .send(request)
            .map_err(|_| StoreError::WriterStopped)
    }

    /// Queues changes for the writer. They commit together, or not at all.
    ///
    /// # Errors
    ///
    /// [`StoreError::WriterStopped`] if the writer has stopped.
    pub fn submit(&self, changes: Vec<Change>, durability: Durability) -> Result<Pending<Applied>> {
        let (reply, pending) = reply_pair();
        self.send(Request::Changes {
            changes,
            durability,
            reply,
        })?;
        Ok(pending)
    }

    /// [`Store::submit`] and wait for the commit.
    ///
    /// # Errors
    ///
    /// The change was refused (nothing in it was saved), or the writer
    /// has stopped.
    pub fn apply(&self, changes: Vec<Change>, durability: Durability) -> Result<Applied> {
        self.submit(changes, durability)?.wait()
    }

    /// Runs `task` on the writer's connection, with a full sync.
    pub(crate) fn run_task<T: Any + Send>(&self, task: Task) -> Result<T> {
        let (reply, pending) = reply_pair::<Box<dyn Any + Send>>();
        self.send(Request::Task { task, reply })?;
        let out = pending.wait()?;
        out.downcast::<T>()
            .map(|b| *b)
            .map_err(|_| StoreError::Refused("The library gave an unexpected answer.".into()))
    }

    /// Copies the library beside itself as `<stem>.<label>-<time>.sqlite3`.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn backup(&self, label: &str) -> Result<PathBuf> {
        self.run_task(writer::backup_task(self.path.clone(), label.to_owned()))
    }

    /// Opens a read-only connection.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn reader(&self) -> Result<Reader> {
        Reader::open(&self.path)
    }

    /// Computes a file's SHA-256, or takes it from the hash cache when the
    /// size and modified time are unchanged, and remembers it.
    ///
    /// # Errors
    ///
    /// The file cannot be read, or it changed while being read.
    pub fn file_sha256(&self, reader: &Reader, path: &Path) -> Result<String> {
        let identity = crate::hash::identity(path)?;
        let key = path.to_string_lossy().into_owned();
        if let Some(sha) = reader.cached_hash(&key, identity.size, identity.mtime_ns)? {
            return Ok(sha);
        }
        let (identity, sha) = crate::hash::sha256_file(path)?;
        self.apply(
            vec![Change::RememberHash {
                path: key,
                size: identity.size,
                mtime_ns: identity.mtime_ns,
                sha256: sha.clone(),
            }],
            Durability::Normal,
        )?;
        Ok(sha)
    }

    /// Waits for the syncs of [`Durability::Full`] commits, commits
    /// everything with a full sync, folds the WAL into the main file and
    /// stops the writer.
    ///
    /// # Errors
    ///
    /// The final sync failed (the changes are still in the WAL file).
    pub fn close(mut self) -> Result<()> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> Result<()> {
        let Some(sender) = self.sender.take() else {
            return Ok(());
        };
        let (reply, pending) = reply_pair();
        let result = match sender.send(Request::Shutdown { reply }) {
            Ok(()) => pending.wait(),
            Err(_) => Err(StoreError::WriterStopped),
        };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        result
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        if let Err(error) = self.shutdown() {
            tracing::warn!(error = %error, "the library did not close cleanly");
        }
    }
}
