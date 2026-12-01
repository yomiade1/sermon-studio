//! Processing recordings: the job queue in the app, its commands and
//! events, the Library rows' live progress, the Windows taskbar and
//! notifications.
//!
//! The queue itself is [`ss_pipeline::queue`]: one recognition at a time,
//! light work beside it, and only the recordings asked for. Here it is
//! given the app's library and the bundled FFmpeg and speech engine
//! ([`app_runner`]), and its events are passed on in the order they
//! happened, on a thread of their own ([`Jobs::install`]):
//!
//! - **Events.** [`JobChanged`], [`JobProgress`], [`JobFinished`] and
//!   [`JobFailed`] each carry the queue's `sequence`, one more than the
//!   last of any of the four, so the interface can tell when it missed
//!   one and ask again ([`job_list`]). Progress goes only to events and
//!   [`Activity`], never to the store.
//! - **Library rows.** [`Activity`] holds each running recording's
//!   progress, so its row says "Listening to the service · 42%";
//!   [`LibraryChanged`] asks the Library to read its rows again, at most
//!   once a second for progress.
//! - **Taskbar.** The main window's taskbar button shows the running
//!   job's progress, paused, or an error.
//! - **Notifications.** On Windows, a notification says when a recording
//!   is ready or could not be processed.
//! - **Closing and starting.** [`Jobs::shutdown`] stops the running job
//!   when the app closes, keeping its finished chunks; [`resume_requested`]
//!   carries on at the next start with what was running or waiting.
//!
//! Start processing in the import sheet hands its recordings to the queue
//! through [`JobsHandle`], the [`ProcessingQueue`] the import uses.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use ss_core::Stage;
use ss_pipeline::queue::recording::{FfmpegMedia, Layout, RecordingRunner, StoreSource, to_resume};
use ss_pipeline::queue::{
    JobEvent, JobEventKind, JobState, Queue, QueueConfig, QueueError, Runner,
};
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_specta::Event;

use crate::bridge::{EventSequence, LibraryChanged};
use crate::import::{ProcessingQueue, QueueRequest};
use crate::library::{self, Activity, Library, LibraryError, LibraryHandle};
use crate::settings::SpeechPrefs;
use crate::startup::MAIN_WINDOW;

/// How long closing waits for the running job to stop.
pub const CLOSE_WAIT: Duration = Duration::from_secs(3);

/// Least time between Library refreshes for progress alone.
const PROGRESS_REFRESH: Duration = Duration::from_secs(1);

/// Where a recording is in the queue, as the interface shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum JobPhase {
    /// Waiting for its turn.
    Waiting,
    /// Being processed.
    Running,
    /// A file was busy; it is tried again shortly.
    Retrying,
    /// Paused by a person; what was done is kept.
    Paused,
    /// Stopped by a person; what was done is kept.
    Stopped,
    /// Stopped because the app is closing; it carries on at the next start.
    Interrupted,
}

/// A recording's place in the queue changed.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event,
)]
#[serde(rename_all = "camelCase")]
pub struct JobChanged {
    /// One more than the last job event's.
    pub sequence: u32,
    pub project: String,
    pub phase: JobPhase,
    /// Why it is being tried again, for [`JobPhase::Retrying`].
    pub message: Option<String>,
}

/// How far a recording's processing has got.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event,
)]
#[serde(rename_all = "camelCase")]
pub struct JobProgress {
    /// One more than the last job event's.
    pub sequence: u32,
    pub project: String,
    /// The step, in words: "Listening to the service".
    pub step: String,
    /// Of that step, 0 to 100, when it is known.
    pub percent: Option<u8>,
    /// About how many seconds the step has left, once there is enough to
    /// judge.
    pub seconds_left: Option<u32>,
}

/// A recording's processing finished.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event,
)]
#[serde(rename_all = "camelCase")]
pub struct JobFinished {
    /// One more than the last job event's.
    pub sequence: u32,
    pub project: String,
    /// What its row now says: "Boundaries to check".
    pub status: String,
}

/// A recording could not be processed.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event,
)]
#[serde(rename_all = "camelCase")]
pub struct JobFailed {
    /// One more than the last job event's.
    pub sequence: u32,
    pub project: String,
    /// What went wrong, in words for a volunteer.
    pub message: String,
}

/// One recording the queue holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JobItem {
    pub project: String,
    /// [`JobPhase::Waiting`], [`JobPhase::Running`] or [`JobPhase::Paused`].
    pub phase: JobPhase,
    /// The step, in words, once it has started.
    pub step: Option<String>,
    pub percent: Option<u8>,
    pub seconds_left: Option<u32>,
}

/// What the queue holds, in the order the recordings were started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JobList {
    pub jobs: Vec<JobItem>,
    /// The last job event's sequence: the list is up to date with it.
    pub sequence: u32,
}

/// The step a stage is, in words.
fn step_words(stage: Stage) -> String {
    library::working_label(stage)
        .unwrap_or_else(|| library::status(stage).0)
        .to_owned()
}

fn percent(fraction: Option<f64>) -> Option<u8> {
    // Clamped to 0..=100 first, so the cast cannot wrap.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fraction.map(|f| (f.clamp(0.0, 1.0) * 100.0).floor() as u8)
}

fn seconds(eta: Option<Duration>) -> Option<u32> {
    eta.map(|d| u32::try_from(d.as_secs()).unwrap_or(u32::MAX))
}

fn sequence_of(event: &JobEvent) -> u32 {
    u32::try_from(event.sequence).unwrap_or(u32::MAX)
}

fn unavailable(message: impl Into<String>) -> LibraryError {
    LibraryError::Unavailable {
        message: message.into(),
    }
}

fn queue_error(error: QueueError) -> LibraryError {
    unavailable(error.to_string())
}

/// The job queue the app uses, once it is installed.
#[derive(Default)]
pub struct Jobs(JobsHandle);

impl std::fmt::Debug for Jobs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Jobs").finish_non_exhaustive()
    }
}

/// A handle on the app's job queue that does not keep the app alive: the
/// import sheet hands new recordings to it.
#[derive(Clone, Default)]
pub struct JobsHandle(Arc<RwLock<Option<Arc<Queue>>>>);

impl std::fmt::Debug for JobsHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JobsHandle").finish_non_exhaustive()
    }
}

impl JobsHandle {
    fn queue(&self) -> Result<Arc<Queue>, LibraryError> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(|| unavailable("Sermon Studio is closing."))
    }

    /// Queues `project` now. It saves the request to the library, so call
    /// it off the async threads.
    ///
    /// # Errors
    ///
    /// [`LibraryError`] when Sermon Studio is closing.
    pub fn start_now(&self, project: &str) -> Result<(), LibraryError> {
        self.queue()
            .and_then(|queue| queue.start(project).map(|_| ()).map_err(queue_error))
    }

    /// Queues `project`, noting a problem in the log. It saves the request
    /// to the library, so call it off the async threads.
    fn start(&self, project: &str) {
        let started = self
            .queue()
            .and_then(|queue| queue.start(project).map_err(queue_error));
        if let Err(error) = started {
            tracing::warn!(%error, "a recording was not started");
        }
    }

    /// Whether `project` is in the queue: waiting, running or paused.
    #[must_use]
    pub fn is_queued(&self, project: &str) -> bool {
        self.queue()
            .is_ok_and(|queue| queue.status().iter().any(|job| job.project == project))
    }

    /// Stops `projects` if they are being processed, keeping what is done.
    pub fn cancel(&self, projects: &[String]) {
        if let Ok(queue) = self.queue() {
            for project in projects {
                // Not being processed: nothing to stop.
                let _ = queue.cancel(project);
            }
        }
    }
}

impl ProcessingQueue for JobsHandle {
    /// Starts the recording. The import saved the request and how to
    /// recognise it with the project, so this only queues it.
    fn enqueue(&self, request: QueueRequest) {
        self.start(&request.project);
    }
}

impl Jobs {
    /// A handle for the import sheet.
    #[must_use]
    pub fn handle(&self) -> JobsHandle {
        self.0.clone()
    }

    fn queue(&self) -> Result<Arc<Queue>, LibraryError> {
        self.0.queue()
    }

    /// Starts a queue that runs `runner`, its events passed on to the
    /// interface. A queue installed before is shut down first, as on close.
    ///
    /// # Errors
    ///
    /// A thread could not be started.
    pub fn install<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        runner: Arc<dyn Runner>,
    ) -> std::io::Result<()> {
        self.shutdown(CLOSE_WAIT);
        let (sender, events) = mpsc::channel::<JobEvent>();
        let handle = app.clone();
        std::thread::Builder::new()
            .name("ss-job-events".into())
            .spawn(move || forward(&handle, &events))?;
        let sender = Mutex::new(sender);
        let queue = Queue::new(
            runner,
            Arc::new(move |event: &JobEvent| {
                // In order: the queue calls this with its lock held.
                let _ = sender
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .send(event.clone());
            }),
            QueueConfig::default(),
        )?;
        *self.0.0.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(queue));
        Ok(())
    }

    /// Stops the running job so it carries on at the next start, and takes
    /// no new ones. Returns whether it stopped within `timeout`.
    pub fn shutdown(&self, timeout: Duration) -> bool {
        let queue = self
            .0
            .0
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        queue.is_none_or(|queue| queue.shutdown(timeout))
    }
}

/// The runner the app uses: the library, the bundled FFmpeg and the speech
/// engine, loaded as the recognition settings say (`prefs`) when each
/// recording is recognised. 1.1.1 projects get their new files in `output`
/// (or the output folder in the settings). A recording in `repairs` has
/// its working files made again instead ([`crate::workspace::RepairingRunner`]).
#[must_use]
pub fn app_runner(
    library: LibraryHandle,
    models: PathBuf,
    output: PathBuf,
    prefs: SpeechPrefs,
    repairs: crate::workspace::Repairs,
) -> Arc<dyn Runner> {
    let source: Arc<dyn StoreSource> = Arc::new(library.clone());
    let processing: Arc<dyn Runner> = Arc::new(RecordingRunner::new(
        source,
        FfmpegMedia::new(Box::new(ss_media::Ffmpeg::beside_app)),
        speech::engine(models, prefs),
        Layout {
            output,
            search: Vec::new(),
        },
    ));
    Arc::new(crate::workspace::RepairingRunner::new(
        processing, repairs, library,
    ))
}

/// The speech engine: whisper.cpp with the small model from the models
/// folder, in a build with the `whisper` feature.
mod speech {
    use std::path::PathBuf;

    use crate::settings::SpeechPrefs;

    /// The small model, loaded on the device and with the threads the
    /// settings say at the time; a change loads it again.
    #[cfg(feature = "whisper")]
    pub struct SettingsSpeech {
        cache: std::sync::Arc<ss_speech::ModelCache<ss_speech::WhisperRecognizer>>,
        models: PathBuf,
        prefs: SpeechPrefs,
    }

    #[cfg(feature = "whisper")]
    impl std::fmt::Debug for SettingsSpeech {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("SettingsSpeech").finish_non_exhaustive()
        }
    }

    #[cfg(feature = "whisper")]
    impl ss_pipeline::queue::recording::Speech for SettingsSpeech {
        fn with_recognizer(
            &self,
            work: &mut dyn FnMut(
                &mut dyn ss_speech::Recognizer,
            ) -> Result<(), ss_pipeline::PipelineError>,
        ) -> Result<(), ss_pipeline::PipelineError> {
            use ss_speech::models::{SILERO_V6_2_0, SMALL_Q8_0};
            use ss_speech::pack::installed_path;
            let (device, threads) = crate::settings::engine_choice(self.prefs.get());
            let vad = installed_path(&self.models, &SILERO_V6_2_0);
            let load = ss_speech::LoadOptions {
                model_path: installed_path(&self.models, &SMALL_Q8_0),
                model: &SMALL_Q8_0,
                vad: vad.is_file().then_some((vad, &SILERO_V6_2_0)),
                device,
                threads,
                flash_attention: false,
            };
            self.cache.with(&load, |recognizer| work(recognizer))?
        }
    }

    #[cfg(feature = "whisper")]
    pub fn engine(models: PathBuf, prefs: SpeechPrefs) -> SettingsSpeech {
        SettingsSpeech {
            cache: std::sync::Arc::new(ss_speech::ModelCache::new()),
            models,
            prefs,
        }
    }

    /// A build without the speech engine refuses to recognise.
    #[cfg(not(feature = "whisper"))]
    pub fn engine(_models: PathBuf, _prefs: SpeechPrefs) -> NoEngine {
        NoEngine
    }

    #[cfg(not(feature = "whisper"))]
    #[derive(Debug)]
    pub struct NoEngine;

    #[cfg(not(feature = "whisper"))]
    impl ss_pipeline::queue::recording::Speech for NoEngine {
        fn with_recognizer(
            &self,
            _work: &mut dyn FnMut(
                &mut dyn ss_speech::Recognizer,
            ) -> Result<(), ss_pipeline::PipelineError>,
        ) -> Result<(), ss_pipeline::PipelineError> {
            tracing::warn!("this build has no speech engine");
            Err(ss_speech::SpeechError::LoadFailed("no speech engine in this build".into()).into())
        }
    }
}

/// Starts what was running or waiting when the app last closed, in the
/// order it was asked for. Nothing else is started.
pub fn resume_requested(library: &LibraryHandle, jobs: &JobsHandle) {
    let found = library
        .open()
        .map_err(|e| e.message)
        .and_then(|open| open.store().reader().map_err(|e| e.to_string()))
        .and_then(|reader| to_resume(&reader).map_err(|e| e.message));
    let ids = match found {
        Ok(ids) => ids,
        Err(error) => {
            tracing::warn!(%error, "what was being processed could not be read");
            return;
        }
    };
    if ids.is_empty() {
        return;
    }
    tracing::info!(count = ids.len(), "carrying on with processing");
    for id in ids {
        jobs.start(&id);
    }
}

/// What the taskbar button shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taskbar {
    Idle,
    Working(Option<u8>),
    Paused,
    Failed,
}

/// The forwarding thread's memory.
#[derive(Default)]
struct Forwarding {
    /// Running recordings and their percent.
    running: HashMap<String, Option<u8>>,
    last_refresh: Option<Instant>,
    taskbar: Option<Taskbar>,
}

/// Passes the queue's events on, in order, until the queue is gone.
fn forward<R: Runtime>(app: &AppHandle<R>, events: &Receiver<JobEvent>) {
    let mut memory = Forwarding::default();
    for event in events {
        pass_on(app, &event, &mut memory);
    }
    set_taskbar(app, &mut memory, Taskbar::Idle);
}

fn pass_on<R: Runtime>(app: &AppHandle<R>, event: &JobEvent, memory: &mut Forwarding) {
    let sequence = sequence_of(event);
    let project = event.project.clone();
    let activity = app.state::<Activity>();
    let changed = |phase: JobPhase, message: Option<String>| JobChanged {
        sequence,
        project: project.clone(),
        phase,
        message,
    };
    let mut refresh = true;
    let mut taskbar = None;
    let sent = match &event.kind {
        JobEventKind::Queued => changed(JobPhase::Waiting, None).emit(app),
        JobEventKind::Started { .. } => {
            activity.set(&project, None);
            memory.running.insert(project.clone(), None);
            changed(JobPhase::Running, None).emit(app)
        }
        JobEventKind::Retrying { message, .. } => {
            activity.set(&project, None);
            changed(JobPhase::Retrying, Some(message.clone())).emit(app)
        }
        JobEventKind::Progress(progress) => {
            #[allow(clippy::cast_possible_truncation)]
            activity.set(&project, progress.fraction.map(|f| f as f32));
            memory
                .running
                .insert(project.clone(), percent(progress.fraction));
            refresh = memory
                .last_refresh
                .is_none_or(|at| at.elapsed() >= PROGRESS_REFRESH);
            JobProgress {
                sequence,
                project: project.clone(),
                step: step_words(progress.stage),
                percent: percent(progress.fraction),
                seconds_left: seconds(progress.eta),
            }
            .emit(app)
        }
        JobEventKind::Paused => {
            activity.clear(&project);
            memory.running.remove(&project);
            taskbar = Some(Taskbar::Paused);
            changed(JobPhase::Paused, None).emit(app)
        }
        JobEventKind::Cancelled => {
            activity.clear(&project);
            memory.running.remove(&project);
            changed(JobPhase::Stopped, None).emit(app)
        }
        JobEventKind::Interrupted => {
            activity.clear(&project);
            memory.running.remove(&project);
            changed(JobPhase::Interrupted, None).emit(app)
        }
        JobEventKind::Finished { stage } => {
            activity.clear(&project);
            memory.running.remove(&project);
            let status = library::status(*stage).0.to_owned();
            notify(app, &project, &format!("{status}."));
            JobFinished {
                sequence,
                project: project.clone(),
                status,
            }
            .emit(app)
        }
        JobEventKind::Failed { message } => {
            activity.clear(&project);
            memory.running.remove(&project);
            taskbar = Some(Taskbar::Failed);
            notify(
                app,
                &project,
                &format!("This recording could not be processed. {message}"),
            );
            JobFailed {
                sequence,
                project: project.clone(),
                message: message.clone(),
            }
            .emit(app)
        }
    };
    if let Err(error) = sent {
        tracing::warn!(%error, "a job event could not be sent");
    }
    if refresh {
        memory.last_refresh = Some(Instant::now());
        let at = app.state::<EventSequence>().next();
        if let Err(error) = (LibraryChanged { sequence: at }).emit(app) {
            tracing::warn!(%error, "the library change could not be sent");
        }
    }
    let next = match (memory.running.values().next(), taskbar) {
        (Some(percent), _) => Taskbar::Working(*percent),
        (None, Some(shown)) => shown,
        // A failure or pause stays shown until something else runs.
        (None, None) => match memory.taskbar {
            Some(kept @ (Taskbar::Failed | Taskbar::Paused)) => kept,
            _ => Taskbar::Idle,
        },
    };
    set_taskbar(app, memory, next);
}

/// Shows `state` on the main window's taskbar button, if it changed.
fn set_taskbar<R: Runtime>(app: &AppHandle<R>, memory: &mut Forwarding, state: Taskbar) {
    use tauri::window::{ProgressBarState, ProgressBarStatus};
    if memory.taskbar == Some(state) {
        return;
    }
    memory.taskbar = Some(state);
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    let (status, progress) = match state {
        Taskbar::Idle => (ProgressBarStatus::None, None),
        Taskbar::Working(None) => (ProgressBarStatus::Indeterminate, None),
        Taskbar::Working(Some(p)) => (ProgressBarStatus::Normal, Some(u64::from(p))),
        Taskbar::Paused => (ProgressBarStatus::Paused, Some(100)),
        Taskbar::Failed => (ProgressBarStatus::Error, Some(100)),
    };
    if let Err(error) = window.set_progress_bar(ProgressBarState {
        status: Some(status),
        progress,
    }) {
        tracing::debug!(%error, "the taskbar progress could not be shown");
    }
}

/// A Windows notification about `project`: its title, then `body`.
fn notify<R: Runtime>(app: &AppHandle<R>, project: &str, body: &str) {
    let library = app.state::<Library>().handle();
    let title = library
        .open()
        .ok()
        .and_then(|open| open.store().reader().ok())
        .and_then(|reader| reader.project(project).ok().flatten())
        .map(|p| {
            if p.title.is_empty() {
                p.source_name
            } else {
                p.title
            }
        })
        .unwrap_or_else(|| "A recording".to_owned());
    show_notification(app, &title, body);
}

#[cfg(windows)]
fn show_notification<R: Runtime>(app: &AppHandle<R>, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    if app
        .try_state::<tauri_plugin_notification::Notification<R>>()
        .is_none()
    {
        return;
    }
    if let Err(error) = app.notification().builder().title(title).body(body).show() {
        tracing::debug!(%error, "the notification could not be shown");
    }
}

#[cfg(not(windows))]
fn show_notification<R: Runtime>(_app: &AppHandle<R>, _title: &str, _body: &str) {
    tracing::debug!("notifications are shown on Windows only");
}

fn list(queue: &Queue) -> JobList {
    let jobs = queue
        .status()
        .into_iter()
        .map(|job| {
            let progress = job.progress.as_ref();
            JobItem {
                project: job.project,
                phase: match job.state {
                    JobState::Waiting => JobPhase::Waiting,
                    JobState::Running => JobPhase::Running,
                    JobState::Paused => JobPhase::Paused,
                },
                step: progress.map(|p| step_words(p.stage)),
                percent: progress.and_then(|p| percent(p.fraction)),
                seconds_left: progress.and_then(|p| seconds(p.eta)),
            }
        })
        .collect();
    JobList {
        jobs,
        sequence: u32::try_from(queue.sequence()).unwrap_or(u32::MAX),
    }
}

/// Runs `control` on the queue on a blocking thread (it saves to the
/// library), then lists the queue.
async fn control(
    jobs: &Jobs,
    control: impl FnOnce(&Queue) -> Result<(), LibraryError> + Send + 'static,
) -> Result<JobList, LibraryError> {
    let queue = jobs.queue()?;
    tauri::async_runtime::spawn_blocking(move || {
        control(&queue)?;
        Ok(list(&queue))
    })
    .await
    .unwrap_or_else(|error| {
        tracing::error!(%error, "a job control stopped");
        Err(unavailable(
            "Sermon Studio could not change the processing.",
        ))
    })
}

/// Processes the recordings named, and only them, in that order. Each
/// waits for its turn; one already waiting or running is left as it is,
/// and a paused one carries on.
///
/// # Errors
///
/// [`LibraryError`] when Sermon Studio is closing.
#[tauri::command]
#[specta::specta]
pub async fn job_start(jobs: State<'_, Jobs>, ids: Vec<String>) -> Result<JobList, LibraryError> {
    control(&jobs, move |queue| {
        for id in &ids {
            queue.start(id).map_err(queue_error)?;
        }
        Ok(())
    })
    .await
}

/// Pauses a recording's processing, keeping what is done.
///
/// # Errors
///
/// [`LibraryError`] when it is not being processed.
#[tauri::command]
#[specta::specta]
pub async fn job_pause(jobs: State<'_, Jobs>, id: String) -> Result<JobList, LibraryError> {
    control(&jobs, move |queue| queue.pause(&id).map_err(queue_error)).await
}

/// Carries on with a paused recording.
///
/// # Errors
///
/// [`LibraryError`] when Sermon Studio is closing.
#[tauri::command]
#[specta::specta]
pub async fn job_resume(jobs: State<'_, Jobs>, id: String) -> Result<JobList, LibraryError> {
    control(&jobs, move |queue| {
        queue.resume(&id).map(|_| ()).map_err(queue_error)
    })
    .await
}

/// Stops a recording's processing, keeping what is done.
///
/// # Errors
///
/// [`LibraryError`] when it is not being processed.
#[tauri::command]
#[specta::specta]
pub async fn job_cancel(jobs: State<'_, Jobs>, id: String) -> Result<JobList, LibraryError> {
    control(&jobs, move |queue| queue.cancel(&id).map_err(queue_error)).await
}

/// What the queue holds now.
///
/// # Errors
///
/// [`LibraryError`] when Sermon Studio is closing.
#[tauri::command]
#[specta::specta]
pub async fn job_list(jobs: State<'_, Jobs>) -> Result<JobList, LibraryError> {
    control(&jobs, |_| Ok(())).await
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
pub(crate) mod gate;
