//! The Library: the store behind it, opened once in the background, and the
//! read-only list the interface shows.
//!
//! The interface never sees the store's own types. Each row arrives as a
//! [`LibraryItem`] with its words already written (title, details line, month
//! and status), the way 1.1.1 wrote them (`ui/recordings_list.py`), so the
//! interface only draws.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use ss_core::{Millis, Stage};
use ss_store::{MAX_PAGE, PageCursor, PageQuery, ProjectSummary, Reader, Store};
use tokio::sync::OnceCell;

/// Most rows one [`library_list`](crate::bridge::library_list) call returns.
pub const MAX_LIMIT: u32 = MAX_PAGE;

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
}

impl LibraryFilter {
    fn admits(self, stage: Stage) -> bool {
        match self {
            Self::All => true,
            Self::NeedsYou => stage.awaits_a_person() || stage == Stage::Failed,
            Self::Working => is_running(stage),
            Self::Published => stage == Stage::Completed,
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
    fn from_store(cursor: &PageCursor) -> Self {
        Self(format!("{}:{}", cursor.updated_at_ms, cursor.id))
    }

    fn to_store(&self) -> Option<PageCursor> {
        let (ms, id) = self.0.split_once(':')?;
        Some(PageCursor {
            updated_at_ms: ms.parse().ok()?,
            id: id.to_owned(),
        })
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
}

/// A page of the Library list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryPage {
    /// The rows, most recently changed first.
    pub items: Vec<LibraryItem>,
    /// Where the next page starts, or nothing on the last page.
    pub next: Option<LibraryCursor>,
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

/// Read connections kept for reuse. More are opened when they are all busy.
const READER_POOL: usize = 4;

/// The Library: opened once, in the background, the first time it is needed.
pub struct Library {
    path: PathBuf,
    /// Set once the first attempt to open has finished.
    opening: OnceCell<Result<(), LibraryError>>,
    /// The open store, until [`Library::close`].
    open: Mutex<Option<Arc<Open>>>,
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
            open: Mutex::new(None),
        }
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

/// One page of the list for `filter` and `search`, starting after `after`.
///
/// The store pages by most recently changed; rows the filter leaves out are
/// skipped here, so a filtered page may read several store pages.
///
/// # Errors
///
/// Store errors.
pub fn list(
    reader: &Reader,
    filter: LibraryFilter,
    search: &str,
    after: Option<&LibraryCursor>,
    limit: u32,
    sequence: u32,
) -> Result<LibraryPage, LibraryError> {
    let limit = limit.clamp(1, MAX_LIMIT) as usize;
    let search = search.trim();
    let mut query = PageQuery {
        include_hidden: false,
        search: (!search.is_empty()).then(|| search.to_owned()),
        after: after.and_then(LibraryCursor::to_store),
        limit: if filter == LibraryFilter::All {
            u32::try_from(limit).unwrap_or(MAX_PAGE)
        } else {
            MAX_PAGE
        },
    };
    let mut items = Vec::with_capacity(limit);
    loop {
        let page = reader.project_page(&query)?;
        let count = page.items.len();
        for (i, project) in page.items.iter().enumerate() {
            if !filter.admits(project.stage()) {
                continue;
            }
            items.push(describe(project));
            if items.len() == limit {
                let last_overall = i + 1 == count && page.next.is_none();
                let next = (!last_overall).then(|| {
                    LibraryCursor::from_store(&PageCursor {
                        updated_at_ms: project.updated_at_ms,
                        id: project.id.clone(),
                    })
                });
                return Ok(LibraryPage {
                    items,
                    next,
                    sequence,
                });
            }
        }
        match page.next {
            Some(next) => query.after = Some(next),
            None => {
                return Ok(LibraryPage {
                    items,
                    next: None,
                    sequence,
                });
            }
        }
    }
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
            None => return Ok(counts),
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

/// What a row's status says, and its tone (1.1.1 `status_for`). Nothing is
/// processed in this version yet, so a running stage reads "Ready to carry
/// on", as it does in 1.1.1 when processing is stopped.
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

/// A Library row for `project` (1.1.1 `describe`).
#[must_use]
pub fn describe(project: &ProjectSummary) -> LibraryItem {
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
    let (status, tone) = status(project.stage());
    LibraryItem {
        id: project.id.clone(),
        title,
        details,
        month: month_label(&project.service_date),
        status: status.to_owned(),
        tone,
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
        }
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
    fn cursors_survive_the_round_trip() {
        let store = PageCursor {
            updated_at_ms: 1_764_000_000_000,
            id: "a:b".into(),
        };
        let cursor = LibraryCursor::from_store(&store);
        assert_eq!(cursor.to_store(), Some(store));
        assert_eq!(LibraryCursor("nonsense".into()).to_store(), None);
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
