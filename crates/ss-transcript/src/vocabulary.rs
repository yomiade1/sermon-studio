//! Names and words: a port of 1.1.1's `core/vocabulary.py` and the list
//! handling of `ui/vocabulary_dialog.py`.
//!
//! - **Word lists** ([`LISTS`]): Church names, Preachers, Bible names and
//!   Church words, kept with each sermon. Nothing in them changes the
//!   transcript. With the speech-model hint switched on
//!   ([`Profile::hint_terms`]) they help recognition spell those words the
//!   next time the recording is processed. [`BIBLICAL_TERMS`] are the
//!   common Bible names "Add common Bible names" adds.
//! - **Corrections** ([`Rule`]): find and replace, as Find and replace does
//!   it ([`crate::Find`], 1.1.1's `Replacement`), within each line.
//!   [`suggestions`] counts the lines each would change; [`preview`] shows
//!   them ("Show what would change"); [`apply_approved`] applies the
//!   approved ones through the [`Editor`], as one undo step that never
//!   moves a time, and only when the person chose to let approved
//!   corrections be applied ([`Policy::Approved`]).
//!   [`undo_last_corrections`] reverses that step while nothing has been
//!   changed since, as 1.1.1's `reverse_last_batch`.
//! - **Import and export** ([`import_list`], [`export_list`]): the JSON
//!   file 1.1.1 reads and writes ("Import a list…", "Export this list…").
//!   An imported list is checked as 1.1.1's `validate_profile` does, and its
//!   approvals, policy and hint switch are turned off: approval must be
//!   given again in this sermon.
//!
//! The words as first recognised are never touched: a correction changes
//! the corrected words only.

use ss_core::json::{self, Object, Value};
use ss_store::{CorrectionRow, Store, VocabularyRows};

use crate::TranscriptError;
use crate::align::Find;
use crate::model::{ChangeSet, EditKind, Editor, TextEdit, Transcript};

/// The word lists, as 1.1.1 keys and names them, in its order.
pub const LISTS: [(&str, &str); 4] = [
    ("church_terms", "Church names"),
    ("preacher_terms", "Preachers"),
    ("biblical_terms", "Bible names"),
    ("theological_terms", "Church words"),
];

/// The Bible names "Add common Bible names" adds (1.1.1 `BIBLICAL_TERMS`).
pub const BIBLICAL_TERMS: [&str; 6] = [
    "Nebuchadnezzar",
    "Melchizedek",
    "Habakkuk",
    "Zephaniah",
    "Gethsemane",
    "Ecclesiastes",
];

/// The most terms a list holds and corrections a sermon holds.
pub const MAX_ITEMS: usize = 1_000;

/// The longest term, find or replace text, in characters.
pub const MAX_CHARS: usize = 200;

/// The largest list file that is imported, in bytes (1.1.1's limit).
pub const MAX_IMPORT_BYTES: u64 = 2_000_000;

/// What can go wrong with Names and words. Messages are written for
/// volunteers.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VocabularyError {
    /// The list file or the lists break one of 1.1.1's rules.
    #[error("{0}")]
    Invalid(&'static str),
    /// The file is not JSON text.
    #[error("This file is not a Names and words list.")]
    NotAList,
    /// The file is over [`MAX_IMPORT_BYTES`].
    #[error("This list is too large to import.")]
    TooLarge,
    /// Applying corrections while the policy is to only suggest them.
    #[error(
        "Corrections are set to only be suggested. Choose “Let me apply approved corrections” first."
    )]
    SuggestOnly,
    /// Undoing corrections with later edits on top.
    #[error(
        "There are later changes. Undo those first, or go back to a saved version, before undoing these corrections."
    )]
    LaterEdits,
    /// Undoing corrections when none were applied.
    #[error("There are no corrections to undo.")]
    NothingToUndo,
}

/// Whether approved corrections may be applied (1.1.1 `policy`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Policy {
    /// "Only suggest corrections": the default.
    #[default]
    Suggest,
    /// "Let me apply approved corrections".
    Approved,
}

impl Policy {
    /// The value 1.1.1 stores.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Suggest => "suggest",
            Self::Approved => "approved",
        }
    }

    /// A stored value; anything else reads as [`Policy::Suggest`].
    #[must_use]
    pub fn parse(text: &str) -> Self {
        if text == "approved" {
            Self::Approved
        } else {
            Self::Suggest
        }
    }
}

/// One correction (1.1.1 `vocabulary.rules[]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// Unique in the sermon (1.1.1: 32 hex digits).
    pub id: String,
    pub find: String,
    pub replace: String,
    pub approved: bool,
    /// Match capitals.
    pub match_case: bool,
    /// Whole words only.
    pub whole_word: bool,
}

impl Rule {
    /// A new, not yet approved correction, with 1.1.1's defaults (any
    /// capitals, whole words) and a new id.
    #[must_use]
    pub fn new(find: impl Into<String>, replace: impl Into<String>) -> Self {
        Self {
            id: ss_core::ids::new_hex_id(),
            find: find.into(),
            replace: replace.into(),
            approved: false,
            match_case: false,
            whole_word: true,
        }
    }

    /// The search it makes.
    #[must_use]
    pub fn find(&self) -> Find {
        Find {
            text: self.find.clone(),
            match_case: self.match_case,
            whole_word: self.whole_word,
        }
    }

    /// `text` with the correction made (1.1.1 `Replacement.apply`).
    #[must_use]
    pub fn apply_to(&self, text: &str) -> String {
        self.find().replace_in(text, &self.replace).0
    }
}

impl From<CorrectionRow> for Rule {
    fn from(row: CorrectionRow) -> Self {
        Self {
            id: row.rule_id,
            find: row.find,
            replace: row.replace,
            approved: row.approved,
            match_case: row.match_case,
            whole_word: row.whole_word,
        }
    }
}

impl From<&Rule> for CorrectionRow {
    fn from(rule: &Rule) -> Self {
        Self {
            rule_id: rule.id.clone(),
            find: rule.find.clone(),
            replace: rule.replace.clone(),
            approved: rule.approved,
            match_case: rule.match_case,
            whole_word: rule.whole_word,
        }
    }
}

/// A sermon's Names and words (1.1.1 `job.vocabulary`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Profile {
    /// The terms of each of [`LISTS`], in that order.
    pub lists: [Vec<String>; 4],
    /// Help the speech model recognise these words next time.
    pub hints_enabled: bool,
    pub policy: Policy,
    pub rules: Vec<Rule>,
}

impl Profile {
    /// The terms of list `key` (one of [`LISTS`]).
    #[must_use]
    pub fn list(&self, key: &str) -> Option<&Vec<String>> {
        LISTS
            .iter()
            .position(|(k, _)| *k == key)
            .map(|i| &self.lists[i])
    }

    /// Every term, in list order, as the speech-model hint is made from
    /// them; none when the hint is switched off (1.1.1
    /// `recognition_options`).
    #[must_use]
    pub fn hint_terms(&self) -> Vec<&str> {
        if !self.hints_enabled {
            return Vec::new();
        }
        self.lists.iter().flatten().map(String::as_str).collect()
    }

    /// The sermon's Names and words as the store has them.
    #[must_use]
    pub fn from_rows(rows: VocabularyRows) -> Self {
        let mut lists: [Vec<String>; 4] = Default::default();
        for (key, terms) in rows.lists {
            if let Some(i) = LISTS.iter().position(|(k, _)| *k == key) {
                lists[i] = terms;
            }
        }
        Self {
            lists,
            hints_enabled: rows.hints_enabled,
            policy: Policy::parse(&rows.policy),
            rules: rows.rules.into_iter().map(Rule::from).collect(),
        }
    }

    /// The rows to save it as.
    #[must_use]
    pub fn to_rows(&self) -> VocabularyRows {
        VocabularyRows {
            lists: LISTS
                .iter()
                .zip(&self.lists)
                .map(|((key, _), terms)| ((*key).to_owned(), terms.clone()))
                .collect(),
            rules: self.rules.iter().map(CorrectionRow::from).collect(),
            hints_enabled: self.hints_enabled,
            policy: self.policy.as_str().to_owned(),
        }
    }

    /// Reads a sermon's Names and words from the store.
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn read(store: &Store, project: &str) -> Result<Self, TranscriptError> {
        Ok(Self::from_rows(store.reader()?.vocabulary(project)?))
    }
}

/// The common Bible names `terms` does not have yet (any capitals), in
/// order: what "Add common Bible names" adds to Bible names.
#[must_use]
pub fn common_bible_names_missing(terms: &[String]) -> Vec<&'static str> {
    BIBLICAL_TERMS
        .iter()
        .copied()
        .filter(|name| {
            let lower = name.to_lowercase();
            !terms.iter().any(|t| t.trim().to_lowercase() == lower)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Checking and the list file
// ---------------------------------------------------------------------------

const BAD_LIST: &str = "Each list holds up to 1,000 words or names of up to 200 characters.";
const BAD_RULE: &str = "Each correction needs words to find, and words to replace them with, each of up to 200 characters.";

fn chars(text: &str) -> usize {
    text.chars().count()
}

/// Checks a list file's contents as 1.1.1's `validate_profile` does and
/// reads it. Members it does not know are ignored; terms are trimmed and
/// empty ones left out, as 1.1.1's dialog does when it saves.
///
/// # Errors
///
/// [`VocabularyError::Invalid`], saying what to fix.
pub fn validate(value: &Value) -> Result<Profile, VocabularyError> {
    let profile = value.as_object().ok_or(VocabularyError::Invalid(
        "This is not a Names and words list.",
    ))?;
    let mut lists: [Vec<String>; 4] = Default::default();
    for (i, (key, _)) in LISTS.iter().enumerate() {
        let Some(found) = profile.get(key) else {
            continue;
        };
        let items = found
            .as_array()
            .filter(|items| items.len() <= MAX_ITEMS)
            .ok_or(VocabularyError::Invalid(BAD_LIST))?;
        for item in items {
            let term = item
                .as_str()
                .filter(|t| chars(t) <= MAX_CHARS)
                .ok_or(VocabularyError::Invalid(BAD_LIST))?;
            let term = term.trim();
            if !term.is_empty() {
                lists[i].push(term.to_owned());
            }
        }
    }
    let policy = match profile.get("policy") {
        None => Policy::Suggest,
        Some(Value::String(p)) if p == "suggest" => Policy::Suggest,
        Some(Value::String(p)) if p == "approved" => Policy::Approved,
        Some(_) => {
            return Err(VocabularyError::Invalid(
                "Choose to only suggest corrections, or to apply approved ones.",
            ));
        }
    };
    let rules_value = match profile.get("rules") {
        None => Vec::new(),
        Some(found) => found
            .as_array()
            .filter(|r| r.len() <= MAX_ITEMS)
            .cloned()
            .ok_or(VocabularyError::Invalid(
                "A list holds up to 1,000 corrections.",
            ))?,
    };
    let mut rules: Vec<Rule> = Vec::with_capacity(rules_value.len());
    for rule in &rules_value {
        let rule = rule.as_object().ok_or(VocabularyError::Invalid(BAD_RULE))?;
        let text = |key: &str| rule.get(key).and_then(Value::as_str);
        let find = text("find")
            .filter(|f| !f.is_empty() && chars(f) <= MAX_CHARS)
            .ok_or(VocabularyError::Invalid(BAD_RULE))?;
        let replace = text("replace")
            .filter(|r| chars(r) <= MAX_CHARS)
            .ok_or(VocabularyError::Invalid(BAD_RULE))?;
        let id = text("id").ok_or(VocabularyError::Invalid(
            "Each correction needs its own id.",
        ))?;
        if rules.iter().any(|r| r.id == id) {
            return Err(VocabularyError::Invalid(
                "Each correction needs its own id.",
            ));
        }
        let flag = |key: &str, default: bool| match rule.get(key) {
            None => Ok(default),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(VocabularyError::Invalid(
                "Approved, Match capitals and Whole words only must each be true or false.",
            )),
        };
        rules.push(Rule {
            id: id.to_owned(),
            find: find.to_owned(),
            replace: replace.to_owned(),
            approved: flag("approved", false)?,
            match_case: flag("match_case", false)?,
            whole_word: flag("whole_word", true)?,
        });
    }
    let hints_enabled = match profile.get("hints_enabled") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            return Err(VocabularyError::Invalid(
                "The speech-model hint must be on or off.",
            ));
        }
    };
    Ok(Profile {
        lists,
        hints_enabled,
        policy,
        rules,
    })
}

/// Reads a list file (1.1.1 "Import a list…"). Approval must be given
/// again in this sermon, so every correction comes in not approved, with
/// the policy set to only suggest and the hint off, as 1.1.1 does.
///
/// # Errors
///
/// [`VocabularyError::TooLarge`] over [`MAX_IMPORT_BYTES`],
/// [`VocabularyError::NotAList`] for a file that is not JSON text, or as
/// [`validate`].
pub fn import_list(bytes: &[u8]) -> Result<Profile, VocabularyError> {
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_IMPORT_BYTES {
        return Err(VocabularyError::TooLarge);
    }
    let value = json::parse_slice(bytes).map_err(|_| VocabularyError::NotAList)?;
    let mut profile = validate(&value)?;
    profile.policy = Policy::Suggest;
    profile.hints_enabled = false;
    for rule in &mut profile.rules {
        rule.approved = false;
    }
    Ok(profile)
}

/// The list file 1.1.1 writes ("Export this list…"): the four lists, the
/// hint switch, the policy and the corrections, in its order, indented as
/// its `atomic_write_json` writes them.
#[must_use]
pub fn export_list(profile: &Profile) -> String {
    let mut out = Object::new();
    for ((key, _), terms) in LISTS.iter().zip(&profile.lists) {
        out.insert(
            *key,
            Value::Array(terms.iter().map(|t| Value::from(t.as_str())).collect()),
        );
    }
    out.insert("hints_enabled", profile.hints_enabled);
    out.insert("policy", profile.policy.as_str());
    let rules = profile
        .rules
        .iter()
        .map(|r| {
            let mut o = Object::new();
            o.insert("id", r.id.as_str());
            o.insert("find", r.find.as_str());
            o.insert("replace", r.replace.as_str());
            o.insert("approved", r.approved);
            o.insert("match_case", r.match_case);
            o.insert("whole_word", r.whole_word);
            Value::Object(o)
        })
        .collect();
    out.insert("rules", Value::Array(rules));
    json::python_indented_json(&Value::Object(out), 2)
}

// ---------------------------------------------------------------------------
// Corrections
// ---------------------------------------------------------------------------

/// A correction that would change at least one line, and how many
/// (1.1.1 `suggestions`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub rule: Rule,
    pub affected_cues: usize,
}

/// Each correction that would change a line of the transcript as it is now,
/// in order, with how many lines it would change.
#[must_use]
pub fn suggestions(transcript: &Transcript, profile: &Profile) -> Vec<Suggestion> {
    profile
        .rules
        .iter()
        .filter_map(|rule| {
            let affected_cues = transcript
                .cues()
                .iter()
                .filter(|c| rule.apply_to(&c.text) != c.text)
                .count();
            (affected_cues > 0).then(|| Suggestion {
                rule: rule.clone(),
                affected_cues,
            })
        })
        .collect()
}

/// What one correction would change: each line before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleChanges {
    pub rule: Rule,
    pub lines: Vec<TextEdit>,
}

/// What Apply approved corrections would do: for each approved correction
/// that matches the transcript now, the lines it changes, each correction
/// working on the text the ones before it left (1.1.1 `apply_approved`).
#[must_use]
pub fn plan(transcript: &Transcript, profile: &Profile) -> Vec<RuleChanges> {
    let mut texts: Vec<String> = transcript.cues().iter().map(|c| c.text.clone()).collect();
    let mut out = Vec::new();
    for suggestion in suggestions(transcript, profile) {
        let rule = suggestion.rule;
        if !rule.approved {
            continue;
        }
        let mut lines = Vec::new();
        for (cue, text) in transcript.cues().iter().zip(texts.iter_mut()) {
            let after = rule.apply_to(text);
            if after != *text {
                lines.push(TextEdit {
                    cue: cue.id,
                    before: std::mem::replace(text, after.clone()),
                    after,
                });
            }
        }
        if !lines.is_empty() {
            out.push(RuleChanges { rule, lines });
        }
    }
    out
}

/// "Show what would change": every correction that matches, approved or
/// not, with the lines it would change. Approved ones show what Apply
/// approved corrections would do ([`plan`]); the others what they would do
/// once approved, each on the text as it is now.
#[must_use]
pub fn preview(transcript: &Transcript, profile: &Profile) -> Vec<RuleChanges> {
    let planned = plan(transcript, profile);
    suggestions(transcript, profile)
        .into_iter()
        .filter_map(|s| {
            if s.rule.approved {
                return planned.iter().find(|p| p.rule.id == s.rule.id).cloned();
            }
            let lines = transcript
                .cues()
                .iter()
                .filter_map(|c| {
                    let after = s.rule.apply_to(&c.text);
                    (after != c.text).then(|| TextEdit {
                        cue: c.id,
                        before: c.text.clone(),
                        after,
                    })
                })
                .collect();
            Some(RuleChanges {
                rule: s.rule,
                lines,
            })
        })
        .collect()
}

/// The lines [`plan`] changes, each from its text now to its text after
/// the last correction that changes it.
fn combined(transcript: &Transcript, planned: &[RuleChanges]) -> ChangeSet {
    let mut edits: Vec<TextEdit> = Vec::new();
    for edit in planned.iter().flat_map(|p| &p.lines) {
        match edits.iter_mut().find(|e| e.cue == edit.cue) {
            Some(found) => found.after.clone_from(&edit.after),
            None => edits.push(edit.clone()),
        }
    }
    edits.sort_by_key(|e| transcript.position(e.cue));
    ChangeSet { edits }
}

/// Applies the approved corrections to the corrected words, as one undo
/// step ("Undo corrections") that changes only the lines they match and
/// never a time. Returns the lines that changed: none when no approved
/// correction matches (1.1.1 returns `False`).
///
/// # Errors
///
/// [`VocabularyError::SuggestOnly`] unless the policy lets approved
/// corrections be applied; store errors (a line changed meanwhile is
/// refused, with nothing changed).
pub fn apply_approved(
    editor: &mut Editor,
    store: &Store,
    profile: &Profile,
) -> Result<Vec<i64>, TranscriptError> {
    if profile.policy != Policy::Approved {
        return Err(VocabularyError::SuggestOnly.into());
    }
    editor.refresh()?;
    let planned = plan(editor.transcript(), profile);
    let changes = combined(editor.transcript(), &planned);
    let cues = editor.apply(store, &changes, EditKind::Corrections)?;
    tracing::debug!(
        cut = editor.cut(),
        rules = planned.len(),
        lines = cues.len(),
        "corrections applied"
    );
    Ok(cues)
}

/// Undoes the latest corrections applied, while they are the latest edit
/// (1.1.1 `reverse_last_batch`: refused when later edits are on top).
/// Returns the lines that changed.
///
/// # Errors
///
/// [`VocabularyError::LaterEdits`] when another edit came after them,
/// [`VocabularyError::NothingToUndo`] when there are none to undo; store
/// errors.
pub fn undo_last_corrections(
    editor: &mut Editor,
    store: &Store,
) -> Result<Vec<i64>, TranscriptError> {
    editor.refresh()?;
    match editor.undo_state()?.undo {
        Some(EditKind::Corrections) => editor.undo(store),
        _ if editor
            .reader
            .has_undo_step(editor.cut(), EditKind::Corrections.as_str())? =>
        {
            Err(VocabularyError::LaterEdits.into())
        }
        _ => Err(VocabularyError::NothingToUndo.into()),
    }
}

/// Whether Undo last corrections would do something now.
///
/// # Errors
///
/// Store errors.
pub fn can_undo_corrections(editor: &Editor) -> Result<bool, TranscriptError> {
    Ok(editor.undo_state()?.undo == Some(EditKind::Corrections))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_bible_names_are_added_once() {
        assert_eq!(common_bible_names_missing(&[]), BIBLICAL_TERMS);
        let have = vec!["habakkuk ".to_owned(), "Ebenezer".to_owned()];
        let missing = common_bible_names_missing(&have);
        assert_eq!(missing.len(), 5);
        assert!(!missing.contains(&"Habakkuk"));
    }

    #[test]
    fn policy_reads_as_1_1_1_stores_it() {
        assert_eq!(Policy::parse("approved"), Policy::Approved);
        assert_eq!(Policy::parse("suggest"), Policy::Suggest);
        assert_eq!(Policy::parse("anything"), Policy::Suggest);
        assert_eq!(Policy::Approved.as_str(), "approved");
    }
}
