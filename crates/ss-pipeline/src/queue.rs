//! The job queue: start, pause, resume and stop, per recording.
//!
//! - **One recognition at a time.** A job runs in a [`Lane`]: one worker
//!   takes [`Lane::Recognition`] jobs, in the order they were started, and
//!   a small pool takes [`Lane::Light`] jobs (hashing, peaks, export)
//!   alongside it.
//! - **Only what was asked for.** [`Queue::start`] queues the one recording
//!   named and nothing else (1.1.1 `application/controller.py:435` started
//!   every unfinished recording once the current one was done).
//! - **Stopping.** Each running job has a [`JobCancel`], which sets both
//!   the speech engine's flag and FFmpeg's, so pause and stop take effect
//!   at the next checkpoint, well within a second. Pausing keeps every
//!   finished chunk; resuming carries on from them.
//! - **Retry.** A transient file error (a file another program holds for a
//!   moment, a recording still being copied) is tried again after a pause
//!   that doubles each time ([`Backoff`]).
//! - **Closing.** [`Queue::shutdown`] stops every job as
//!   [`StopReason::Shutdown`]: its stage stays as it was, and so does the
//!   request [`Runner::queued`] saved, so the next start finds it and
//!   carries on.
//! - **Events.** Every change is sent to the [`Observer`] as a [`JobEvent`]
//!   whose `sequence` is one more than the last, in the order the changes
//!   happened, so a missed event shows as a gap. Progress goes only to
//!   events, never to the store's change log.
//!
//! [`recording`] is the [`Runner`] that processes a recording; [`relink`]
//! finds a moved recording by its SHA-256.

pub mod recording;
pub mod relink;

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ss_core::Stage;
use ss_media::{Cancel, MediaError};
use ss_speech::CancelFlag;

use crate::stages::PipelineError;

/// Which workers run a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    /// Speech recognition: one at a time.
    Recognition,
    /// Short work that may run beside recognition.
    Light,
}

/// Why a running job was asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StopReason {
    /// The app is closing; carry on at the next start.
    Shutdown = 1,
    /// Paused by a person: keep what is done, carry on when resumed.
    Pause = 2,
    /// Stopped by a person.
    Cancel = 3,
}

impl StopReason {
    fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Shutdown),
            2 => Some(Self::Pause),
            3 => Some(Self::Cancel),
            _ => None,
        }
    }
}

/// A running job's stop switch. Setting it sets both the speech engine's
/// [`CancelFlag`] and FFmpeg's [`Cancel`], so whatever the job is doing
/// stops at its next checkpoint. Cheap to clone; clones share the switch.
#[derive(Debug, Clone, Default)]
pub struct JobCancel {
    media: Arc<AtomicBool>,
    speech: CancelFlag,
    reason: Arc<AtomicU8>,
}

impl JobCancel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The switch as FFmpeg's [`Cancel`]: the same flag, not a copy.
    #[must_use]
    pub fn media(&self) -> Cancel {
        Cancel::from_flag(Arc::clone(&self.media))
    }

    /// The switch as the speech engine's [`CancelFlag`].
    #[must_use]
    pub fn speech(&self) -> &CancelFlag {
        &self.speech
    }

    /// Asks the job to stop. A stronger reason replaces a weaker one: a
    /// stop after a pause is a stop, and closing never undoes a pause.
    pub fn stop(&self, reason: StopReason) {
        self.reason.fetch_max(reason as u8, Ordering::SeqCst);
        self.media.store(true, Ordering::SeqCst);
        self.speech.cancel();
    }

    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.media.load(Ordering::SeqCst) || self.speech.is_cancelled()
    }

    /// Why it was asked to stop, if it was.
    #[must_use]
    pub fn reason(&self) -> Option<StopReason> {
        StopReason::from_code(self.reason.load(Ordering::SeqCst))
    }

    /// Waits for `time`, or less if the job is asked to stop. Returns
    /// whether the whole time passed.
    #[must_use]
    pub fn sleep(&self, time: Duration) -> bool {
        let until = Instant::now() + time;
        loop {
            if self.is_stopped() {
                return false;
            }
            let now = Instant::now();
            if now >= until {
                return true;
            }
            std::thread::sleep((until - now).min(Duration::from_millis(20)));
        }
    }
}

/// Why a job did not finish. Messages are for volunteers.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct JobError {
    pub message: String,
    /// Worth trying again shortly: another program held a file for a
    /// moment, or the recording was still being copied.
    pub transient: bool,
}

impl JobError {
    /// An error that trying again will not fix.
    pub fn lasting(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            transient: false,
        }
    }

    /// An error that may pass if tried again shortly.
    pub fn transient(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            transient: true,
        }
    }
}

fn io_is_transient(error: &std::io::Error) -> bool {
    use std::io::ErrorKind;
    ss_core::atomic::is_transient(error)
        || matches!(
            error.kind(),
            ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut
        )
}

fn media_is_transient(error: &MediaError) -> bool {
    match error {
        MediaError::Io { source, .. } => io_is_transient(source),
        MediaError::FileChanged { .. } => true,
        MediaError::Write(ss_core::atomic::WriteError::Busy { .. }) => true,
        _ => false,
    }
}

impl From<&PipelineError> for JobError {
    fn from(error: &PipelineError) -> Self {
        let transient = match error {
            PipelineError::Media(media) => media_is_transient(media),
            PipelineError::Write(ss_core::atomic::WriteError::Busy { .. }) => true,
            _ => false,
        };
        Self {
            message: error.to_string(),
            transient,
        }
    }
}

/// How a run ended other than by finishing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    /// It stopped because its [`JobCancel`] was set.
    Stopped,
    Failed(JobError),
}

impl From<PipelineError> for RunError {
    fn from(error: PipelineError) -> Self {
        match error {
            PipelineError::Cancelled => Self::Stopped,
            other => Self::Failed(JobError::from(&other)),
        }
    }
}

impl From<JobError> for RunError {
    fn from(error: JobError) -> Self {
        Self::Failed(error)
    }
}

/// How far a job has got.
#[derive(Debug, Clone, PartialEq)]
pub struct JobProgress {
    /// The step being worked on.
    pub stage: Stage,
    /// Of that step, 0 to 1, when it is known.
    pub fraction: Option<f64>,
    /// About how long the step has left, once there is enough to judge.
    pub eta: Option<Duration>,
}

impl JobProgress {
    fn percent(&self) -> Option<i64> {
        // A fraction is 0 to 1, so the percent fits.
        #[allow(clippy::cast_possible_truncation)]
        self.fraction
            .map(|f| (f.clamp(0.0, 1.0) * 100.0).floor() as i64)
    }
}

/// What a running job is given.
pub struct JobContext<'a> {
    pub project: &'a str,
    pub cancel: &'a JobCancel,
    /// 1 for the first try, 2 for the first retry, and so on.
    pub attempt: u32,
    progress: Reporter,
}

/// Where a job reports progress; see [`JobContext::reporter`].
pub type Reporter = Arc<dyn Fn(JobProgress) + Send + Sync>;

impl std::fmt::Debug for JobContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JobContext")
            .field("project", &self.project)
            .field("attempt", &self.attempt)
            .finish_non_exhaustive()
    }
}

impl JobContext<'_> {
    /// Reports progress. Cheap; call it as often as there is news.
    pub fn progress(&self, progress: JobProgress) {
        (self.progress)(progress);
    }

    /// The progress callback itself, for work that needs to own it.
    #[must_use]
    pub fn reporter(&self) -> Reporter {
        Arc::clone(&self.progress)
    }
}

/// The work the queue runs, and where it keeps what it must remember.
///
/// The hooks run on a queue thread while the queue is locked, so they
/// must be short (one row-level save) and must not call the queue.
pub trait Runner: Send + Sync + 'static {
    /// Which workers run `project`'s job.
    fn lane(&self, _project: &str) -> Lane {
        Lane::Recognition
    }

    /// Does the work. Returns the stage reached (such as boundaries to
    /// check). Must return soon after `job.cancel` is set.
    ///
    /// # Errors
    ///
    /// [`RunError::Stopped`] when stopped, or why it failed.
    fn run(&self, job: &JobContext<'_>) -> Result<Stage, RunError>;

    /// A job was queued (started or resumed), so the request can be kept
    /// for the next start.
    fn queued(&self, _project: &str) {}

    /// A job was paused, stopped or interrupted by closing; also called
    /// for a waiting job that is paused or stopped.
    fn stopped(&self, _project: &str, _reason: StopReason) {}

    /// A job failed, after any retries.
    fn failed(&self, _project: &str, _error: &JobError) {}

    /// A job finished, reaching `stage`.
    fn finished(&self, _project: &str, _stage: Stage) {}
}

/// What happened to a job.
#[derive(Debug, Clone, PartialEq)]
pub enum JobEventKind {
    /// Waiting for its turn.
    Queued,
    /// Running, on its `attempt`th try.
    Started {
        attempt: u32,
    },
    Progress(JobProgress),
    /// A transient error; it runs again after `delay`.
    Retrying {
        attempt: u32,
        delay: Duration,
        message: String,
    },
    Paused,
    Cancelled,
    /// Stopped because the app is closing; it carries on at the next start.
    Interrupted,
    Finished {
        stage: Stage,
    },
    Failed {
        message: String,
    },
}

/// One change to a job. `sequence` is one more than the previous event's.
#[derive(Debug, Clone, PartialEq)]
pub struct JobEvent {
    pub sequence: u64,
    pub project: String,
    pub kind: JobEventKind,
}

/// Where events go. Called with the queue locked, so events arrive in
/// order: it must be quick (send to a channel) and must not call the queue.
pub type Observer = Arc<dyn Fn(&JobEvent) + Send + Sync>;

/// How long to wait before each retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    /// Tries in all, the first included.
    pub attempts: u32,
    pub first: Duration,
    pub max: Duration,
}

impl Default for Backoff {
    /// Five tries: after 2, 4, 8 and 16 seconds.
    fn default() -> Self {
        Self {
            attempts: 5,
            first: Duration::from_secs(2),
            max: Duration::from_secs(30),
        }
    }
}

impl Backoff {
    /// The wait before try `attempt + 1`.
    #[must_use]
    pub fn delay(&self, attempt: u32) -> Duration {
        let doubled = self
            .first
            .saturating_mul(1_u32 << attempt.saturating_sub(1).min(16));
        doubled.min(self.max)
    }
}

/// How the queue is set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueConfig {
    /// Workers for [`Lane::Light`] jobs.
    pub light_workers: usize,
    pub retry: Backoff,
}

impl Default for QueueConfig {
    fn default() -> Self {
        Self {
            light_workers: 2,
            retry: Backoff::default(),
        }
    }
}

/// Where a job is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Waiting,
    Running,
    Paused,
}

/// A job the queue holds.
#[derive(Debug, Clone, PartialEq)]
pub struct JobStatus {
    pub project: String,
    pub lane: Lane,
    pub state: JobState,
    pub progress: Option<JobProgress>,
    pub attempt: u32,
}

/// What [`Queue::start`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Started {
    /// Queued; it runs when its lane is free.
    Queued,
    /// It was already waiting or running; nothing changed.
    Already,
}

/// Why a control did nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum QueueError {
    #[error("This recording is not being processed.")]
    NotInQueue,
    #[error("Sermon Studio is closing.")]
    Closing,
}

struct Entry {
    lane: Lane,
    state: JobState,
    cancel: JobCancel,
    progress: Option<JobProgress>,
    attempt: u32,
    /// The order it was started in, so the status lists jobs that way.
    order: u64,
    /// Started again while it was stopping: queue it once it has stopped.
    requeue: bool,
}

#[derive(Default)]
struct State {
    jobs: HashMap<String, Entry>,
    recognition: VecDeque<String>,
    light: VecDeque<String>,
    closing: bool,
    sequence: u64,
    started: u64,
    running_workers: usize,
}

impl State {
    fn lane_mut(&mut self, lane: Lane) -> &mut VecDeque<String> {
        match lane {
            Lane::Recognition => &mut self.recognition,
            Lane::Light => &mut self.light,
        }
    }
}

struct Shared {
    state: Mutex<State>,
    /// Signalled when a job is queued or the queue closes.
    work: Condvar,
    /// Signalled when a worker ends.
    ended: Condvar,
    runner: Arc<dyn Runner>,
    observer: Observer,
    config: QueueConfig,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends one event, numbered in order. Call with the queue locked.
    fn emit(&self, state: &mut State, project: &str, kind: JobEventKind) {
        state.sequence += 1;
        (self.observer)(&JobEvent {
            sequence: state.sequence,
            project: project.to_owned(),
            kind,
        });
    }
}

/// The job queue. Dropping it shuts it down.
pub struct Queue {
    shared: Arc<Shared>,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue")
            .field("config", &self.shared.config)
            .finish_non_exhaustive()
    }
}

/// How a run ended, after retries.
enum Outcome {
    Finished(Stage),
    Stopped(StopReason),
    Failed(JobError),
}

impl Queue {
    /// Starts the workers.
    ///
    /// # Errors
    ///
    /// A worker thread could not be started.
    pub fn new(
        runner: Arc<dyn Runner>,
        observer: Observer,
        config: QueueConfig,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            work: Condvar::new(),
            ended: Condvar::new(),
            runner,
            observer,
            config,
        });
        let queue = Self {
            shared,
            workers: Mutex::new(Vec::new()),
        };
        let lanes = std::iter::once(Lane::Recognition).chain(std::iter::repeat_n(
            Lane::Light,
            config.light_workers.max(1),
        ));
        for (i, lane) in lanes.enumerate() {
            let shared = Arc::clone(&queue.shared);
            shared.lock().running_workers += 1;
            let spawned = std::thread::Builder::new()
                .name(format!("ss-jobs-{i}"))
                .spawn(move || worker(shared, lane));
            match spawned {
                Ok(handle) => queue
                    .workers
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(handle),
                Err(error) => {
                    queue.shared.lock().running_workers -= 1;
                    queue.shutdown(Duration::from_secs(1));
                    return Err(error);
                }
            }
        }
        Ok(queue)
    }

    /// Queues `project`, and only it. A paused job is resumed. Starting a
    /// job that is already waiting or running changes nothing; one that is
    /// still stopping after a pause or stop is queued again once it has.
    ///
    /// # Errors
    ///
    /// [`QueueError::Closing`] once [`Queue::shutdown`] has begun.
    pub fn start(&self, project: &str) -> Result<Started, QueueError> {
        let mut state = self.shared.lock();
        if state.closing {
            return Err(QueueError::Closing);
        }
        match state.jobs.get_mut(project) {
            Some(entry) if entry.state == JobState::Running && entry.cancel.is_stopped() => {
                entry.requeue = true;
                return Ok(Started::Queued);
            }
            Some(entry) if entry.state != JobState::Paused => return Ok(Started::Already),
            Some(_) => {}
            None => {
                let lane = self.shared.runner.lane(project);
                state.started += 1;
                let order = state.started;
                state.jobs.insert(
                    project.to_owned(),
                    Entry {
                        lane,
                        state: JobState::Paused,
                        cancel: JobCancel::new(),
                        progress: None,
                        attempt: 0,
                        order,
                        requeue: false,
                    },
                );
            }
        }
        self.shared.queue_paused(&mut state, project);
        Ok(Started::Queued)
    }
}

impl Shared {
    /// Moves a paused entry to the back of its lane.
    fn queue_paused(&self, state: &mut State, project: &str) {
        let Some(entry) = state.jobs.get_mut(project) else {
            return;
        };
        entry.state = JobState::Waiting;
        entry.cancel = JobCancel::new();
        entry.requeue = false;
        let lane = entry.lane;
        state.lane_mut(lane).push_back(project.to_owned());
        self.runner.queued(project);
        self.emit(state, project, JobEventKind::Queued);
        self.work.notify_all();
    }
}

impl Queue {
    /// Pauses `project`: a waiting job leaves its lane, a running job stops
    /// at its next checkpoint, keeping what it finished.
    ///
    /// # Errors
    ///
    /// [`QueueError::NotInQueue`] if it is not waiting or running.
    pub fn pause(&self, project: &str) -> Result<(), QueueError> {
        let mut state = self.shared.lock();
        let Some(entry) = state.jobs.get(project) else {
            return Err(QueueError::NotInQueue);
        };
        match entry.state {
            JobState::Paused => Ok(()),
            JobState::Running => {
                entry.cancel.stop(StopReason::Pause);
                if let Some(entry) = state.jobs.get_mut(project) {
                    entry.requeue = false;
                }
                Ok(())
            }
            JobState::Waiting => {
                let lane = entry.lane;
                state.lane_mut(lane).retain(|p| p != project);
                if let Some(entry) = state.jobs.get_mut(project) {
                    entry.state = JobState::Paused;
                }
                self.shared.runner.stopped(project, StopReason::Pause);
                self.shared.emit(&mut state, project, JobEventKind::Paused);
                Ok(())
            }
        }
    }

    /// Carries on with a paused job, or starts one the queue does not hold
    /// (one paused before the app was last closed).
    ///
    /// # Errors
    ///
    /// [`QueueError::Closing`] once [`Queue::shutdown`] has begun.
    pub fn resume(&self, project: &str) -> Result<Started, QueueError> {
        self.start(project)
    }

    /// Stops `project`. A waiting or paused job is dropped at once; a
    /// running one stops at its next checkpoint, keeping what it finished.
    ///
    /// # Errors
    ///
    /// [`QueueError::NotInQueue`] if the queue does not hold it.
    pub fn cancel(&self, project: &str) -> Result<(), QueueError> {
        let mut state = self.shared.lock();
        let Some(entry) = state.jobs.get(project) else {
            return Err(QueueError::NotInQueue);
        };
        match entry.state {
            JobState::Running => {
                entry.cancel.stop(StopReason::Cancel);
                if let Some(entry) = state.jobs.get_mut(project) {
                    entry.requeue = false;
                }
                Ok(())
            }
            JobState::Waiting | JobState::Paused => {
                let lane = entry.lane;
                state.lane_mut(lane).retain(|p| p != project);
                state.jobs.remove(project);
                self.shared.runner.stopped(project, StopReason::Cancel);
                self.shared
                    .emit(&mut state, project, JobEventKind::Cancelled);
                Ok(())
            }
        }
    }

    /// Every job the queue holds, in the order they were started.
    #[must_use]
    pub fn status(&self) -> Vec<JobStatus> {
        let state = self.shared.lock();
        let mut jobs: Vec<(u64, JobStatus)> = state
            .jobs
            .iter()
            .map(|(project, e)| {
                (
                    e.order,
                    JobStatus {
                        project: project.clone(),
                        lane: e.lane,
                        state: e.state,
                        progress: e.progress.clone(),
                        attempt: e.attempt,
                    },
                )
            })
            .collect();
        jobs.sort_by_key(|(order, _)| *order);
        jobs.into_iter().map(|(_, s)| s).collect()
    }

    /// The last event's sequence (0 before the first).
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.shared.lock().sequence
    }

    /// Stops every running job as [`StopReason::Shutdown`], takes no new
    /// ones, and waits up to `timeout` for the workers to end. Waiting
    /// jobs are left as they are, for the next start. Returns whether every
    /// worker ended in time.
    pub fn shutdown(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self.shared.lock();
        state.closing = true;
        for entry in state.jobs.values() {
            if entry.state == JobState::Running {
                entry.cancel.stop(StopReason::Shutdown);
            }
        }
        self.shared.work.notify_all();
        while state.running_workers > 0 {
            let now = Instant::now();
            if now >= deadline {
                tracing::warn!("a job did not stop in time; closing anyway");
                return false;
            }
            state = self
                .shared
                .ended
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        drop(state);
        let workers =
            std::mem::take(&mut *self.workers.lock().unwrap_or_else(PoisonError::into_inner));
        for handle in workers {
            let _ = handle.join();
        }
        true
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        self.shutdown(Duration::from_secs(5));
    }
}

/// One worker: takes the next job in its lane and runs it, until closing.
/// Recognition runs below normal priority (PLAN section 3.3), so editing
/// stays quick while it works.
fn worker(shared: Arc<Shared>, lane: Lane) {
    if lane == Lane::Recognition && !ss_speech::threads::lower_current_thread_priority() {
        tracing::debug!("the recognition worker kept normal priority");
    }
    while let Some((project, cancel)) = next_job(&shared, lane) {
        let outcome = run_with_retry(&shared, &project, &cancel);
        finish(&shared, &project, outcome);
    }
    let mut state = shared.lock();
    state.running_workers -= 1;
    shared.ended.notify_all();
}

/// Waits for the next job in `lane` and marks it running; `None` once the
/// queue is closing.
fn next_job(shared: &Shared, lane: Lane) -> Option<(String, JobCancel)> {
    let mut state = shared.lock();
    loop {
        if state.closing {
            return None;
        }
        if let Some(project) = state.lane_mut(lane).pop_front() {
            let entry = state.jobs.get_mut(&project)?;
            entry.state = JobState::Running;
            entry.attempt = 1;
            entry.progress = None;
            let cancel = entry.cancel.clone();
            shared.emit(&mut state, &project, JobEventKind::Started { attempt: 1 });
            return Some((project, cancel));
        }
        state = shared
            .work
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

/// A step and its whole per cent, to tell news from repeats.
type NewsKey = (Stage, Option<i64>);

/// Runs a job, trying again after a transient error.
fn run_with_retry(shared: &Arc<Shared>, project: &str, cancel: &JobCancel) -> Outcome {
    let stopped = || Outcome::Stopped(cancel.reason().unwrap_or(StopReason::Shutdown));
    let last: Arc<Mutex<Option<NewsKey>>> = Arc::new(Mutex::new(None));
    let report: Reporter = {
        let shared = Arc::clone(shared);
        let last = Arc::clone(&last);
        let project = project.to_owned();
        Arc::new(move |progress: JobProgress| {
            let key = (progress.stage, progress.percent());
            {
                let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
                // Only news: a new step, or a whole per cent more.
                if *last == Some(key) {
                    return;
                }
                *last = Some(key);
            }
            let mut state = shared.lock();
            if let Some(entry) = state.jobs.get_mut(&project) {
                entry.progress = Some(progress.clone());
            }
            shared.emit(&mut state, &project, JobEventKind::Progress(progress));
        })
    };
    let mut attempt = 1;
    loop {
        let context = JobContext {
            project,
            cancel,
            attempt,
            progress: Arc::clone(&report),
        };
        let result =
            catch_unwind(AssertUnwindSafe(|| shared.runner.run(&context))).unwrap_or_else(|_| {
                tracing::error!("a job stopped unexpectedly");
                Err(RunError::Failed(JobError::lasting(
                    "Sermon Studio hit a problem it did not expect. Try again.",
                )))
            });
        match result {
            Ok(stage) => return Outcome::Finished(stage),
            Err(_) if cancel.is_stopped() => return stopped(),
            Err(RunError::Stopped) => return stopped(),
            Err(RunError::Failed(error))
                if error.transient && attempt < shared.config.retry.attempts =>
            {
                let delay = shared.config.retry.delay(attempt);
                tracing::info!(
                    attempt,
                    delay_ms = delay.as_millis(),
                    "a file was busy; trying again"
                );
                attempt += 1;
                {
                    let mut state = shared.lock();
                    if let Some(entry) = state.jobs.get_mut(project) {
                        entry.attempt = attempt;
                    }
                    shared.emit(
                        &mut state,
                        project,
                        JobEventKind::Retrying {
                            attempt,
                            delay,
                            message: error.message.clone(),
                        },
                    );
                }
                if !cancel.sleep(delay) {
                    return stopped();
                }
                *last.lock().unwrap_or_else(PoisonError::into_inner) = None;
                let mut state = shared.lock();
                shared.emit(&mut state, project, JobEventKind::Started { attempt });
            }
            Err(RunError::Failed(error)) => return Outcome::Failed(error),
        }
    }
}

/// Records how a job ended and tells the observer.
fn finish(shared: &Shared, project: &str, outcome: Outcome) {
    let mut state = shared.lock();
    match outcome {
        Outcome::Finished(stage) => {
            state.jobs.remove(project);
            shared.runner.finished(project, stage);
            shared.emit(&mut state, project, JobEventKind::Finished { stage });
        }
        Outcome::Stopped(reason @ (StopReason::Pause | StopReason::Cancel)) => {
            let requeue = !state.closing && state.jobs.get(project).is_some_and(|e| e.requeue);
            if let Some(entry) = state.jobs.get_mut(project) {
                entry.state = JobState::Paused;
            }
            shared.runner.stopped(project, reason);
            let kind = if reason == StopReason::Cancel {
                JobEventKind::Cancelled
            } else {
                JobEventKind::Paused
            };
            shared.emit(&mut state, project, kind);
            if requeue {
                // Started again while it was stopping.
                shared.queue_paused(&mut state, project);
            } else if reason == StopReason::Cancel {
                state.jobs.remove(project);
            }
        }
        Outcome::Stopped(StopReason::Shutdown) => {
            state.jobs.remove(project);
            shared.runner.stopped(project, StopReason::Shutdown);
            shared.emit(&mut state, project, JobEventKind::Interrupted);
        }
        Outcome::Failed(error) => {
            state.jobs.remove(project);
            tracing::warn!(error = %error, "a job failed");
            shared.runner.failed(project, &error);
            shared.emit(
                &mut state,
                project,
                JobEventKind::Failed {
                    message: error.message,
                },
            );
        }
    }
}
