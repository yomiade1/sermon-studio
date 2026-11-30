//! The Library: the store behind it, opened once in the background, and the
//! read-only list the interface shows.
//!
//! The interface never sees the store's own types. Each row arrives as a
//! [`LibraryItem`] with its words already written (title, details line, month
//! and status), the way 1.1.1 wrote them (`ui/recordings_list.py`), so the
//! interface only draws. A row found by its transcript also carries the line
//! that was found ([`LibraryLine`]), so the sermon can open at it.

use std::collections::HashMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use ss_core::{Millis, Stage};
use ss_store::{
    LineMatch, MAX_PAGE, MAX_SEARCH_PAGE, PageQuery, ProjectSummary, Reader, SearchQuery,
    SortOrder, Store,
};
use tokio::sync::OnceCell;

/// Most rows one [`library_list`](crate::bridge::library_list) call returns.
pub const MAX_LIMIT: u32 = MAX_SEARCH_PAGE;

/// Which part of the Library to list, as in the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum LibraryFilter {
    /// Every sermon.
    #[default]
    All,
    /// Waiting for a person: boundaries to check, a transcript to review,
    /// or a retry.
    NeedsYou,
    /// Part way through processing.
    Working,
    /// Published.
    Published,
    /// Removed from the Library, and kept so they can be put back.
    Removed,
}

impl LibraryFilter {
    fn admits(self, stage: Stage) -> bool {
        match self {
            Self::All | Self::Removed => true,
            Self::NeedsYou => stage.awaits_a_person() || stage == Stage::Failed,
            Self::Working => is_running(stage),
            Self::Published => stage == Stage::Completed,
        }
    }

    /// The stages this filter shows, or `None` for every stage.
    fn stages(self) -> Option<Vec<Stage>> {
        match self {
            Self::All | Self::Removed => None,
            _ => Some(
                Stage::ALL
                    .into_iter()
                    .filter(|stage| self.admits(*stage))
                    .collect(),
            ),
        }
    }
}

/// How the Library list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum LibrarySort {
    /// Service date, newest first. Rows sit under month headings.
    #[default]
    Newest,
    /// Service date, oldest first. Rows sit under month headings.
    Oldest,
    /// Most recently changed first.
    Changed,
    /// Title, A to Z.
    Title,
}

impl From<LibrarySort> for SortOrder {
    fn from(sort: LibrarySort) -> Self {
        match sort {
            LibrarySort::Newest => Self::Newest,
            LibrarySort::Oldest => Self::Oldest,
            LibrarySort::Changed => Self::Changed,
            LibrarySort::Title => Self::Title,
        }
    }
}

/// The stages 1.1.1 shows as running (`RUNNING` in `ui/recordings_list.py`).
fn is_running(stage: Stage) -> bool {
    matches!(
        stage,
        Stage::PreparingAudio
            | Stage::AnalyzingService
            | Stage::ProposingCuts
            | Stage::ExtractingSermon
            | Stage::TranscribingSermon
            | Stage::Exporting
    )
}

/// How a status reads at a glance. Always shown with its words and an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum StatusTone {
    /// A person has something to do.
    Todo,
    /// Finished.
    Done,
    /// Something went wrong.
    Problem,
    /// Nothing to do yet.
    Neutral,
}

/// Where the next page starts. The interface passes it back unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct LibraryCursor(pub String);

impl LibraryCursor {
    fn at(offset: u32) -> Self {
        Self(format!("from:{offset}"))
    }

    fn offset(&self) -> Option<u32> {
        self.0.strip_prefix("from:")?.parse().ok()
    }
}

/// A piece of a transcript line; the words the search found are `marked`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LinePart {
    pub text: String,
    pub marked: bool,
}

/// The transcript line a search found, to open the sermon at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryLine {
    /// The line (cue) to open at.
    pub cue: String,
    /// The section of the sermon it is in.
    pub cut: String,
    /// When the line starts, as on a clock: "12:34", or "1:02:03".
    pub time: String,
    /// The same time in words for screen readers: "12 min 34 sec".
    pub spoken_time: String,
    /// The line, shortened around the found words.
    pub parts: Vec<LinePart>,
}

/// A time in words, for screen readers: "1 hour 2 minutes 3 seconds",
/// "12 minutes 34 seconds", "1 second". Seconds are cut off, as on the clock.
#[must_use]
pub fn spoken_time(ms: i64) -> String {
    let secs = ms.max(0) / 1000;
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    let unit = |n: i64, one: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {one}s")
        }
    };
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(unit(h, "hour"));
    }
    if h > 0 || m > 0 {
        parts.push(unit(m, "minute"));
    }
    parts.push(unit(s, "second"));
    parts.join(" ")
}

impl From<LineMatch> for LibraryLine {
    fn from(line: LineMatch) -> Self {
        let at = Millis::from_millis(line.start_ms);
        Self {
            cue: line.cue.to_string(),
            cut: line.cut,
            time: at.clock(),
            spoken_time: spoken_time(line.start_ms),
            parts: line
                .parts
                .into_iter()
                .map(|p| LinePart {
                    text: p.text,
                    marked: p.marked,
                })
                .collect(),
        }
    }
}

/// One row of the Library list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItem {
    /// The project's id.
    pub id: String,
    /// The sermon title, or the recording's file name when there is none.
    pub title: String,
    /// Date, preacher and length, joined by " · ".
    pub details: String,
    /// The month heading this row sits under, such as "November 2026".
    pub month: String,
    /// What the row's status says.
    pub status: String,
    /// How the status reads at a glance.
    pub tone: StatusTone,
    /// How far the step being worked on now has got, from 0 to 100, when it
    /// is known. The status words say the same.
    pub percent: Option<u8>,
    /// The transcript line the search found, when the words were not in the
    /// title or details.
    pub line: Option<LibraryLine>,
}

/// A page of the Library list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryPage {
    /// The rows, in the order asked for.
    pub items: Vec<LibraryItem>,
    /// Where the next page starts, or nothing on the last page.
    pub next: Option<LibraryCursor>,
    /// How many rows the whole list has, on every page.
    pub total: u32,
    /// The search words are in nearly every transcript, so only titles and
    /// details were searched.
    pub lines_skipped: bool,
    /// The event sequence this page is up to date with. A `libraryChanged`
    /// event with a higher number means the page should be read again.
    pub sequence: u32,
}

/// How many sermons each sidebar filter holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCounts {
    pub all: u32,
    pub needs_you: u32,
    pub working: u32,
    pub published: u32,
    /// Removed from the Library, and kept so they can be put back.
    pub removed: u32,
    /// As in [`LibraryPage::sequence`].
    pub sequence: u32,
}

/// Why the Library cannot be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LibraryError {
    /// Another copy of Sermon Studio has this library open.
    #[error("This library is open in another Sermon Studio window. Close that one first.")]
    InUse,
    /// The library could not be opened or read.
    #[error("{message}")]
    Unavailable {
        /// What went wrong, in words for a volunteer.
        message: String,
    },
}

impl From<ss_store::StoreError> for LibraryError {
    fn from(error: ss_store::StoreError) -> Self {
        Self::Unavailable {
            message: error.to_string(),
        }
    }
}

/// The recordings being processed right now, with how far the current step
/// has got (0 to 1, or `None` while that is not known). The job queue keeps
/// it; the Library only reads it, so a row says "Listening to the service ·
/// 42%" while it works and "Ready to carry on" once it stops.
#[derive(Debug, Default)]
pub struct Activity(Mutex<HashMap<String, Option<f32>>>);

impl Activity {
    /// `project` is being processed, `ratio` of the way through its step.
    pub fn set(&self, project: &str, ratio: Option<f32>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(project.to_owned(), ratio.map(|r| r.clamp(0.0, 1.0)));
    }

    /// `project` is no longer being processed.
    pub fn clear(&self, project: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(project);
    }

    /// A copy, so a read does not hold the lock.
    pub(crate) fn snapshot(&self) -> HashMap<String, Option<f32>> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// An exclusive lock on a file beside the library, held while the app has it
/// open, so a second copy of the app cannot write to the same library.
#[derive(Debug)]
pub struct LibraryLock {
    _file: File,
}

impl LibraryLock {
    /// The lock file for `library`: its name with `.lock` added.
    #[must_use]
    pub fn path_for(library: &Path) -> PathBuf {
        let mut name = library.as_os_str().to_owned();
        name.push(".lock");
        PathBuf::from(name)
    }

    /// Takes the lock without waiting.
    ///
    /// # Errors
    ///
    /// [`LibraryError::InUse`] if another process holds it, or
    /// [`LibraryError::Unavailable`] if the lock file cannot be made.
    pub fn acquire(library: &Path) -> Result<Self, LibraryError> {
        let unavailable = |error: std::io::Error| {
            tracing::warn!(%error, "the library lock file could not be opened");
            LibraryError::Unavailable {
                message: "Sermon Studio could not open its library folder. Check that the folder still exists and that you can save files in it.".into(),
            }
        };
        if let Some(parent) = library.parent() {
            std::fs::create_dir_all(parent).map_err(unavailable)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(Self::path_for(library))
            .map_err(unavailable)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => Err(LibraryError::InUse),
            Err(TryLockError::Error(error)) => Err(unavailable(error)),
        }
    }
}

/// The store once it is open, with a few read connections to share.
struct Open {
    store: Store,
    readers: Mutex<Vec<Reader>>,
    _lock: LibraryLock,
}

impl Open {
    fn with_reader<T>(
        &self,
        read: impl FnOnce(&Reader) -> Result<T, LibraryError>,
    ) -> Result<T, LibraryError> {
        let taken = self
            .readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        let reader = match taken {
            Some(reader) => reader,
            None => self.store.reader()?,
        };
        let result = read(&reader);
        let mut pool = self.readers.lock().unwrap_or_else(PoisonError::into_inner);
        if pool.len() < READER_POOL {
            pool.push(reader);
        }
        result
    }
}

impl ss_pipeline::queue::recording::StoreRef for Open {
    fn store(&self) -> &Store {
        &self.store
    }
}

/// Read connections kept for reuse. More are opened when they are all busy.
const READER_POOL: usize = 4;

/// The open store, for work that runs on its own threads (the job queue),
/// without waiting: nothing while the library is still opening or after
/// it has closed.
#[derive(Clone)]
pub struct LibraryHandle(Arc<Mutex<Option<Arc<Open>>>>);

impl std::fmt::Debug for LibraryHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryHandle").finish_non_exhaustive()
    }
}

impl ss_pipeline::queue::recording::StoreSource for LibraryHandle {
    fn open(
        &self,
    ) -> Result<Arc<dyn ss_pipeline::queue::recording::StoreRef>, ss_pipeline::queue::JobError>
    {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .map(|open| open as Arc<dyn ss_pipeline::queue::recording::StoreRef>)
            .ok_or_else(|| {
                // It opens at start-up and closes as the app ends.
                ss_pipeline::queue::JobError::transient("The library is not open yet.")
            })
    }
}

/// The Library: opened once, in the background, the first time it is needed.
pub struct Library {
    path: PathBuf,
    /// Set once the first attempt to open has finished.
    opening: OnceCell<Result<(), LibraryError>>,
    /// The open store, until [`Library::close`].
    open: Arc<Mutex<Option<Arc<Open>>>>,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library").finish_non_exhaustive()
    }
}

fn closed() -> LibraryError {
    LibraryError::Unavailable {
        message: "Sermon Studio is closing its library.".into(),
    }
}

impl Library {
    /// A Library for the file at `path`. Nothing is opened yet.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            opening: OnceCell::new(),
            open: Arc::new(Mutex::new(None)),
        }
    }

    /// The open store, for the job queue's threads.
    #[must_use]
    pub fn handle(&self) -> LibraryHandle {
        LibraryHandle(Arc::clone(&self.open))
    }

    /// Commits everything with a full sync and closes the store. Reads and
    /// saves after this are refused.
    pub fn close(&self) {
        let open = self
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(open) = open else { return };
        match Arc::try_unwrap(open) {
            Ok(open) => match open.store.close() {
                Ok(()) => tracing::info!("library closed"),
                Err(error) => tracing::warn!(%error, "the library did not close cleanly"),
            },
            // A read is still running; the store closes when it finishes.
            Err(_) => tracing::info!("library closes after the last read"),
        }
    }

    /// The library file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Opens the store if it is not open yet, off the async threads, and
    /// waits for it.
    async fn opened(&self) -> Result<Arc<Open>, LibraryError> {
        self.opening
            .get_or_init(|| async {
                let path = self.path.clone();
                let started = std::time::Instant::now();
                let result = tauri::async_runtime::spawn_blocking(move || open_store(&path))
                    .await
                    .unwrap_or_else(|error| {
                        tracing::error!(%error, "opening the library stopped");
                        Err(LibraryError::Unavailable {
                            message: "Sermon Studio could not open its library.".into(),
                        })
                    });
                match result {
                    Ok(open) => {
                        tracing::info!(
                            elapsed_ms = started.elapsed().as_millis(),
                            "library opened"
                        );
                        *self.open.lock().unwrap_or_else(PoisonError::into_inner) =
                            Some(Arc::new(open));
                        Ok(())
                    }
                    Err(error) => {
                        tracing::warn!(%error, "library not opened");
                        Err(error)
                    }
                }
            })
            .await
            .clone()?;
        self.open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(closed)
    }

    /// Starts opening the store, so it is ready by the time the interface
    /// asks. Returns whether it opened.
    pub async fn warm(&self) -> bool {
        self.opened().await.is_ok()
    }

    /// Runs `read` with a read connection on a blocking thread.
    pub(crate) async fn read<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Reader) -> Result<T, LibraryError> + Send + 'static,
    ) -> Result<T, LibraryError> {
        let open = self.opened().await?;
        tauri::async_runtime::spawn_blocking(move || open.with_reader(read))
            .await
            .unwrap_or_else(|error| {
                tracing::error!(%error, "a library read stopped");
                Err(LibraryError::Unavailable {
                    message: "Sermon Studio could not read its library.".into(),
                })
            })
    }

    /// Runs `write` with the store on a blocking thread.
    pub(crate) async fn write<T: Send + 'static>(
        &self,
        write: impl FnOnce(&Store) -> Result<T, LibraryError> + Send + 'static,
    ) -> Result<T, LibraryError> {
        let open = self.opened().await?;
        tauri::async_runtime::spawn_blocking(move || write(&open.store))
            .await
            .unwrap_or_else(|error| {
                tracing::error!(%error, "a library save stopped");
                Err(LibraryError::Unavailable {
                    message: "Sermon Studio could not save to its library.".into(),
                })
            })
    }
}

fn open_store(path: &Path) -> Result<Open, LibraryError> {
    let lock = LibraryLock::acquire(path)?;
    let store = Store::open(path)?;
    let reader = store.reader()?;
    Ok(Open {
        store,
        readers: Mutex::new(vec![reader]),
        _lock: lock,
    })
}

/// What to list: the sidebar filter, the search words and the order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRequest<'a> {
    pub filter: LibraryFilter,
    pub search: &'a str,
    pub sort: LibrarySort,
    pub after: Option<&'a LibraryCursor>,
    pub limit: u32,
    /// The time now, in milliseconds since 1970, for "Removed 3 days ago".
    pub now_ms: i64,
}

/// Milliseconds since 1970.
#[must_use]
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// How long ago a sermon was removed, in words, such as "Removed 3 days
/// ago". Nothing for a sermon 1.1.1 had hidden, which kept no time.
#[must_use]
pub fn removed_words(removed_at_ms: Option<i64>, now_ms: i64) -> Option<String> {
    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 24 * HOUR;
    let ago = now_ms.saturating_sub(removed_at_ms?).max(0);
    let count = |n: i64, one: &str, many: &str| {
        if n == 1 {
            format!("Removed 1 {one} ago")
        } else {
            format!("Removed {n} {many} ago")
        }
    };
    Some(match ago / DAY {
        0 if ago < HOUR => "Removed just now".to_owned(),
        0 => count(ago / HOUR, "hour", "hours"),
        days @ 1..=13 => count(days, "day", "days"),
        days @ 14..=59 => count(days / 7, "week", "weeks"),
        days @ 60..=729 => count(days / 30, "month", "months"),
        days => count(days / 365, "year", "years"),
    })
}

/// One page of the list for `request`.
///
/// # Errors
///
/// Store errors.
pub fn list(
    reader: &Reader,
    request: &ListRequest<'_>,
    activity: &HashMap<String, Option<f32>>,
    sequence: u32,
) -> Result<LibraryPage, LibraryError> {
    let limit = request.limit.clamp(1, MAX_LIMIT);
    let offset = request.after.and_then(LibraryCursor::offset).unwrap_or(0);
    let page = reader.search(&SearchQuery {
        text: request.search.trim().to_owned(),
        stages: request.filter.stages(),
        removed: request.filter == LibraryFilter::Removed,
        sort: request.sort.into(),
        offset,
        limit,
    })?;
    let shown = u32::try_from(page.rows.len()).unwrap_or(limit);
    let end = offset.saturating_add(shown);
    let items = page
        .rows
        .into_iter()
        .map(|row| {
            let live = activity.get(&row.project.id).copied();
            let mut item = describe_live(&row.project, live);
            item.line = row.line.map(LibraryLine::from);
            if let Some(words) = removed_words(row.project.removed_at_ms, request.now_ms) {
                if !item.details.is_empty() {
                    item.details.push_str(" · ");
                }
                item.details.push_str(&words);
            }
            item
        })
        .collect();
    Ok(LibraryPage {
        items,
        next: (end < page.total).then(|| LibraryCursor::at(end)),
        total: page.total,
        lines_skipped: page.lines_skipped,
        sequence,
    })
}

/// How many sermons each filter holds (hidden ones are left out).
///
/// # Errors
///
/// Store errors.
pub fn counts(reader: &Reader, sequence: u32) -> Result<LibraryCounts, LibraryError> {
    let mut counts = LibraryCounts {
        sequence,
        ..LibraryCounts::default()
    };
    let mut query = PageQuery {
        limit: MAX_PAGE,
        ..PageQuery::default()
    };
    loop {
        let page = reader.project_page(&query)?;
        for project in &page.items {
            let stage = project.stage();
            counts.all += 1;
            for (filter, count) in [
                (LibraryFilter::NeedsYou, &mut counts.needs_you),
                (LibraryFilter::Working, &mut counts.working),
                (LibraryFilter::Published, &mut counts.published),
            ] {
                if filter.admits(stage) {
                    *count += 1;
                }
            }
        }
        match page.next {
            Some(next) => query.after = Some(next),
            None => {
                counts.removed = u32::try_from(reader.removed_count()?).unwrap_or(u32::MAX);
                return Ok(counts);
            }
        }
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The heading for rows with no usable service date.
pub const NO_DATE: &str = "No service date";

/// `(year, month, day)` from an ISO date such as `2026-11-29`, as Python's
/// `date.fromisoformat` reads it for the dates 1.1.1 writes.
fn iso_date(text: &str) -> Option<(u32, usize, u32)> {
    let mut parts = text.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if !(all_digits(y) && all_digits(m) && all_digits(d)) {
        return None;
    }
    let (year, month, day): (u32, usize, u32) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (year >= 1 && (1..=days).contains(&day)).then_some((year, month, day))
}

/// "November 2026", or [`NO_DATE`] (1.1.1 `month_label`).
#[must_use]
pub fn month_label(service_date: &str) -> String {
    iso_date(service_date).map_or_else(
        || NO_DATE.to_owned(),
        |(year, month, _)| format!("{} {year}", MONTHS[month - 1]),
    )
}

/// "29 November 2026", or nothing (1.1.1 `short_date`).
fn short_date(service_date: &str) -> String {
    iso_date(service_date).map_or_else(String::new, |(year, month, day)| {
        format!("{day} {} {year}", MONTHS[month - 1])
    })
}

/// What a running stage is called while it works (1.1.1 `STAGE_LABELS`).
pub(crate) fn working_label(stage: Stage) -> Option<&'static str> {
    Some(match stage {
        Stage::PreparingAudio => "Preparing the audio",
        Stage::AnalyzingService => "Listening to the service",
        Stage::ProposingCuts => "Finding the sermon",
        Stage::ExtractingSermon => "Saving the sermon audio",
        Stage::TranscribingSermon => "Writing the transcript",
        Stage::Exporting => "Creating files",
        _ => return None,
    })
}

/// What a row's status says, and its tone (1.1.1 `status_for`), for a
/// project that is not being processed now. A running stage reads "Ready to
/// carry on", as it does in 1.1.1 when processing is stopped.
#[must_use]
pub fn status(stage: Stage) -> (&'static str, StatusTone) {
    match stage {
        Stage::Completed => ("Published", StatusTone::Done),
        Stage::AwaitingTextReview => ("Transcript to review", StatusTone::Todo),
        Stage::AwaitingCutApproval => ("Boundaries to check", StatusTone::Todo),
        Stage::Failed => ("Needs retry", StatusTone::Problem),
        Stage::Queued => ("Not processed yet", StatusTone::Neutral),
        Stage::Paused => ("Paused", StatusTone::Neutral),
        Stage::Cancelled => ("Stopped", StatusTone::Neutral),
        _ => ("Ready to carry on", StatusTone::Neutral),
    }
}

/// What a row's status says, its tone and its percent. `live` is set while
/// the project is being processed: `Some(ratio)` of the way through the
/// step, or `Some(None)` while that is not known (1.1.1 `status_for` with
/// `processing`).
#[must_use]
pub fn live_status(stage: Stage, live: Option<Option<f32>>) -> (String, StatusTone, Option<u8>) {
    match (working_label(stage), live) {
        (Some(label), Some(Some(ratio))) => {
            // In 0..=100 after the clamp, so the cast cannot wrap.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let percent = (ratio.clamp(0.0, 1.0) * 100.0).round() as u8;
            (
                format!("{label} · {percent}%"),
                StatusTone::Neutral,
                Some(percent),
            )
        }
        (Some(label), Some(None)) => (label.to_owned(), StatusTone::Neutral, None),
        _ => {
            let (words, tone) = status(stage);
            (words.to_owned(), tone, None)
        }
    }
}

/// A Library row for `project`, when it is not being processed (1.1.1
/// `describe`).
#[must_use]
pub fn describe(project: &ProjectSummary) -> LibraryItem {
    describe_live(project, None)
}

/// A Library row for `project`; `live` as in [`live_status`].
#[must_use]
pub fn describe_live(project: &ProjectSummary, live: Option<Option<f32>>) -> LibraryItem {
    let title = if project.title.is_empty() {
        project.source_name.clone()
    } else {
        project.title.clone()
    };
    let mut parts = vec![short_date(&project.service_date), project.preacher.clone()];
    if parts.iter().all(String::is_empty) {
        parts = vec![if project.title.is_empty() {
            String::new()
        } else {
            project.source_name.clone()
        }];
    }
    parts.push(
        project
            .duration_ms
            .filter(|ms| *ms > 0)
            .map(|ms| Millis::from_millis(ms).human_duration())
            .unwrap_or_default(),
    );
    let details = parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let (status, tone, percent) = live_status(project.stage(), live);
    LibraryItem {
        id: project.id.clone(),
        title,
        details,
        month: month_label(&project.service_date),
        status,
        tone,
        percent,
        line: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(
        title: &str,
        date: &str,
        preacher: &str,
        duration_ms: Option<i64>,
    ) -> ProjectSummary {
        ProjectSummary {
            id: "p1".into(),
            title: title.into(),
            church: String::new(),
            preacher: preacher.into(),
            service_date: date.into(),
            passage: String::new(),
            series: String::new(),
            topics: String::new(),
            stage_text: "awaiting_text_review".into(),
            source_name: "2026-11-29 Morning.mp4".into(),
            duration_ms,
            created_at_ms: 0,
            updated_at_ms: 0,
            hidden: false,
            cut_count: 0,
            removed_at_ms: None,
        }
    }

    #[test]
    fn filters_list_their_stages() {
        assert_eq!(LibraryFilter::All.stages(), None);
        assert_eq!(LibraryFilter::Removed.stages(), None);
        assert_eq!(
            LibraryFilter::Published.stages(),
            Some(vec![Stage::Completed])
        );
        assert_eq!(LibraryFilter::Working.stages().map(|s| s.len()), Some(6));
    }

    #[test]
    fn rows_read_as_in_1_1_1() {
        let item = describe(&project(
            "Grace in the storm",
            "2026-11-29",
            "A. Preacher",
            Some(5_400_000),
        ));
        assert_eq!(item.title, "Grace in the storm");
        assert_eq!(item.details, "29 November 2026 · A. Preacher · 1 hr 30 min");
        assert_eq!(item.month, "November 2026");
        assert_eq!(item.status, "Transcript to review");
        assert_eq!(item.tone, StatusTone::Todo);
    }

    #[test]
    fn a_row_without_details_falls_back_to_the_file_name() {
        let item = describe(&project("", "", "", None));
        assert_eq!(item.title, "2026-11-29 Morning.mp4");
        assert_eq!(item.details, "");
        assert_eq!(item.month, NO_DATE);

        let item = describe(&project("Named", "not a date", "", Some(125_000)));
        assert_eq!(item.details, "2026-11-29 Morning.mp4 · 2 min 5 sec");
    }

    #[test]
    fn removal_times_are_said_in_words() {
        const HOUR: i64 = 3_600_000;
        const DAY: i64 = 24 * HOUR;
        let now = 1_800_000_000_000;
        let said = |ago: i64| removed_words(Some(now - ago), now);
        assert_eq!(removed_words(None, now), None);
        assert_eq!(said(0).as_deref(), Some("Removed just now"));
        assert_eq!(said(-5).as_deref(), Some("Removed just now"));
        assert_eq!(said(HOUR).as_deref(), Some("Removed 1 hour ago"));
        assert_eq!(said(23 * HOUR).as_deref(), Some("Removed 23 hours ago"));
        assert_eq!(said(DAY).as_deref(), Some("Removed 1 day ago"));
        assert_eq!(said(3 * DAY + HOUR).as_deref(), Some("Removed 3 days ago"));
        assert_eq!(said(14 * DAY).as_deref(), Some("Removed 2 weeks ago"));
        assert_eq!(said(60 * DAY).as_deref(), Some("Removed 2 months ago"));
        assert_eq!(said(800 * DAY).as_deref(), Some("Removed 2 years ago"));
    }

    #[test]
    fn month_labels_need_a_real_date() {
        assert_eq!(month_label("2024-02-29"), "February 2024");
        assert_eq!(month_label("2023-02-29"), NO_DATE);
        assert_eq!(month_label("2026-13-01"), NO_DATE);
        assert_eq!(month_label("2026-1-01"), NO_DATE);
        assert_eq!(month_label("2026-01-01T00:00"), NO_DATE);
        assert_eq!(month_label("+026-01-01"), NO_DATE);
    }

    #[test]
    fn every_stage_has_words() {
        for stage in Stage::ALL {
            let (words, _) = status(stage);
            assert!(!words.is_empty());
        }
        assert_eq!(status(Stage::Failed), ("Needs retry", StatusTone::Problem));
        assert_eq!(status(Stage::Exporting).0, "Ready to carry on");
    }

    #[test]
    fn filters_match_the_sidebar() {
        assert!(LibraryFilter::NeedsYou.admits(Stage::AwaitingCutApproval));
        assert!(LibraryFilter::NeedsYou.admits(Stage::Failed));
        assert!(!LibraryFilter::NeedsYou.admits(Stage::Completed));
        assert!(LibraryFilter::Working.admits(Stage::TranscribingSermon));
        assert!(!LibraryFilter::Working.admits(Stage::Queued));
        assert!(LibraryFilter::Published.admits(Stage::Completed));
    }

    #[test]
    fn times_are_said_in_words() {
        assert_eq!(spoken_time(754_999), "12 minutes 34 seconds");
        assert_eq!(spoken_time(3_723_000), "1 hour 2 minutes 3 seconds");
        assert_eq!(spoken_time(3_600_000), "1 hour 0 minutes 0 seconds");
        assert_eq!(spoken_time(1_000), "1 second");
        assert_eq!(spoken_time(-5), "0 seconds");
    }

    #[test]
    fn cursors_survive_the_round_trip() {
        assert_eq!(LibraryCursor::at(120).offset(), Some(120));
        assert_eq!(LibraryCursor("nonsense".into()).offset(), None);
    }

    /// Every row state in the parity checklist (Recordings), in words.
    #[test]
    fn every_row_state_in_the_checklist() {
        let words = |stage, live| live_status(stage, live).0;
        assert_eq!(words(Stage::Queued, None), "Not processed yet");
        for (stage, label) in [
            (Stage::PreparingAudio, "Preparing the audio"),
            (Stage::AnalyzingService, "Listening to the service"),
            (Stage::ProposingCuts, "Finding the sermon"),
            (Stage::ExtractingSermon, "Saving the sermon audio"),
            (Stage::TranscribingSermon, "Writing the transcript"),
            (Stage::Exporting, "Creating files"),
        ] {
            assert_eq!(words(stage, Some(Some(0.424))), format!("{label} · 42%"));
            assert_eq!(live_status(stage, Some(Some(0.424))).2, Some(42));
            assert_eq!(words(stage, Some(None)), label);
            assert_eq!(words(stage, None), "Ready to carry on");
        }
        assert_eq!(
            words(Stage::AwaitingCutApproval, None),
            "Boundaries to check"
        );
        assert_eq!(
            words(Stage::AwaitingTextReview, None),
            "Transcript to review"
        );
        assert_eq!(words(Stage::Completed, None), "Published");
        assert_eq!(words(Stage::Failed, None), "Needs retry");
        assert_eq!(words(Stage::Paused, None), "Paused");
        assert_eq!(words(Stage::Cancelled, None), "Stopped");
        // A stage that waits for a person says so even while a job runs.
        assert_eq!(
            words(Stage::AwaitingCutApproval, Some(Some(0.5))),
            "Boundaries to check"
        );
        assert_eq!(live_status(Stage::Exporting, Some(Some(7.0))).2, Some(100));
    }

    #[test]
    fn a_second_lock_on_the_same_library_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library.sqlite3");
        let first = LibraryLock::acquire(&library).unwrap();
        assert_eq!(
            LibraryLock::acquire(&library).unwrap_err(),
            LibraryError::InUse
        );
        drop(first);
        LibraryLock::acquire(&library).unwrap();
    }
}
