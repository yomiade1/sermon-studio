//! The Transcript page's commands: the sermon's lines for the editor, every
//! edit saved row by row, Undo and Redo, Replace all, Readable, Earlier
//! versions (named and 1.1.1's; deleting one can be undone, and a 1.1.1
//! one is only hidden), and the spelling check.
//!
//! Each open sermon has one [`ss_transcript::Editor`] here, behind a lock,
//! and every command runs it on a blocking thread through
//! [`Library::write`]: nothing here touches the disk on the interface
//! thread, and the interface sees no path.
//!
//! **Saving.** The interface sends each change of the text as soon as it is
//! made: one [`transcript_edit`] per keystroke, with at most one on its way
//! at a time (keystrokes typed meanwhile go together in the next). Each is
//! committed (`Durability::Normal`: in the write-ahead log, which survives
//! the app being killed) before the command answers, so a kill loses at
//! most the keystroke being saved. Typing in a line within 2 seconds joins
//! one undo step in the store, so saving each keystroke does not make Undo
//! go one letter at a time.
//!
//! **Lines as shown.** The editor shows each line without the white space
//! at its ends ([`ss_transcript::Cue::display_text`]). An edit comes back as
//! the line as shown before and after; the line's own white space (1.1.1's
//! leading space from recognition) is put back around it, so editing never
//! strips it from lines the person did not change. Word positions sent to
//! the interface count UTF-16 code units in the line as shown, as
//! JavaScript strings and the editor do.
//!
//! **History.** Each sermon keeps its newest [`UNDO_STEPS`] undo steps and
//! everything its named versions need: the history is trimmed after every
//! [`COMPACT_EVERY`] saves and when the page closes.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use ss_core::Millis;
use ss_store::{Change, Durability, Store};
use ss_transcript::versions::DiffPart;
use ss_transcript::{
    ChangeSet, Cue, EditKind, Editor, Find, OldVersionKind, Speller, TextEdit, TranscriptError,
    UNDO_STEPS, align,
};
use tauri::State;

use crate::library::{Library, LibraryError, spoken_time};

/// A word heard with less than this probability is underlined as unsure
/// (as in the editor spike and 1.1.1's review of hard-to-hear words).
pub const UNSURE_BELOW: f64 = 0.5;

/// How many saves between trimming the undo history.
pub const COMPACT_EVERY: u32 = 200;

fn unavailable(message: impl Into<String>) -> LibraryError {
    LibraryError::Unavailable {
        message: message.into(),
    }
}

impl From<TranscriptError> for LibraryError {
    fn from(error: TranscriptError) -> Self {
        unavailable(error.to_string())
    }
}

fn small(n: i64) -> Result<u32, LibraryError> {
    u32::try_from(n).map_err(|_| unavailable("This sermon is too long to open."))
}

fn ms(t: Millis) -> u32 {
    u32::try_from(t.as_millis().max(0)).unwrap_or(u32::MAX)
}

// ---------------------------------------------------------------------------
// What the interface gets
// ---------------------------------------------------------------------------

/// A word's place in a line as shown, in UTF-16 code units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub from: u32,
    pub to: u32,
}

/// A word of a line, with its time when it matches a word heard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WordView {
    pub from: u32,
    pub to: u32,
    /// When it was said, in milliseconds from the sermon's start; none for
    /// a word a person typed.
    pub start: Option<u32>,
    /// Where to play from for it: its own start, else the nearest earlier
    /// word's, else the line's.
    pub play: u32,
    /// The speech model was not sure of it.
    pub unsure: bool,
}

/// One line of the transcript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LineView {
    pub id: u32,
    /// Milliseconds from the sermon's start. They never change in the editor.
    pub start: u32,
    pub end: u32,
    /// The words as corrected, as shown (no white space at the ends).
    pub text: String,
    pub words: Vec<WordView>,
    /// The words as first heard, as shown; none when 1.1.1 did not keep them.
    pub heard: Option<String>,
    /// The heard words in `heard`.
    pub heard_words: Vec<WordView>,
    /// A person changed this line.
    pub edited: bool,
}

/// What kind of edit Undo or Redo would reverse or make again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum StepKind {
    Typing,
    Edit,
    Replace,
    GoBack,
    /// Keep, Change or Use the suggestion in Passages to check ("Undo checking").
    Review,
    /// A change in Speakers ("Undo speaker change").
    Speakers,
    /// Apply approved corrections in Names and words ("Undo corrections").
    Corrections,
    /// Edit lines and timings: join, split, add, remove or retime lines.
    Lines,
    /// Tidy paragraphs.
    Tidy,
}

impl From<EditKind> for StepKind {
    fn from(kind: EditKind) -> Self {
        match kind {
            EditKind::Typing => Self::Typing,
            EditKind::Edit => Self::Edit,
            EditKind::ReplaceAll => Self::Replace,
            EditKind::GoBack => Self::GoBack,
            EditKind::Review => Self::Review,
            EditKind::Speakers => Self::Speakers,
            EditKind::Corrections => Self::Corrections,
            EditKind::Lines => Self::Lines,
            EditKind::Tidy => Self::Tidy,
        }
    }
}

/// What Undo and Redo would do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub undo: Option<StepKind>,
    pub redo: Option<StepKind>,
}

/// The sermon open in the Transcript page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptView {
    /// The section being edited (`cuts.key`); every other command names it.
    pub cut: u32,
    /// Its id (`cuts.id`), as Passages to check names it.
    pub cut_id: String,
    /// Its name, as on the Boundaries page.
    pub name: String,
    /// Where it starts in the service recording, in milliseconds. Line and
    /// word times count from here.
    pub offset: u32,
    pub lines: Vec<LineView>,
    pub history: History,
}

/// A line an edit, Undo or Redo changed: its words as they are now, the
/// words' times again and the words the spelling check does not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LineUpdate {
    pub id: u32,
    pub text: String,
    pub words: Vec<WordView>,
    /// None until the spelling check has been loaded
    /// ([`transcript_spelling`]).
    pub misspelt: Option<Vec<Span>>,
}

/// What an edit, Undo, Redo, Replace all or going back did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct EditOutcome {
    /// The lines that changed, in order.
    pub lines: Vec<LineUpdate>,
    pub history: History,
}

/// One line's new words, as shown, and the words it was changed from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LineEdit {
    pub id: u32,
    /// The line as shown before the change; the save is refused if the
    /// line no longer reads so.
    pub before: String,
    pub after: String,
}

/// Typing in one line, or any other change (a cut, a paste, a
/// replacement).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EditSort {
    Typing,
    Edit,
}

/// What Replace all did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceOutcome {
    /// How many were replaced.
    pub count: u32,
    pub outcome: EditOutcome,
}

/// A Readable paragraph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ParagraphView {
    /// When its first line starts, from the sermon's start.
    pub start: u32,
    /// Its first line.
    pub first: u32,
    pub text: String,
}

/// A version in Earlier versions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VersionItem {
    /// `named:<id>` for a version saved here, `old:<n>` and `old:readable`
    /// for the ones 1.1.1 kept.
    pub id: String,
    pub name: String,
    /// When it was saved, in milliseconds since 1970, if known.
    pub saved_at: Option<f64>,
    /// Kept by version 1.1.1: it can be compared and gone back to;
    /// deleting it only hides it here, and 1.1.1's files are never changed.
    pub old: bool,
}

/// Words in a comparison: in both, only in the version, or only now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DiffSide {
    Same,
    Removed,
    Added,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DiffPiece {
    pub side: DiffSide,
    pub text: String,
}

/// A line that differs between a version and now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LineDiffView {
    pub id: u32,
    /// The line's time now, "12:34", and in words.
    pub time: String,
    pub spoken_time: String,
    pub pieces: Vec<DiffPiece>,
    /// Its times differ too (a version from before lines were retimed).
    pub times_changed: bool,
}

/// The words of a line the spelling check does not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LineSpelling {
    pub id: u32,
    pub misspelt: Vec<Span>,
}

// ---------------------------------------------------------------------------
// Lines as shown
// ---------------------------------------------------------------------------

/// UTF-16 position of byte `at` in `text`.
fn utf16_at(text: &str, at: usize) -> u32 {
    let units = text.get(..at).map_or(0, |t| t.encode_utf16().count());
    u32::try_from(units).unwrap_or(u32::MAX)
}

fn span(text: &str, range: &Range<usize>) -> Span {
    Span {
        from: utf16_at(text, range.start),
        to: utf16_at(text, range.end),
    }
}

/// Where the line as shown starts in the stored text, in bytes.
fn shown_offset(text: &str) -> usize {
    text.len() - text.trim_start_matches(align::is_space).len()
}

/// The stored text for `shown`, keeping `stored`'s white space at the ends.
fn restore_padding(stored: &str, shown: &str) -> String {
    let lead = &stored[..shown_offset(stored)];
    let trimmed_end = stored.trim_end_matches(align::is_space);
    let tail = if trimmed_end.len() < shown_offset(stored) {
        ""
    } else {
        &stored[trimmed_end.len()..]
    };
    if shown.is_empty() {
        return String::new();
    }
    format!("{lead}{shown}{tail}")
}

/// The words of a line as shown, with their times.
fn words_of(cue: &Cue) -> Vec<WordView> {
    let offset = shown_offset(&cue.text);
    let shown = cue.display_text();
    cue.timed_words()
        .into_iter()
        .filter(|w| w.range.start >= offset)
        .map(|w| {
            let range = (w.range.start - offset)..(w.range.end - offset);
            let s = span(shown, &range);
            let unsure = w
                .heard
                .and_then(|h| cue.words.get(h))
                .and_then(|h| h.probability)
                .is_some_and(|p| p < UNSURE_BELOW);
            WordView {
                from: s.from,
                to: s.to,
                start: w.start.map(ms),
                play: ms(w.play_from),
                unsure,
            }
        })
        .collect()
}

/// The heard words in the line as heard, found in order.
fn heard_words_of(cue: &Cue, heard: &str) -> Vec<WordView> {
    let mut at = 0usize;
    let mut out = Vec::new();
    for word in &cue.words {
        let w = word.heard.trim_matches(align::is_space);
        if w.is_empty() {
            continue;
        }
        let Some(found) = heard.get(at..).and_then(|rest| rest.find(w)) else {
            continue;
        };
        let range = (at + found)..(at + found + w.len());
        at = range.end;
        let s = span(heard, &range);
        out.push(WordView {
            from: s.from,
            to: s.to,
            start: Some(ms(word.start)),
            play: ms(word.start),
            unsure: word.probability.is_some_and(|p| p < UNSURE_BELOW),
        });
    }
    out
}

fn line_view(cue: &Cue) -> Result<LineView, LibraryError> {
    let heard = cue
        .heard
        .as_deref()
        .map(|h| h.trim_matches(align::is_space).to_owned());
    Ok(LineView {
        id: small(cue.id)?,
        start: ms(cue.start),
        end: ms(cue.end),
        text: cue.display_text().to_owned(),
        words: words_of(cue),
        heard_words: heard
            .as_deref()
            .map(|h| heard_words_of(cue, h))
            .unwrap_or_default(),
        heard,
        edited: cue.human_edited,
    })
}

fn misspelt(speller: Option<&Speller>, text: &str) -> Vec<Span> {
    speller.map_or_else(Vec::new, |s| {
        s.check(text).iter().map(|m| span(text, &m.range)).collect()
    })
}

// ---------------------------------------------------------------------------
// Open sermons
// ---------------------------------------------------------------------------

/// One sermon open in the Transcript page.
#[derive(Debug)]
pub struct Session {
    pub editor: Editor,
    /// Saves since the history was last trimmed.
    saves: u32,
}

impl Session {
    #[must_use]
    pub fn new(editor: Editor) -> Self {
        Self { editor, saves: 0 }
    }
}

type Shared<T> = Arc<Mutex<T>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The sermons open for editing, and the spelling check.
#[derive(Debug, Clone, Default)]
pub struct Transcripts {
    open: Shared<HashMap<i64, Shared<Session>>>,
    speller: Shared<Option<Speller>>,
}

impl Transcripts {
    /// The open session for `cut`, opened now if it is not open.
    ///
    /// # Errors
    ///
    /// The sermon could not be read.
    pub fn session(&self, store: &Store, cut: i64) -> Result<Shared<Session>, LibraryError> {
        if let Some(found) = lock(&self.open).get(&cut) {
            return Ok(Arc::clone(found));
        }
        let session = Arc::new(Mutex::new(Session::new(Editor::open(store, cut)?)));
        lock(&self.open).insert(cut, Arc::clone(&session));
        Ok(session)
    }

    /// Opens `cut` afresh, as the store has it.
    fn reopen(&self, store: &Store, cut: i64) -> Result<Shared<Session>, LibraryError> {
        let session = Arc::new(Mutex::new(Session::new(Editor::open(store, cut)?)));
        lock(&self.open).insert(cut, Arc::clone(&session));
        Ok(session)
    }

    /// The spelling check, made the first time with Added words and every
    /// Names and words term. `None` when its dictionaries could not be read.
    fn speller(&self, store: &Store) -> Result<Option<Speller>, LibraryError> {
        if let Some(s) = lock(&self.speller).as_ref() {
            return Ok(Some(s.clone()));
        }
        if !Speller::warm() {
            return Ok(None);
        }
        let speller = known_words(store)?;
        *lock(&self.speller) = Some(speller.clone());
        Ok(Some(speller))
    }

    /// The spelling check learns `term` (a word added to Names and words or
    /// Added words), if it has been made.
    pub(crate) fn learn(&self, term: &str) {
        if let Some(speller) = lock(&self.speller).as_mut() {
            speller.add(term);
        }
    }

    /// Makes the spelling check again from the store, if it has been made:
    /// after a word was taken out of a list.
    ///
    /// # Errors
    ///
    /// Store errors.
    pub(crate) fn relearn(&self, store: &Store) -> Result<(), LibraryError> {
        if lock(&self.speller).is_some() {
            let speller = known_words(store)?;
            *lock(&self.speller) = Some(speller);
        }
        Ok(())
    }

    /// The lines `changed` as they are now in `editor`, with the words the
    /// spelling check does not know, and the undo history.
    ///
    /// # Errors
    ///
    /// Store errors.
    pub(crate) fn outcome_for(
        &self,
        editor: &Editor,
        changed: &[i64],
    ) -> Result<EditOutcome, LibraryError> {
        outcome(editor, changed, lock(&self.speller).as_ref())
    }
}

/// A spelling check that knows Added words and every Names and words term.
fn known_words(store: &Store) -> Result<Speller, LibraryError> {
    let reader = store.reader()?;
    let mut words = reader.added_words()?;
    words.extend(reader.vocabulary_terms()?);
    Ok(Speller::new(words))
}

/// What Undo and Redo would do now (also for Lines and timings).
///
/// # Errors
///
/// Store errors.
pub(crate) fn history_of(editor: &Editor) -> Result<History, LibraryError> {
    history(editor)
}

fn history(editor: &Editor) -> Result<History, LibraryError> {
    let state = editor.undo_state()?;
    Ok(History {
        undo: state.undo.map(StepKind::from),
        redo: state.redo.map(StepKind::from),
    })
}

/// The changed lines as they are now, in order.
fn outcome(
    editor: &Editor,
    changed: &[i64],
    speller: Option<&Speller>,
) -> Result<EditOutcome, LibraryError> {
    let mut lines = Vec::with_capacity(changed.len());
    for &id in changed {
        if let Some(cue) = editor.transcript().cue(id) {
            let text = cue.display_text().to_owned();
            lines.push(LineUpdate {
                id: small(id)?,
                misspelt: speller.map(|s| misspelt(Some(s), &text)),
                words: words_of(cue),
                text,
            });
        }
    }
    Ok(EditOutcome {
        lines,
        history: history(editor)?,
    })
}

/// Trims the history once enough saves have been made since last time.
fn after_save(session: &mut Session, store: &Store) {
    session.saves += 1;
    if session.saves >= COMPACT_EVERY {
        session.saves = 0;
        if let Err(error) = session.editor.compact_history(store, UNDO_STEPS) {
            tracing::warn!(%error, "the undo history could not be trimmed");
        }
    }
}

/// The section of sermon `id` the Transcript page edits: the first approved
/// one with lines, else the first with lines.
///
/// # Errors
///
/// The sermon is not in the library, or has no transcript yet.
pub fn transcript_cut(store: &Store, id: &str) -> Result<(i64, String, String, u32), LibraryError> {
    let cuts = store.reader()?.cuts(id)?;
    let chosen = cuts
        .iter()
        .find(|c| c.approved && c.cue_count > 0)
        .or_else(|| cuts.iter().find(|c| c.cue_count > 0))
        .ok_or_else(|| {
            unavailable("This sermon has no transcript yet. Check the boundaries first.")
        })?;
    Ok((
        chosen.key,
        chosen.id.clone(),
        chosen.name.clone(),
        u32::try_from(chosen.start_ms.max(0)).unwrap_or(u32::MAX),
    ))
}

/// Opens sermon `id`'s transcript, as the store has it now.
///
/// # Errors
///
/// As [`transcript_cut`]; store errors.
pub fn open_blocking(
    transcripts: &Transcripts,
    store: &Store,
    id: &str,
) -> Result<TranscriptView, LibraryError> {
    let (cut, cut_id, name, offset) = transcript_cut(store, id)?;
    let session = transcripts.reopen(store, cut)?;
    let session = lock(&session);
    let lines = session
        .editor
        .transcript()
        .cues()
        .iter()
        .map(line_view)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(TranscriptView {
        cut: small(cut)?,
        cut_id,
        name,
        offset,
        lines,
        history: history(&session.editor)?,
    })
}

/// Saves one change of the text: the lines as shown before and after.
///
/// # Errors
///
/// Refused, with nothing saved, when a line is not in the sermon or no
/// longer reads as `before` (open the transcript again); store errors.
pub fn edit_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
    sort: EditSort,
    edits: &[LineEdit],
) -> Result<EditOutcome, LibraryError> {
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    // Passages to check, or another window, may have changed lines since.
    session.editor.refresh()?;
    let mut changes = ChangeSet::default();
    for e in edits {
        let cue = session
            .editor
            .transcript()
            .cue(i64::from(e.id))
            .ok_or(TranscriptError::NoSuchLine)?;
        if cue.display_text() != e.before {
            return Err(unavailable(
                "This line changed in another window. The transcript was read again.",
            ));
        }
        let after = restore_padding(&cue.text, &e.after);
        if after != cue.text {
            changes.edits.push(TextEdit {
                cue: cue.id,
                before: cue.text.clone(),
                after,
            });
        }
    }
    let kind = match sort {
        EditSort::Typing if changes.edits.len() <= 1 => EditKind::Typing,
        _ => EditKind::Edit,
    };
    let changed = session.editor.apply(store, &changes, kind)?;
    after_save(&mut session, store);
    outcome(
        &session.editor,
        &changed,
        lock(&transcripts.speller).as_ref(),
    )
}

/// Undo (`redo` false) or Redo.
///
/// # Errors
///
/// Store errors; refused when a line changed since.
pub fn undo_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
    redo: bool,
) -> Result<EditOutcome, LibraryError> {
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    session.editor.refresh()?;
    let changed = if redo {
        session.editor.redo(store)?
    } else {
        session.editor.undo(store)?
    };
    outcome(
        &session.editor,
        &changed,
        lock(&transcripts.speller).as_ref(),
    )
}

/// The lines changed since the page last heard from the core (by Passages
/// to check, which saves through its own editor), and what Undo and Redo
/// would do now: the sermon has one undo history.
///
/// # Errors
///
/// Store errors.
pub fn refresh_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
) -> Result<EditOutcome, LibraryError> {
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    let changed = session.editor.refresh()?;
    outcome(
        &session.editor,
        &changed,
        lock(&transcripts.speller).as_ref(),
    )
}

fn version_of(id: &str) -> Result<Version, LibraryError> {
    let missing = || LibraryError::from(TranscriptError::NoSuchVersion);
    if let Some(n) = id.strip_prefix("named:") {
        return n.parse().map(Version::Named).map_err(|_| missing());
    }
    match id.strip_prefix("old:") {
        Some("readable") => Ok(Version::Old(OldVersionKind::Readable)),
        Some(n) => n
            .parse()
            .map(|n| Version::Old(OldVersionKind::Named(n)))
            .map_err(|_| missing()),
        None => Err(missing()),
    }
}

enum Version {
    Named(i64),
    Old(OldVersionKind),
}

fn versions_of(editor: &Editor) -> Result<Vec<VersionItem>, LibraryError> {
    // Named in 1.1.1 first: they are older than anything saved here.
    #[allow(clippy::cast_precision_loss)]
    let mut out: Vec<VersionItem> = editor
        .old_versions()?
        .into_iter()
        .map(|v| VersionItem {
            id: match v.kind {
                OldVersionKind::Named(n) => format!("old:{n}"),
                OldVersionKind::Readable => "old:readable".to_owned(),
            },
            name: v.name,
            saved_at: v.created_at_ms.map(|t| t as f64),
            old: true,
        })
        .collect();
    #[allow(clippy::cast_precision_loss)]
    out.extend(editor.versions()?.into_iter().map(|v| VersionItem {
        id: format!("named:{}", v.id),
        name: v.name,
        saved_at: Some(v.created_at_ms as f64),
        old: false,
    }));
    Ok(out)
}

fn diff_view(editor: &Editor, version: &Version) -> Result<Vec<LineDiffView>, LibraryError> {
    let diffs = match version {
        Version::Named(id) => editor.version_diff(*id)?,
        Version::Old(kind) => editor.old_version_diff(*kind)?,
    };
    diffs
        .into_iter()
        .map(|d| {
            Ok(LineDiffView {
                id: small(d.cue)?,
                time: d.now.start.clock(),
                spoken_time: spoken_time(d.now.start.as_millis()),
                times_changed: (d.version.start, d.version.end) != (d.now.start, d.now.end),
                pieces: d
                    .words
                    .into_iter()
                    .map(|p| match p {
                        DiffPart::Same(text) => DiffPiece {
                            side: DiffSide::Same,
                            text,
                        },
                        DiffPart::Removed(text) => DiffPiece {
                            side: DiffSide::Removed,
                            text,
                        },
                        DiffPart::Added(text) => DiffPiece {
                            side: DiffSide::Added,
                            text,
                        },
                    })
                    .collect(),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// Opens sermon `id` in the Transcript page: its lines with their words'
/// times, and what Undo and Redo would do.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or the sermon has no
/// transcript yet.
#[tauri::command]
#[specta::specta]
pub async fn transcript_open(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    id: String,
) -> Result<TranscriptView, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| open_blocking(&transcripts, store, &id))
        .await
}

/// Saves a change of the text, row by row. Answers once it is committed,
/// with the changed lines' words timed again and checked for spelling.
///
/// # Errors
///
/// [`LibraryError`]: refused when a line no longer reads as `before`.
#[tauri::command]
#[specta::specta]
pub async fn transcript_edit(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    sort: EditSort,
    edits: Vec<LineEdit>,
) -> Result<EditOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| edit_blocking(&transcripts, store, i64::from(cut), sort, &edits))
        .await
}

/// The lines another part of the app changed (Passages to check), and
/// what Undo and Redo would do now.
///
/// # Errors
///
/// [`LibraryError`] if the sermon cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn transcript_refresh(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<EditOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| refresh_blocking(&transcripts, store, i64::from(cut)))
        .await
}

/// Undoes the latest edit not yet undone. Returns the lines it changed.
///
/// # Errors
///
/// [`LibraryError`] if it could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn transcript_undo(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<EditOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| undo_blocking(&transcripts, store, i64::from(cut), false))
        .await
}

/// Makes the earliest undone edit again. Returns the lines it changed.
///
/// # Errors
///
/// [`LibraryError`] if it could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn transcript_redo(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<EditOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| undo_blocking(&transcripts, store, i64::from(cut), true))
        .await
}

/// Replace all, as one undo step: `find` as typed, with Match capitals and
/// Whole words only.
///
/// # Errors
///
/// [`LibraryError`]: nothing to find, or it could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn transcript_replace_all(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    find: String,
    replacement: String,
    match_case: bool,
    whole_word: bool,
) -> Result<ReplaceOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            let session = transcripts.session(store, i64::from(cut))?;
            let mut session = lock(&session);
            let find = Find {
                text: find,
                match_case,
                whole_word,
            };
            let (count, changed) = session.editor.replace_all(store, &find, &replacement)?;
            after_save(&mut session, store);
            Ok(ReplaceOutcome {
                count: u32::try_from(count).unwrap_or(u32::MAX),
                outcome: outcome(
                    &session.editor,
                    &changed,
                    lock(&transcripts.speller).as_ref(),
                )?,
            })
        })
        .await
}

/// The Readable paragraphs, made from the lines as they are now, with each
/// wording suggestion a person used in place and 1.1.1's hand-shaped
/// paragraphs kept until Tidy paragraphs.
///
/// # Errors
///
/// [`LibraryError`] if the sermon cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn transcript_readable(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<Vec<ParagraphView>, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            let session = transcripts.session(store, i64::from(cut))?;
            let session = lock(&session);
            let transcript = session.editor.transcript();
            session
                .editor
                .readable_view()?
                .paragraphs
                .into_iter()
                .map(|p| {
                    let first = transcript
                        .cues()
                        .get(p.cues.start)
                        .map_or(Ok(0), |c| small(c.id))?;
                    Ok(ParagraphView {
                        start: ms(p.start),
                        first,
                        text: p.text,
                    })
                })
                .collect()
        })
        .await
}

/// Earlier versions: the ones 1.1.1 kept, then the ones saved here, oldest
/// first.
///
/// # Errors
///
/// [`LibraryError`] if the sermon cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn transcript_versions(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<Vec<VersionItem>, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            let session = transcripts.session(store, i64::from(cut))?;
            let session = lock(&session);
            versions_of(&session.editor)
        })
        .await
}

/// Names the transcript as it is now. Returns Earlier versions again.
///
/// # Errors
///
/// [`LibraryError`]: an empty name or one over 200 characters, or it could
/// not be saved.
#[tauri::command]
#[specta::specta]
pub async fn transcript_version_save(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    name: String,
) -> Result<Vec<VersionItem>, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            let session = transcripts.session(store, i64::from(cut))?;
            let mut session = lock(&session);
            let name = name.trim();
            if name.is_empty() || name.chars().count() > ss_store::MAX_VERSION_NAME {
                return Err(unavailable(
                    "Give the version a name of 1 to 200 characters.",
                ));
            }
            session.editor.save_version(store, name)?;
            versions_of(&session.editor)
        })
        .await
}

/// Deletes a version from Earlier versions. The transcript does not
/// change, and [`transcript_version_restore`] brings the version back
/// (Undo). One version 1.1.1 kept is only hidden here: 1.1.1's files and
/// its record of the version are never changed. Returns Earlier versions
/// again.
///
/// # Errors
///
/// [`LibraryError`]: no such version, or it could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn transcript_version_delete(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    version: String,
) -> Result<Vec<VersionItem>, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            let version = version_of(&version)?;
            let session = transcripts.session(store, i64::from(cut))?;
            let mut session = lock(&session);
            match version {
                Version::Named(id) => session.editor.delete_version(store, id)?,
                Version::Old(kind) => session.editor.hide_old_version(store, kind, true)?,
            }
            versions_of(&session.editor)
        })
        .await
}

/// Brings back a version deleted from Earlier versions (Undo), as it was.
/// Returns Earlier versions again.
///
/// # Errors
///
/// [`LibraryError`]: no such deleted version, or it can no longer be
/// brought back because the history it needs was cleared.
#[tauri::command]
#[specta::specta]
pub async fn transcript_version_restore(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    version: String,
) -> Result<Vec<VersionItem>, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            let version = version_of(&version)?;
            let session = transcripts.session(store, i64::from(cut))?;
            let mut session = lock(&session);
            match version {
                Version::Named(id) => session.editor.restore_version(store, id)?,
                Version::Old(kind) => session.editor.hide_old_version(store, kind, false)?,
            }
            versions_of(&session.editor)
        })
        .await
}

/// The lines that differ between a version and now, word by word.
///
/// # Errors
///
/// [`LibraryError`]: no such version, or the sermon cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn transcript_version_diff(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    version: String,
) -> Result<Vec<LineDiffView>, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            let version = version_of(&version)?;
            let session = transcripts.session(store, i64::from(cut))?;
            let session = lock(&session);
            diff_view(&session.editor, &version)
        })
        .await
}

/// Puts every line back as the version has it, as one edit Undo reverses.
///
/// # Errors
///
/// [`LibraryError`]: no such version, or it could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn transcript_version_go_back(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    version: String,
) -> Result<EditOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            let version = version_of(&version)?;
            let session = transcripts.session(store, i64::from(cut))?;
            let mut session = lock(&session);
            let changed = match version {
                Version::Named(id) => session.editor.go_back(store, id)?,
                Version::Old(kind) => session.editor.go_back_to_old(store, kind)?,
            };
            outcome(
                &session.editor,
                &changed,
                lock(&transcripts.speller).as_ref(),
            )
        })
        .await
}

/// The words of every line the spelling check does not know. The first
/// call loads the dictionaries, which takes a moment.
///
/// # Errors
///
/// [`LibraryError`] if the sermon cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn transcript_spelling(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<Vec<LineSpelling>, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            let Some(speller) = transcripts.speller(store)? else {
                return Ok(Vec::new());
            };
            let session = transcripts.session(store, i64::from(cut))?;
            let session = lock(&session);
            let mut out = Vec::new();
            for cue in session.editor.transcript().cues() {
                let found = misspelt(Some(&speller), cue.display_text());
                if !found.is_empty() {
                    out.push(LineSpelling {
                        id: small(cue.id)?,
                        misspelt: found,
                    });
                }
            }
            Ok(out)
        })
        .await
}

/// Words to write instead of `word`, most likely first.
///
/// # Errors
///
/// [`LibraryError`] if the dictionaries cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn transcript_suggest(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    word: String,
) -> Result<Vec<String>, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            let speller = transcripts.speller(store)?.unwrap_or_default();
            Ok(speller.suggest(&word)?)
        })
        .await
}

/// Add to dictionary: `word` joins Added words, the library's own list in
/// Names and words, and the spelling check knows it in every sermon from
/// now on (owner, 2026-11-30).
///
/// # Errors
///
/// [`LibraryError`]: the list is full, the word is too long, or it could
/// not be saved.
#[tauri::command]
#[specta::specta]
pub async fn transcript_add_word(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    word: String,
) -> Result<(), LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            // The sermon must still be there; the word is for every sermon.
            store.reader()?.cut_project(i64::from(cut))?;
            store.apply(
                vec![Change::AddWord { term: word.clone() }],
                Durability::Normal,
            )?;
            transcripts.learn(&word);
            Ok(())
        })
        .await
}

/// The Transcript page closed: trims the undo history and lets the sermon
/// go.
///
/// # Errors
///
/// [`LibraryError`] if the library is closed.
#[tauri::command]
#[specta::specta]
pub async fn transcript_close(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<(), LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            let session = lock(&transcripts.open).remove(&i64::from(cut));
            if let Some(session) = session
                && let Err(error) = lock(&session).editor.compact_history(store, UNDO_STEPS)
            {
                tracing::warn!(%error, "the undo history could not be trimmed");
            }
            Ok(())
        })
        .await
}

#[cfg(test)]
mod tests;
