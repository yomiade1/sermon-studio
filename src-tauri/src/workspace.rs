//! The sermon workspace: what the workspace shows around its pages, and the
//! tools that work on one sermon's files.
//!
//! - [`workspace_open`]: the sermon's heading and state, 1.1.1's five steps
//!   (Prepare audio, Analyse the service, Boundaries, Transcript, Publish)
//!   with ticks and the reason a step is locked, and the page to open it at:
//!   its next step (1.1.1 `recording_detail.steps_done` and Continue).
//! - [`project_open_folder`] and [`output_open_folder`]: the core opens the
//!   recording's folder or the output folder in File Explorer. The interface
//!   never sees either path, and the main window is granted none of the
//!   opener plugin's commands: the plugin is not even registered, the core
//!   calls its functions ([`Folders`]).
//! - [`workspace_check_files`] and [`workspace_repair_files`]: Check this
//!   recording's files. The working audio and its peaks are checked against
//!   their receipts (size and SHA-256). Repair makes them again from the
//!   original, which is only read, as a job in the queue ([`Repairs`]): the
//!   same code the processing job uses to prepare the audio, and nothing
//!   else of the sermon changes.
//! - [`workspace_so_far`]: the last lines recognised while a recording is
//!   processed, read from the chunk receipts saved as each chunk finishes
//!   (1.1.1's Transcript so far).
//! - [`layout_get`] and [`layout_set`]: the side panel's width and which
//!   panels and disclosures are open, one settings row each, under 1.1.1's
//!   keys (`panel_sizes`, `tool_disclosures`). The window's size is saved
//!   when it closes and put back before it is shown (`window_size`, as
//!   1.1.1, and `window_maximized`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use serde::{Deserialize, Serialize};
use ss_core::json::{Object, Value};
use ss_core::{Millis, Stage};
use ss_media::Cancel;
use ss_media::decode::PEAKS_ALGORITHM;
use ss_pipeline::StoreCheckpoints;
use ss_pipeline::checkpoints::{first_artifact_sha256, stage_valid};
use ss_pipeline::queue::JobProgress as PipelineProgress;
use ss_pipeline::queue::recording::{FfmpegMedia, Media, StoreSource};
use ss_pipeline::queue::{JobContext, JobError, Lane, RunError, Runner, StopReason};
use ss_pipeline::stages::{ProjectFiles, keys};
use ss_store::{Change, Durability, ProjectRecord, Reader};
use tauri::{AppHandle, Manager, Runtime, State};

use crate::jobs::Jobs;
use crate::library::{self, Library, LibraryError, LibraryHandle};
use crate::sermon::SermonView;
use crate::setup::Setup;
use crate::startup::MAIN_WINDOW;

fn unavailable(message: &str) -> LibraryError {
    LibraryError::Unavailable {
        message: message.to_owned(),
    }
}

fn not_found() -> LibraryError {
    unavailable("This sermon is not in the library.")
}

// ---------------------------------------------------------------------------
// The five steps and the next one
// ---------------------------------------------------------------------------

/// One of 1.1.1's five steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum StepKey {
    PrepareAudio,
    AnalyseService,
    Boundaries,
    Transcript,
    Publish,
}

/// Where a step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum StepState {
    Done,
    /// The first step not done yet.
    Current,
    ToDo,
}

/// A step, as the step list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub key: StepKey,
    /// "Boundaries".
    pub name: String,
    /// What happens in it: "You confirm where the sermon starts and ends".
    pub about: String,
    pub state: StepState,
    /// Why its page cannot be opened yet. Always `None` for the two steps
    /// that processing does, which have no page.
    pub locked: Option<String>,
}

/// A page of the workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Page {
    Boundaries,
    Transcript,
    Publish,
}

/// A sermon, as the workspace shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceView {
    /// The heading and state, as the Phase 2 sermon page had them.
    pub sermon: SermonView,
    /// The five steps, in order.
    pub steps: Vec<Step>,
    /// The page to open: the first step that needs the person and can be
    /// done now, or Publish once all are done. `None` until the service
    /// has been analysed: the workspace then shows the processing state.
    pub next: Option<Page>,
    /// Every section's boundaries are approved and its transcript is
    /// still being written: the Transcript step opens, and shows the
    /// transcript so far until the words are ready.
    pub writing: bool,
}

/// What the steps are worked out from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Progress {
    pub stage: Option<Stage>,
    /// Working audio was made (its receipt is kept).
    pub audio: bool,
    /// The service was analysed and there is at least one section.
    pub analysed: bool,
    /// Every section's boundaries were approved.
    pub approved: bool,
    /// A section has a transcript for its present boundaries.
    pub transcript: bool,
}

const LOCK_PROCESS: &str = "Process the recording first.";
const LOCK_BOUNDARIES: &str = "Check the boundaries first. The transcript is written after that.";
const LOCK_WRITING: &str = "The transcript is being written. Publish opens when it is ready.";

/// Every section approved, and no transcript for its boundaries yet.
fn writing(p: Progress) -> bool {
    p.approved && !p.transcript && p.stage != Some(Stage::Completed)
}

/// How many of the five steps are done (1.1.1 `steps_done`).
fn steps_done(p: Progress) -> usize {
    if p.stage == Some(Stage::Completed) {
        return 5;
    }
    if p.transcript || p.approved {
        return if p.transcript && p.approved && p.stage != Some(Stage::AwaitingTextReview) {
            4
        } else {
            3
        };
    }
    if p.analysed {
        return 2;
    }
    usize::from(p.audio && p.stage != Some(Stage::PreparingAudio))
}

/// The page to open (1.1.1's Continue: the first step not finished that
/// can be done now).
fn next_page(p: Progress) -> Option<Page> {
    let complete = p.stage == Some(Stage::Completed);
    if complete {
        return Some(Page::Publish);
    }
    if !p.analysed {
        return None;
    }
    if !p.approved {
        return Some(Page::Boundaries);
    }
    // With a transcript, or approved with its transcript still being
    // written: the Transcript step shows the transcript so far until then.
    Some(Page::Transcript)
}

pub(crate) fn steps(p: Progress) -> Vec<Step> {
    const STEPS: [(StepKey, &str, &str); 5] = [
        (
            StepKey::PrepareAudio,
            "Prepare audio",
            "A working copy is made from the original",
        ),
        (
            StepKey::AnalyseService,
            "Analyse the service",
            "Music, Scripture, prayer and preaching are found",
        ),
        (
            StepKey::Boundaries,
            "Boundaries",
            "You confirm where the sermon starts and ends",
        ),
        (
            StepKey::Transcript,
            "Transcript",
            "You read and correct the text",
        ),
        (
            StepKey::Publish,
            "Publish",
            "Choose the files for your audience",
        ),
    ];
    let done = steps_done(p);
    let complete = p.stage == Some(Stage::Completed);
    STEPS
        .iter()
        .enumerate()
        .map(|(n, (key, name, about))| {
            let locked = match key {
                StepKey::PrepareAudio | StepKey::AnalyseService => None,
                StepKey::Boundaries => (!p.analysed).then_some(LOCK_PROCESS),
                StepKey::Transcript | StepKey::Publish => {
                    if complete || p.transcript || (*key == StepKey::Transcript && writing(p)) {
                        None
                    } else if writing(p) {
                        Some(LOCK_WRITING)
                    } else if p.analysed {
                        Some(LOCK_BOUNDARIES)
                    } else {
                        Some(LOCK_PROCESS)
                    }
                }
            };
            Step {
                key: *key,
                name: (*name).to_owned(),
                about: (*about).to_owned(),
                state: match n.cmp(&done) {
                    std::cmp::Ordering::Less => StepState::Done,
                    std::cmp::Ordering::Equal => StepState::Current,
                    std::cmp::Ordering::Greater => StepState::ToDo,
                },
                locked: locked.map(str::to_owned),
            }
        })
        .collect()
}

fn progress_of(reader: &Reader, record: &ProjectRecord) -> Result<Progress, LibraryError> {
    let cuts = reader.cut_states(&record.id)?;
    let analysed = record.service_analysis_complete && !cuts.is_empty();
    // The stage to judge by: where a stopped recording stopped.
    let stage = match record.stage {
        Stage::Paused | Stage::Cancelled | Stage::Failed => record.resume_stage,
        other => Some(other),
    };
    Ok(Progress {
        stage,
        audio: reader.receipt(&record.id, keys::SERVICE_AUDIO)?.is_some(),
        analysed,
        approved: analysed && cuts.iter().all(|c| c.approved),
        transcript: cuts
            .iter()
            .any(|c| c.transcription_complete && c.text_bounds == Some((c.start_ms, c.end_ms))),
    })
}

/// The workspace's view of sermon `id`.
pub(crate) fn open_view(reader: &Reader, id: &str) -> Result<WorkspaceView, LibraryError> {
    let sermon = crate::sermon::view(reader, id)?;
    let record = reader.project_record(id)?.ok_or_else(not_found)?;
    let progress = progress_of(reader, &record)?;
    Ok(WorkspaceView {
        sermon,
        steps: steps(progress),
        next: next_page(progress),
        writing: writing(progress),
    })
}

/// A sermon for the workspace: its heading, its five steps and the page to
/// open it at.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or has no such sermon.
#[tauri::command]
#[specta::specta]
pub async fn workspace_open(
    library: State<'_, Library>,
    id: String,
) -> Result<WorkspaceView, LibraryError> {
    library.read(move |reader| open_view(reader, &id)).await
}

// ---------------------------------------------------------------------------
// Folders
// ---------------------------------------------------------------------------

/// What to show in File Explorer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Show {
    /// Open this folder.
    Folder(PathBuf),
}

/// Opens a folder: File Explorer in the app, a stand-in in tests. Blocks,
/// so it is only called from a blocking thread.
pub type ShowFn = dyn Fn(Show) -> Result<(), String> + Send + Sync;

/// How the core opens folders. On Windows, the opener plugin's functions;
/// elsewhere nothing, until [`Folders::set`].
pub struct Folders(RwLock<Arc<ShowFn>>);

impl Default for Folders {
    fn default() -> Self {
        Self(RwLock::new(Arc::new(system_show)))
    }
}

impl std::fmt::Debug for Folders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Folders").finish_non_exhaustive()
    }
}

impl Folders {
    /// Use `show` from now on.
    pub fn set(&self, show: Arc<ShowFn>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = show;
    }

    async fn show(&self, what: Show) -> Result<(), String> {
        let show = self
            .0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        tauri::async_runtime::spawn_blocking(move || show(what))
            .await
            .unwrap_or_else(|error| Err(error.to_string()))
    }
}

/// File Explorer, through the opener plugin's function (no plugin command
/// is registered or granted).
#[cfg(windows)]
fn system_show(what: Show) -> Result<(), String> {
    match what {
        Show::Folder(folder) => {
            tauri_plugin_opener::open_path(&folder, None::<&str>).map_err(|e| e.to_string())
        }
    }
}

/// The app runs on Windows only; elsewhere folders are not opened.
#[cfg(not(windows))]
fn system_show(_what: Show) -> Result<(), String> {
    Err("folders open on Windows only".into())
}

/// What opening a folder did, in words for a volunteer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderOutcome {
    pub opened: bool,
    /// Set when it was not opened.
    pub message: Option<String>,
}

async fn open_folder(folders: &Folders, folder: PathBuf, missing: &str) -> FolderOutcome {
    let exists = {
        let folder = folder.clone();
        tauri::async_runtime::spawn_blocking(move || folder.is_dir())
            .await
            .unwrap_or(false)
    };
    if !exists {
        return FolderOutcome {
            opened: false,
            message: Some(missing.to_owned()),
        };
    }
    match folders.show(Show::Folder(folder)).await {
        Ok(()) => FolderOutcome {
            opened: true,
            message: None,
        },
        Err(error) => {
            // The reason only: the folder's path stays out of the log.
            tracing::warn!(error = %crate::logging::redact(&error, 120), "a folder could not be opened");
            FolderOutcome {
                opened: false,
                message: Some("File Explorer could not open the folder. Try again.".into()),
            }
        }
    }
}

/// The folder a sermon's new files are in: its own, or for a continued
/// 1.1.1 project, the folder this build writes to.
fn project_folder(record: &ProjectRecord) -> PathBuf {
    PathBuf::from(record.work_folder.as_deref().unwrap_or(&record.folder))
}

/// Opens the sermon's folder (1.1.1's Open the recording's folder: the
/// folder its files are made in) in File Explorer.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or has no such sermon.
#[tauri::command]
#[specta::specta]
pub async fn project_open_folder(
    library: State<'_, Library>,
    folders: State<'_, Folders>,
    id: String,
) -> Result<FolderOutcome, LibraryError> {
    let record = library
        .read(move |reader| reader.project_record(&id)?.ok_or_else(not_found))
        .await?;
    Ok(open_folder(
        &folders,
        project_folder(&record),
        "This recording's folder is not there yet. It is made when the recording is processed.",
    )
    .await)
}

/// Opens the output folder, where new recordings' folders go, in File
/// Explorer. It is made if it is not there yet.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn output_open_folder(
    library: State<'_, Library>,
    setup: State<'_, Setup>,
    folders: State<'_, Folders>,
) -> Result<FolderOutcome, LibraryError> {
    let usual = setup.usual_output().to_owned();
    let chosen = library
        .read(|reader| crate::settings::read(reader).map_err(LibraryError::from))
        .await?
        .files
        .output_folder;
    let folder = if chosen.trim().is_empty() {
        usual
    } else {
        PathBuf::from(chosen.trim())
    };
    {
        let folder = folder.clone();
        let made = tauri::async_runtime::spawn_blocking(move || std::fs::create_dir_all(folder))
            .await
            .is_ok_and(|r| r.is_ok());
        if !made {
            tracing::warn!("the output folder could not be made");
        }
    }
    Ok(open_folder(
        &folders,
        folder,
        "The output folder could not be made. Choose another one in Settings.",
    )
    .await)
}

// ---------------------------------------------------------------------------
// Check this recording's files
// ---------------------------------------------------------------------------

/// A file the check looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CheckedFile {
    /// The original recording. It is only read, never changed.
    Original,
    /// `full_service.mp3`, the working copy everything plays.
    WorkingAudio,
    /// `waveform_peaks.npy`, the picture of the sound.
    Waveform,
}

/// What the check found for a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FileState {
    /// It is the file its receipt describes (or, for the original, it is
    /// where it was).
    Good,
    /// It is not there.
    Missing,
    /// It is there but is not the file its receipt describes.
    Changed,
    /// It has not been made yet: the recording has not been processed.
    NotMade,
}

/// One file's result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileResult {
    pub file: CheckedFile,
    /// "Working audio".
    pub name: String,
    pub state: FileState,
    /// What it means, in words for a volunteer.
    pub words: String,
}

/// What Check this recording's files found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileCheck {
    pub files: Vec<FileResult>,
    /// A working file is missing or changed.
    pub needs_repair: bool,
    /// Repair can be started. When it cannot, `summary` says why.
    pub can_repair: bool,
    /// One sentence about the whole check.
    pub summary: String,
}

fn result(file: CheckedFile, state: FileState) -> FileResult {
    let (name, good) = match file {
        CheckedFile::Original => (
            "Original recording",
            "Found. Sermon Studio only reads it and never changes it.",
        ),
        CheckedFile::WorkingAudio => ("Working audio", "Matches what was saved."),
        CheckedFile::Waveform => ("Waveform", "Matches what was saved."),
    };
    let words = match (file, state) {
        (_, FileState::Good) => good,
        (CheckedFile::Original, FileState::Missing) => {
            "Not where it was. Put it back, or find it from the sermon's page."
        }
        (CheckedFile::Original, _) => "Not checked.",
        (_, FileState::Missing) => "Missing. Repair makes it again from the original.",
        (_, FileState::Changed) => "Changed since it was made. Repair makes it again.",
        (_, FileState::NotMade) => "Not made yet. It is made when the recording is processed.",
    };
    FileResult {
        file,
        name: name.to_owned(),
        state,
        words: words.to_owned(),
    }
}

/// The receipt's first file, inside `folder`.
fn first_artifact(folder: &Path, receipt: &Value) -> Option<PathBuf> {
    let relative = receipt
        .get("artifacts")?
        .as_array()?
        .first()?
        .get("path")?
        .as_str()?;
    Some(folder.join(relative))
}

fn state_of(
    folder: &Path,
    receipt: Option<&Value>,
    inputs: Option<&Value>,
    cancel: &Cancel,
) -> FileState {
    let Some(receipt) = receipt else {
        return FileState::NotMade;
    };
    if stage_valid(Some(receipt), folder, inputs, None, true, cancel).unwrap_or(false) {
        return FileState::Good;
    }
    match first_artifact(folder, receipt) {
        Some(path) if path.is_file() => FileState::Changed,
        _ => FileState::Missing,
    }
}

/// Checks the working audio and its peaks against their receipts: same
/// size and SHA-256, the audio made from this recording and the peaks from
/// this audio. Reads every byte of both, so it takes a moment.
pub(crate) fn check_files(reader: &Reader, id: &str) -> Result<FileCheck, LibraryError> {
    let record = reader.project_record(id)?.ok_or_else(not_found)?;
    let folder = project_folder(&record);
    let cancel = Cancel::new();
    let audio_receipt = reader.receipt(id, keys::SERVICE_AUDIO)?;
    let mut audio = state_of(&folder, audio_receipt.as_ref(), None, &cancel);
    // Made from another recording: not this sermon's audio.
    let made_from = audio_receipt
        .as_ref()
        .and_then(|r| r.get("inputs"))
        .and_then(|i| i.get("source_sha256"))
        .and_then(Value::as_str);
    if audio == FileState::Good
        && let Some(want) = record.source_sha256.as_deref().filter(|s| !s.is_empty())
        && made_from.is_some_and(|m| m != want)
    {
        audio = FileState::Changed;
    }
    let peaks_receipt = reader.receipt(id, keys::SERVICE_WAVEFORM)?;
    let peaks_inputs = audio_receipt
        .as_ref()
        .and_then(first_artifact_sha256)
        .map(|sha| {
            let mut inputs = Object::new();
            inputs.insert("algorithm", PEAKS_ALGORITHM);
            inputs.insert("audio_sha256", sha);
            Value::Object(inputs)
        });
    let peaks = state_of(
        &folder,
        peaks_receipt.as_ref(),
        peaks_inputs.as_ref(),
        &cancel,
    );
    let original = if Path::new(&record.source_path).is_file() {
        FileState::Good
    } else {
        FileState::Missing
    };
    let needs_repair = [audio, peaks]
        .iter()
        .any(|s| matches!(s, FileState::Missing | FileState::Changed));
    let legacy_only = record.is_legacy() && record.work_folder.is_none();
    let (can_repair, summary) = if !needs_repair {
        let made = audio != FileState::NotMade;
        (
            false,
            if made {
                "Every saved file was checked. Nothing needs repair."
            } else {
                "Nothing to check yet. The files are made when the recording is processed."
            },
        )
    } else if legacy_only {
        (
            false,
            "These files were made by Sermon Studio 1.1.1, and their folder is only read. Process the recording to make new ones beside them.",
        )
    } else if original != FileState::Good {
        (
            false,
            "Some files need repair, but the original recording is not where it was. Find it first.",
        )
    } else {
        (
            true,
            "Some files need repair. Repair makes them again from the original recording. Your corrections are kept.",
        )
    };
    Ok(FileCheck {
        files: vec![
            result(CheckedFile::Original, original),
            result(CheckedFile::WorkingAudio, audio),
            result(CheckedFile::Waveform, peaks),
        ],
        needs_repair,
        can_repair,
        summary: summary.to_owned(),
    })
}

/// Check this recording's files: the working audio and the waveform
/// against their receipts, and whether the original is where it was.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or has no such sermon.
#[tauri::command]
#[specta::specta]
pub async fn workspace_check_files(
    library: State<'_, Library>,
    id: String,
) -> Result<FileCheck, LibraryError> {
    library.read(move |reader| check_files(reader, &id)).await
}

/// What Repair did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepairOutcome {
    pub started: bool,
    /// In words for a volunteer.
    pub message: String,
}

/// The recordings whose next job is a repair, not processing.
#[derive(Debug, Clone, Default)]
pub struct Repairs(Arc<Mutex<HashSet<String>>>);

impl Repairs {
    fn set(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, project: &str) {
        self.set().insert(project.to_owned());
    }

    /// Whether `project`'s job is a repair.
    #[must_use]
    pub fn has(&self, project: &str) -> bool {
        self.set().contains(project)
    }

    fn done(&self, project: &str) {
        self.set().remove(project);
    }
}

/// Makes the working audio and its peaks again from the original, as a job
/// in the queue: one at a time with the other light work, with progress,
/// Pause and Stop. Nothing else of the sermon changes, and the original
/// is only read.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or the job could not be
/// queued.
#[tauri::command]
#[specta::specta]
pub async fn workspace_repair_files(
    library: State<'_, Library>,
    jobs: State<'_, Jobs>,
    repairs: State<'_, Repairs>,
    id: String,
) -> Result<RepairOutcome, LibraryError> {
    let busy = jobs.handle().is_queued(&id);
    if busy {
        return Ok(RepairOutcome {
            started: false,
            message: "This recording is being processed. Check its files when that has finished."
                .into(),
        });
    }
    let asked = id.clone();
    let check = library
        .read(move |reader| check_files(reader, &asked))
        .await?;
    if !check.needs_repair || !check.can_repair {
        return Ok(RepairOutcome {
            started: false,
            message: check.summary,
        });
    }
    repairs.add(&id);
    let handle = jobs.handle();
    let project = id.clone();
    let started = tauri::async_runtime::spawn_blocking(move || handle.start_now(&project)).await;
    if !matches!(started, Ok(Ok(()))) {
        repairs.done(&id);
        return Ok(RepairOutcome {
            started: false,
            message: "The repair could not start. Try again.".into(),
        });
    }
    tracing::info!("a recording's files are being made again");
    Ok(RepairOutcome {
        started: true,
        message: "Repairing. The files are made again from the original recording.".into(),
    })
}

/// The app's runner, with repairs: a project in [`Repairs`] only has its
/// working audio and peaks made again, through the same [`Media`] the
/// processing job prepares audio with; its stage, request and text are left
/// as they were. Every other project is processed by `inner`.
pub struct RepairingRunner<M: Media> {
    inner: Arc<dyn Runner>,
    repairs: Repairs,
    library: Arc<dyn StoreSource>,
    media: M,
}

impl RepairingRunner<FfmpegMedia> {
    /// With the bundled FFmpeg.
    #[must_use]
    pub fn new(inner: Arc<dyn Runner>, repairs: Repairs, library: LibraryHandle) -> Self {
        Self::with_media(
            inner,
            repairs,
            Arc::new(library),
            FfmpegMedia::new(Box::new(ss_media::Ffmpeg::beside_app)),
        )
    }
}

impl<M: Media> RepairingRunner<M> {
    /// With `media` in place of the bundled FFmpeg (for tests).
    pub fn with_media(
        inner: Arc<dyn Runner>,
        repairs: Repairs,
        library: Arc<dyn StoreSource>,
        media: M,
    ) -> Self {
        Self {
            inner,
            repairs,
            library,
            media,
        }
    }

    fn repair(&self, job: &JobContext<'_>) -> Result<Stage, RunError> {
        let store_error = |e: ss_store::StoreError| {
            JobError::lasting(format!("The library could not be read: {e}"))
        };
        let library = self.library.open()?;
        let store = library.store();
        let reader = store.reader().map_err(store_error)?;
        let record = reader
            .project_record(job.project)
            .map_err(store_error)?
            .ok_or_else(|| JobError::lasting("This recording is no longer in the library."))?;
        if record.is_legacy() && record.work_folder.is_none() {
            return Err(JobError::lasting(
                "These files were made by Sermon Studio 1.1.1, and their folder is only read.",
            )
            .into());
        }
        let reporter = job.reporter();
        reporter(PipelineProgress {
            stage: Stage::PreparingAudio,
            fraction: None,
            eta: None,
        });
        // The original, checked by its SHA-256: a different file is never
        // taken for it.
        let located =
            ss_pipeline::queue::relink::locate(store, &reader, &record, &[], &job.cancel.media())?;
        if job.cancel.is_stopped() {
            return Err(RunError::Stopped);
        }
        let folder = project_folder(&record);
        std::fs::create_dir_all(&folder).map_err(|error| {
            JobError::lasting(format!(
                "Sermon Studio could not make the folder for this recording's files ({error})."
            ))
        })?;
        let files = ProjectFiles {
            folder,
            source: located.path.clone(),
        };
        let mut identity = Object::new();
        identity.insert("path", located.path.to_string_lossy().into_owned());
        identity.insert("size", located.size);
        identity.insert("mtime_ns", located.mtime_ns);
        let mut checkpoints = StoreCheckpoints::new(store, job.project)?;
        self.media.working_audio(
            store,
            &mut checkpoints,
            &files,
            &located,
            &Value::Object(identity),
            record.duration_ms.map(Millis::from_millis),
            job.cancel,
            &|f| {
                reporter(PipelineProgress {
                    stage: Stage::PreparingAudio,
                    fraction: Some(f),
                    eta: None,
                });
            },
        )?;
        tracing::info!("a recording's files were made again");
        Ok(record.stage)
    }
}

impl<M: Media> Runner for RepairingRunner<M> {
    fn lane(&self, project: &str) -> Lane {
        if self.repairs.has(project) {
            Lane::Light
        } else {
            self.inner.lane(project)
        }
    }

    fn run(&self, job: &JobContext<'_>) -> Result<Stage, RunError> {
        if !self.repairs.has(job.project) {
            return self.inner.run(job);
        }
        let result = self.repair(job);
        if job.cancel.is_stopped() && result.is_err() {
            return Err(RunError::Stopped);
        }
        result
    }

    fn queued(&self, project: &str) {
        // A repair is not kept for the next start: it is asked for again.
        if !self.repairs.has(project) {
            self.inner.queued(project);
        }
    }

    fn stopped(&self, project: &str, reason: StopReason) {
        if self.repairs.has(project) {
            self.repairs.done(project);
        } else {
            self.inner.stopped(project, reason);
        }
    }

    fn failed(&self, project: &str, error: &JobError) {
        // A failed repair leaves the sermon as it was; the job's own event
        // says why.
        if self.repairs.has(project) {
            self.repairs.done(project);
        } else {
            self.inner.failed(project, error);
        }
    }

    fn finished(&self, project: &str, stage: Stage) {
        if self.repairs.has(project) {
            self.repairs.done(project);
        } else {
            self.inner.finished(project, stage);
        }
    }
}

// ---------------------------------------------------------------------------
// Transcript so far
// ---------------------------------------------------------------------------

/// The most lines Transcript so far shows (1.1.1 showed 200).
pub const SO_FAR_LINES: usize = 200;

/// A line recognised so far.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SoFarLine {
    /// "12:34", from the start of the service.
    pub time: String,
    /// The same in words, for screen readers.
    pub spoken_time: String,
    pub text: String,
}

/// The transcript so far.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SoFar {
    /// The newest lines, oldest first, at most [`SO_FAR_LINES`].
    pub lines: Vec<SoFarLine>,
    /// Parts of about five minutes recognised so far.
    pub parts_done: u32,
}

fn millis_of(value: &Value, ms: &str, seconds: &str) -> Option<i64> {
    value.get(ms).and_then(Value::as_i64).or_else(|| {
        value
            .get(seconds)
            .and_then(Value::as_f64)
            .and_then(|s| Millis::from_secs_f64(s).ok())
            .map(Millis::as_millis)
    })
}

/// The lines in a chunk receipt (this build's, or 1.1.1's with times in
/// seconds), in time order.
fn chunk_lines(record: &Value) -> (Vec<(i64, String)>, u32) {
    let chunks = record
        .get("chunks")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut lines = Vec::new();
    for chunk in chunks {
        let segments = chunk
            .get("segments")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        for segment in segments {
            let text = segment
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            if let (false, Some(start)) = (text.is_empty(), millis_of(segment, "start_ms", "start"))
            {
                lines.push((start, text.to_owned()));
            }
        }
    }
    lines.sort_by_key(|(start, _)| *start);
    (lines, u32::try_from(chunks.len()).unwrap_or(u32::MAX))
}

pub(crate) fn so_far(reader: &Reader, id: &str) -> Result<SoFar, LibraryError> {
    let record = reader.receipt(id, keys::SERVICE_CHUNKS)?;
    let (lines, parts_done) = record.as_ref().map(chunk_lines).unwrap_or_default();
    let skip = lines.len().saturating_sub(SO_FAR_LINES);
    Ok(SoFar {
        lines: lines
            .into_iter()
            .skip(skip)
            .map(|(start, text)| SoFarLine {
                time: Millis::from_millis(start).clock(),
                spoken_time: library::spoken_time(start),
                text,
            })
            .collect(),
        parts_done,
    })
}

/// The lines recognised so far while the service is listened to: each
/// part of about five minutes is added as it is saved. The last line may
/// still change.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn workspace_so_far(
    library: State<'_, Library>,
    id: String,
) -> Result<SoFar, LibraryError> {
    library.read(move |reader| so_far(reader, &id)).await
}

// ---------------------------------------------------------------------------
// Layout and window state
// ---------------------------------------------------------------------------

/// 1.1.1's settings key for splitter sizes.
pub const PANEL_SIZES: &str = "panel_sizes";
/// 1.1.1's settings key for open disclosures.
pub const TOOL_DISCLOSURES: &str = "tool_disclosures";
/// 1.1.1's settings key for the window size, `[width, height]`.
pub const WINDOW_SIZE: &str = "window_size";
/// Whether the window was maximised (new).
pub const WINDOW_MAXIMIZED: &str = "window_maximized";

const SIDE_PANEL: &str = "workspace_side";
const STEPS: &str = "workspace_steps";
const FILES: &str = "workspace_files";

/// The side panel's narrowest and widest, in pixels.
pub const SIDE_MIN: u32 = 240;
pub const SIDE_MAX: u32 = 640;
const SIDE_DEFAULT: u32 = 320;

/// 1.1.1's smallest window, and the size it starts at.
const WINDOW_MIN: (u32, u32) = (960, 600);
const WINDOW_LIMIT: u32 = 20_000;

/// The workspace's layout, as the person left it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    /// The side panel's width in pixels, from [`SIDE_MIN`] to [`SIDE_MAX`].
    pub side_width: u32,
    /// The side panel (steps and files) is open.
    pub side_open: bool,
    /// The Steps disclosure is open.
    pub steps_open: bool,
    /// The Files disclosure is open.
    pub files_open: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            side_width: SIDE_DEFAULT,
            side_open: true,
            steps_open: true,
            files_open: false,
        }
    }
}

fn object_setting(reader: &Reader, key: &str) -> Result<Object, LibraryError> {
    Ok(reader
        .setting(key)?
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default())
}

pub(crate) fn read_layout(reader: &Reader) -> Result<Layout, LibraryError> {
    let sizes = object_setting(reader, PANEL_SIZES)?;
    let open = object_setting(reader, TOOL_DISCLOSURES)?;
    let usual = Layout::default();
    let flag = |key: &str, usual: bool| open.get(key).and_then(Value::as_bool).unwrap_or(usual);
    Ok(Layout {
        side_width: sizes
            .get(SIDE_PANEL)
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_u64)
            .and_then(|w| u32::try_from(w).ok())
            .map_or(usual.side_width, |w| w.clamp(SIDE_MIN, SIDE_MAX)),
        side_open: flag(SIDE_PANEL, usual.side_open),
        steps_open: flag(STEPS, usual.steps_open),
        files_open: flag(FILES, usual.files_open),
    })
}

/// The settings rows that save `layout`, keeping what else 1.1.1 kept
/// under the same keys. A row whose value would not change is left out.
pub(crate) fn layout_changes(
    reader: &Reader,
    layout: &Layout,
) -> Result<Vec<Change>, LibraryError> {
    let mut changes = Vec::new();
    let before = object_setting(reader, PANEL_SIZES)?;
    let mut sizes = before.clone();
    sizes.insert(
        SIDE_PANEL,
        Value::Array(vec![Value::from(
            layout.side_width.clamp(SIDE_MIN, SIDE_MAX),
        )]),
    );
    if sizes != before {
        changes.push(Change::SetSetting {
            key: PANEL_SIZES.into(),
            value: Value::Object(sizes),
        });
    }
    let before = object_setting(reader, TOOL_DISCLOSURES)?;
    let mut open = before.clone();
    open.insert(SIDE_PANEL, layout.side_open);
    open.insert(STEPS, layout.steps_open);
    open.insert(FILES, layout.files_open);
    if open != before {
        changes.push(Change::SetSetting {
            key: TOOL_DISCLOSURES.into(),
            value: Value::Object(open),
        });
    }
    Ok(changes)
}

/// The workspace's layout as it was left.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn layout_get(library: State<'_, Library>) -> Result<Layout, LibraryError> {
    library.read(read_layout).await
}

/// Saves the workspace's layout: only the settings rows that changed.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be saved.
#[tauri::command]
#[specta::specta]
pub async fn layout_set(library: State<'_, Library>, layout: Layout) -> Result<(), LibraryError> {
    library
        .write(move |store| {
            let changes = layout_changes(&store.reader()?, &layout)?;
            if !changes.is_empty() {
                store.apply(changes, Durability::Normal)?;
            }
            Ok(())
        })
        .await
}

/// A window size as saved, in logical pixels, if it is one a window can
/// have.
/// A saved window: its size in logical pixels, and whether it was maximised.
pub(crate) type SavedWindow = ((u32, u32), bool);

pub(crate) fn saved_window(reader: &Reader) -> Result<Option<SavedWindow>, LibraryError> {
    let size = reader.setting(WINDOW_SIZE)?.and_then(|v| {
        let a = v.as_array()?;
        let w = u32::try_from(a.first()?.as_u64()?).ok()?;
        let h = u32::try_from(a.get(1)?.as_u64()?).ok()?;
        (w > 0 && h > 0 && w < WINDOW_LIMIT && h < WINDOW_LIMIT)
            .then_some((w.max(WINDOW_MIN.0), h.max(WINDOW_MIN.1)))
    });
    let maximized = reader
        .setting(WINDOW_MAXIMIZED)?
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Ok(size.map(|s| (s, maximized)))
}

/// The settings rows that save a window of `size` (logical pixels).
pub(crate) fn window_changes(size: (u32, u32), maximized: bool) -> Vec<Change> {
    vec![
        Change::SetSetting {
            key: WINDOW_SIZE.into(),
            value: Value::Array(vec![Value::from(size.0), Value::from(size.1)]),
        },
        Change::SetSetting {
            key: WINDOW_MAXIMIZED.into(),
            value: Value::from(maximized),
        },
    ]
}

/// Gives the main window the size it was left at. Called while it is still
/// hidden, once the library is open.
pub fn restore_window<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.state::<Library>().handle();
    let saved = handle
        .open()
        .map_err(|e| e.message)
        .and_then(|open| open.store().reader().map_err(|e| e.to_string()))
        .and_then(|reader| saved_window(&reader).map_err(|e| e.to_string()));
    let Ok(Some(((width, height), maximized))) = saved else {
        return;
    };
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        if let Err(error) = window.set_size(tauri::LogicalSize::new(width, height)) {
            tracing::warn!(%error, "the window size could not be put back");
        }
        if maximized && let Err(error) = window.maximize() {
            tracing::warn!(%error, "the window could not be maximised");
        }
    }
}

/// Saves the main window's size as it closes (1.1.1 saved it on close).
pub fn save_window<R: Runtime>(window: &tauri::Window<R>) {
    if window.label() != MAIN_WINDOW {
        return;
    }
    let maximized = window.is_maximized().unwrap_or(false);
    let size = window
        .inner_size()
        .and_then(|s| window.scale_factor().map(|f| s.to_logical::<f64>(f)));
    let Ok(size) = size else { return };
    // Rounded and kept to a size a window can have, so the casts are exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let size = (
        size.width.round().clamp(1.0, f64::from(WINDOW_LIMIT)) as u32,
        size.height.round().clamp(1.0, f64::from(WINDOW_LIMIT)) as u32,
    );
    let handle = window.app_handle().state::<Library>().handle();
    let saved = handle.open().map_err(|e| e.message).and_then(|open| {
        open.store()
            .apply(window_changes(size, maximized), Durability::Normal)
            .map(|_| ())
            .map_err(|e| e.to_string())
    });
    if let Err(error) = saved {
        tracing::warn!(%error, "the window size could not be saved");
    }
}

/// The main window's events the workspace follows: closing saves its size.
pub fn on_window_event<R: Runtime>(window: &tauri::Window<R>, event: &tauri::WindowEvent) {
    if let tauri::WindowEvent::CloseRequested { .. } = event {
        save_window(window);
    }
}

#[cfg(test)]
mod tests;
