//! Edit lines and timings and Tidy paragraphs, beside the transcript
//! (`ss_transcript::cues` and `ss_transcript::polish`).
//!
//! - [`cues_view`]: the sermon's length, and whether its Readable
//!   paragraphs can be tidied.
//! - [`cues_act`]: join, split, add, remove or retime lines, each one undo
//!   step on the sermon's one history.
//! - [`cues_tidy`]: Tidy paragraphs, one undo step.
//!
//! Every command works on the Transcript page's own open sermon
//! ([`Transcripts`]) on a blocking thread through [`Library::write`], so
//! nothing runs on the interface thread and Undo there sees each change.
//! No command takes or returns a path.
//!
//! 1.1.1's wording suggestions (Polishing) were dropped (owner,
//! 2026-11-30): nothing here makes one. Those in an imported 1.1.1 sermon
//! are still read: Passages to check lists them, and a used one still
//! reads in the Readable text ([`CuesView::suggestions_used`]).

use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use ss_core::Millis;
use ss_store::Store;
use ss_transcript::{Editor, LinesError, TranscriptError};
use tauri::State;

use crate::library::{Library, LibraryError};
use crate::transcript::{History, Transcripts, history_of};

fn ms(t: Millis) -> u32 {
    u32::try_from(t.as_millis().max(0)).unwrap_or(u32::MAX)
}

// ---------------------------------------------------------------------------
// What the interface gets
// ---------------------------------------------------------------------------

/// What the Lines and timings panel needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CuesView {
    /// How long the sermon's text is, in milliseconds: line times run from
    /// 0 to this.
    pub length: u32,
    /// The Readable paragraphs were shaped by hand in 1.1.1, so Tidy
    /// paragraphs would change them.
    pub can_tidy: bool,
    /// Wording suggestions used in the Readable text: only in a sermon
    /// brought from 1.1.1, which made them.
    pub suggestions_used: u32,
}

/// A change of the lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LineAction {
    /// Join two or more lines next to each other, by id.
    Join { lines: Vec<u32> },
    /// Split a line in two at `at`, a place in the line as shown, in
    /// UTF-16 code units (as the editor counts).
    Split { line: u32, at: u32 },
    /// Add a line with its words and times (milliseconds from the
    /// sermon's start).
    Add {
        start_ms: u32,
        end_ms: u32,
        text: String,
    },
    /// Remove lines, by id. They are hidden, and Undo brings them back.
    Remove { lines: Vec<u32> },
    /// New times for a line.
    Retime {
        line: u32,
        start_ms: u32,
        end_ms: u32,
    },
}

/// What a change did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CuesOutcome {
    /// What happened, in words, for the screen reader and the toast.
    pub message: String,
    /// The line to put the caret on afterwards (the joined, split, added or
    /// retimed line), if any.
    pub line: Option<u32>,
    pub history: History,
    pub view: CuesView,
}

// ---------------------------------------------------------------------------
// Blocking work
// ---------------------------------------------------------------------------

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn view_of(editor: &Editor) -> Result<CuesView, LibraryError> {
    let readable = editor.readable_view()?;
    Ok(CuesView {
        length: ms(editor.length()?),
        can_tidy: readable.hand_shaped,
        suggestions_used: u32::try_from(readable.suggestions_used).unwrap_or(u32::MAX),
    })
}

/// The panel's view of sermon `cut`.
///
/// # Errors
///
/// Store errors.
pub fn view_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
) -> Result<CuesView, LibraryError> {
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    session.editor.refresh()?;
    view_of(&session.editor)
}

/// A place in `text` in UTF-16 code units, as a byte offset; `None` inside
/// a character.
fn byte_at(text: &str, at: u32) -> Option<usize> {
    let want = usize::try_from(at).ok()?;
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        if units == want {
            return Some(byte);
        }
        if units > want {
            return None;
        }
        units += c.len_utf16();
    }
    (units == want).then_some(text.len())
}

fn ids(lines: &[u32]) -> Vec<i64> {
    lines.iter().map(|&l| i64::from(l)).collect()
}

fn lines_word(n: usize) -> String {
    if n == 1 {
        "1 line".to_owned()
    } else {
        format!("{n} lines")
    }
}

/// Does `action` on sermon `cut`'s lines, as one undo step.
///
/// # Errors
///
/// Refused, with nothing changed, when the change breaks 1.1.1's rules for
/// lines and times (the message says which); store errors.
pub fn act_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
    action: &LineAction,
) -> Result<CuesOutcome, LibraryError> {
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    let editor = &mut session.editor;
    editor.refresh()?;
    let at = |t: u32| Millis::from_millis(i64::from(t));
    let (done, message) = match action {
        LineAction::Join { lines } => {
            let done = editor.join_lines(store, &ids(lines))?;
            (done, format!("Joined {}.", lines_word(lines.len())))
        }
        LineAction::Split { line, at: place } => {
            let cue = editor
                .transcript()
                .cue(i64::from(*line))
                .ok_or(TranscriptError::NoSuchLine)?;
            let byte = byte_at(cue.display_text(), *place)
                .ok_or(TranscriptError::Lines(LinesError::SplitPlace))?;
            let done = editor.split_line(store, i64::from(*line), byte)?;
            (done, "Split the line in two.".to_owned())
        }
        LineAction::Add {
            start_ms,
            end_ms,
            text,
        } => {
            let done = editor.add_line(store, at(*start_ms), at(*end_ms), text)?;
            (done, "Added a line.".to_owned())
        }
        LineAction::Remove { lines } => {
            let done = editor.remove_lines(store, &ids(lines))?;
            (
                done,
                format!(
                    "Removed {}. Undo brings {} back.",
                    lines_word(lines.len()),
                    if lines.len() == 1 { "it" } else { "them" }
                ),
            )
        }
        LineAction::Retime {
            line,
            start_ms,
            end_ms,
        } => {
            let done = editor.retime_line(store, i64::from(*line), at(*start_ms), at(*end_ms))?;
            (done, "Changed the line's times.".to_owned())
        }
    };
    let focus = match action {
        LineAction::Remove { .. } => None,
        _ => done.added.or_else(|| done.lines.first().copied()),
    };
    Ok(CuesOutcome {
        message,
        line: focus.and_then(|id| u32::try_from(id).ok()),
        history: history_of(editor)?,
        view: view_of(editor)?,
    })
}

/// Tidy paragraphs, as one undo step.
///
/// # Errors
///
/// Store errors.
pub fn tidy_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
) -> Result<CuesOutcome, LibraryError> {
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    session.editor.refresh()?;
    let changed = session.editor.tidy_paragraphs(store)?;
    Ok(CuesOutcome {
        message: if changed {
            "Paragraphs tidied. The words did not change.".to_owned()
        } else {
            "The paragraphs are already tidy.".to_owned()
        },
        line: None,
        history: history_of(&session.editor)?,
        view: view_of(&session.editor)?,
    })
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// The Lines and timings panel's view of sermon `cut` (`cuts.key`).
///
/// # Errors
///
/// [`LibraryError`] if the sermon cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn cues_view(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<CuesView, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| view_blocking(&transcripts, store, i64::from(cut)))
        .await
}

/// Join, split, add, remove or retime lines, as one undo step.
///
/// # Errors
///
/// [`LibraryError`]: refused, with nothing changed, when the change breaks
/// the rules for lines and times.
#[tauri::command]
#[specta::specta]
pub async fn cues_act(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    action: LineAction,
) -> Result<CuesOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| act_blocking(&transcripts, store, i64::from(cut), &action))
        .await
}

/// Tidy paragraphs, as one undo step. The words never change.
///
/// # Errors
///
/// [`LibraryError`] if it could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn cues_tidy(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<CuesOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| tidy_blocking(&transcripts, store, i64::from(cut)))
        .await
}

#[cfg(test)]
mod tests;
