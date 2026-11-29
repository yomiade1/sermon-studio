//! Test helpers: a library of synthetic projects, and (with the
//! `test-switches` feature) switches that point the app at it and report
//! when it is ready. None of this is in a release build.
//!
//! Every title and name here is made up.

use std::path::Path;

use ss_store::Store;
use ss_store::legacy::project::ProjectRows;

/// Why a test library could not be made.
#[derive(Debug, thiserror::Error)]
pub enum MakeError {
    #[error(transparent)]
    Store(#[from] ss_store::StoreError),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] ss_core::json::JsonError),
}

const TITLES: [&str; 12] = [
    "Grace in the storm",
    "Hope for the weary",
    "The patient father",
    "Bread for the journey",
    "Light in a dark place",
    "A house built on rock",
    "Rest for the restless",
    "The road to Emmaus",
    "Faith that waits",
    "Seeds and harvest",
    "Joy in the morning",
    "Living water",
];

const PREACHERS: [&str; 5] = [
    "Preacher One",
    "Preacher Two",
    "Guest Speaker",
    "Preacher Three",
    "",
];

const PASSAGES: [&str; 6] = [
    "Romans 8:12-17",
    "Luke 15:11-32",
    "Psalm 23",
    "John 6:35",
    "Isaiah 40:28-31",
    "",
];

/// Stages spread over the library, most of them published, as in a library
/// that has been used for a few years.
const STAGES: [&str; 10] = [
    "completed",
    "completed",
    "completed",
    "completed",
    "awaiting_text_review",
    "transcribing_sermon",
    "awaiting_approval",
    "completed",
    "failed",
    "queued",
];

/// `(year, month, day)` for a day counted from 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    // Howard Hinnant's algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The 1.1.1 manifest of synthetic project `i`. Project 0 is the newest:
/// a Sunday service each week going back from 29 November 2026.
fn manifest(i: usize) -> serde_json::Value {
    // 2026-11-29 is day 20_786 after 1970-01-01.
    let weeks = i64::try_from(i).unwrap_or(0);
    let day = 20_786 - 7 * weeks;
    let (y, m, d) = civil_from_days(day);
    let date = format!("{y:04}-{m:02}-{d:02}");
    let updated = (day * 86_400 + 13 * 3_600) as f64;
    let title = format!("{} ({})", TITLES[i % TITLES.len()], i / TITLES.len() + 1);
    let file = format!("{date} Sunday service.mp4");
    serde_json::json!({
        "id": format!("synthetic-{i:05}"),
        "source_path": format!("/synthetic/services/{file}"),
        "folder": format!("/synthetic/output/synthetic-{i:05}"),
        "stage": STAGES[i % STAGES.len()],
        "duration": 2_400 + (i % 7) as i64 * 600,
        "created_at": updated - 3_600.0,
        "updated_at": updated,
        "revision": 1,
        "metadata": {
            "title": title,
            "church": "Example Church",
            "preacher": PREACHERS[i % PREACHERS.len()],
            "service_date": date,
            "passage": PASSAGES[i % PASSAGES.len()],
            "series": "",
            "topics": "",
        },
        "cuts": [],
    })
}

/// Makes a new library at `path` holding `count` synthetic projects.
///
/// # Errors
///
/// Store or SQLite errors, for example if `path` already holds projects.
pub fn make_library(path: &Path, count: usize) -> Result<(), MakeError> {
    Store::open(path)?.close()?;
    let mut conn = rusqlite::Connection::open(path)?;
    let tx = conn.transaction()?;
    for i in 0..count {
        let text = manifest(i).to_string();
        let value = ss_core::json::parse(&text)?;
        ProjectRows::from_legacy(&value, "synthetic")?.insert(&tx)?;
    }
    tx.commit()?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    Ok(())
}

/// Switches read from the environment by a build with `test-switches`.
#[cfg(feature = "test-switches")]
pub mod switches {
    use std::path::PathBuf;

    use tauri::{AppHandle, Runtime};

    use crate::startup::{ReadyMark, Startup};

    /// Use this library file instead of the one in the app's data folder.
    pub const LIBRARY: &str = "SERMON_STUDIO_TEST_LIBRARY";
    /// When the Library list is first shown, write the startup times to this
    /// file as JSON and close the app.
    pub const READY_FILE: &str = "SERMON_STUDIO_TEST_READY_FILE";

    /// The library named by [`LIBRARY`], if set.
    #[must_use]
    pub fn library() -> Option<PathBuf> {
        std::env::var_os(LIBRARY).map(PathBuf::from)
    }

    /// The file named by [`READY_FILE`], if set.
    #[must_use]
    pub fn ready_file() -> Option<PathBuf> {
        std::env::var_os(READY_FILE).map(PathBuf::from)
    }

    /// Writes the startup times and closes the app, if [`READY_FILE`] is set.
    pub fn report_ready<R: Runtime>(startup: &Startup, app: &AppHandle<R>) {
        let Some(path) = &startup.ready_file else {
            return;
        };
        let at = |mark: ReadyMark| {
            startup
                .marks()
                .iter()
                .find(|(m, _)| *m == mark)
                .map(|(_, ms)| *ms)
        };
        let report = serde_json::json!({
            "firstPaintMs": at(ReadyMark::FirstPaint),
            "libraryShownMs": at(ReadyMark::LibraryShown),
        });
        if let Err(error) = std::fs::write(path, report.to_string()) {
            tracing::error!(%error, "the startup report could not be written");
        }
        app.exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_become_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_786), (2026, 11, 29));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    }

    #[test]
    fn the_library_holds_every_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite3");
        make_library(&path, 25).unwrap();
        let store = Store::open(&path).unwrap();
        assert_eq!(store.reader().unwrap().project_count(false).unwrap(), 25);
    }
}
