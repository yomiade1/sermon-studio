//! Names and words, beside the transcript: the sermon's word lists and
//! Added words, Add common Bible names, the speech-model hint switch, the
//! corrections and their policy, Show what would change, Apply approved
//! corrections and Undo last corrections, and importing and exporting a
//! list in 1.1.1's file format.
//!
//! Every command names the sermon by its section (`cuts.key`), as the
//! Transcript page's do, and runs on a blocking thread through
//! [`Library::write`]. Each list or correction change saves only its own
//! row. Applying and undoing corrections go through the sermon's open
//! [`ss_transcript::Editor`], so they are steps in the one undo history and
//! never move a time. File pickers are the core's ([`Chooser`]); the
//! interface sees only the file's name.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use ss_core::Millis;
use ss_store::{Change, Durability, Store};
use ss_transcript::vocabulary::{
    self as words, LISTS, MAX_IMPORT_BYTES, Policy, Profile, Rule, RuleChanges,
};
use ss_transcript::{Editor, TextEdit};
use tauri::State;

use crate::dialogs::{Ask, Chooser};
use crate::library::{Library, LibraryError, spoken_time};
use crate::transcript::{EditOutcome, Transcripts};

/// The file name Export this list suggests, as 1.1.1.
pub const EXPORT_NAME: &str = "names-and-words.json";

fn unavailable(message: impl Into<String>) -> LibraryError {
    LibraryError::Unavailable {
        message: message.into(),
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------------------
// What the interface gets
// ---------------------------------------------------------------------------

/// A word list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WordListKind {
    /// Church names (1.1.1 `church_terms`).
    Church,
    /// Preachers (`preacher_terms`).
    Preachers,
    /// Bible names (`biblical_terms`).
    Bible,
    /// Church words (`theological_terms`): the other words.
    Other,
    /// Added words: Add to dictionary's list, for every sermon.
    Added,
}

impl WordListKind {
    /// The sermon's list it is, or `None` for Added words.
    fn key(self) -> Option<&'static str> {
        let i = match self {
            Self::Church => 0,
            Self::Preachers => 1,
            Self::Bible => 2,
            Self::Other => 3,
            Self::Added => return None,
        };
        Some(LISTS[i].0)
    }

    const ALL: [Self; 5] = [
        Self::Church,
        Self::Preachers,
        Self::Bible,
        Self::Other,
        Self::Added,
    ];
}

/// One word list and its terms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WordList {
    pub kind: WordListKind,
    /// Its name, as 1.1.1's help centre names it.
    pub name: String,
    pub terms: Vec<String>,
}

/// Only suggest corrections, or let the person apply the approved ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CorrectionPolicy {
    Suggest,
    Approved,
}

impl From<Policy> for CorrectionPolicy {
    fn from(p: Policy) -> Self {
        match p {
            Policy::Suggest => Self::Suggest,
            Policy::Approved => Self::Approved,
        }
    }
}

impl From<CorrectionPolicy> for Policy {
    fn from(p: CorrectionPolicy) -> Self {
        match p {
            CorrectionPolicy::Suggest => Self::Suggest,
            CorrectionPolicy::Approved => Self::Approved,
        }
    }
}

/// A correction: a row of the corrections table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionView {
    /// Empty for a new correction; the core gives it an id.
    pub id: String,
    pub find: String,
    /// "Replace with".
    pub replace: String,
    pub approved: bool,
    /// Match capitals.
    pub match_case: bool,
    /// Whole words only.
    pub whole_word: bool,
}

impl From<&Rule> for CorrectionView {
    fn from(r: &Rule) -> Self {
        Self {
            id: r.id.clone(),
            find: r.find.clone(),
            replace: r.replace.clone(),
            approved: r.approved,
            match_case: r.match_case,
            whole_word: r.whole_word,
        }
    }
}

/// Names and words for the sermon open in the Transcript page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VocabularyView {
    /// Church names, Preachers, Bible names, Church words, Added words.
    pub lists: Vec<WordList>,
    /// Help the speech model recognise these words next time.
    pub hints: bool,
    pub policy: CorrectionPolicy,
    pub corrections: Vec<CorrectionView>,
    /// How many approved corrections would change a line now.
    pub ready: u32,
    /// Undo last corrections would do something now.
    pub can_undo: bool,
}

/// A line a correction would change, as shown (no white space at the
/// ends).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LineChangeView {
    pub id: u32,
    /// The line's time, "12:34", and in words.
    pub time: String,
    pub spoken_time: String,
    pub before: String,
    pub after: String,
}

/// What one correction would change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionPreview {
    pub correction: CorrectionView,
    pub lines: Vec<LineChangeView>,
}

/// What Apply approved corrections or Undo last corrections did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionsOutcome {
    /// The lines that changed, and the undo history.
    pub outcome: EditOutcome,
    pub view: VocabularyView,
}

/// What Import a list did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportedList {
    /// The file's name.
    pub file_name: String,
    pub view: VocabularyView,
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

/// Names and words as each sermon had it before its last import, so the
/// import's Undo can put it back. Kept while the app runs.
#[derive(Debug, Clone, Default)]
pub struct Vocabularies {
    before_import: Arc<Mutex<HashMap<String, Profile>>>,
}

// ---------------------------------------------------------------------------
// The work, on a blocking thread
// ---------------------------------------------------------------------------

fn project_of(store: &Store, cut: i64) -> Result<String, LibraryError> {
    Ok(store.reader()?.cut_project(cut)?)
}

fn index(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The view, with what the open editor (if any) says about the transcript.
///
/// # Errors
///
/// Store errors.
pub fn view_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
) -> Result<VocabularyView, LibraryError> {
    let project = project_of(store, cut)?;
    let profile = Profile::read(store, &project)?;
    let added = store.reader()?.added_words()?;
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    session.editor.refresh()?;
    view_of(&profile, added, &session.editor)
}

fn view_of(
    profile: &Profile,
    added: Vec<String>,
    editor: &Editor,
) -> Result<VocabularyView, LibraryError> {
    let mut lists: Vec<WordList> = LISTS
        .iter()
        .zip(&profile.lists)
        .zip(WordListKind::ALL)
        .map(|(((_, name), terms), kind)| WordList {
            kind,
            name: (*name).to_owned(),
            terms: terms.clone(),
        })
        .collect();
    lists.push(WordList {
        kind: WordListKind::Added,
        name: "Added words".to_owned(),
        terms: added,
    });
    let ready = words::suggestions(editor.transcript(), profile)
        .iter()
        .filter(|s| s.rule.approved)
        .count();
    Ok(VocabularyView {
        lists,
        hints: profile.hints_enabled,
        policy: profile.policy.into(),
        corrections: profile.rules.iter().map(CorrectionView::from).collect(),
        ready: index(ready),
        can_undo: words::can_undo_corrections(editor)?,
    })
}

/// Adds `term` to a list; the spelling check knows it at once.
///
/// # Errors
///
/// The term is empty or too long, the list is full, or it could not be
/// saved.
pub fn add_term_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
    list: WordListKind,
    term: &str,
) -> Result<VocabularyView, LibraryError> {
    let change = match list.key() {
        Some(key) => Change::AddVocabularyTerm {
            project: project_of(store, cut)?,
            list: key.to_owned(),
            term: term.to_owned(),
        },
        None => Change::AddWord {
            term: term.to_owned(),
        },
    };
    store.apply(vec![change], Durability::Normal)?;
    transcripts.learn(term);
    view_blocking(transcripts, store, cut)
}

/// Takes `term` (as shown) out of a list.
///
/// # Errors
///
/// It could not be saved.
pub fn remove_term_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
    list: WordListKind,
    term: &str,
) -> Result<VocabularyView, LibraryError> {
    let change = match list.key() {
        Some(key) => Change::RemoveVocabularyTerm {
            project: project_of(store, cut)?,
            list: key.to_owned(),
            term: term.to_owned(),
        },
        None => Change::RemoveWord {
            term: term.to_owned(),
        },
    };
    store.apply(vec![change], Durability::Normal)?;
    transcripts.relearn(store)?;
    view_blocking(transcripts, store, cut)
}

/// Adds the common Bible names that Bible names does not have yet.
///
/// # Errors
///
/// The list is full, or it could not be saved.
pub fn add_bible_names_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
) -> Result<VocabularyView, LibraryError> {
    let project = project_of(store, cut)?;
    let profile = Profile::read(store, &project)?;
    let missing = words::common_bible_names_missing(&profile.lists[2]);
    if !missing.is_empty() {
        let changes = missing
            .iter()
            .map(|name| Change::AddVocabularyTerm {
                project: project.clone(),
                list: LISTS[2].0.to_owned(),
                term: (*name).to_owned(),
            })
            .collect();
        store.apply(changes, Durability::Normal)?;
        for name in missing {
            transcripts.learn(name);
        }
    }
    view_blocking(transcripts, store, cut)
}

/// Adds a correction (no id) or changes one (by id), in its place.
///
/// # Errors
///
/// The find or replace text is empty or too long, or it could not be saved.
pub fn set_correction_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
    correction: CorrectionView,
) -> Result<VocabularyView, LibraryError> {
    let project = project_of(store, cut)?;
    let rule = Rule {
        id: if correction.id.is_empty() {
            ss_core::ids::new_hex_id()
        } else {
            correction.id
        },
        find: correction.find,
        replace: correction.replace,
        approved: correction.approved,
        match_case: correction.match_case,
        whole_word: correction.whole_word,
    };
    store.apply(
        vec![Change::SetCorrection {
            project,
            rule: (&rule).into(),
        }],
        Durability::Normal,
    )?;
    view_blocking(transcripts, store, cut)
}

/// Removes a correction.
///
/// # Errors
///
/// It could not be saved.
pub fn remove_correction_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
    id: &str,
) -> Result<VocabularyView, LibraryError> {
    let project = project_of(store, cut)?;
    store.apply(
        vec![Change::RemoveCorrection {
            project,
            rule_id: id.to_owned(),
        }],
        Durability::Normal,
    )?;
    view_blocking(transcripts, store, cut)
}

/// Switches the speech-model hint, or sets the corrections policy.
///
/// # Errors
///
/// It could not be saved.
pub fn set_options_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
    hints: Option<bool>,
    policy: Option<CorrectionPolicy>,
) -> Result<VocabularyView, LibraryError> {
    let project = project_of(store, cut)?;
    store.apply(
        vec![Change::SetVocabularyOptions {
            project,
            hints_enabled: hints,
            policy: policy.map(|p| Policy::from(p).as_str().to_owned()),
        }],
        Durability::Normal,
    )?;
    view_blocking(transcripts, store, cut)
}

fn line_change(editor: &Editor, edit: &TextEdit) -> Result<LineChangeView, LibraryError> {
    let start = editor
        .transcript()
        .cue(edit.cue)
        .map_or(Millis::from_millis(0), |c| c.start);
    Ok(LineChangeView {
        id: u32::try_from(edit.cue).map_err(|_| unavailable("This sermon is too long."))?,
        time: start.clock(),
        spoken_time: spoken_time(start.as_millis()),
        before: edit.before.trim().to_owned(),
        after: edit.after.trim().to_owned(),
    })
}

fn preview_of(
    editor: &Editor,
    changes: &[RuleChanges],
) -> Result<Vec<CorrectionPreview>, LibraryError> {
    changes
        .iter()
        .map(|c| {
            Ok(CorrectionPreview {
                correction: CorrectionView::from(&c.rule),
                lines: c
                    .lines
                    .iter()
                    .map(|l| line_change(editor, l))
                    .collect::<Result<_, _>>()?,
            })
        })
        .collect()
}

/// Show what would change: each correction that matches and the lines it
/// would change. With `approved_only`, what Apply approved corrections
/// would do.
///
/// # Errors
///
/// Store errors.
pub fn preview_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
    approved_only: bool,
) -> Result<Vec<CorrectionPreview>, LibraryError> {
    let project = project_of(store, cut)?;
    let profile = Profile::read(store, &project)?;
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    session.editor.refresh()?;
    let changes = if approved_only {
        words::plan(session.editor.transcript(), &profile)
    } else {
        words::preview(session.editor.transcript(), &profile)
    };
    preview_of(&session.editor, &changes)
}

/// Applies the approved corrections, as one undo step.
///
/// # Errors
///
/// The policy is to only suggest, a line changed meanwhile, or it could
/// not be saved.
pub fn apply_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
) -> Result<CorrectionsOutcome, LibraryError> {
    let project = project_of(store, cut)?;
    let profile = Profile::read(store, &project)?;
    let added = store.reader()?.added_words()?;
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    let changed = words::apply_approved(&mut session.editor, store, &profile)?;
    tracing::info!(cut, lines = changed.len(), "approved corrections applied");
    Ok(CorrectionsOutcome {
        outcome: transcripts.outcome_for(&session.editor, &changed)?,
        view: view_of(&profile, added, &session.editor)?,
    })
}

/// Undoes the last corrections applied, while nothing has been changed
/// since.
///
/// # Errors
///
/// Later edits are on top, there are none to undo, or it could not be
/// saved.
pub fn undo_blocking(
    transcripts: &Transcripts,
    store: &Store,
    cut: i64,
) -> Result<CorrectionsOutcome, LibraryError> {
    let project = project_of(store, cut)?;
    let profile = Profile::read(store, &project)?;
    let added = store.reader()?.added_words()?;
    let session = transcripts.session(store, cut)?;
    let mut session = lock(&session);
    let changed = words::undo_last_corrections(&mut session.editor, store)?;
    Ok(CorrectionsOutcome {
        outcome: transcripts.outcome_for(&session.editor, &changed)?,
        view: view_of(&profile, added, &session.editor)?,
    })
}

/// Replaces the sermon's Names and words with a list file's, keeping what
/// it had for Undo.
///
/// # Errors
///
/// The file is too large, not a list, breaks a rule, or could not be read
/// or saved.
pub fn import_blocking(
    transcripts: &Transcripts,
    vocabularies: &Vocabularies,
    store: &Store,
    cut: i64,
    path: &Path,
) -> Result<VocabularyView, LibraryError> {
    let project = project_of(store, cut)?;
    let size = std::fs::metadata(path)
        .map_err(|_| unavailable("That file could not be read."))?
        .len();
    if size > MAX_IMPORT_BYTES {
        return Err(ss_transcript::TranscriptError::from(words::VocabularyError::TooLarge).into());
    }
    let bytes = std::fs::read(path).map_err(|_| unavailable("That file could not be read."))?;
    let imported = words::import_list(&bytes).map_err(ss_transcript::TranscriptError::from)?;
    let before = Profile::read(store, &project)?;
    store.apply(
        vec![Change::ReplaceVocabulary {
            project: project.clone(),
            rows: imported.to_rows(),
        }],
        Durability::Normal,
    )?;
    lock(&vocabularies.before_import).insert(project, before);
    transcripts.relearn(store)?;
    tracing::info!(cut, "a Names and words list was imported");
    view_blocking(transcripts, store, cut)
}

/// Puts back what the sermon had before its last import.
///
/// # Errors
///
/// There is no import to undo, or it could not be saved.
pub fn undo_import_blocking(
    transcripts: &Transcripts,
    vocabularies: &Vocabularies,
    store: &Store,
    cut: i64,
) -> Result<VocabularyView, LibraryError> {
    let project = project_of(store, cut)?;
    let before = lock(&vocabularies.before_import)
        .remove(&project)
        .ok_or_else(|| unavailable("There is no import to undo."))?;
    store.apply(
        vec![Change::ReplaceVocabulary {
            project,
            rows: before.to_rows(),
        }],
        Durability::Normal,
    )?;
    transcripts.relearn(store)?;
    view_blocking(transcripts, store, cut)
}

/// Where a list may not be saved: inside the sermon's folders or the
/// library's, or over a file that is not a list.
fn refused_target(target: &Path, folders: &[PathBuf]) -> bool {
    let json = target
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    !json || folders.iter().any(|f| target.starts_with(f))
}

/// Writes the sermon's Names and words to `target` in 1.1.1's format.
///
/// # Errors
///
/// The place is refused, or the file could not be written.
pub fn export_blocking(
    store: &Store,
    library_folder: Option<PathBuf>,
    cut: i64,
    target: &Path,
) -> Result<String, LibraryError> {
    let project = project_of(store, cut)?;
    let reader = store.reader()?;
    let record = reader
        .project_record(&project)?
        .ok_or_else(|| unavailable("This sermon is not in the library."))?;
    let mut folders = vec![PathBuf::from(&record.folder)];
    folders.extend(record.work_folder.map(PathBuf::from));
    folders.extend(library_folder);
    if refused_target(target, &folders) {
        return Err(unavailable(
            "Save the list as a .json file, somewhere other than the sermon's or the library's folder.",
        ));
    }
    let profile = Profile::read(store, &project)?;
    ss_core::atomic::atomic_write_text(target, &words::export_list(&profile)).map_err(|error| {
        tracing::warn!(%error, "a Names and words list could not be saved");
        unavailable("The list could not be saved there. Choose another folder.")
    })?;
    Ok(target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default())
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// Names and words for the sermon whose section `cut` is open.
///
/// # Errors
///
/// [`LibraryError`] if it could not be read.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_get(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<VocabularyView, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| view_blocking(&transcripts, store, i64::from(cut)))
        .await
}

/// Adds a word or name to a list.
///
/// # Errors
///
/// [`LibraryError`]: the word is empty or too long, the list is full, or it
/// could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_add_term(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    list: WordListKind,
    term: String,
) -> Result<VocabularyView, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| add_term_blocking(&transcripts, store, i64::from(cut), list, &term))
        .await
}

/// Takes a word or name out of a list.
///
/// # Errors
///
/// [`LibraryError`] if it could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_remove_term(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    list: WordListKind,
    term: String,
) -> Result<VocabularyView, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| remove_term_blocking(&transcripts, store, i64::from(cut), list, &term))
        .await
}

/// Add common Bible names.
///
/// # Errors
///
/// [`LibraryError`] if they could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_add_bible_names(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<VocabularyView, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| add_bible_names_blocking(&transcripts, store, i64::from(cut)))
        .await
}

/// Adds or changes a correction.
///
/// # Errors
///
/// [`LibraryError`]: the words are empty or too long, or it could not be
/// saved.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_set_correction(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    correction: CorrectionView,
) -> Result<VocabularyView, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            set_correction_blocking(&transcripts, store, i64::from(cut), correction)
        })
        .await
}

/// Removes a correction.
///
/// # Errors
///
/// [`LibraryError`] if it could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_remove_correction(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    id: String,
) -> Result<VocabularyView, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| remove_correction_blocking(&transcripts, store, i64::from(cut), &id))
        .await
}

/// Switches the speech-model hint, or sets the corrections policy.
///
/// # Errors
///
/// [`LibraryError`] if it could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_set_options(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    hints: Option<bool>,
    policy: Option<CorrectionPolicy>,
) -> Result<VocabularyView, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| {
            set_options_blocking(&transcripts, store, i64::from(cut), hints, policy)
        })
        .await
}

/// Show what would change. With `approvedOnly`, what Apply approved
/// corrections would do.
///
/// # Errors
///
/// [`LibraryError`] if it could not be read.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_preview(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
    approved_only: bool,
) -> Result<Vec<CorrectionPreview>, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| preview_blocking(&transcripts, store, i64::from(cut), approved_only))
        .await
}

/// Apply approved corrections.
///
/// # Errors
///
/// [`LibraryError`]: corrections are only suggested, a line changed
/// meanwhile, or it could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_apply(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<CorrectionsOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| apply_blocking(&transcripts, store, i64::from(cut)))
        .await
}

/// Undo last corrections.
///
/// # Errors
///
/// [`LibraryError`]: later changes are on top, there are none, or it could
/// not be saved.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_undo(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    cut: u32,
) -> Result<CorrectionsOutcome, LibraryError> {
    let transcripts = transcripts.inner().clone();
    library
        .write(move |store| undo_blocking(&transcripts, store, i64::from(cut)))
        .await
}

/// Import a list: the person chooses a file; it replaces this sermon's
/// Names and words. `None` when they cancelled.
///
/// # Errors
///
/// [`LibraryError`]: the file is too large, not a list, or could not be
/// read or saved.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_import(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    vocabularies: State<'_, Vocabularies>,
    chooser: State<'_, Chooser>,
    cut: u32,
) -> Result<Option<ImportedList>, LibraryError> {
    let Some(path) = chooser.ask(Ask::WordListOpen).await else {
        return Ok(None);
    };
    let transcripts = transcripts.inner().clone();
    let vocabularies = vocabularies.inner().clone();
    library
        .write(move |store| {
            let view = import_blocking(&transcripts, &vocabularies, store, i64::from(cut), &path)?;
            Ok(Some(ImportedList {
                file_name: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                view,
            }))
        })
        .await
}

/// Undo an import: what the sermon had before comes back.
///
/// # Errors
///
/// [`LibraryError`]: there is no import to undo, or it could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_undo_import(
    library: State<'_, Library>,
    transcripts: State<'_, Transcripts>,
    vocabularies: State<'_, Vocabularies>,
    cut: u32,
) -> Result<VocabularyView, LibraryError> {
    let transcripts = transcripts.inner().clone();
    let vocabularies = vocabularies.inner().clone();
    library
        .write(move |store| {
            undo_import_blocking(&transcripts, &vocabularies, store, i64::from(cut))
        })
        .await
}

/// Export this list: the person chooses where. Returns the file's name, or
/// `None` when they cancelled.
///
/// # Errors
///
/// [`LibraryError`]: the place is refused, or the file could not be saved.
#[tauri::command]
#[specta::specta]
pub async fn vocabulary_export(
    library: State<'_, Library>,
    chooser: State<'_, Chooser>,
    cut: u32,
) -> Result<Option<String>, LibraryError> {
    let Some(target) = chooser
        .ask(Ask::WordListSave {
            file_name: EXPORT_NAME.into(),
        })
        .await
    else {
        return Ok(None);
    };
    let library_folder = library.path().parent().map(Path::to_owned);
    library
        .write(move |store| {
            export_blocking(store, library_folder, i64::from(cut), &target).map(Some)
        })
        .await
}

#[cfg(test)]
mod tests;
