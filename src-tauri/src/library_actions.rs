//! What a person does to the Library beyond reading it: the Next up card,
//! removing sermons and putting them back.
//!
//! Removing hides a sermon from the Library, as 1.1.1's "Remove from the
//! list" does (`application/controller.py` `remove_membership`). Nothing on
//! disk is touched: the recording, the project folder and any published
//! files stay where they are. Unlike 1.1.1, a removal can be undone (an Undo
//! toast, and the Recently removed view), so it needs no question first.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use ss_core::Stage;
use ss_store::{Change, Durability, Reader};
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_specta::Event;

use crate::bridge::{EventSequence, LibraryChanged};
use crate::library::{self, Library, LibraryError, LibraryItem};

/// Most sermons one remove or put-back may name.
pub const MAX_IDS: usize = 10_000;

/// The sermon to carry on with, shown above the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NextUp {
    pub item: LibraryItem,
    /// What there is to do, in a sentence.
    pub what: String,
}

/// What a remove or put-back did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryUpdate {
    /// How many sermons it changed.
    pub count: u32,
    /// The `libraryChanged` event sent for it.
    pub sequence: u32,
}

/// The Next up card for the sermon most recently changed that waits for a
/// person, if there is one.
///
/// # Errors
///
/// Store errors.
pub fn next_up(reader: &Reader) -> Result<Option<NextUp>, LibraryError> {
    let Some(project) = reader.next_up()? else {
        return Ok(None);
    };
    let what = match project.stage() {
        Stage::AwaitingCutApproval => "We found the sermon. Check where it starts and ends.",
        _ => "The transcript is ready. Read it through and check the marked passages.",
    };
    Ok(Some(NextUp {
        item: library::describe(&project),
        what: what.to_owned(),
    }))
}

/// The ids once each, or a refusal for too many.
fn unique(ids: Vec<String>) -> Result<Vec<String>, LibraryError> {
    let ids: BTreeSet<String> = ids.into_iter().collect();
    if ids.len() > MAX_IDS {
        return Err(LibraryError::Unavailable {
            message: format!("Choose at most {MAX_IDS} sermons at a time."),
        });
    }
    Ok(ids.into_iter().collect())
}

/// Hides or shows `ids`, then tells every window.
async fn set_hidden<R: Runtime>(
    app: &AppHandle<R>,
    library: &Library,
    sequence: &EventSequence,
    ids: Vec<String>,
    hidden: bool,
) -> Result<LibraryUpdate, LibraryError> {
    let ids = unique(ids)?;
    let count = u32::try_from(ids.len()).unwrap_or(u32::MAX);
    if ids.is_empty() {
        return Ok(LibraryUpdate {
            count,
            sequence: sequence.current(),
        });
    }
    let changes = ids
        .into_iter()
        .map(|project| Change::SetHidden { project, hidden })
        .collect();
    library
        .write(move |store| {
            store
                .apply(changes, Durability::Normal)
                .map_err(LibraryError::from)
        })
        .await?;
    tracing::info!(count, hidden, "library membership changed");
    let at = sequence.next();
    if let Err(error) = (LibraryChanged { sequence: at }).emit(app) {
        tracing::warn!(%error, "the library change could not be sent");
    }
    Ok(LibraryUpdate {
        count,
        sequence: at,
    })
}

/// The sermon to carry on with: the one most recently changed that has
/// boundaries to check or a transcript to review. Nothing when there is none.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be opened or read.
#[tauri::command]
#[specta::specta]
pub async fn library_next_up(library: State<'_, Library>) -> Result<Option<NextUp>, LibraryError> {
    library.read(next_up).await
}

/// Removes sermons from the Library. Their recordings and files are kept,
/// and `project_restore` puts them back. All are removed, or none.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be saved, or a sermon is not in it.
#[tauri::command]
#[specta::specta]
pub async fn project_remove<R: Runtime>(
    app: AppHandle<R>,
    library: State<'_, Library>,
    sequence: State<'_, EventSequence>,
    ids: Vec<String>,
) -> Result<LibraryUpdate, LibraryError> {
    let removed = ids.clone();
    let update = set_hidden(&app, &library, &sequence, ids, true).await?;
    // A removed sermon is not processed further; what was done is kept.
    let jobs = app.state::<crate::jobs::Jobs>().handle();
    let stopped = tauri::async_runtime::spawn_blocking(move || jobs.cancel(&removed)).await;
    if let Err(error) = stopped {
        tracing::warn!(%error, "processing of a removed sermon was not stopped");
    }
    Ok(update)
}

/// Puts removed sermons back in the Library. All are put back, or none.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be saved, or a sermon is not in it.
#[tauri::command]
#[specta::specta]
pub async fn project_restore<R: Runtime>(
    app: AppHandle<R>,
    library: State<'_, Library>,
    sequence: State<'_, EventSequence>,
    ids: Vec<String>,
) -> Result<LibraryUpdate, LibraryError> {
    set_hidden(&app, &library, &sequence, ids, false).await
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::library::{LibraryCounts, LibraryPage};
    use crate::tests::{app, invoke, window};

    type Main = tauri::WebviewWindow<tauri::test::MockRuntime>;

    fn list(main: &Main, filter: &str, query: &str) -> LibraryPage {
        serde_json::from_value(
            invoke(
                main,
                "library_list",
                json!({ "filter": filter, "query": query, "sort": "newest", "after": null, "limit": 500 }),
            )
            .unwrap(),
        )
        .unwrap()
    }

    fn counts(main: &Main) -> LibraryCounts {
        serde_json::from_value(invoke(main, "library_count", json!({})).unwrap()).unwrap()
    }

    /// A library of `n` synthetic sermons, the third with a transcript.
    fn library_with_lines(dir: &tempfile::TempDir, n: usize) {
        let path = dir.path().join(crate::LIBRARY_FILE);
        crate::testing::make_library(&path, n).unwrap();
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute(
            "INSERT INTO cuts (project, position, id, name) VALUES ('synthetic-00002', 0, 'cut-1', 'Sermon')",
            [],
        )
        .unwrap();
        let cut = conn.last_insert_rowid();
        for (i, text) in [
            "Good morning, church.",
            "Turn with me to the widow at Zarephath.",
        ]
        .into_iter()
        .enumerate()
        {
            let at = i64::try_from(i).unwrap() * 754_000;
            conn.execute(
                "INSERT INTO cues (cut, ord, start_ms, end_ms, text) VALUES (?1, ?2, ?3, ?3 + 4000, ?4)",
                rusqlite::params![cut, i64::try_from(i).unwrap(), at, text],
            )
            .unwrap();
        }
    }

    #[test]
    fn a_transcript_line_is_found_and_can_be_opened() {
        let dir = tempfile::tempdir().unwrap();
        library_with_lines(&dir, 30);
        let app = app(&dir);
        let main = window(&app, "main");
        let page = list(&main, "all", "zareph");
        assert_eq!(page.total, 1);
        let item = &page.items[0];
        assert_eq!(item.id, "synthetic-00002");
        let line = item.line.as_ref().unwrap();
        assert_eq!(line.cut, "cut-1");
        assert_eq!(line.time, "12:34");
        assert_eq!(line.spoken_time, "12 minutes 34 seconds");
        let marked: Vec<&str> = line
            .parts
            .iter()
            .filter(|p| p.marked)
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(marked, ["Zarephath"]);
        // Found by the title: no line.
        let page = list(&main, "all", "patient father");
        assert!(page.total > 0);
        assert!(page.items.iter().all(|i| i.line.is_none()));
    }

    #[test]
    fn removed_sermons_can_be_put_back() {
        let dir = tempfile::tempdir().unwrap();
        library_with_lines(&dir, 30);
        let app = app(&dir);
        let main = window(&app, "main");
        let (sender, heard) = mpsc::channel();
        LibraryChanged::listen(&app, move |event| {
            sender.send(event.payload.sequence).unwrap();
        });
        let before = counts(&main);
        assert_eq!((before.all, before.removed), (30, 0));

        let done: LibraryUpdate = serde_json::from_value(
            invoke(
                &main,
                "project_remove",
                json!({ "ids": ["synthetic-00002", "synthetic-00003", "synthetic-00002"] }),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(done.count, 2);
        // The library also says it changed when it first opens.
        let sent = std::iter::from_fn(|| heard.recv_timeout(Duration::from_secs(5)).ok())
            .find(|s| *s >= done.sequence);
        assert_eq!(sent, Some(done.sequence));

        let after = counts(&main);
        assert_eq!((after.all, after.removed), (28, 2));
        assert!(list(&main, "all", "zareph").items.is_empty());
        let removed = list(&main, "removed", "");
        let mut ids: Vec<&str> = removed.items.iter().map(|i| i.id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["synthetic-00002", "synthetic-00003"]);
        // The Recently removed view can be searched too.
        assert_eq!(list(&main, "removed", "zareph").total, 1);
        // Each row says when it was removed.
        assert!(
            removed
                .items
                .iter()
                .all(|i| i.details.ends_with(" · Removed just now")),
            "{:?}",
            removed.items
        );

        // The sermon removed last comes first.
        std::thread::sleep(Duration::from_millis(5));
        invoke(
            &main,
            "project_remove",
            json!({ "ids": ["synthetic-00009"] }),
        )
        .unwrap();
        let removed = list(&main, "removed", "");
        assert_eq!(removed.items[0].id, "synthetic-00009");
        invoke(
            &main,
            "project_restore",
            json!({ "ids": ["synthetic-00009"] }),
        )
        .unwrap();

        let back: LibraryUpdate = serde_json::from_value(
            invoke(
                &main,
                "project_restore",
                json!({ "ids": ["synthetic-00002", "synthetic-00003"] }),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(back.sequence > done.sequence, "sequences must rise");
        let restored = counts(&main);
        assert_eq!((restored.all, restored.removed), (30, 0));
        assert_eq!(list(&main, "all", "zareph").total, 1);
    }

    #[test]
    fn removing_a_sermon_that_is_not_there_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        library_with_lines(&dir, 5);
        let app = app(&dir);
        let main = window(&app, "main");
        let error = invoke(
            &main,
            "project_remove",
            json!({ "ids": ["synthetic-00001", "no-such-sermon"] }),
        )
        .unwrap_err();
        let error: LibraryError = serde_json::from_value(error).unwrap();
        assert!(matches!(error, LibraryError::Unavailable { .. }));
        assert_eq!(counts(&main).removed, 0);
    }

    #[test]
    fn next_up_is_a_sermon_that_needs_a_person() {
        let dir = tempfile::tempdir().unwrap();
        library_with_lines(&dir, 30);
        let app = app(&dir);
        let main = window(&app, "main");
        let next: Option<NextUp> =
            serde_json::from_value(invoke(&main, "library_next_up", json!({})).unwrap()).unwrap();
        let next = next.unwrap();
        // The newest with a transcript to review (synthetic project 4).
        assert_eq!(next.item.id, "synthetic-00004");
        assert_eq!(next.item.status, "Transcript to review");
        assert!(next.what.starts_with("The transcript is ready."));

        let empty = tempfile::tempdir().unwrap();
        crate::testing::make_library(&empty.path().join(crate::LIBRARY_FILE), 1).unwrap();
        let app = crate::tests::app(&empty);
        let main = window(&app, "main");
        let next: Option<NextUp> =
            serde_json::from_value(invoke(&main, "library_next_up", json!({})).unwrap()).unwrap();
        assert_eq!(next, None);
    }

    #[test]
    fn ids_are_taken_once_and_capped() {
        assert_eq!(
            unique(vec!["b".into(), "a".into(), "b".into()]).unwrap(),
            ["a", "b"]
        );
        let many = (0..=MAX_IDS).map(|i| i.to_string()).collect();
        assert!(unique(many).is_err());
    }
}
