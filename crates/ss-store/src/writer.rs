//! The writer thread: the only code that writes to the store.
//!
//! Requests arrive on a channel. Consecutive change requests are batched
//! into one transaction, each in its own savepoint, so one refused change
//! does not undo its neighbours; every request is acknowledged after the
//! commit. Every batch commits with `synchronous = NORMAL`, so no save waits
//! for the disk. A request marked [`Durability::Full`] (a stage boundary) is
//! acknowledged only once the flusher thread has synced the WAL after the
//! commit, which is as safe from a power cut as `synchronous = FULL` (see
//! [`crate::flush`] for why). Closing the store commits with a full sync.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{
    self, Receiver, RecvTimeoutError, SendError, Sender, SyncSender, TryRecvError,
};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use ss_core::json::{self, Value};
use ss_core::{SermonMetadata, Stage};

use crate::edits::{self, CueEdit};
use crate::error::{Result, StoreError};
use crate::flush::{self, Shared};
use crate::legacy::shape::Shape;
use crate::pipeline::{self, JobChoice, Line, NewCut, RecognisedCue};
use crate::schema::{self, now_ms};
use crate::sources::{self, NewProject};
use crate::vocabulary;

/// Most change requests committed in one transaction.
const MAX_BATCH: usize = 256;

/// How long the writer waits with nothing to do before it asks the flusher
/// to checkpoint.
const IDLE: Duration = Duration::from_millis(250);

/// WAL pages before SQLite checkpoints during a commit. The flusher
/// checkpoints when the writer is idle and every few seconds while it is
/// busy, so this is only a ceiling for long bursts.
pub(crate) const AUTOCHECKPOINT_PAGES: i64 = 4_000;

/// How hard a commit holds on to the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Durability {
    /// An edit: safe from a crash of the app, committed without waiting
    /// for the disk (`synchronous = NORMAL` in WAL mode).
    #[default]
    Normal,
    /// A stage boundary: also safe from a power cut. Committed like an
    /// edit, and acknowledged once the WAL is synced.
    Full,
}

/// One change to the store.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// A person changed the words of a cue. Marks the cue and its cut as
    /// edited by a person, which protects the text from recognition.
    SetCueText { cue: i64, text: String },
    /// New start and end for a cue, in milliseconds.
    SetCueTimes {
        cue: i64,
        start_ms: i64,
        end_ms: i64,
    },
    /// New sermon details. Checked first with [`SermonMetadata::validate`].
    SetMetadata {
        project: String,
        metadata: SermonMetadata,
    },
    /// A new stage.
    SetStage { project: String, stage: Stage },
    /// Hides a project from the Library list, or shows it again. Hiding
    /// records when (`removed_at_ms`), unless it was already hidden;
    /// showing clears it.
    SetHidden { project: String, hidden: bool },
    /// Sets one setting.
    SetSetting { key: String, value: Value },
    /// Remembers a file's checksum for its size and modified time.
    RememberHash {
        path: String,
        size: i64,
        mtime_ns: i64,
        sha256: String,
    },
    /// Drops a project's oldest change-log entries beyond `keep`. Entries
    /// from the oldest named version on are kept, since going back to a
    /// version reads them; so is each version's own entry. Undo steps whose
    /// entries were dropped are forgotten.
    CompactChanges { project: String, keep: i64 },
    /// Adds a word or name to one of a project's Names and words lists
    /// (`vocabulary`, 1.1.1 `vocabulary.<list>`), at the end. Nothing
    /// changes when the list has it already (any capitals). Refused for an
    /// unknown list, an empty term, one over 200 characters, or a list that
    /// has 1,000 terms (1.1.1 `validate_profile`). Not logged: the
    /// transcript's Undo does not take a word out of the lists.
    AddVocabularyTerm {
        project: String,
        list: String,
        term: String,
    },
    /// Takes a word or name out of one of a project's Names and words
    /// lists (the term exactly as stored). Nothing changes when the list
    /// does not have it. Not logged.
    RemoveVocabularyTerm {
        project: String,
        list: String,
        term: String,
    },
    /// Adds a word to Added words, the library's own list that the
    /// spelling check knows for every sermon (Add to dictionary). Nothing
    /// changes when it has the word already (any capitals). Refused for an
    /// empty word, one over 200 characters, or a full list. Not logged.
    AddWord { term: String },
    /// Takes a word out of Added words (exactly as stored). Not logged.
    RemoveWord { term: String },
    /// Adds a correction to a project's Names and words, at the end, or
    /// changes the one with the same `rule_id` in its place. Refused for
    /// empty find text, find or replace text over 200 characters, or a
    /// project with 1,000 corrections already (1.1.1 `validate_profile`).
    /// Not logged.
    SetCorrection {
        project: String,
        rule: crate::vocabulary::CorrectionRow,
    },
    /// Removes a project's correction. Not logged.
    RemoveCorrection { project: String, rule_id: String },
    /// Turns the speech-model hint on or off, and sets the corrections
    /// policy (`suggest` or `approved`), for one project. `None` leaves it
    /// as it is. Kept where 1.1.1 keeps them, in the manifest's
    /// `vocabulary`. Not logged.
    SetVocabularyOptions {
        project: String,
        hints_enabled: Option<bool>,
        policy: Option<String>,
    },
    /// Replaces a project's whole Names and words (importing a list).
    /// Checked as 1.1.1's `validate_profile`; repeated terms in a list are
    /// kept once. Not logged.
    ReplaceVocabulary {
        project: String,
        rows: crate::vocabulary::VocabularyRows,
    },
    /// A person's edit of one sermon's lines: new words and, when going
    /// back to a version, new times, for the lines it touches only. Logged
    /// line by line and recorded as one undo step of `kind` (dropping
    /// anything that could be redone). With `merge_ms` above zero, an edit
    /// of the same kind and the same lines within that many milliseconds of
    /// the last step joins it, so one Undo reverses a burst of typing.
    /// Refused, with nothing changed, when a line is not in the cut or its
    /// words are no longer the `before` the edit was made from.
    EditCues {
        cut: i64,
        kind: String,
        merge_ms: i64,
        edits: Vec<CueEdit>,
    },
    /// Checking passages: review marks, with any line edits they go with,
    /// saved and logged as one undo step of `kind` (dropping anything that
    /// could be redone), so one Undo reverses a correction and its mark
    /// together. A mark with no state removes its row. Refused, with
    /// nothing changed, as [`Change::EditCues`], or when a mark names a
    /// line not in the cut. Marks the cut as not yet exported.
    Review {
        cut: i64,
        kind: String,
        edits: Vec<CueEdit>,
        marks: Vec<crate::review::ReviewMark>,
    },
    /// Who is speaking in the cut's recording: speakers added or renamed,
    /// parts added, changed or removed, the preacher chosen, or a guess
    /// replacing them all. Saved row by row and logged, as one undo step of
    /// `kind` on the cut's history (dropping anything that could be
    /// redone). Refused, with nothing changed, for an empty or too long
    /// name, a part that ends before it starts, or a speaker the recording
    /// does not have.
    Speakers {
        cut: i64,
        kind: String,
        writes: Vec<crate::speakers::SpeakerWrite>,
    },
    /// A person's change of a sermon's lines themselves (Edit lines and
    /// timings: join, split, add, remove, retime), saved and logged as one
    /// undo step of `kind`: new words and times for `edits`, the line
    /// `added` (shown after the line it names), and lines removed (`false`)
    /// or brought back (`true`) in `shown`. A removed line is hidden, never
    /// deleted. Refused, with nothing changed, as [`Change::EditCues`], for
    /// an added line with no words or times out of order, and for a line
    /// outside the section's bounds. Marks the cut as edited by a person.
    EditLines {
        cut: i64,
        kind: String,
        edits: Vec<CueEdit>,
        added: Option<crate::edits::NewLine>,
        shown: Vec<(i64, bool)>,
    },
    /// Undoes the cut's latest undo step that has not been undone. Logged.
    /// Nothing happens when there is none, or its log entries were
    /// compacted away. Refused when a line it touched has changed since.
    UndoEdit { cut: i64 },
    /// Redoes the cut's earliest undone step. Logged; as [`Change::UndoEdit`].
    RedoEdit { cut: i64 },
    /// Names the cut's transcript as it is now (a change-log position).
    /// Marks the cut as edited by a person, so a named version is never
    /// replaced by new recognition. Refused for an empty name or one over
    /// 200 characters.
    SaveVersion { cut: i64, name: String },
    /// Deletes a named version: it is no longer listed, and no longer keeps
    /// the history it needs from being trimmed. [`Change::RestoreVersion`]
    /// brings it back until that history is trimmed; then trimming removes
    /// its row. Not logged.
    DeleteVersion { version: i64 },
    /// Brings back a deleted named version (Undo). Refused once the history
    /// it needs has been trimmed. Not logged.
    RestoreVersion { version: i64 },
    /// Hides one of the versions 1.1.1 kept for a cut (`version`: `readable`
    /// or its position in `transcript_state.versions`), or shows it again.
    /// 1.1.1's own record of it is never changed. Not logged.
    SetOldVersionHidden {
        cut: i64,
        version: String,
        hidden: bool,
    },
    /// Saves one processing receipt (1.1.1 `processing_records[key]`),
    /// replacing the one with the same key and keeping its position. Not
    /// logged: a receipt says what the pipeline did, not what a person
    /// changed, so it is never undone.
    SetReceipt {
        project: String,
        key: String,
        record: Value,
    },
    /// Where processing has got: the stage, the stage to carry on from
    /// (1.1.1 `resume_stage`, set when it pauses, stops or fails) and the
    /// error to show. Not logged: it records what the pipeline did.
    SetJobStage {
        project: String,
        stage: Stage,
        resume_stage: Option<Stage>,
        error_message: Option<String>,
    },
    /// The service's lines as recognised: replaces that project's
    /// `service_segments` rows, marks the service analysed and records the
    /// working audio's length. Not logged.
    SetServiceLines {
        project: String,
        lines: Vec<Line>,
        duration_ms: Option<i64>,
    },
    /// Boundary proposals (1.1.1 `proposals`), and the first cut to make
    /// from the best of them when the project has no cut yet. Not logged.
    SetProposals {
        project: String,
        proposals: Value,
        first_cut: Option<NewCut>,
    },
    /// A cut's transcript as recognised: replaces its cues and words, and
    /// records the bounds it was made for. Refused with
    /// [`StoreError::EditedText`] when a person edited any of its text.
    /// Not logged.
    SetCutTranscript {
        project: String,
        cut: String,
        text_bounds: (i64, i64),
        cues: Vec<RecognisedCue>,
    },
    /// A person moved a section's start or end, in milliseconds from the
    /// start of the recording. Leaves it not approved (1.1.1 `_set_bounds`)
    /// and its lines untouched: [`Change::MergeCutText`] brings them up to
    /// date when the job queue runs. Logged. Refused for bounds outside the
    /// recording, in the wrong order, or under 1 second apart.
    SetCutBounds {
        project: String,
        cut: String,
        start_ms: i64,
        end_ms: i64,
    },
    /// A person approved a section's boundaries, or they were set aside.
    /// Logged. Approval is refused for bounds that cannot be used.
    SetCutApproved {
        project: String,
        cut: String,
        approved: bool,
    },
    /// A person added a section (1.1.1 "Add another section"). Logged.
    AddCut { project: String, cut: NewCut },
    /// A person renamed a section. Logged.
    RenameCut {
        project: String,
        cut: String,
        name: String,
    },
    /// A person deleted a section, with its lines. Logged. Refused for the
    /// only section.
    DeleteCut { project: String, cut: String },
    /// Brings a section's text up to date with its bounds without changing
    /// any line's words: lines outside are hidden and lines inside shown,
    /// new lines are added for audio it never had, and times are moved to
    /// count from the new start. Logs a named version of the text as it
    /// was, if asked and there are lines; nothing else is logged.
    MergeCutText {
        project: String,
        cut: String,
        merge: crate::cuts::MergeText,
    },
    /// The recording was found at another path with the same contents
    /// (SHA-256). Not logged.
    SetSource {
        project: String,
        path: String,
        size: i64,
        mtime_ns: i64,
    },
    /// Where this build writes a project's new files, when its own folder
    /// may not be written (a 1.1.1 project). Not logged.
    SetWorkFolder { project: String, folder: String },
    /// The recording's length, from the working audio's sample count: the
    /// one length every later step uses. Not logged.
    SetDuration { project: String, duration_ms: i64 },
    /// How to recognise the recording, kept for every later run. Not
    /// logged.
    SetJobChoice { project: String, choice: JobChoice },
    /// Someone asked for the recording to be processed (`true`: a place at
    /// the back of the line, kept if it has one), or it finished, failed or
    /// was paused or stopped (`false`). Kept so the line survives closing
    /// the app. Not logged.
    RequestJob { project: String, requested: bool },
    /// Adds a project for a new recording, queued and not yet processed.
    /// Refused when the id or folder is taken or the details are not valid.
    AddProject { project: NewProject },
    /// Records where one detail came from (1.1.1 `metadata_evidence[field]`):
    /// typed by a person (`"status": "manual"`) or heard in the recording
    /// and chosen by a person (`"approved inference"`), replacing what was
    /// kept for that field. Kept with the project's other 1.1.1 members, so
    /// it writes back to `job_manifest.json`. Not logged: the details change
    /// it goes with is.
    SetMetadataEvidence {
        project: String,
        field: String,
        evidence: Value,
    },
}

/// What a request did: for each change, the change-log position it was
/// recorded at (`None` for changes that are not logged or changed nothing).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Applied {
    pub logged: Vec<Option<i64>>,
}

/// The answer to a request, once its transaction has committed.
#[derive(Debug)]
pub struct Pending<T> {
    rx: Receiver<Result<T>>,
}

impl<T> Pending<T> {
    /// Waits for the commit.
    ///
    /// # Errors
    ///
    /// The request's own error, or [`StoreError::WriterStopped`].
    pub fn wait(self) -> Result<T> {
        self.rx.recv().map_err(|_| StoreError::WriterStopped)?
    }
}

pub(crate) type Task =
    Box<dyn FnOnce(&mut Connection) -> Result<Box<dyn std::any::Any + Send>> + Send>;

pub(crate) enum Request {
    Changes {
        changes: Vec<Change>,
        durability: Durability,
        reply: SyncSender<Result<Applied>>,
    },
    /// Work that needs the writing connection to itself (an import, a
    /// backup), committed with a full sync.
    Task {
        task: Task,
        reply: SyncSender<Result<Box<dyn std::any::Any + Send>>>,
    },
    Shutdown {
        reply: SyncSender<Result<()>>,
    },
}

pub(crate) fn reply_pair<T>() -> (SyncSender<Result<T>>, Pending<T>) {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    (tx, Pending { rx })
}

/// How the writer is started: the connection the flusher checkpoints with,
/// and the flush delay tests use to stand in for a slow disk.
pub(crate) struct Setup {
    pub(crate) checkpointer: Option<Connection>,
    pub(crate) flush_delay: Duration,
}

/// Where the answers to [`Durability::Full`] requests go once committed.
struct Flusher<'a> {
    /// The flusher thread, or `None` if it could not start: the writer then
    /// syncs and checkpoints itself, as before.
    tx: Option<Sender<flush::Job>>,
    wal: &'a Path,
    delay: Duration,
    shared: &'a Shared,
}

impl Flusher<'_> {
    fn answer(&self, waiting: Vec<flush::Waiting>) {
        if waiting.is_empty() {
            return;
        }
        let job = flush::Job::Answer(waiting);
        let job = match &self.tx {
            Some(tx) => match tx.send(job) {
                Ok(()) => return,
                Err(SendError(job)) => job,
            },
            None => job,
        };
        // No flusher: sync here, so the answer still waits for the disk.
        if let flush::Job::Answer(waiting) = job {
            flush::answer(waiting, &flush::sync_wal(self.wal, self.delay));
        }
    }

    /// Nothing to do for a while. Returns whether the writer should restart
    /// the WAL now.
    fn idle(&self, conn: &Connection, dirty: bool) -> bool {
        if dirty {
            match &self.tx {
                Some(tx) if tx.send(flush::Job::Idle).is_ok() => {}
                _ => {
                    // Fold the WAL into the main file while nobody waits.
                    if let Err(error) =
                        conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))
                    {
                        tracing::debug!(error = %error, "idle checkpoint skipped");
                    }
                }
            }
            return false;
        }
        self.shared.restart_wanted.swap(false, Ordering::AcqRel)
    }
}

/// The writer thread's loop. Returns when asked to shut down or when every
/// sender is gone, after the flusher has answered everything.
pub(crate) fn run(mut conn: Connection, rx: &Receiver<Request>, path: &Path, setup: Setup) {
    let wal = flush::wal_path(path);
    let shared = Shared::default();
    let mut shutdown = None;
    std::thread::scope(|scope| {
        let tx = setup.checkpointer.and_then(|checkpointer| {
            let (tx, flush_rx) = mpsc::channel();
            let (wal, shared, delay) = (&wal, &shared, setup.flush_delay);
            match std::thread::Builder::new()
                .name("ss-store-flusher".into())
                .spawn_scoped(scope, move || {
                    flush::run(&checkpointer, &flush_rx, wal, delay, shared);
                }) {
                Ok(_) => Some(tx),
                Err(error) => {
                    tracing::warn!(error = %error, "the flusher did not start; saving waits for the disk");
                    None
                }
            }
        });
        let flusher = Flusher {
            tx,
            wal: &wal,
            delay: setup.flush_delay,
            shared: &shared,
        };
        shutdown = serve(&mut conn, rx, &flusher);
        // Dropping the flusher's sender lets it answer what it holds and
        // stop; the scope waits for it.
    });
    let result = close(&conn);
    if let Some(reply) = shutdown {
        let _ = reply.send(result);
    }
    drop(conn);
    tracing::debug!(store = %path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(), "store closed");
}

/// Serves requests until a shutdown (returned) or until every sender is
/// gone.
fn serve(
    conn: &mut Connection,
    rx: &Receiver<Request>,
    flusher: &Flusher<'_>,
) -> Option<SyncSender<Result<()>>> {
    let mut held: Option<Request> = None;
    let mut dirty = false;
    loop {
        let first = match held.take() {
            Some(r) => r,
            None => match rx.recv_timeout(IDLE) {
                Ok(r) => r,
                Err(RecvTimeoutError::Timeout) => {
                    if flusher.idle(conn, dirty) {
                        // The flusher's checkpoint copied the whole WAL. The
                        // next commit starts it again and syncs its header:
                        // let that be this one, while nobody waits.
                        if let Err(error) = restart_wal(conn) {
                            tracing::debug!(error = %error, "WAL restart skipped");
                        }
                    }
                    dirty = false;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return None,
            },
        };
        dirty = true;
        match first {
            Request::Changes {
                changes,
                durability,
                reply,
            } => {
                let mut batch = vec![(changes, durability, reply)];
                while batch.len() < MAX_BATCH {
                    match rx.try_recv() {
                        Ok(Request::Changes {
                            changes,
                            durability,
                            reply,
                        }) => batch.push((changes, durability, reply)),
                        Ok(other) => {
                            held = Some(other);
                            break;
                        }
                        Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
                    }
                }
                let waiting = commit_batch(conn, batch);
                flusher.shared.commits.fetch_add(1, Ordering::AcqRel);
                // This commit restarted the WAL if it was due.
                flusher
                    .shared
                    .restart_wanted
                    .store(false, Ordering::Release);
                flusher.answer(waiting);
            }
            Request::Task { task, reply } => {
                let result = with_full_sync(conn, |_| Ok(())).and_then(|()| {
                    let out = task(conn);
                    // A task writes a lot (an import); fold it in now, while
                    // its caller waits anyway, not during the next edit.
                    let _ = conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()));
                    let _ = conn.pragma_update(None, "synchronous", "NORMAL");
                    out
                });
                dirty = false;
                flusher.shared.restart_wanted.store(true, Ordering::Release);
                let _ = reply.send(result);
            }
            Request::Shutdown { reply } => return Some(reply),
        }
    }
}

/// Starts the WAL again from the beginning after a checkpoint copied all of
/// it, by rewriting one value with itself (`user_version`, which only this
/// build sets). SQLite restarts the WAL at the first commit after such a
/// checkpoint and syncs the new header; doing it here keeps that sync out
/// of a person's save.
fn restart_wal(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    tx.pragma_update(None, "user_version", version)?;
    tx.commit()?;
    Ok(())
}

fn with_full_sync(conn: &Connection, f: impl FnOnce(&Connection) -> Result<()>) -> Result<()> {
    conn.pragma_update(None, "synchronous", "FULL")?;
    f(conn)
}

/// Writes everything to the main file with a full sync.
fn close(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    Ok(())
}

type Item = (Vec<Change>, Durability, SyncSender<Result<Applied>>);

/// Commits a batch with `synchronous = NORMAL` and answers every request
/// that need not wait for the disk: the [`Durability::Normal`] ones and any
/// that failed. Returns the answers to the [`Durability::Full`] ones, to be
/// sent once the WAL is synced (see [`crate::flush`]).
fn commit_batch(conn: &mut Connection, batch: Vec<Item>) -> Vec<flush::Waiting> {
    let mut results: Vec<Result<Applied>> = Vec::with_capacity(batch.len());
    let outcome = (|| -> Result<()> {
        let mut tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for (changes, _, _) in &batch {
            let mut sp = tx.savepoint()?;
            match apply_all(&sp, changes) {
                Ok(applied) => {
                    sp.commit()?;
                    results.push(Ok(applied));
                }
                Err(error) => {
                    sp.rollback()?;
                    results.push(Err(error));
                }
            }
        }
        tx.commit()?;
        Ok(())
    })();
    let mut waiting = Vec::new();
    match outcome {
        Ok(()) => {
            for ((_, durability, reply), result) in batch.into_iter().zip(results) {
                match (durability, result) {
                    (Durability::Full, Ok(applied)) => waiting.push((reply, applied)),
                    (_, result) => {
                        let _ = reply.send(result);
                    }
                }
            }
        }
        Err(error) => {
            tracing::warn!(error = %error, "a save did not commit");
            let message = error.to_string();
            for (_, _, reply) in batch {
                let _ = reply.send(Err(StoreError::Refused(message.clone())));
            }
        }
    }
    waiting
}

fn apply_all(conn: &Connection, changes: &[Change]) -> Result<Applied> {
    let mut logged = Vec::with_capacity(changes.len());
    let now = now_ms();
    for change in changes {
        logged.push(apply(conn, change, now)?);
    }
    Ok(Applied { logged })
}

pub(crate) fn log(
    conn: &Connection,
    project: &str,
    at: i64,
    kind: &str,
    target: &str,
    before: &Value,
    after: &Value,
) -> Result<i64> {
    conn.prepare_cached(
        "INSERT INTO changes (project, at_ms, kind, target, before, after) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        project,
        at,
        kind,
        target,
        json::canonical_json(before)?,
        json::canonical_json(after)?
    ])?;
    let seq = conn.last_insert_rowid();
    conn.prepare_cached("UPDATE projects SET updated_at_ms = ?2 WHERE id = ?1")?
        .execute(params![project, at])?;
    Ok(seq)
}

/// Rewrites an `extra` column after a column took over `keys`.
fn forget(extra: Option<String>, keys: &[&str]) -> Result<Option<String>> {
    if extra.is_none() {
        return Ok(None);
    }
    let mut shape = Shape::from_extra(extra.as_deref())?;
    for key in keys {
        shape.forget(key);
    }
    Ok(shape.to_extra())
}

pub(crate) struct CueAt {
    pub(crate) project: String,
    pub(crate) cut: i64,
    pub(crate) text: String,
    pub(crate) start_ms: i64,
    pub(crate) end_ms: i64,
    pub(crate) extra: Option<String>,
}

pub(crate) fn cue_at(conn: &Connection, cue: i64) -> Result<CueAt> {
    conn.prepare_cached(
        "SELECT k.project, c.cut, c.text, c.start_ms, c.end_ms, c.extra FROM cues c JOIN cuts k ON k.key = c.cut WHERE c.id = ?1",
    )?
    .query_row([cue], |r| {
        Ok(CueAt {
            project: r.get(0)?,
            cut: r.get(1)?,
            text: r.get(2)?,
            start_ms: r.get(3)?,
            end_ms: r.get(4)?,
            extra: r.get(5)?,
        })
    })
    .optional()?
    .ok_or(StoreError::NotFound { what: "line" })
}

fn project_extra(conn: &Connection, project: &str) -> Result<Option<String>> {
    conn.prepare_cached("SELECT extra FROM projects WHERE id = ?1")?
        .query_row([project], |r| r.get::<_, Option<String>>(0))
        .optional()?
        .ok_or(StoreError::NotFound { what: "recording" })
}

/// Sets a cue's words, marking the cue and its cut as edited by a person,
/// and logs the change. `None` when the text is already `text`.
pub(crate) fn set_cue_text(
    conn: &Connection,
    cue: i64,
    text: &str,
    now: i64,
) -> Result<Option<i64>> {
    let at = cue_at(conn, cue)?;
    if at.text == text {
        return Ok(None);
    }
    let extra = forget(at.extra, &["text"])?;
    conn.prepare_cached("UPDATE cues SET text = ?2, human_edited = 1, extra = ?3 WHERE id = ?1")?
        .execute(params![cue, text, extra])?;
    conn.prepare_cached("UPDATE cuts SET human_edited = 1 WHERE key = ?1 AND human_edited = 0")?
        .execute([at.cut])?;
    let seq = log(
        conn,
        &at.project,
        now,
        "cue.text",
        &cue.to_string(),
        &Value::from(at.text),
        &Value::from(text),
    )?;
    Ok(Some(seq))
}

/// Sets a cue's start and end and logs the change. `None` when they are
/// already those times.
pub(crate) fn set_cue_times(
    conn: &Connection,
    cue: i64,
    start_ms: i64,
    end_ms: i64,
    now: i64,
) -> Result<Option<i64>> {
    if start_ms < 0 || end_ms <= start_ms {
        return Err(StoreError::Refused(
            "The end time must come after the start time.".into(),
        ));
    }
    let at = cue_at(conn, cue)?;
    if (at.start_ms, at.end_ms) == (start_ms, end_ms) {
        return Ok(None);
    }
    let extra = forget(at.extra, &["start", "end"])?;
    conn.prepare_cached("UPDATE cues SET start_ms = ?2, end_ms = ?3, extra = ?4 WHERE id = ?1")?
        .execute(params![cue, start_ms, end_ms, extra])?;
    let pair = |a: i64, b: i64| Value::Array(vec![Value::from(a), Value::from(b)]);
    let seq = log(
        conn,
        &at.project,
        now,
        "cue.times",
        &cue.to_string(),
        &pair(at.start_ms, at.end_ms),
        &pair(start_ms, end_ms),
    )?;
    Ok(Some(seq))
}

fn apply(conn: &Connection, change: &Change, now: i64) -> Result<Option<i64>> {
    match change {
        Change::SetCueText { cue, text } => set_cue_text(conn, *cue, text, now),
        Change::SetCueTimes {
            cue,
            start_ms,
            end_ms,
        } => set_cue_times(conn, *cue, *start_ms, *end_ms, now),
        Change::SetMetadata { project, metadata } => {
            metadata
                .validate()
                .map_err(|e| StoreError::Refused(e.to_string()))?;
            let before = conn
                .prepare_cached(
                    "SELECT title, church, preacher, service_date, passage, series, topics FROM projects WHERE id = ?1",
                )?
                .query_row([project], |r| {
                    Ok(SermonMetadata {
                        title: r.get(0)?,
                        church: r.get(1)?,
                        preacher: r.get(2)?,
                        service_date: r.get(3)?,
                        passage: r.get(4)?,
                        series: r.get(5)?,
                        topics: r.get(6)?,
                    })
                })
                .optional()?
                .ok_or(StoreError::NotFound { what: "recording" })?;
            if before == *metadata {
                return Ok(None);
            }
            let extra = project_extra(conn, project)?;
            let extra = match extra {
                None => None,
                Some(text) => {
                    let mut shape = Shape::from_extra(Some(&text))?;
                    shape.forget("metadata");
                    let mut nested = shape.take_nested("metadata");
                    for key in SermonMetadata::FIELDS {
                        nested.forget(key);
                    }
                    shape.nested.push(("metadata".to_owned(), nested));
                    shape.to_extra()
                }
            };
            let m = metadata;
            conn.prepare_cached(
                "UPDATE projects SET title = ?2, church = ?3, preacher = ?4, service_date = ?5, passage = ?6,
                    series = ?7, topics = ?8, extra = ?9 WHERE id = ?1",
            )?
            .execute(params![
                project,
                m.title,
                m.church,
                m.preacher,
                m.service_date,
                m.passage,
                m.series,
                m.topics,
                extra
            ])?;
            let seq = log(
                conn,
                project,
                now,
                "project.metadata",
                project,
                &before.to_value(),
                &m.to_value(),
            )?;
            Ok(Some(seq))
        }
        Change::SetStage { project, stage } => {
            let before: String = conn
                .prepare_cached("SELECT stage FROM projects WHERE id = ?1")?
                .query_row([project], |r| r.get(0))
                .optional()?
                .ok_or(StoreError::NotFound { what: "recording" })?;
            if before == stage.as_str() {
                return Ok(None);
            }
            let extra = forget(project_extra(conn, project)?, &["stage"])?;
            conn.prepare_cached("UPDATE projects SET stage = ?2, extra = ?3 WHERE id = ?1")?
                .execute(params![project, stage.as_str(), extra])?;
            let seq = log(
                conn,
                project,
                now,
                "project.stage",
                project,
                &Value::from(before),
                &Value::from(stage.as_str()),
            )?;
            Ok(Some(seq))
        }
        Change::SetHidden { project, hidden } => {
            // A removal keeps the time it was first made; putting back
            // clears it.
            let n = conn
                .prepare_cached(
                    "UPDATE projects SET
                        removed_at_ms = CASE WHEN NOT ?2 THEN NULL WHEN hidden THEN removed_at_ms ELSE ?3 END,
                        hidden = ?2
                     WHERE id = ?1",
                )?
                .execute(params![project, hidden, now])?;
            if n == 0 {
                return Err(StoreError::NotFound { what: "recording" });
            }
            Ok(None)
        }
        Change::SetSetting { key, value } => {
            let text = json::canonical_json(value)?;
            conn.prepare_cached(
                "INSERT INTO settings (key, position, value)
                 VALUES (?1, (SELECT COALESCE(MAX(position), -1) + 1 FROM settings), ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )?
            .execute(params![key, text])?;
            Ok(None)
        }
        Change::RememberHash {
            path,
            size,
            mtime_ns,
            sha256,
        } => {
            conn.prepare_cached(
                "INSERT INTO hash_cache (path, size, mtime_ns, sha256) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(path) DO UPDATE SET size = excluded.size, mtime_ns = excluded.mtime_ns, sha256 = excluded.sha256",
            )?
            .execute(params![path, size, mtime_ns, sha256])?;
            Ok(None)
        }
        Change::CompactChanges { project, keep } => {
            edits::compact(conn, project, *keep)?;
            Ok(None)
        }
        Change::AddVocabularyTerm {
            project,
            list,
            term,
        } => {
            vocabulary::add_term(conn, project, list, term)?;
            Ok(None)
        }
        Change::RemoveVocabularyTerm {
            project,
            list,
            term,
        } => {
            vocabulary::remove_term(conn, project, list, term)?;
            Ok(None)
        }
        Change::AddWord { term } => {
            vocabulary::add_word(conn, term, now)?;
            Ok(None)
        }
        Change::RemoveWord { term } => {
            vocabulary::remove_word(conn, term)?;
            Ok(None)
        }
        Change::SetCorrection { project, rule } => {
            vocabulary::set_correction(conn, project, rule)?;
            Ok(None)
        }
        Change::RemoveCorrection { project, rule_id } => {
            vocabulary::remove_correction(conn, project, rule_id)?;
            Ok(None)
        }
        Change::SetVocabularyOptions {
            project,
            hints_enabled,
            policy,
        } => {
            vocabulary::set_options(conn, project, *hints_enabled, policy.as_deref())?;
            Ok(None)
        }
        Change::ReplaceVocabulary { project, rows } => {
            vocabulary::replace(conn, project, rows)?;
            Ok(None)
        }
        Change::EditCues {
            cut,
            kind,
            merge_ms,
            edits,
        } => edits::edit_cues(conn, *cut, kind, *merge_ms, edits, &[], now),
        Change::Review {
            cut,
            kind,
            edits,
            marks,
        } => edits::edit_cues(conn, *cut, kind, 0, edits, marks, now),
        Change::Speakers { cut, kind, writes } => {
            crate::speakers::apply(conn, *cut, kind, writes, now)
        }
        Change::EditLines {
            cut,
            kind,
            edits,
            added,
            shown,
        } => edits::edit_lines(
            conn,
            *cut,
            kind,
            edits::LinesChange {
                edits,
                added: added.as_ref(),
                shown,
            },
            now,
        ),
        Change::UndoEdit { cut } => edits::undo(conn, *cut, now),
        Change::RedoEdit { cut } => edits::redo(conn, *cut, now),
        Change::SaveVersion { cut, name } => edits::save_version(conn, *cut, name, now),
        Change::DeleteVersion { version } => {
            edits::delete_version(conn, *version, now)?;
            Ok(None)
        }
        Change::RestoreVersion { version } => {
            edits::restore_version(conn, *version)?;
            Ok(None)
        }
        Change::SetOldVersionHidden {
            cut,
            version,
            hidden,
        } => {
            edits::set_old_version_hidden(conn, *cut, version, *hidden)?;
            Ok(None)
        }
        Change::SetReceipt {
            project,
            key,
            record,
        } => {
            let text_of = |k: &str| record.get(k).and_then(Value::as_str).map(str::to_owned);
            // The same text form the importer stores.
            let n = conn
                .prepare_cached(
                    "INSERT INTO receipts (project, key, position, status, input_fingerprint, record)
                     SELECT ?1, ?2, (SELECT COALESCE(MAX(position), -1) + 1 FROM receipts WHERE project = ?1), ?3, ?4, ?5
                     WHERE EXISTS (SELECT 1 FROM projects WHERE id = ?1)
                     ON CONFLICT(project, key) DO UPDATE SET status = excluded.status,
                       input_fingerprint = excluded.input_fingerprint, record = excluded.record",
                )?
                .execute(params![
                    project,
                    key,
                    text_of("status"),
                    text_of("input_fingerprint"),
                    json::python_indented_json(record, 0),
                ])?;
            if n == 0 {
                return Err(StoreError::NotFound { what: "recording" });
            }
            Ok(None)
        }
        Change::SetJobStage {
            project,
            stage,
            resume_stage,
            error_message,
        } => {
            pipeline::set_job_stage(
                conn,
                project,
                *stage,
                *resume_stage,
                error_message.as_deref(),
                now,
            )?;
            Ok(None)
        }
        Change::SetServiceLines {
            project,
            lines,
            duration_ms,
        } => {
            pipeline::set_service_lines(conn, project, lines, *duration_ms, now)?;
            Ok(None)
        }
        Change::SetProposals {
            project,
            proposals,
            first_cut,
        } => {
            pipeline::set_proposals(conn, project, proposals, first_cut.as_ref(), now)?;
            Ok(None)
        }
        Change::SetCutTranscript {
            project,
            cut,
            text_bounds,
            cues,
        } => {
            pipeline::set_cut_transcript(conn, project, cut, *text_bounds, cues, now)?;
            Ok(None)
        }
        Change::SetCutBounds {
            project,
            cut,
            start_ms,
            end_ms,
        } => crate::cuts::set_bounds(conn, project, cut, *start_ms, *end_ms, now),
        Change::SetCutApproved {
            project,
            cut,
            approved,
        } => crate::cuts::set_approved(conn, project, cut, *approved, now),
        Change::AddCut { project, cut } => crate::cuts::add(conn, project, cut, now),
        Change::RenameCut { project, cut, name } => {
            crate::cuts::rename(conn, project, cut, name, now)
        }
        Change::DeleteCut { project, cut } => crate::cuts::delete(conn, project, cut, now),
        Change::MergeCutText {
            project,
            cut,
            merge,
        } => crate::cuts::merge_text(conn, project, cut, merge, now),
        Change::SetSource {
            project,
            path,
            size,
            mtime_ns,
        } => {
            pipeline::set_source(conn, project, path, *size, *mtime_ns, now)?;
            Ok(None)
        }
        Change::SetWorkFolder { project, folder } => {
            pipeline::set_work_folder(conn, project, folder)?;
            Ok(None)
        }
        Change::SetDuration {
            project,
            duration_ms,
        } => {
            pipeline::set_duration(conn, project, *duration_ms)?;
            Ok(None)
        }
        Change::SetJobChoice { project, choice } => {
            pipeline::set_job_choice(conn, project, choice)?;
            Ok(None)
        }
        Change::RequestJob { project, requested } => {
            pipeline::request_job(conn, project, *requested)?;
            Ok(None)
        }
        Change::AddProject { project } => {
            sources::add_project(conn, project, now)?;
            Ok(None)
        }
        Change::SetMetadataEvidence {
            project,
            field,
            evidence,
        } => {
            pipeline::set_metadata_evidence(conn, project, field, evidence)?;
            Ok(None)
        }
    }
}

/// Backs the store up from the writer's connection.
pub(crate) fn backup_task(path: PathBuf, label: String) -> Task {
    Box::new(move |conn: &mut Connection| {
        let target = schema::backup_to(conn, &path, &label)?;
        Ok(Box::new(target) as Box<dyn std::any::Any + Send>)
    })
}
