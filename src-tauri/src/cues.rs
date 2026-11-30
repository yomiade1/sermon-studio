//! Edit lines and timings, Tidy paragraphs and Suggest tidier wording,
//! beside the transcript (`ss_transcript::cues` and `ss_transcript::polish`).
//!
//! - [`cues_view`]: the sermon's length, whether its Readable paragraphs
//!   can be tidied, and whether wording suggestions can be asked for.
//! - [`cues_act`]: join, split, add, remove or retime lines, each one undo
//!   step on the sermon's one history.
//! - [`cues_tidy`]: Tidy paragraphs, one undo step.
//! - [`cues_suggest`] and [`cues_suggest_stop`]: ask the local wording
//!   helper for one line. The suggestion only ever goes to Passages to
//!   check; it changes nothing until a person listens and uses it there.
//!
//! Every command works on the Transcript page's own open sermon
//! ([`Transcripts`]) on a blocking thread through [`Library::write`], so
//! nothing runs on the interface thread and Undo there sees each change.
//! The wording helper runs on a blocking thread of its own with nothing
//! locked, and the line is checked again before its suggestion is kept.
//! No command takes or returns a path.
//!
//! **Wording suggestions are off.** They need the `wording_suggestions`
//! setting turned on and a helper this build ships and pins
//! ([`Wording::shipped`]). This build ships none, so the interface says so
//! and the action stays unavailable.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use ss_core::Millis;
use ss_core::json::Value;
use ss_store::Store;
use ss_transcript::polish::{Benchmark, PolishError, Runner, WordingRequest};
use ss_transcript::{Editor, LinesError, TranscriptError};
use tauri::State;

use crate::library::{Library, LibraryError};
use crate::passages::find_references;
use crate::transcript::{History, Transcripts, history_of};

/// The setting that turns wording suggestions on. Off unless it is `true`.
pub const WORDING_SETTING: &str = "wording_suggestions";

fn refused(message: impl Into<String>) -> LibraryError {
    LibraryError::Unavailable {
        message: message.into(),
    }
}

fn ms(t: Millis) -> u32 {
    u32::try_from(t.as_millis().max(0)).unwrap_or(u32::MAX)
}

// ---------------------------------------------------------------------------
// What the interface gets
// ---------------------------------------------------------------------------

/// Whether Suggest tidier wording can be used now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum WordingState {
    /// Ready: a line can be sent to the helper.
    Ready,
    /// Not available; `message` says why, in words for a volunteer.
    Unavailable { message: String },
}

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
    /// Wording suggestions used in the Readable text.
    pub suggestions_used: u32,
    pub wording: WordingState,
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
// The wording helper
// ---------------------------------------------------------------------------

/// The wording helper, and the Stop button for the suggestion being made.
#[derive(Clone)]
pub struct Wording {
    runner: Option<Arc<dyn Runner>>,
    stop: Arc<AtomicBool>,
    busy: Arc<Mutex<bool>>,
}

impl std::fmt::Debug for Wording {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wording")
            .field("ready", &self.runner.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for Wording {
    fn default() -> Self {
        Self::shipped()
    }
}

/// Why no helper is available in this build.
pub const NOT_INCLUDED: &str = "Suggest tidier wording is not included in this version of Sermon Studio. Nothing is downloaded.";

/// Why the setting is off.
pub const TURNED_OFF: &str =
    "Suggest tidier wording is turned off. It is an optional test feature.";

impl Wording {
    /// The helper this build ships and pins: none yet. A shipped helper
    /// would be a [`ss_transcript::polish::LocalModel`] whose program and
    /// model hashes are compiled in.
    #[must_use]
    pub fn shipped() -> Self {
        Self::with(None)
    }

    /// With `runner` (tests).
    #[must_use]
    pub fn with(runner: Option<Arc<dyn Runner>>) -> Self {
        Self {
            runner,
            stop: Arc::new(AtomicBool::new(false)),
            busy: Arc::new(Mutex::new(false)),
        }
    }

    fn state(&self, store: &Store) -> Result<WordingState, LibraryError> {
        let on = store
            .reader()?
            .setting(WORDING_SETTING)?
            .as_ref()
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(if !on {
            WordingState::Unavailable {
                message: TURNED_OFF.to_owned(),
            }
        } else if self.runner.is_none() {
            WordingState::Unavailable {
                message: NOT_INCLUDED.to_owned(),
            }
        } else {
            WordingState::Ready
        })
    }

    /// Marks a suggestion as being made; false if one already is.
    fn start(&self) -> bool {
        let mut busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        if *busy {
            return false;
        }
        *busy = true;
        self.stop.store(false, Ordering::SeqCst);
        true
    }

    fn finish(&self) {
        *self.busy.lock().unwrap_or_else(PoisonError::into_inner) = false;
    }
}

// ---------------------------------------------------------------------------
// Blocking work
// ---------------------------------------------------------------------------

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn view_of(editor: &Editor, wording: &Wording, store: &Store) -> Result<CuesView, LibraryError> {
    let readable = editor.readable_view()?;
    Ok(CuesView {
        length: ms(editor.length()?),
        can_tidy: readable.hand_shaped,
        suggestions_used: u32::try_from(readable.suggestions_used).unwrap_or(u32::MAX),
        wording: wording.state(store)?,
    })
}

/// The panel's view of sermon `cut`.
///
/// # Errors
///
/// Store errors.
pub fn view_blocking(
    transcripts: &Transcripts,
    wording: &Wording,
    store: &Store,
    cut: i64,
) -> Result<CuesView, LibraryError> {
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    session.editor.refresh()?;
    view_of(&session.editor, wording, store)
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
    wording: &Wording,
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
        view: view_of(editor, wording, store)?,
    })
}

/// Tidy paragraphs, as one undo step.
///
/// # Errors
///
/// Store errors.
pub fn tidy_blocking(
    transcripts: &Transcripts,
    wording: &Wording,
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
        view: view_of(&session.editor, wording, store)?,
    })
}

/// The request for a suggestion for `line`, when suggestions can be made.
///
/// # Errors
///
/// Refused when wording suggestions are off or not included, or the line
/// has no words or is too long.
pub fn request_blocking(
    transcripts: &Transcripts,
    wording: &Wording,
    store: &Store,
    cut: i64,
    line: u32,
) -> Result<WordingRequest, LibraryError> {
    if let WordingState::Unavailable { message } = wording.state(store)? {
        return Err(refused(message));
    }
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    session.editor.refresh()?;
    Ok(session.editor.wording_request(i64::from(line), &[])?)
}

/// Keeps the helper's suggestion in Passages to check.
///
/// # Errors
///
/// Refused when the line changed meanwhile; store errors.
pub fn keep_blocking(
    transcripts: &Transcripts,
    wording: &Wording,
    store: &Store,
    cut: i64,
    request: &WordingRequest,
    after: &str,
    benchmark: &Benchmark,
) -> Result<CuesOutcome, LibraryError> {
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    session
        .editor
        .add_suggestion(store, &find_references, request, after, Some(benchmark))?;
    Ok(CuesOutcome {
        message: "A wording suggestion was added to Passages to check. Listen to the line before you use it.".to_owned(),
        line: u32::try_from(request.cue).ok(),
        history: history_of(&session.editor)?,
        view: view_of(&session.editor, wording, store)?,
    })
}

/// Runs the helper for `request`, with nothing locked. Slow: call it on a
/// blocking thread.
///
/// # Errors
///
/// [`PolishError`], as a refusal.
pub fn run_blocking(
    wording: &Wording,
    request: &WordingRequest,
) -> Result<(String, Benchmark), LibraryError> {
    let runner = wording
        .runner
        .as_ref()
        .ok_or_else(|| refused(NOT_INCLUDED))?;
    let stop = Arc::clone(&wording.stop);
    runner
        .suggest(&request.text, &request.protected, &move || {
            stop.load(Ordering::SeqCst)
        })
        .map_err(|e: PolishError| refused(e.to_string()))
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
    wording: State<'_, Wording>,
    cut: u32,
) -> Result<CuesView, LibraryError> {
    let transcripts = transcripts.inner().clone();
    let wording = wording.inner().clone();
    library
        .write(move |store| view_blocking(&transcripts, &wording, store, i64::from(cut)))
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
    wording: State<'_, Wording>,
    cut: u32,
    action: LineAction,
) -> Result<CuesOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    let wording = wording.inner().clone();
    library
        .write(move |store| act_blocking(&transcripts, &wording, store, i64::from(cut), &action))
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
    wording: State<'_, Wording>,
    cut: u32,
) -> Result<CuesOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    let wording = wording.inner().clone();
    library
        .write(move |store| tidy_blocking(&transcripts, &wording, store, i64::from(cut)))
        .await
}

/// Asks the wording helper for tidier wording for one line, and adds it to
/// Passages to check. One at a time; [`cues_suggest_stop`] stops it.
///
/// # Errors
///
/// [`LibraryError`]: refused when suggestions are off or not included,
/// one is already being made, the helper could not make one, or the line
/// changed meanwhile. The transcript is unchanged then.
#[tauri::command]
#[specta::specta]
pub async fn cues_suggest(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    wording: State<'_, Wording>,
    cut: u32,
    line: u32,
) -> Result<CuesOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    let wording = wording.inner().clone();
    if !wording.start() {
        return Err(refused(
            "A suggestion is already being made. Wait for it, or stop it.",
        ));
    }
    let result = suggest(&library, transcripts, wording.clone(), i64::from(cut), line).await;
    wording.finish();
    result
}

async fn suggest(
    library: &Library,
    transcripts: Transcripts,
    wording: Wording,
    cut: i64,
    line: u32,
) -> Result<CuesOutcome, LibraryError> {
    let (t, w) = (transcripts.clone(), wording.clone());
    let request = library
        .write(move |store| request_blocking(&t, &w, store, cut, line))
        .await?;
    let w = wording.clone();
    let asked = request.clone();
    let (after, benchmark) = tauri::async_runtime::spawn_blocking(move || run_blocking(&w, &asked))
        .await
        .unwrap_or_else(|error| {
            tracing::error!(%error, "the wording helper stopped");
            Err(refused(PolishError::Failed.to_string()))
        })?;
    library
        .write(move |store| {
            keep_blocking(
                &transcripts,
                &wording,
                store,
                cut,
                &request,
                &after,
                &benchmark,
            )
        })
        .await
}

/// Stops the suggestion being made, if any.
#[tauri::command]
#[specta::specta]
pub fn cues_suggest_stop(wording: State<'_, Wording>) {
    wording.stop.store(true, Ordering::SeqCst);
}

#[cfg(test)]
mod tests;
