//! Importing recordings: one sheet for every way in.
//!
//! The interface never sees a path or touches a file. Recordings reach the
//! core three ways, and each becomes an [`ImportBatch`] the sheet shows:
//!
//! - **Choose files or a folder:** [`import_choose`] opens the Windows file
//!   or folder picker through Tauri's dialog plugin, here in the core.
//! - **Drag and drop:** Tauri's drag-drop window event hands the core the
//!   dropped paths ([`on_window_event`]); the core sends [`ImportOffered`].
//!
//! A folder gives the recordings directly inside it (not in folders inside
//! it), by name. Then [`import_check`] reads each file once: its kind by
//! name, then the FFmpeg probe (so an unsupported or damaged file gets a
//! plain message), then its SHA-256 (from the hash cache when the file is
//! unchanged), so a recording already in the library is found by its
//! content. [`ImportProgress`] reports each file as it is done.
//!
//! [`import_start`] adds the ready recordings as queued projects, with the
//! title and date the person gave (guessed from the file name to start
//! with, [`ss_core::guess`]) and the preacher and church (remembered from
//! last time, [`import_defaults`]). Start processing then hands each one to
//! the [`ProcessingQueue`]; Add without processing leaves them waiting.
//!
//! The original recording is only ever read. The only thing made on disk is
//! each new project's empty folder in the output folder.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use serde::{Deserialize, Serialize};
use ss_core::guess::{date_in_name, title_from_name};
use ss_core::names::{is_supported_name, job_folder_name, unique_name};
use ss_core::{ProjectId, SermonMetadata};
use ss_media::hash::{CacheError, HashCache, HashKey, sha256_cached};
use ss_media::{Cancel, Ffmpeg, MediaError, MediaInfo};
use ss_store::{Change, Durability, JobChoice, NewProject, Reader, SourceFile, Store};
use tauri::{AppHandle, Manager, Runtime, State, Window, WindowEvent};
use tauri_specta::Event;

use crate::bridge::{EventSequence, LibraryChanged};
use crate::library::{Library, LibraryError};
use crate::startup::MAIN_WINDOW;

/// Most recordings one import may hold.
pub const MAX_ITEMS: usize = 100;

/// Most files looked at in a chosen or dropped folder.
const MAX_LISTED: usize = 20_000;

/// The extensions the file picker offers, as 1.1.1's `FILE_FILTER`.
pub const EXTENSIONS: [&str; 7] = ["mp3", "m4a", "wav", "flac", "mp4", "mov", "mkv"];

/// Where the output folder is kept in the settings, as 1.1.1 keeps it.
const OUTPUT_SETTING: &str = "output_dir";

/// The usual language, as 1.1.1 keeps it.
const LANGUAGE_SETTING: &str = "language";

/// What to open the picker for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ImportSource {
    /// One or more recordings.
    Files,
    /// Every recording in one folder.
    Folder,
}

/// How far a recording in the sheet has been checked, and whether it can
/// be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ImportState {
    /// Not read yet.
    Checking,
    /// Can be added.
    Ready,
    /// The library already has it, or it was chosen twice.
    AlreadyThere,
    /// Not a kind of file Sermon Studio reads.
    Unsupported,
    /// Damaged, or has no sound.
    Damaged,
    /// Gone, or cannot be opened.
    Missing,
    /// Something else stopped the check; the message says what.
    Problem,
}

/// One recording in the import sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportItem {
    /// Its number in this import.
    pub id: u32,
    /// The file name.
    pub name: String,
    /// Size, length and kind once checked: "1.8 GB · 1 hr 28 min · video
    /// with stereo sound".
    pub about: String,
    pub state: ImportState,
    /// Why it cannot be added, in plain words. Empty when it can.
    pub message: String,
    /// The title guessed from the file name.
    pub title: String,
    /// The service date found in the file name, as `YYYY-MM-DD`.
    pub date: Option<String>,
    /// When the file was last changed, in milliseconds since 1970, for the
    /// interface to turn into a local date when the name has none.
    pub modified_ms: Option<f64>,
}

/// The recordings one import holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportBatch {
    pub id: u32,
    pub items: Vec<ImportItem>,
    /// The folder's name, when a folder was chosen or dropped.
    pub folder: Option<String>,
    /// Files left out because they are not recordings.
    pub skipped: u32,
    /// More recordings were there than one import holds.
    pub more: bool,
}

/// Speed or accuracy, as in the recognition settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Speed {
    Faster,
    #[default]
    Balanced,
    MostAccurate,
}

impl Speed {
    /// The name the library keeps it under.
    #[must_use]
    pub fn stored(self) -> &'static str {
        use ss_pipeline::queue::recording::Speed as Kept;
        match self {
            Self::Faster => Kept::Faster,
            Self::Balanced => Kept::Balanced,
            Self::MostAccurate => Kept::MostAccurate,
        }
        .as_str()
    }
}

/// A language the speech engine can listen for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Language {
    /// An ISO 639-1 code, or `auto` to let the engine work it out.
    pub code: String,
    pub name: String,
}

/// The languages offered, in the order shown. English first, as in 1.1.1.
pub const LANGUAGES: [(&str, &str); 12] = [
    ("en", "English"),
    ("auto", "Work it out"),
    ("yo", "Yoruba"),
    ("fr", "French"),
    ("es", "Spanish"),
    ("pt", "Portuguese"),
    ("de", "German"),
    ("sw", "Swahili"),
    ("ha", "Hausa"),
    ("ko", "Korean"),
    ("zh", "Chinese"),
    ("nl", "Dutch"),
];

/// What the sheet starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportDefaults {
    /// The preacher given last time.
    pub preacher: String,
    /// The church given last time.
    pub church: String,
    /// The usual language's code.
    pub language: String,
    pub languages: Vec<Language>,
    pub speed: Speed,
}

/// How to recognise the recordings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Recognition {
    /// A code from [`ImportDefaults::languages`].
    pub language: String,
    pub speed: Speed,
}

/// The details the person gave one recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportChoice {
    /// The item's id in the batch.
    pub id: u32,
    pub title: String,
    /// `YYYY-MM-DD`.
    pub service_date: String,
    pub passage: String,
}

/// What to add, and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportRequest {
    pub batch: u32,
    /// The recordings to add, with their details.
    pub items: Vec<ImportChoice>,
    pub preacher: String,
    pub church: String,
    pub recognition: Recognition,
    /// Start processing (true), or add without processing (false).
    pub process: bool,
}

/// What an import did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportDone {
    /// The new sermons' ids, in the order asked for.
    pub added: Vec<String>,
    /// Recordings left out because the library had them by then.
    pub already_there: u32,
    /// Whether they were handed on for processing.
    pub processing: bool,
    /// The `libraryChanged` event sent for it.
    pub sequence: u32,
}

/// Recordings were dropped on the window. Open the import sheet for them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct ImportOffered {
    pub sequence: u32,
    pub batch: ImportBatch,
}

/// One recording in an import has been checked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct ImportProgress {
    pub sequence: u32,
    pub batch: u32,
    pub item: ImportItem,
    /// How many are checked so far.
    pub done: u32,
    pub total: u32,
}

/// Something is being dragged over the window (`over`), or not any more.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event,
)]
#[serde(rename_all = "camelCase")]
pub struct ImportDragging {
    pub sequence: u32,
    pub over: bool,
}

// ---------------------------------------------------------------------------
// Seams: the picker, the probe and the processing queue.

/// Asks the person for recordings: the file or folder picker in the app,
/// a stand-in in tests. `None` when the person cancelled.
pub type PickFn = dyn Fn(ImportSource) -> Option<Vec<PathBuf>> + Send + Sync;

/// The picker the app uses. Starts with none (always cancelled) until
/// [`Picker::set`]; the app sets the dialog plugin's in [`crate::run`].
pub struct Picker(RwLock<Arc<PickFn>>);

impl Default for Picker {
    fn default() -> Self {
        Self(RwLock::new(Arc::new(|_| None)))
    }
}

impl Picker {
    /// Use `pick` from now on.
    pub fn set(&self, pick: Arc<PickFn>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = pick;
    }

    fn get(&self) -> Arc<PickFn> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The Windows file or folder picker, through Tauri's dialog plugin, over
/// the main window. Blocks until the person answers, so it is only called
/// from a blocking thread. (Elsewhere, for development, there is no picker:
/// drop the recordings on the window instead.)
#[cfg(windows)]
pub fn dialog_picker<R: Runtime>(app: AppHandle<R>) -> Arc<PickFn> {
    use tauri_plugin_dialog::DialogExt;
    Arc::new(move |source| {
        let mut dialog = app.dialog().file();
        if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
            dialog = dialog.set_parent(&window);
        }
        let paths = match source {
            ImportSource::Files => dialog
                .set_title("Choose service recordings")
                .add_filter("Service recordings", &EXTENSIONS)
                .add_filter("All files", &["*"])
                .blocking_pick_files()?,
            ImportSource::Folder => vec![
                dialog
                    .set_title("Choose a folder of service recordings")
                    .blocking_pick_folder()?,
            ],
        };
        Some(
            paths
                .into_iter()
                .filter_map(|p| p.into_path().ok())
                .collect(),
        )
    })
}

/// Reads what a recording holds. The app uses the bundled FFmpeg; tests
/// use a stand-in.
pub trait Inspect: Send + Sync {
    /// The probe of `path`.
    ///
    /// # Errors
    ///
    /// As [`Ffmpeg::probe`].
    fn probe(&self, path: &Path, cancel: &Cancel) -> Result<MediaInfo, MediaError>;
}

/// The FFmpeg bundled beside the app, found again for each probe.
#[derive(Debug, Default)]
pub struct BundledFfmpeg;

impl Inspect for BundledFfmpeg {
    fn probe(&self, path: &Path, cancel: &Cancel) -> Result<MediaInfo, MediaError> {
        Ffmpeg::beside_app()?.probe(path, cancel)
    }
}

/// The probe the app uses.
pub struct Inspector(RwLock<Arc<dyn Inspect>>);

impl Default for Inspector {
    fn default() -> Self {
        Self(RwLock::new(Arc::new(BundledFfmpeg)))
    }
}

impl Inspector {
    /// Use `inspect` from now on.
    pub fn set(&self, inspect: Arc<dyn Inspect>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = inspect;
    }

    fn get(&self) -> Arc<dyn Inspect> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// A sermon to process, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueRequest {
    pub project: String,
    pub recognition: Recognition,
}

/// Where Start processing hands new sermons: the job queue
/// ([`crate::jobs::JobsHandle`]). The import has already saved the request
/// and the recognition choices with each project. Tests use
/// [`WaitingList`], which only notes them.
pub trait ProcessingQueue: Send + Sync {
    /// Process `request.project` when its turn comes. Returns at once.
    fn enqueue(&self, request: QueueRequest);
}

/// Notes the sermons asked to be processed, and does nothing else. Each
/// stays "Not processed yet" in the Library, as its stage is queued.
#[derive(Debug, Default)]
pub struct WaitingList(Mutex<Vec<QueueRequest>>);

impl WaitingList {
    /// The requests so far, oldest first.
    pub fn waiting(&self) -> Vec<QueueRequest> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl ProcessingQueue for WaitingList {
    fn enqueue(&self, request: QueueRequest) {
        tracing::info!(language = %request.recognition.language, speed = ?request.recognition.speed, "a sermon is waiting to be processed");
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(request);
    }
}

/// The processing queue the app uses.
pub struct Queue(RwLock<Arc<dyn ProcessingQueue>>);

impl Default for Queue {
    fn default() -> Self {
        Self(RwLock::new(Arc::new(WaitingList::default())))
    }
}

impl Queue {
    /// Hand new sermons to `queue` from now on.
    pub fn set(&self, queue: Arc<dyn ProcessingQueue>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = queue;
    }

    fn get(&self) -> Arc<dyn ProcessingQueue> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

// ---------------------------------------------------------------------------
// Batches.

/// One recording the core holds for the sheet.
#[derive(Debug, Clone)]
struct Entry {
    path: PathBuf,
    item: ImportItem,
    source: Option<SourceFile>,
    duration_ms: Option<i64>,
}

/// One import, until it is added or the sheet closes.
#[derive(Debug)]
struct Batch {
    entries: Mutex<Vec<Entry>>,
    folder: Option<String>,
    skipped: u32,
    more: bool,
    cancel: Cancel,
    checking: AtomicBool,
}

impl Batch {
    fn snapshot(&self, id: u32) -> ImportBatch {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        ImportBatch {
            id,
            items: entries.iter().map(|e| e.item.clone()).collect(),
            folder: self.folder.clone(),
            skipped: self.skipped,
            more: self.more,
        }
    }
}

/// The imports in progress, and where new projects' folders go.
pub struct Imports {
    next: AtomicU32,
    batches: Mutex<HashMap<u32, Arc<Batch>>>,
    /// The output folder when the settings name none.
    output: PathBuf,
}

/// Imports kept at once; the oldest is dropped beyond this.
const MAX_BATCHES: usize = 8;

impl Imports {
    /// No imports yet; new project folders go in `output` unless the
    /// settings say otherwise.
    #[must_use]
    pub fn new(output: PathBuf) -> Self {
        Self {
            next: AtomicU32::new(0),
            batches: Mutex::new(HashMap::new()),
            output,
        }
    }

    fn add(&self, gathered: Gathered) -> ImportBatch {
        let id = self.next.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        let batch = Arc::new(Batch {
            entries: Mutex::new(gathered.entries),
            folder: gathered.folder,
            skipped: gathered.skipped,
            more: gathered.more,
            cancel: Cancel::new(),
            checking: AtomicBool::new(false),
        });
        let snapshot = batch.snapshot(id);
        let mut batches = self.batches.lock().unwrap_or_else(PoisonError::into_inner);
        while batches.len() >= MAX_BATCHES {
            let Some(oldest) = batches.keys().min().copied() else {
                break;
            };
            if let Some(old) = batches.remove(&oldest) {
                old.cancel.cancel();
            }
        }
        batches.insert(id, batch);
        snapshot
    }

    fn get(&self, id: u32) -> Result<Arc<Batch>, LibraryError> {
        self.batches
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .cloned()
            .ok_or_else(|| unavailable("This import has closed. Choose the recordings again."))
    }

    fn remove(&self, id: u32) -> Option<Arc<Batch>> {
        self.batches
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id)
    }
}

fn unavailable(message: &str) -> LibraryError {
    LibraryError::Unavailable {
        message: message.to_owned(),
    }
}

/// The files and folders chosen or dropped, as recordings for the sheet.
#[derive(Debug, Default)]
struct Gathered {
    entries: Vec<Entry>,
    folder: Option<String>,
    skipped: u32,
    more: bool,
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn modified_ms(path: &Path) -> Option<f64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    // Milliseconds since 1970 fit a double exactly for a quarter of a
    // million years.
    #[allow(clippy::cast_precision_loss)]
    Some(since.as_millis() as f64)
}

/// The recordings directly in `folder`, by name, and how many other files
/// were left out. Links and folders inside it are not followed.
fn list_folder(folder: &Path) -> (Vec<PathBuf>, u32, bool) {
    let Ok(read) = std::fs::read_dir(folder) else {
        return (Vec::new(), 0, false);
    };
    let mut found = Vec::new();
    let mut skipped = 0_u32;
    let mut more = false;
    for (n, entry) in read.flatten().enumerate() {
        if n >= MAX_LISTED {
            more = true;
            break;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_file() {
            continue;
        }
        let path = entry.path();
        if is_supported_name(&name_of(&path)) {
            found.push(path);
        } else {
            skipped = skipped.saturating_add(1);
        }
    }
    found.sort_by_key(|p| name_of(p).to_lowercase());
    (found, skipped, more)
}

/// `paths` as the recordings to show: a folder gives the recordings in
/// it; a file is shown as it is, even one that is not a recording, so the
/// sheet can say why it cannot be added. The same path is listed once.
fn gather(paths: Vec<PathBuf>) -> Gathered {
    let mut gathered = Gathered::default();
    let mut files = Vec::new();
    let folders: Vec<&PathBuf> = paths.iter().filter(|p| p.is_dir()).collect();
    if let [only] = folders.as_slice() {
        gathered.folder = Some(name_of(only));
    }
    for path in &paths {
        if path.is_dir() {
            let (found, skipped, more) = list_folder(path);
            files.extend(found);
            gathered.skipped = gathered.skipped.saturating_add(skipped);
            gathered.more |= more;
        } else {
            files.push(path.clone());
        }
    }
    let mut seen = std::collections::HashSet::new();
    for path in files {
        if !seen.insert(path.clone()) {
            continue;
        }
        if gathered.entries.len() >= MAX_ITEMS {
            gathered.more = true;
            break;
        }
        let name = name_of(&path);
        let id = u32::try_from(gathered.entries.len()).unwrap_or(u32::MAX);
        gathered.entries.push(Entry {
            item: ImportItem {
                id,
                title: title_from_name(&name),
                date: date_in_name(&name),
                modified_ms: modified_ms(&path),
                name,
                about: String::new(),
                state: ImportState::Checking,
                message: String::new(),
            },
            path,
            source: None,
            duration_ms: None,
        });
    }
    gathered
}

// ---------------------------------------------------------------------------
// Checking one recording.

/// The hash cache in the library: `Reader::cached_hash` and
/// `Change::RememberHash`.
struct StoreCache<'a> {
    store: &'a Store,
    reader: Mutex<Reader>,
}

impl HashCache for StoreCache<'_> {
    fn lookup(&self, key: &HashKey) -> Result<Option<String>, CacheError> {
        let reader = self.reader.lock().map_err(|_| "hash cache lock poisoned")?;
        Ok(reader.cached_hash(&key.path, key.identity.size, key.identity.mtime_ns)?)
    }

    fn remember(&self, key: &HashKey, sha256: &str) -> Result<(), CacheError> {
        self.store.apply(
            vec![Change::RememberHash {
                path: key.path.clone(),
                size: key.identity.size,
                mtime_ns: key.identity.mtime_ns,
                sha256: sha256.to_owned(),
            }],
            Durability::Normal,
        )?;
        Ok(())
    }
}

const NOT_SUPPORTED: &str = "Sermon Studio cannot read this kind of file. Use an MP4, MOV, MKV, MP3, M4A, WAV or FLAC file.";
const MISSING: &str = "This recording can no longer be found. Choose it again.";

/// "1.8 GB", as 1.1.1's import sheet writes sizes (`size_text`).
#[must_use]
pub fn size_text(bytes: i64) -> String {
    let mut size = bytes.max(0);
    if size < 1024 {
        return format!("{size} bytes");
    }
    // Tenths of the unit, rounded as `f"{size:.1f}"` does near enough for
    // a size on screen.
    for unit in ["KB", "MB", "GB"] {
        if size < 1024 * 1024 || unit == "GB" {
            let tenths = (size * 10 + 512) / 1024;
            return format!("{}.{} {unit}", tenths / 10, tenths % 10);
        }
        size /= 1024;
    }
    String::new()
}

/// "video with stereo sound", or "mono sound".
fn kind_text(info: &MediaInfo) -> String {
    let sound = match info.audio.channels {
        1 => "mono sound",
        2 => "stereo sound",
        _ => "sound",
    };
    if info.has_video {
        format!("video with {sound}")
    } else {
        sound.to_owned()
    }
}

/// What a failed probe or hash means for the person.
fn refusal(error: &MediaError) -> (ImportState, String) {
    let state = match error {
        MediaError::NotSupported { .. } => ImportState::Unsupported,
        MediaError::NoAudio | MediaError::Unreadable { .. } | MediaError::Failed { .. } => {
            ImportState::Damaged
        }
        MediaError::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound => {
            return (ImportState::Missing, MISSING.to_owned());
        }
        MediaError::Io { .. } => {
            return (
                ImportState::Missing,
                "Sermon Studio could not open this recording. Check that it is on this computer and not open in another program.".to_owned(),
            );
        }
        _ => ImportState::Problem,
    };
    (state, error.to_string())
}

/// What the library holds for a recording with this file and content.
fn already_there(reader: &Reader, source: &SourceFile) -> Result<Option<String>, LibraryError> {
    let found = reader.same_source(source)?;
    Ok(found.first().map(|m| {
        if m.hidden {
            format!(
                "This recording is already in Recently removed, as “{}”. Put it back from there.",
                m.title
            )
        } else {
            format!(
                "This recording is already in your library, as “{}”.",
                m.title
            )
        }
    }))
}

/// Checks one recording: its name, the probe, then its content.
fn check_entry(
    entry: &mut Entry,
    inspect: &dyn Inspect,
    cache: &StoreCache<'_>,
    cancel: &Cancel,
) -> Result<(), LibraryError> {
    let item = &mut entry.item;
    let set = |item: &mut ImportItem, state: ImportState, message: String| {
        item.state = state;
        item.message = message;
    };
    if !is_supported_name(&item.name) {
        set(item, ImportState::Unsupported, NOT_SUPPORTED.to_owned());
        return Ok(());
    }
    match std::fs::metadata(&entry.path) {
        Ok(meta) if meta.is_file() => {}
        _ => {
            set(item, ImportState::Missing, MISSING.to_owned());
            return Ok(());
        }
    }
    let info = match inspect.probe(&entry.path, cancel) {
        Ok(info) => info,
        Err(MediaError::Cancelled) => return Ok(()),
        Err(error) => {
            tracing::info!(%error, "a recording could not be imported");
            let (state, message) = refusal(&error);
            set(item, state, message);
            return Ok(());
        }
    };
    // No length means no sound to work with: a file cut short, or one
    // still being copied (1.1.1 `ImportCatalog.scan`).
    let duration = info.duration();
    let Some(duration_ms) = Some(duration.as_millis()).filter(|ms| *ms > 0) else {
        set(
            item,
            ImportState::Damaged,
            MediaError::Unreadable {
                detail: String::new(),
            }
            .to_string(),
        );
        return Ok(());
    };
    let hash = match sha256_cached(cache, &entry.path, cancel) {
        Ok(hash) => hash,
        Err(MediaError::Cancelled) => return Ok(()),
        Err(error) => {
            let (state, message) = refusal(&error);
            set(item, state, message);
            return Ok(());
        }
    };
    item.about = [
        size_text(hash.identity.size),
        duration.human_duration(),
        kind_text(&info),
    ]
    .join(" · ");
    let source = SourceFile {
        path: entry.path.to_string_lossy().into_owned(),
        size: hash.identity.size,
        mtime_ns: hash.identity.mtime_ns,
        sha256: Some(hash.sha256),
    };
    let reader = cache
        .reader
        .lock()
        .map_err(|_| unavailable("Sermon Studio could not read its library."))?;
    match already_there(&reader, &source)? {
        Some(message) => set(item, ImportState::AlreadyThere, message),
        None => set(item, ImportState::Ready, String::new()),
    }
    entry.source = Some(source);
    entry.duration_ms = Some(duration_ms);
    Ok(())
}

/// Checks every recording of `batch` not yet checked, sending
/// [`ImportProgress`] for each.
fn check_batch<R: Runtime>(
    app: &AppHandle<R>,
    store: &Store,
    id: u32,
    batch: &Batch,
    inspect: &dyn Inspect,
) -> Result<ImportBatch, LibraryError> {
    let cache = StoreCache {
        store,
        reader: Mutex::new(store.reader()?),
    };
    let total = u32::try_from(
        batch
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len(),
    )
    .unwrap_or(u32::MAX);
    let mut done = 0_u32;
    for index in 0..usize::try_from(total).unwrap_or(0) {
        if batch.cancel.is_cancelled() {
            break;
        }
        // Check a copy, so the list can be read while a file is read.
        let Some(mut entry) = batch
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(index)
            .cloned()
        else {
            break;
        };
        if entry.item.state == ImportState::Checking {
            check_entry(&mut entry, inspect, &cache, &batch.cancel)?;
            let mut entries = batch.entries.lock().unwrap_or_else(PoisonError::into_inner);
            // The same recording chosen twice in one import: keep the first.
            let twice = entry.item.state == ImportState::Ready
                && entries[..index].iter().any(|e| {
                    e.item.state == ImportState::Ready
                        && e.source.as_ref().and_then(|s| s.sha256.as_ref())
                            == entry.source.as_ref().and_then(|s| s.sha256.as_ref())
                });
            if twice {
                entry.item.state = ImportState::AlreadyThere;
                entry.item.message =
                    "This is the same recording as one above, so it is left out.".to_owned();
            }
            if let Some(slot) = entries.get_mut(index) {
                *slot = entry.clone();
            }
        }
        if entry.item.state != ImportState::Checking {
            done += 1;
        }
        let sequence = app.state::<EventSequence>().next();
        let event = ImportProgress {
            sequence,
            batch: id,
            item: entry.item,
            done,
            total,
        };
        if let Err(error) = event.emit(app) {
            tracing::warn!(%error, "import progress could not be sent");
        }
    }
    Ok(batch.snapshot(id))
}

// ---------------------------------------------------------------------------
// Adding.

/// The output folder: the one in the settings, or `fallback`.
fn output_folder(reader: &Reader, fallback: &Path) -> Result<PathBuf, LibraryError> {
    let saved = reader.setting(OUTPUT_SETTING)?;
    Ok(saved
        .as_ref()
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| fallback.to_owned(), PathBuf::from))
}

/// Makes a new, empty project folder for `source` in `output`, named as
/// 1.1.1 names them, and not used by any project in the library.
fn make_folder(reader: &Reader, output: &Path, source: &Path) -> Result<PathBuf, LibraryError> {
    let failed = |error: std::io::Error| {
        tracing::warn!(%error, "a project folder could not be made");
        unavailable(
            "Sermon Studio could not make a folder for the recording. Check that the output folder exists and that you can save files in it.",
        )
    };
    std::fs::create_dir_all(output).map_err(failed)?;
    let base = job_folder_name(source);
    let mut problem = None;
    let mut store_error = None;
    let name = unique_name(&base, |name| {
        let folder = output.join(name);
        match reader.folder_taken(&folder.to_string_lossy()) {
            Ok(true) => return true,
            Ok(false) => {}
            Err(error) => {
                store_error = Some(error);
                return false;
            }
        }
        match std::fs::create_dir(&folder) {
            Ok(()) => false,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => true,
            Err(e) => {
                problem = Some(e);
                false
            }
        }
    });
    if let Some(error) = store_error {
        return Err(error.into());
    }
    if let Some(error) = problem {
        return Err(failed(error));
    }
    Ok(output.join(name))
}

/// The details for one recording, checked.
fn details(
    choice: &ImportChoice,
    preacher: &str,
    church: &str,
) -> Result<SermonMetadata, LibraryError> {
    let metadata = SermonMetadata {
        title: choice.title.trim().to_owned(),
        church: church.trim().to_owned(),
        preacher: preacher.trim().to_owned(),
        service_date: choice.service_date.trim().to_owned(),
        passage: choice.passage.trim().to_owned(),
        series: String::new(),
        topics: String::new(),
    };
    if metadata.title.is_empty() {
        return Err(unavailable("Enter the sermon title."));
    }
    if metadata.service_date.is_empty() {
        return Err(unavailable("Enter the date of the service."));
    }
    metadata
        .validate()
        .map_err(|e| unavailable(&e.to_string()))?;
    Ok(metadata)
}

/// What [`add_batch`] made.
struct Added {
    ids: Vec<String>,
    already_there: u32,
}

/// Adds the chosen, ready recordings of `batch` as queued projects, all or
/// none.
fn add_batch(
    store: &Store,
    batch: &Batch,
    request: &ImportRequest,
    fallback_output: &Path,
) -> Result<Added, LibraryError> {
    let entries = batch
        .entries
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let reader = store.reader()?;
    let output = output_folder(&reader, fallback_output)?;
    let mut planned = Vec::with_capacity(request.items.len());
    let mut already = 0_u32;
    let mut seen = std::collections::HashSet::new();
    for choice in &request.items {
        let entry = entries
            .iter()
            .find(|e| e.item.id == choice.id)
            .ok_or_else(|| unavailable("A recording in this import is no longer there."))?;
        if !seen.insert(choice.id) {
            continue;
        }
        let metadata = details(choice, &request.preacher, &request.church)?;
        let (ImportState::Ready, Some(source)) = (entry.item.state, entry.source.as_ref()) else {
            return Err(unavailable(&format!(
                "“{}” cannot be added. {}",
                entry.item.name, entry.item.message
            )));
        };
        // Another import may have added it since it was checked.
        if !reader.same_source(source)?.is_empty() {
            already += 1;
            continue;
        }
        planned.push((entry, source.clone(), metadata));
    }
    let mut made = Vec::with_capacity(planned.len());
    let mut changes = Vec::with_capacity(planned.len());
    let mut ids = Vec::with_capacity(planned.len());
    for (entry, source, metadata) in planned {
        let folder = match make_folder(&reader, &output, &entry.path) {
            Ok(folder) => folder,
            Err(error) => {
                remove_empty(&made);
                return Err(error);
            }
        };
        let id = ProjectId::generate().as_str().to_owned();
        ids.push(id.clone());
        changes.push(Change::AddProject {
            project: NewProject {
                id: id.clone(),
                folder: folder.to_string_lossy().into_owned(),
                source,
                duration_ms: entry.duration_ms,
                metadata,
            },
        });
        // How to recognise it, and whether to, kept with it so both
        // survive closing the app.
        changes.push(Change::SetJobChoice {
            project: id.clone(),
            choice: JobChoice {
                language: request.recognition.language.clone(),
                speed: request.recognition.speed.stored().to_owned(),
            },
        });
        if request.process {
            changes.push(Change::RequestJob {
                project: id,
                requested: true,
            });
        }
        made.push(folder);
    }
    if !changes.is_empty()
        && let Err(error) = store.apply(changes, Durability::Full)
    {
        remove_empty(&made);
        return Err(error.into());
    }
    Ok(Added {
        ids,
        already_there: already,
    })
}

/// Takes away folders this import made, if they are still empty.
fn remove_empty(folders: &[PathBuf]) {
    for folder in folders {
        let _ = std::fs::remove_dir(folder);
    }
}

fn languages() -> Vec<Language> {
    LANGUAGES
        .iter()
        .map(|(code, name)| Language {
            code: (*code).to_owned(),
            name: (*name).to_owned(),
        })
        .collect()
}

/// The defaults for the sheet, from the library.
///
/// # Errors
///
/// Store errors.
pub fn defaults(reader: &Reader) -> Result<ImportDefaults, LibraryError> {
    let recent = reader.recent_details()?;
    let saved = reader.setting(LANGUAGE_SETTING)?;
    let language = saved
        .as_ref()
        .and_then(|v| v.as_str())
        .filter(|code| LANGUAGES.iter().any(|(c, _)| c == code))
        .unwrap_or("en")
        .to_owned();
    Ok(ImportDefaults {
        preacher: recent.preacher,
        church: recent.church,
        language,
        languages: languages(),
        speed: Speed::default(),
    })
}

// ---------------------------------------------------------------------------
// Drag and drop.

/// Sends [`ImportDragging`].
fn dragging<R: Runtime>(app: &AppHandle<R>, over: bool) {
    let sequence = app.state::<EventSequence>().next();
    if let Err(error) = (ImportDragging { sequence, over }).emit(app) {
        tracing::warn!(%error, "the drag could not be sent");
    }
}

/// Recordings were dropped: hold them as an import and offer it to the
/// interface. Folders are listed off the event loop.
pub fn offer<R: Runtime>(app: &AppHandle<R>, paths: Vec<PathBuf>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let gathered = tauri::async_runtime::spawn_blocking(move || gather(paths)).await;
        let Ok(gathered) = gathered else {
            tracing::warn!("dropped recordings could not be listed");
            return;
        };
        let batch = app.state::<Imports>().add(gathered);
        tracing::info!(count = batch.items.len(), "recordings were dropped");
        let sequence = app.state::<EventSequence>().next();
        if let Err(error) = (ImportOffered { sequence, batch }).emit(&app) {
            tracing::warn!(%error, "the dropped recordings could not be offered");
        }
    });
}

/// Tauri's drag-drop events on the main window: recordings dropped on it
/// go to the import sheet.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if window.label() != MAIN_WINDOW {
        return;
    }
    let WindowEvent::DragDrop(drag) = event else {
        return;
    };
    let app = window.app_handle();
    match drag {
        tauri::DragDropEvent::Enter { .. } => dragging(app, true),
        tauri::DragDropEvent::Leave => dragging(app, false),
        tauri::DragDropEvent::Drop { paths, .. } => {
            dragging(app, false);
            if !paths.is_empty() {
                offer(app, paths.clone());
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Commands.

/// The preacher and church given last time, the languages, and the usual
/// language and speed, for a new import.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be opened or read.
#[tauri::command]
#[specta::specta]
pub async fn import_defaults(library: State<'_, Library>) -> Result<ImportDefaults, LibraryError> {
    library.read(defaults).await
}

/// Opens the Windows picker for recordings or a folder of them. Nothing
/// when the person cancels.
///
/// # Errors
///
/// [`LibraryError`] if the picker stopped.
#[tauri::command]
#[specta::specta]
pub async fn import_choose(
    picker: State<'_, Picker>,
    imports: State<'_, Imports>,
    source: ImportSource,
) -> Result<Option<ImportBatch>, LibraryError> {
    let pick = picker.get();
    let gathered = tauri::async_runtime::spawn_blocking(move || pick(source).map(gather))
        .await
        .map_err(|error| {
            tracing::error!(%error, "the file picker stopped");
            unavailable("The file picker stopped. Try again.")
        })?;
    Ok(gathered.map(|g| imports.add(g)))
}

/// Reads each recording of an import not yet checked: its kind, the FFmpeg
/// probe and its content, and whether the library has it already.
/// [`ImportProgress`] reports each one. Gives the whole import when done.
///
/// # Errors
///
/// [`LibraryError`] if the import has closed or the library cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn import_check<R: Runtime>(
    app: AppHandle<R>,
    library: State<'_, Library>,
    imports: State<'_, Imports>,
    inspector: State<'_, Inspector>,
    batch: u32,
) -> Result<ImportBatch, LibraryError> {
    let held = imports.get(batch)?;
    if held.checking.swap(true, Ordering::SeqCst) {
        return Err(unavailable("These recordings are already being checked."));
    }
    let inspect = inspector.get();
    let work = held.clone();
    let result = library
        .write(move |store| check_batch(&app, store, batch, &work, inspect.as_ref()))
        .await;
    held.checking.store(false, Ordering::SeqCst);
    result
}

/// Closes an import without adding anything, and stops checking it.
#[tauri::command]
#[specta::specta]
pub fn import_cancel(imports: State<'_, Imports>, batch: u32) {
    if let Some(held) = imports.remove(batch) {
        held.cancel.cancel();
    }
}

/// Adds the chosen recordings as new sermons, with their details, then
/// starts processing them or leaves them waiting. All are added, or none.
/// A recording the library already has is left out.
///
/// # Errors
///
/// [`LibraryError`] for a missing title or date, a recording that cannot be
/// added, or a library that cannot be saved.
#[tauri::command]
#[specta::specta]
pub async fn import_start<R: Runtime>(
    app: AppHandle<R>,
    library: State<'_, Library>,
    imports: State<'_, Imports>,
    queue: State<'_, Queue>,
    sequence: State<'_, EventSequence>,
    request: ImportRequest,
) -> Result<ImportDone, LibraryError> {
    if !LANGUAGES
        .iter()
        .any(|(code, _)| *code == request.recognition.language)
    {
        return Err(unavailable("Choose a language from the list."));
    }
    if request.items.is_empty() {
        return Err(unavailable("Choose at least one recording to add."));
    }
    let held = imports.get(request.batch)?;
    let output = imports.output.clone();
    let asked = request.clone();
    let work = held.clone();
    let added = library
        .write(move |store| add_batch(store, &work, &asked, &output))
        .await?;
    imports.remove(request.batch);
    tracing::info!(
        count = added.ids.len(),
        already = added.already_there,
        process = request.process,
        "recordings imported"
    );
    let at = sequence.next();
    if let Err(error) = (LibraryChanged { sequence: at }).emit(&app) {
        tracing::warn!(%error, "the library change could not be sent");
    }
    if request.process {
        // In order, off the async threads: the queue saves to the library.
        let queue = queue.get();
        let ids = added.ids.clone();
        let recognition = request.recognition.clone();
        let handed = tauri::async_runtime::spawn_blocking(move || {
            for project in ids {
                queue.enqueue(QueueRequest {
                    project,
                    recognition: recognition.clone(),
                });
            }
        })
        .await;
        if let Err(error) = handed {
            tracing::warn!(%error, "the new recordings were not started");
        }
    }
    Ok(ImportDone {
        added: added.ids,
        already_there: added.already_there,
        processing: request.process,
        sequence: at,
    })
}

#[cfg(test)]
mod tests;
