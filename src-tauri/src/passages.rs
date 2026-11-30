//! Passages to check, beside the transcript: hard-to-hear lines, Bible
//! references and wording suggestions, with Keep, Change, Use the
//! suggestion and Undo (`ss_transcript::review`).
//!
//! - [`passages_get`]: the list in time order, the progress, and every
//!   Bible reference with Matches or Check.
//! - [`passages_act`]: Keep, Change, Use the suggestion (only with the
//!   listening confirmation), Check again, or flag a line as hard to hear.
//!   Each is saved as one undo step through the transcript editor, so no
//!   action can move a line's times, and the words as first heard are
//!   kept.
//! - [`passages_undo`]: Undo the sermon's latest step.
//!
//! The interface names the sermon by its project id and cut id; every
//! command opens the transcript afresh on a blocking thread, so it always
//! sees the lines as saved, whatever changed them.

use serde::{Deserialize, Serialize};
use ss_store::{Reader, Store};
use ss_transcript::review::{self, BibleTag, ItemKind, Passages, ReviewAction, ReviewItem, Source};
use ss_transcript::{EditKind, Editor, Reference, TranscriptError};
use tauri::State;

use crate::library::{Library, LibraryError};

/// Why the passages could not be read, or an action was not done.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PassageError {
    /// Another copy of Sermon Studio has this library open.
    #[error("This library is open in another Sermon Studio window. Close that one first.")]
    InUse,
    /// The library could not be read or saved.
    #[error("{message}")]
    Unavailable { message: String },
    /// The action was refused, and nothing changed. The message says why.
    #[error("{message}")]
    Refused { message: String },
}

impl From<LibraryError> for PassageError {
    fn from(error: LibraryError) -> Self {
        match error {
            LibraryError::InUse => Self::InUse,
            LibraryError::Unavailable { message } => Self::Unavailable { message },
        }
    }
}

impl From<ss_store::StoreError> for PassageError {
    fn from(error: ss_store::StoreError) -> Self {
        match error {
            ss_store::StoreError::Refused(message) => Self::Refused { message },
            other => Self::Unavailable {
                message: other.to_string(),
            },
        }
    }
}

impl From<TranscriptError> for PassageError {
    fn from(error: TranscriptError) -> Self {
        match error {
            TranscriptError::Store(store) => store.into(),
            other => Self::Refused {
                message: other.to_string(),
            },
        }
    }
}

/// What kind of passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PassageKind {
    HardToHear,
    BibleReference,
    WordingSuggestion,
}

/// One passage to check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Passage {
    pub id: String,
    pub kind: PassageKind,
    /// "Hard to hear", "Bible reference" or "Wording suggestion".
    pub kind_name: String,
    /// "James 5:7", "Unclear recognition marker", "Listener flagged" or
    /// "Tidier wording".
    pub label: String,
    /// Where its line is in the transcript (from 0).
    pub line: u32,
    /// When the line starts and ends in the sermon's audio, in
    /// milliseconds.
    pub start_ms: u32,
    pub end_ms: u32,
    /// The line's words (a suggestion's words before).
    pub text: String,
    /// A wording suggestion's new words.
    pub suggestion: Option<String>,
    pub resolved: bool,
    /// Protected wording a suggestion would change; it cannot be used.
    pub blocked: Vec<String>,
    /// A Bible reference: whether it is in the service passage's book
    /// (Matches) or not (Check).
    pub matches: Option<bool>,
    /// Why it is listed, in words.
    pub why: String,
}

/// A Bible reference found in the transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BibleReference {
    pub label: String,
    pub line: u32,
    /// When its line starts, in milliseconds.
    pub start_ms: u32,
    /// In the service passage's book.
    pub matches: bool,
}

/// The passages of one sermon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PassagesView {
    pub items: Vec<Passage>,
    pub done: u32,
    pub total: u32,
    /// "3 of 9 checked", or "Nothing to check".
    pub summary: String,
    /// The Bible passage in the recording details.
    pub service_passage: String,
    pub references: Vec<BibleReference>,
    /// What Undo would undo ("Undo checking"), if anything.
    pub undo: Option<String>,
}

/// What a person did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum PassageAction {
    /// Keep the words as heard, or turn a wording suggestion down.
    Keep { id: String },
    /// Correct the line to `text`; or use a wording suggestion, which needs
    /// `listened`: "I listened, and the new wording keeps the meaning".
    Change {
        id: String,
        text: Option<String>,
        listened: bool,
    },
    /// Check a checked item again.
    Reopen { id: String },
    /// Mark a line as hard to hear.
    Flag { line: u32 },
}

/// The list after an action, and what happened, in words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PassageOutcome {
    pub view: PassagesView,
    /// "Kept as heard. 3 of 9 checked."
    pub message: String,
}

/// `ss-pipeline`'s Bible reference finder (1.1.1 `core/bibleref.py`).
pub fn find_references(text: &str) -> Vec<Reference> {
    ss_pipeline::bibleref::find_references(text)
        .into_iter()
        .map(|r| Reference {
            start: r.start,
            label: r.label(),
            text: r.text,
            book: r.book,
        })
        .collect()
}

fn index(i: usize) -> u32 {
    u32::try_from(i).unwrap_or(u32::MAX)
}

/// Seconds as whole milliseconds for the interface.
fn ms(seconds: f64) -> u32 {
    ss_core::Millis::from_secs_f64(seconds)
        .map(ss_core::Millis::as_millis)
        .ok()
        .and_then(|ms| u32::try_from(ms).ok())
        .unwrap_or(0)
}

fn summary(done: usize, total: usize) -> String {
    if total == 0 {
        "Nothing to check".to_owned()
    } else {
        format!("{done} of {total} checked")
    }
}

fn kind(kind: ItemKind) -> PassageKind {
    match kind {
        ItemKind::HardToHear => PassageKind::HardToHear,
        ItemKind::BibleReference => PassageKind::BibleReference,
        ItemKind::WordingSuggestion => PassageKind::WordingSuggestion,
    }
}

fn why(item: &ReviewItem, matches: Option<bool>, service_passage: &str) -> String {
    match item.kind {
        ItemKind::HardToHear if item.label == "Listener flagged" => {
            "Hard to hear. You marked this line to check.".to_owned()
        }
        ItemKind::HardToHear => "Hard to hear. The words were not clear when it was written down.".to_owned(),
        ItemKind::BibleReference => match matches {
            _ if service_passage.trim().is_empty() => {
                "Bible reference. Check it was heard correctly.".to_owned()
            }
            Some(true) => {
                format!("Bible reference. The same book as the service passage, {service_passage}.")
            }
            _ => "Bible reference. A different book from the service passage, so check it was heard correctly.".to_owned(),
        },
        ItemKind::WordingSuggestion if !item.blocked.is_empty() => format!(
            "This suggestion changes protected wording ({}), so it cannot be used.",
            item.blocked.join(", ")
        ),
        ItemKind::WordingSuggestion => {
            "Suggested wording. It changes how the line is written, not what was said. Listen before you use it.".to_owned()
        }
    }
}

/// The view of `passages` for an open sermon.
fn view(
    editor: &Editor,
    passages: Passages,
    service_passage: &str,
) -> Result<PassagesView, PassageError> {
    let lines = editor.transcript().cues();
    let tags = |i: usize| -> Vec<BibleTag> {
        lines
            .get(i)
            .map(|l| review::bible_tags(&l.text, service_passage, &find_references))
            .unwrap_or_default()
    };
    let items = passages
        .items
        .iter()
        .map(|item| {
            let matches = (item.kind == ItemKind::BibleReference).then(|| {
                tags(item.index)
                    .iter()
                    .any(|t| t.label == item.label && t.matches)
            });
            Passage {
                id: item.id.clone(),
                kind: kind(item.kind),
                kind_name: item.kind.name().to_owned(),
                label: item.label.clone(),
                line: index(item.index),
                start_ms: ms(item.start),
                end_ms: ms(item.end),
                text: item.text.trim().to_owned(),
                suggestion: item.suggestion.clone(),
                resolved: item.resolved,
                blocked: item.blocked.clone(),
                why: why(item, matches, service_passage),
                matches,
            }
        })
        .collect();
    let mut references = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        for tag in review::bible_tags(&line.text, service_passage, &find_references) {
            references.push(BibleReference {
                label: tag.label,
                line: index(i),
                start_ms: u32::try_from(line.start.as_millis()).unwrap_or(u32::MAX),
                matches: tag.matches,
            });
        }
    }
    let undo = editor.undo_state()?.undo.map(|k| {
        match k {
            EditKind::Typing => "Undo typing",
            EditKind::Edit => "Undo edit",
            EditKind::ReplaceAll => "Undo replace all",
            EditKind::GoBack => "Undo going back",
            EditKind::Review => "Undo checking",
            EditKind::Speakers => "Undo speaker change",
            EditKind::Corrections => "Undo corrections",
            EditKind::Lines => "Undo line change",
            EditKind::Tidy => "Undo Tidy paragraphs",
        }
        .to_owned()
    });
    let (done, total) = passages.progress;
    Ok(PassagesView {
        items,
        done: index(done),
        total: index(total),
        summary: summary(done, total),
        service_passage: service_passage.to_owned(),
        references,
        undo,
    })
}

/// The cut's key and the service passage.
fn sermon(reader: &Reader, id: &str, cut: &str) -> Result<(i64, String), PassageError> {
    let missing = || PassageError::Unavailable {
        message: "This sermon is not in the library.".into(),
    };
    let project = reader.project(id)?.ok_or_else(missing)?;
    let key = reader
        .cuts(id)?
        .into_iter()
        .find(|c| c.id == cut)
        .ok_or_else(missing)?
        .key;
    Ok((key, project.passage))
}

fn open(store: &Store, id: &str, cut: &str) -> Result<(Editor, String), PassageError> {
    let (key, passage) = sermon(&store.reader()?, id, cut)?;
    Ok((Editor::open(store, key)?, passage))
}

fn current(editor: &Editor, passage: &str) -> Result<PassagesView, PassageError> {
    view(editor, editor.passages(&find_references)?, passage)
}

/// What happened, in words.
fn said(action: &PassageAction, item: Option<&ReviewItem>) -> &'static str {
    let wording = item.is_some_and(|i| i.source == Source::Wording);
    match action {
        PassageAction::Keep { .. } if wording => "Suggestion turned down.",
        PassageAction::Keep { .. } => "Kept as heard.",
        PassageAction::Change { .. } if wording => "Suggested wording used.",
        PassageAction::Change { .. } => "Changed.",
        PassageAction::Reopen { .. } => "Marked to check again.",
        PassageAction::Flag { .. } => "Marked as hard to hear.",
    }
}

/// Does `action` on a sermon's passages and returns the list after it.
///
/// # Errors
///
/// [`PassageError::Refused`] when the passage changed, the corrected words
/// are empty, or a suggestion cannot be used; nothing changes then.
pub fn act(
    store: &Store,
    id: &str,
    cut: &str,
    action: &PassageAction,
) -> Result<PassageOutcome, PassageError> {
    let (mut editor, passage) = open(store, id, cut)?;
    let review_action = match action.clone() {
        PassageAction::Keep { id } => ReviewAction::Keep { id },
        PassageAction::Change { id, text, listened } => ReviewAction::Change { id, text, listened },
        PassageAction::Reopen { id } => ReviewAction::Reopen { id },
        PassageAction::Flag { line } => {
            let cue = usize::try_from(line)
                .ok()
                .and_then(|i| editor.transcript().cues().get(i))
                .ok_or(TranscriptError::NoSuchLine)?
                .id;
            ReviewAction::Flag { cue }
        }
    };
    let item = editor.review(store, &find_references, &review_action)?;
    let view = current(&editor, &passage)?;
    let message = format!("{} {}.", said(action, item.as_ref()), view.summary);
    Ok(PassageOutcome { view, message })
}

/// Undoes the sermon's latest step and returns the list after it.
///
/// # Errors
///
/// [`PassageError::Refused`] when a line it would undo changed since.
pub fn undo(store: &Store, id: &str, cut: &str) -> Result<PassageOutcome, PassageError> {
    let (mut editor, passage) = open(store, id, cut)?;
    let had = editor.undo_state()?.can_undo();
    editor.undo(store)?;
    let view = current(&editor, &passage)?;
    let message = if had {
        format!("Undone. {}.", view.summary)
    } else {
        "There is nothing to undo.".to_owned()
    };
    Ok(PassageOutcome { view, message })
}

/// Passages to check for sermon `cut` of recording `id`.
///
/// # Errors
///
/// [`PassageError`] if the library cannot be read or has no such sermon.
#[tauri::command]
#[specta::specta]
pub async fn passages_get(
    library: State<'_, Library>,
    id: String,
    cut: String,
) -> Result<PassagesView, PassageError> {
    library
        .write(move |store| {
            Ok(open(store, &id, &cut).and_then(|(editor, passage)| current(&editor, &passage)))
        })
        .await?
}

/// Keep, Change, Use the suggestion, Check again, or mark a line as hard
/// to hear. Saved as one undo step.
///
/// # Errors
///
/// [`PassageError::Refused`] when the action cannot be done; nothing
/// changes then.
#[tauri::command]
#[specta::specta]
pub async fn passages_act(
    library: State<'_, Library>,
    id: String,
    cut: String,
    action: PassageAction,
) -> Result<PassageOutcome, PassageError> {
    library
        .write(move |store| Ok(act(store, &id, &cut, &action)))
        .await?
}

/// Undo the sermon's latest step.
///
/// # Errors
///
/// [`PassageError::Refused`] when a line it would undo changed since.
#[tauri::command]
#[specta::specta]
pub async fn passages_undo(
    library: State<'_, Library>,
    id: String,
    cut: String,
) -> Result<PassageOutcome, PassageError> {
    library
        .write(move |store| Ok(undo(store, &id, &cut)))
        .await?
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use ss_core::SermonMetadata;
    use ss_store::{Change, Durability, NewCut, NewProject, RecognisedCue, SourceFile};

    const PROJECT: &str = "job_0123456789abcdef0123456789abcdef";

    fn line(start: i64, end: i64, text: &str) -> RecognisedCue {
        RecognisedCue {
            start_ms: start,
            end_ms: end,
            text: text.into(),
            words: Vec::new(),
        }
    }

    fn store(dir: &std::path::Path) -> Store {
        let store = Store::open(&dir.join("library.sqlite3")).unwrap();
        let metadata = SermonMetadata {
            passage: "Psalm 23".into(),
            ..SermonMetadata::default()
        };
        store
            .apply(
                vec![
                    Change::AddProject {
                        project: NewProject {
                            id: PROJECT.into(),
                            folder: "/out/service".into(),
                            source: SourceFile {
                                path: "/in/service.mp4".into(),
                                size: 1,
                                mtime_ns: 1,
                                sha256: None,
                            },
                            duration_ms: Some(20_000),
                            metadata,
                        },
                    },
                    Change::SetProposals {
                        project: PROJECT.into(),
                        proposals: ss_core::json::Value::Array(vec![]),
                        first_cut: Some(NewCut {
                            id: "cut_1".into(),
                            name: "Sermon".into(),
                            start_ms: 0,
                            end_ms: 20_000,
                        }),
                    },
                    Change::SetCutTranscript {
                        project: PROJECT.into(),
                        cut: "cut_1".into(),
                        text_bounds: (0, 20_000),
                        cues: vec![
                            line(0, 4_000, " We read Psalm 23 together."),
                            line(4_000, 8_000, " And then [inaudible] came."),
                            line(8_000, 12_000, " Turn to John 3:16."),
                        ],
                    },
                ],
                Durability::Normal,
            )
            .unwrap();
        store
    }

    #[test]
    fn passages_are_listed_with_matches_and_check() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let (editor, passage) = open(&store, PROJECT, "cut_1").unwrap();
        let view = current(&editor, &passage).unwrap();
        let kinds: Vec<_> = view.items.iter().map(|i| (i.kind, i.matches)).collect();
        assert_eq!(
            kinds,
            [
                (PassageKind::BibleReference, Some(true)),
                (PassageKind::HardToHear, None),
                (PassageKind::BibleReference, Some(false)),
            ]
        );
        assert_eq!(view.summary, "0 of 3 checked");
        assert_eq!(view.items[0].text, "We read Psalm 23 together.");
        let refs: Vec<_> = view
            .references
            .iter()
            .map(|r| (r.label.as_str(), r.matches))
            .collect();
        assert_eq!(refs, [("Psalm 23", true), ("John 3:16", false)]);
        assert_eq!(view.undo, None);
    }

    #[test]
    fn an_action_is_saved_and_undone() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let (editor, passage) = open(&store, PROJECT, "cut_1").unwrap();
        let first = current(&editor, &passage).unwrap().items[0].id.clone();
        let done = act(
            &store,
            PROJECT,
            "cut_1",
            &PassageAction::Keep { id: first.clone() },
        )
        .unwrap();
        assert_eq!(done.message, "Kept as heard. 1 of 3 checked.");
        assert_eq!(done.view.undo.as_deref(), Some("Undo checking"));
        let again = act(
            &store,
            PROJECT,
            "cut_1",
            &PassageAction::Keep { id: "gone".into() },
        );
        assert!(matches!(again, Err(PassageError::Refused { .. })));
        let undone = undo(&store, PROJECT, "cut_1").unwrap();
        assert_eq!(undone.message, "Undone. 0 of 3 checked.");
        let changed = act(
            &store,
            PROJECT,
            "cut_1",
            &PassageAction::Change {
                id: undone.view.items[1].id.clone(),
                text: Some("And then the Spirit came.".into()),
                listened: false,
            },
        )
        .unwrap();
        assert_eq!(changed.message, "Changed. 0 of 2 checked.");
        let empty = act(
            &store,
            PROJECT,
            "cut_1",
            &PassageAction::Change {
                id: first,
                text: Some(" ".into()),
                listened: false,
            },
        );
        assert_eq!(
            empty,
            Err(PassageError::Refused {
                message: "Type the corrected words for this line.".into()
            })
        );
        let flagged = act(&store, PROJECT, "cut_1", &PassageAction::Flag { line: 2 }).unwrap();
        assert_eq!(flagged.message, "Marked as hard to hear. 0 of 3 checked.");
        assert!(act(&store, PROJECT, "cut_1", &PassageAction::Flag { line: 9 }).is_err());
    }
}
