//! Passages to check: hard-to-hear lines, Bible references and wording
//! suggestions, in one list.
//!
//! A port of 1.1.1 `core/review_queue.py` and the listening review in
//! `core/passage_review.py`. The list is worked out from the lines each
//! time, as 1.1.1 does:
//!
//! - **Hard to hear**: a line with a recognition marker such as
//!   `[inaudible]` ("Unclear recognition marker"), or one a person flagged
//!   ("Listener flagged").
//! - **Bible reference**: each reference found in a line. It is only
//!   flagged; nothing is looked up and no Bible text is added.
//! - **Wording suggestion**: a tidier way to write a line. It changes the
//!   Readable text only; the line keeps its words.
//!
//! A passage's identity is 1.1.1's fingerprint of its line's times and
//! words, its kind and its label, so a mark made on it no longer applies
//! once the line changes, and the person checks it again. Marks are kept in
//! the store's `review_items` ([`ss_store::ReviewMark`]); a 1.1.1 project's
//! own marks are read from its kept `transcript_state` and never rewritten.
//!
//! Every action ([`ReviewAction`]) is planned here without touching the
//! store ([`plan`]), then saved by [`Editor::review`] as one undo step with
//! any line edit it makes, so Undo reverses a correction and its checked
//! mark together, and no action can move a line's times.
//!
//! Bible references are found by `ss-pipeline`'s port of
//! `core/bibleref.py`. This crate may not depend on it, so the caller
//! passes the finder in ([`FindReferences`]).

use std::cmp::Ordering;
use std::collections::HashMap;

use ss_core::json::{self, Object, Value};
use ss_store::{ReviewMark, ReviewRow};

use crate::PARAGRAPH_CHARS;
use crate::TranscriptError;
use crate::align::{self, Find};
use crate::model::{ChangeSet, EditKind, Editor, TextEdit, paragraphs, readable_text};

/// 1.1.1's `review_queue` messages, for volunteers.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReviewError {
    /// The item is no longer in the list: its line changed.
    #[error("This passage changed. Review its current text and audio again.")]
    Changed,
    /// Change with no words.
    #[error("Type the corrected words for this line.")]
    NoWords,
    /// A wording suggestion made before the transcript last changed.
    #[error("The transcript changed after this suggestion was made. Ask for a new suggestion.")]
    Stale,
    /// A wording suggestion that changes protected wording.
    #[error("This suggestion changes protected wording ({0}), so it cannot be used.")]
    Protected(String),
    /// Use the suggestion without the listening confirmation.
    #[error("Listen to the line, then tick “I listened, and the new wording keeps the meaning”.")]
    NotListened,
    /// A suggestion with no words, or too many.
    #[error("A suggestion needs new words, at most 4,000 characters long.")]
    BadSuggestion,
}

/// One Bible reference found in a text, from the finder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// Where it starts, in characters (Python string indices).
    pub start: usize,
    /// The words as they appear in the text.
    pub text: String,
    /// The book as found ("Second Timothy").
    pub book: String,
    /// "John 3:16", or "Psalm 23" without a verse.
    pub label: String,
}

/// Finds the Bible references in a text, in order
/// (`ss_pipeline::bibleref::find_references`).
pub type FindReferences<'a> = &'a dyn Fn(&str) -> Vec<Reference>;

/// A line as the review sees it: its id, its times in seconds as 1.1.1
/// stored them, and its words.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewLine {
    pub cue: i64,
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// What kind of passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemKind {
    HardToHear,
    BibleReference,
    WordingSuggestion,
}

impl ItemKind {
    /// The name the list shows (1.1.1's words).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::HardToHear => "Hard to hear",
            Self::BibleReference => "Bible reference",
            Self::WordingSuggestion => "Wording suggestion",
        }
    }
}

/// Where an item comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The listening review: hard-to-hear lines and Bible references.
    Passage,
    /// A wording suggestion.
    Wording,
}

impl Source {
    fn as_str(self) -> &'static str {
        match self {
            Self::Passage => "passage",
            Self::Wording => "wording",
        }
    }
}

/// One item of the list (1.1.1 `review_queue.passages`).
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewItem {
    pub id: String,
    pub source: Source,
    pub kind: ItemKind,
    /// "James 5:7", "Unclear recognition marker", "Listener flagged" or
    /// "Tidier wording".
    pub label: String,
    /// Where its line is in the transcript.
    pub index: usize,
    /// Its line (`cues.id`).
    pub cue: i64,
    pub start: f64,
    pub end: f64,
    /// The line's words (a suggestion's words before).
    pub text: String,
    /// A wording suggestion's new words.
    pub suggestion: Option<String>,
    /// Checked: kept, changed, or a suggestion used or turned down.
    pub resolved: bool,
    /// Protected wording a suggestion would change.
    pub blocked: Vec<String>,
}

impl ReviewItem {
    /// The item as 1.1.1 lists it, for comparing with the golden files.
    #[must_use]
    pub fn to_legacy(&self) -> Value {
        let mut o = Object::new();
        o.insert("id", self.id.as_str());
        o.insert("source", self.source.as_str());
        o.insert("kind", self.kind.name());
        o.insert("label", self.label.as_str());
        o.insert("cue", self.index);
        o.insert("start", self.start);
        o.insert("end", self.end);
        o.insert("text", self.text.as_str());
        o.insert(
            "suggestion",
            self.suggestion.as_deref().map_or(Value::Null, Value::from),
        );
        o.insert("resolved", self.resolved);
        o.insert(
            "blocked",
            Value::Array(
                self.blocked
                    .iter()
                    .map(|b| Value::from(b.as_str()))
                    .collect(),
            ),
        );
        Value::Object(o)
    }
}

/// A passage of the listening review (1.1.1 `passage_review.items`).
#[derive(Debug, Clone, PartialEq)]
pub struct PassageItem {
    pub id: String,
    /// 1.1.1's kind: `Scripture` or `Uncertain`.
    pub kind: &'static str,
    pub label: String,
    pub index: usize,
    pub start: f64,
    pub end: f64,
    pub evidence: String,
    /// Its saved mark, if any: `confirmed`, `note`, `at`.
    pub saved: Option<Object>,
}

impl PassageItem {
    #[must_use]
    pub fn confirmed(&self) -> bool {
        self.saved
            .as_ref()
            .and_then(|s| s.get("confirmed"))
            .is_some_and(Value::is_truthy)
    }

    /// The item as 1.1.1 lists it, for comparing with the golden files.
    #[must_use]
    pub fn to_legacy(&self) -> Value {
        let mut o = Object::new();
        o.insert("id", self.id.as_str());
        o.insert("kind", self.kind);
        o.insert("label", self.label.as_str());
        o.insert("start", self.start);
        o.insert("end", self.end);
        o.insert("evidence", self.evidence.as_str());
        match &self.saved {
            Some(saved) => {
                for (k, v) in saved.iter() {
                    o.insert(k, v.clone());
                }
            }
            None => {
                o.insert("confirmed", false);
                o.insert("note", "");
            }
        }
        Value::Object(o)
    }
}

/// A wording suggestion as saved: its line and 1.1.1's fields (`before`,
/// `after`, `source_digest`, `protected`, `blocked_terms`, `status`, …).
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub id: String,
    /// Its line (`cues.id`).
    pub cue: i64,
    /// 1.1.1's fields, without `cue` (an index in 1.1.1).
    pub data: Object,
}

impl Suggestion {
    fn text(&self, key: &str) -> &str {
        self.data.get(key).and_then(Value::as_str).unwrap_or("")
    }

    /// `pending`, `approved`, `rejected` or `superseded`.
    #[must_use]
    pub fn status(&self) -> &str {
        self.text("status")
    }

    #[must_use]
    pub fn before(&self) -> &str {
        self.text("before")
    }

    #[must_use]
    pub fn after(&self) -> &str {
        self.text("after")
    }

    #[must_use]
    pub fn blocked_terms(&self) -> Vec<String> {
        strings(self.data.get("blocked_terms"))
    }

    /// The suggestion as 1.1.1 saves it, with its line's index.
    #[must_use]
    pub fn to_legacy(&self, index: usize) -> Value {
        let mut o = Object::new();
        o.insert("id", self.id.as_str());
        o.insert("cue", index);
        for (k, v) in self.data.iter() {
            if k != "id" {
                o.insert(k, v.clone());
            }
        }
        Value::Object(o)
    }

    fn mark(&self) -> ReviewMark {
        let mut state = self.data.clone();
        state.insert("id", self.id.as_str());
        ReviewMark {
            key: self.id.clone(),
            kind: Source::Wording.as_str().to_owned(),
            cue: Some(self.cue),
            suggestion: Some(self.after().to_owned()),
            state: Some(Value::Object(state)),
        }
    }
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The marks of one cut: passage marks by identity, and wording
/// suggestions in the order they were made.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReviewState {
    pub passages: HashMap<String, Object>,
    pub suggestions: Vec<Suggestion>,
}

impl ReviewState {
    /// A cut's marks: those 1.1.1 kept in `transcript_state`
    /// (`passage_review`, `polish_proposals`), then the saved rows, which
    /// stand in front of them.
    #[must_use]
    pub fn from_parts(legacy: Option<&Value>, rows: &[ReviewRow], lines: &[ReviewLine]) -> Self {
        let mut state = Self::default();
        if let Some(legacy) = legacy {
            if let Some(marks) = legacy.get("passage_review").and_then(Value::as_object) {
                for (key, mark) in marks.iter() {
                    if let Some(mark) = mark.as_object() {
                        state.passages.insert(key.to_owned(), mark.clone());
                    }
                }
            }
            for proposal in legacy
                .get("polish_proposals")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(object) = proposal.as_object() else {
                    continue;
                };
                let Some(id) = object.get("id").and_then(Value::as_str) else {
                    continue;
                };
                // 1.1.1 names the line by its place; one out of range is
                // left out of the list, as 1.1.1 does.
                let cue = object
                    .get("cue")
                    .and_then(Value::as_i64)
                    .and_then(|i| usize::try_from(i).ok())
                    .and_then(|i| lines.get(i))
                    .map_or(-1, |line| line.cue);
                let mut data = object.clone();
                data.remove("cue");
                data.remove("id");
                state.suggestions.push(Suggestion {
                    id: id.to_owned(),
                    cue,
                    data,
                });
            }
        }
        for row in rows {
            let Some(object) = row.state.as_object() else {
                continue;
            };
            match row.kind.as_str() {
                "passage" => {
                    state.passages.insert(row.key.clone(), object.clone());
                }
                "wording" => {
                    let mut data = object.clone();
                    data.remove("id");
                    data.remove("cue");
                    state.put(Suggestion {
                        id: row.key.clone(),
                        cue: row.cue.unwrap_or(-1),
                        data,
                    });
                }
                _ => {}
            }
        }
        state
    }

    fn put(&mut self, suggestion: Suggestion) {
        match self.suggestions.iter_mut().find(|s| s.id == suggestion.id) {
            Some(slot) => *slot = suggestion,
            None => self.suggestions.push(suggestion),
        }
    }

    /// Applies saved marks here (the store is not touched). A mark with no
    /// state removes the item's mark.
    pub fn apply(&mut self, marks: &[ReviewMark]) {
        for mark in marks {
            match (
                mark.kind.as_str(),
                mark.state.as_ref().and_then(Value::as_object),
            ) {
                ("passage", Some(state)) => {
                    self.passages.insert(mark.key.clone(), state.clone());
                }
                ("passage", None) => {
                    self.passages.remove(&mark.key);
                }
                ("wording", Some(state)) => {
                    let mut data = state.clone();
                    data.remove("id");
                    self.put(Suggestion {
                        id: mark.key.clone(),
                        cue: mark.cue.unwrap_or(-1),
                        data,
                    });
                }
                ("wording", None) => self.suggestions.retain(|s| s.id != mark.key),
                _ => {}
            }
        }
    }

    /// The suggestions as 1.1.1 saves them (`polish_proposals`).
    #[must_use]
    pub fn legacy_suggestions(&self, lines: &[ReviewLine]) -> Vec<Value> {
        self.suggestions
            .iter()
            .filter_map(|s| {
                let index = lines.iter().position(|l| l.cue == s.cue)?;
                Some(s.to_legacy(index))
            })
            .collect()
    }
}

/// 1.1.1 `checkpoints.fingerprint` of a passage.
fn identity(line: &ReviewLine, kind: &str, label: &str) -> String {
    let mut o = Object::new();
    o.insert("start", line.start);
    o.insert("end", line.end);
    o.insert("text", line.text.as_str());
    o.insert("kind", kind);
    o.insert("label", label);
    // Only a NaN or infinite time could fail, and times never are.
    json::fingerprint(&Value::Object(o)).unwrap_or_default()
}

const UNCERTAIN: &str = "Uncertain";
const SCRIPTURE: &str = "Scripture";
const FLAGGED: &str = "Listener flagged";
const MARKER: &str = "Unclear recognition marker";

/// Whether a line has a recognition marker: 1.1.1's
/// `\[(?:inaudible|unclear|unintelligible)[^\]]*\]|\b(?:inaudible|unintelligible)\b`,
/// with any capitals.
#[must_use]
pub fn is_unclear(text: &str) -> bool {
    const BRACKETED: [&str; 3] = ["inaudible", "unclear", "unintelligible"];
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c != '[' {
            continue;
        }
        for word in BRACKETED {
            let len = word.chars().count();
            let Some(after) = chars.get(i + 1..i + 1 + len) else {
                continue;
            };
            if after
                .iter()
                .zip(word.chars())
                .all(|(&a, w)| align::fold(a) == w)
                && chars[i + 1 + len..].contains(&']')
            {
                return true;
            }
        }
    }
    ["inaudible", "unintelligible"]
        .iter()
        .any(|w| !Find::new(*w).find_in(text).is_empty())
}

/// The passages of the listening review, line by line (1.1.1
/// `passage_review.items`).
#[must_use]
pub fn passage_items(
    lines: &[ReviewLine],
    state: &ReviewState,
    find: FindReferences<'_>,
) -> Vec<PassageItem> {
    let mut out = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let mut found: Vec<(&'static str, String)> = find(&line.text)
            .into_iter()
            .map(|r| (SCRIPTURE, r.label))
            .collect();
        if is_unclear(&line.text) {
            found.push((UNCERTAIN, MARKER.to_owned()));
        }
        if state
            .passages
            .contains_key(&identity(line, UNCERTAIN, FLAGGED))
        {
            found.push((UNCERTAIN, FLAGGED.to_owned()));
        }
        for (kind, label) in found {
            let id = identity(line, kind, &label);
            out.push(PassageItem {
                saved: state.passages.get(&id).cloned(),
                id,
                kind,
                label,
                index,
                start: line.start,
                end: line.end,
                evidence: line.text.clone(),
            });
        }
    }
    out
}

/// 1.1.1 `polishing.source_digest`: the fingerprint of every line's times
/// and words. A suggestion can be used only while it is unchanged.
#[must_use]
pub fn source_digest(lines: &[ReviewLine]) -> String {
    let segments = lines
        .iter()
        .map(|l| {
            let mut o = Object::new();
            o.insert("start", l.start);
            o.insert("end", l.end);
            o.insert("text", l.text.as_str());
            Value::Object(o)
        })
        .collect();
    json::fingerprint(&Value::Array(segments)).unwrap_or_default()
}

/// The list in time order, each item marked once it is checked (1.1.1
/// `review_queue.passages`).
#[must_use]
pub fn items(
    lines: &[ReviewLine],
    state: &ReviewState,
    find: FindReferences<'_>,
) -> Vec<ReviewItem> {
    let mut out = Vec::new();
    for item in passage_items(lines, state, find) {
        // 1.1.1 finds the line again by its times and words: the first
        // that has them.
        let Some(index) = lines[..=item.index]
            .iter()
            .position(|l| l.start == item.start && l.end == item.end && l.text == item.evidence)
        else {
            continue;
        };
        out.push(ReviewItem {
            resolved: item.confirmed(),
            kind: if item.kind == UNCERTAIN {
                ItemKind::HardToHear
            } else {
                ItemKind::BibleReference
            },
            source: Source::Passage,
            label: item.label,
            cue: lines[index].cue,
            index,
            start: item.start,
            end: item.end,
            text: item.evidence,
            suggestion: None,
            blocked: Vec::new(),
            id: item.id,
        });
    }
    if !state.suggestions.is_empty() {
        let digest = source_digest(lines);
        for s in &state.suggestions {
            let Some(index) = lines.iter().position(|l| l.cue == s.cue) else {
                continue;
            };
            let status = s.status();
            if status == "superseded"
                || (status == "pending"
                    && s.data.get("source_digest").and_then(Value::as_str) != Some(&digest))
            {
                // Changed since: this suggestion can no longer be used.
                continue;
            }
            let line = &lines[index];
            out.push(ReviewItem {
                id: s.id.clone(),
                source: Source::Wording,
                kind: ItemKind::WordingSuggestion,
                label: "Tidier wording".to_owned(),
                index,
                cue: line.cue,
                start: line.start,
                end: line.end,
                text: s.before().to_owned(),
                suggestion: Some(s.after().to_owned()),
                resolved: status != "pending",
                blocked: s.blocked_terms(),
            });
        }
    }
    // Python's sort is stable, as is this one.
    out.sort_by(|a, b| {
        a.start
            .partial_cmp(&b.start)
            .unwrap_or(Ordering::Equal)
            .then(a.index.cmp(&b.index))
            .then(a.kind.name().cmp(b.kind.name()))
    });
    out
}

/// How many items are checked, and how many there are.
#[must_use]
pub fn progress(items: &[ReviewItem]) -> (usize, usize) {
    (items.iter().filter(|i| i.resolved).count(), items.len())
}

/// A Bible reference in a text, and whether it is in the service passage's
/// book ("Matches") or not ("Check").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BibleTag {
    pub label: String,
    /// Where it starts, in characters.
    pub offset: usize,
    pub matches: bool,
}

/// Python's `str.casefold()` for book names: simple folding, and `ß` as
/// `ss`.
fn casefold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == 'ß' || c == 'ẞ' {
            out.push_str("ss");
        } else {
            out.push(align::fold(c));
        }
    }
    out
}

/// 1.1.1 `review_queue.bible_tags`: each reference in `text`, and whether
/// its book is the service passage's book.
#[must_use]
pub fn bible_tags(text: &str, service_passage: &str, find: FindReferences<'_>) -> Vec<BibleTag> {
    let mut books: Vec<String> = find(service_passage)
        .into_iter()
        .map(|r| casefold(&r.book))
        .collect();
    if books.is_empty()
        && let Some(first) = service_passage
            .split(align::is_space)
            .find(|w| !w.is_empty())
    {
        books.push(casefold(first));
    }
    find(text)
        .into_iter()
        .map(|r| BibleTag {
            matches: books.contains(&casefold(&r.book)),
            label: r.label,
            offset: r.start,
        })
        .collect()
}

/// The words 1.1.1 never lets a wording suggestion change
/// (`polishing.PROTECTED`).
pub const PROTECTED: [&str; 24] = [
    "God",
    "Jesus",
    "Christ",
    "Holy Spirit",
    "Trinity",
    "salvation",
    "resurrection",
    "not",
    "never",
    "no",
    "faith",
    "grace",
    "sin",
    "atonement",
    "justification",
    "sanctification",
    "Father",
    "Son",
    "Spirit",
    "eternal",
    "heaven",
    "hell",
    "only",
    "alone",
];

/// 1.1.1 `\b\d+(?::\d+)?\b`: whole numbers and chapter-and-verse pairs.
/// Digits are Unicode numbers (Python counts decimal digits only; the
/// difference is digits such as superscripts).
fn numbers(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let digit = |i: usize| chars.get(i).is_some_and(|c| c.is_numeric());
    let boundary_after = |i: usize| chars.get(i).is_none_or(|&c| !align::is_word_char(c));
    let run_end = |mut i: usize| {
        while digit(i) {
            i += 1;
        }
        i
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !digit(i) || (i > 0 && align::is_word_char(chars[i - 1])) {
            i += 1;
            continue;
        }
        let j = run_end(i);
        let mut end = None;
        if chars.get(j) == Some(&':') && digit(j + 1) {
            let k = run_end(j + 1);
            if boundary_after(k) {
                end = Some(k);
            }
        }
        if end.is_none() && boundary_after(j) {
            end = Some(j);
        }
        match end {
            Some(e) => {
                out.push(chars[i..e].iter().collect());
                i = e;
            }
            None => i = j,
        }
    }
    out
}

/// 1.1.1 `polishing.protected_changes`: the protected words, and the Bible
/// references in `before`, whose count changes, and "Numeric wording" when
/// the numbers change.
#[must_use]
pub fn protected_changes(
    before: &str,
    after: &str,
    protected: &[String],
    find: FindReferences<'_>,
) -> Vec<String> {
    let mut terms: Vec<String> = protected.to_vec();
    // 1.1.1 adds each reference's words as found in the line.
    terms.extend(find(before).into_iter().map(|r| r.text));
    let count = |term: &str, text: &str| {
        Find {
            text: term.to_owned(),
            match_case: false,
            whole_word: false,
        }
        .find_in(text)
        .len()
    };
    let mut changed: Vec<String> = terms
        .into_iter()
        .filter(|t| !t.is_empty() && count(t, before) != count(t, after))
        .collect();
    if numbers(before) != numbers(after) {
        changed.push("Numeric wording".to_owned());
    }
    changed
}

/// What a person did to an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewAction {
    /// Keep the words as heard, or turn a wording suggestion down.
    Keep { id: String },
    /// Correct the line to `text`; or, for a wording suggestion, use it,
    /// which needs `listened` (the person ticked "I listened, and the new
    /// wording keeps the meaning").
    Change {
        id: String,
        text: Option<String>,
        listened: bool,
    },
    /// Mark a checked item as not checked, to check it again. A used
    /// suggestion goes back to waiting; the line's words stay as they are.
    Reopen { id: String },
    /// Flag a line as hard to hear.
    Flag { cue: i64 },
    /// Add a wording suggestion for a line (from the wording-suggestion
    /// feature).
    Suggest { cue: i64, after: String },
}

/// What an action saves: line edits and marks, as one undo step.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    pub changes: ChangeSet,
    pub marks: Vec<ReviewMark>,
    /// The item acted on (as it was), if any.
    pub item: Option<ReviewItem>,
}

fn passage_mark(key: String, cue: i64, confirmed: bool, note: &str, now: f64) -> ReviewMark {
    let mut state = Object::new();
    state.insert("confirmed", confirmed);
    // 1.1.1 keeps at most 2,000 characters of a note.
    state.insert("note", note.chars().take(2000).collect::<String>());
    state.insert("at", now);
    ReviewMark {
        key,
        kind: Source::Passage.as_str().to_owned(),
        cue: Some(cue),
        suggestion: None,
        state: Some(Value::Object(state)),
    }
}

/// Plans `action` on the lines and marks as they are. `now` is the time in
/// seconds since 1970, which 1.1.1 records with each mark; `new_id` names a
/// new suggestion.
///
/// # Errors
///
/// [`ReviewError`] when the item is gone, or the action is refused;
/// [`TranscriptError::NoSuchLine`] for a line that is not in the sermon.
pub fn plan(
    lines: &[ReviewLine],
    state: &ReviewState,
    find: FindReferences<'_>,
    action: &ReviewAction,
    now: f64,
    new_id: impl FnOnce() -> String,
) -> Result<Plan, TranscriptError> {
    let found = |id: &str| -> Result<ReviewItem, TranscriptError> {
        items(lines, state, find)
            .into_iter()
            .find(|i| i.id == id)
            .ok_or_else(|| ReviewError::Changed.into())
    };
    let suggestion = |id: &str| -> Result<&Suggestion, TranscriptError> {
        state
            .suggestions
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| ReviewError::Changed.into())
    };
    match action {
        ReviewAction::Keep { id } => {
            let item = found(id)?;
            let mark = match item.source {
                Source::Wording => {
                    let mut s = suggestion(id)?.clone();
                    s.data.insert("status", "rejected");
                    s.mark()
                }
                Source::Passage => {
                    passage_mark(item.id.clone(), item.cue, true, "Kept as heard", now)
                }
            };
            Ok(Plan {
                changes: ChangeSet::default(),
                marks: vec![mark],
                item: Some(item),
            })
        }
        ReviewAction::Change { id, text, listened } => {
            let item = found(id)?;
            match item.source {
                Source::Wording => approve(lines, state, &item, *listened, now).map(|marks| Plan {
                    changes: ChangeSet::default(),
                    marks,
                    item: Some(item),
                }),
                Source::Passage => {
                    let text = text.as_deref().unwrap_or("").trim_matches(align::is_space);
                    if text.is_empty() {
                        return Err(ReviewError::NoWords.into());
                    }
                    let line = &lines[item.index];
                    let mut changes = ChangeSet::default();
                    let mut after = lines.to_vec();
                    if line.text != text {
                        changes.edits.push(TextEdit {
                            cue: line.cue,
                            before: line.text.clone(),
                            after: text.to_owned(),
                        });
                        after[item.index].text = text.to_owned();
                    }
                    // The line's passages, now with its new words, are
                    // checked by the correction.
                    let marks = passage_items(&after, state, find)
                        .into_iter()
                        .filter(|p| p.start == item.start && p.end == item.end && !p.confirmed())
                        .map(|p| {
                            let cue = after[p.index].cue;
                            passage_mark(p.id, cue, true, "Corrected while checking", now)
                        })
                        .collect();
                    Ok(Plan {
                        changes,
                        marks,
                        item: Some(item),
                    })
                }
            }
        }
        ReviewAction::Reopen { id } => {
            let item = found(id)?;
            if !item.resolved {
                return Ok(Plan {
                    item: Some(item),
                    ..Plan::default()
                });
            }
            let mark = match item.source {
                Source::Wording => {
                    let mut s = suggestion(id)?.clone();
                    if s.data.get("source_digest").and_then(Value::as_str)
                        != Some(source_digest(lines).as_str())
                    {
                        return Err(ReviewError::Stale.into());
                    }
                    s.data.insert("status", "pending");
                    for key in ["faithfulness_confirmed", "approved_at", "approval_digest"] {
                        s.data.remove(key);
                    }
                    s.mark()
                }
                Source::Passage => passage_mark(item.id.clone(), item.cue, false, "", now),
            };
            Ok(Plan {
                changes: ChangeSet::default(),
                marks: vec![mark],
                item: Some(item),
            })
        }
        ReviewAction::Flag { cue } => {
            let line = lines
                .iter()
                .find(|l| l.cue == *cue)
                .ok_or(TranscriptError::NoSuchLine)?;
            Ok(Plan {
                changes: ChangeSet::default(),
                marks: vec![passage_mark(
                    identity(line, UNCERTAIN, FLAGGED),
                    line.cue,
                    false,
                    "",
                    now,
                )],
                item: None,
            })
        }
        ReviewAction::Suggest { cue, after } => {
            if after.trim_matches(align::is_space).is_empty() || after.chars().count() > 4000 {
                return Err(ReviewError::BadSuggestion.into());
            }
            let line = lines
                .iter()
                .find(|l| l.cue == *cue)
                .ok_or(TranscriptError::NoSuchLine)?;
            let protected: Vec<String> = PROTECTED.iter().map(|p| (*p).to_owned()).collect();
            let blocked = protected_changes(&line.text, after, &protected, find);
            let mut data = Object::new();
            data.insert("before", line.text.as_str());
            data.insert("after", after.as_str());
            data.insert("source_digest", source_digest(lines));
            data.insert(
                "protected",
                Value::Array(protected.iter().map(|p| Value::from(p.as_str())).collect()),
            );
            data.insert(
                "blocked_terms",
                Value::Array(blocked.iter().map(|b| Value::from(b.as_str())).collect()),
            );
            data.insert("status", "pending");
            data.insert("benchmark", Value::Object(Object::new()));
            data.insert("at", now);
            let s = Suggestion {
                id: new_id(),
                cue: line.cue,
                data,
            };
            Ok(Plan {
                changes: ChangeSet::default(),
                marks: vec![s.mark()],
                item: None,
            })
        }
    }
}

/// 1.1.1 `polishing.approve`: the suggestion becomes the line's Readable
/// wording, in place of any used before for that line.
fn approve(
    lines: &[ReviewLine],
    state: &ReviewState,
    item: &ReviewItem,
    listened: bool,
    now: f64,
) -> Result<Vec<ReviewMark>, TranscriptError> {
    let Some(s) = state.suggestions.iter().find(|s| s.id == item.id) else {
        return Err(ReviewError::Changed.into());
    };
    let digest = source_digest(lines);
    if s.data.get("source_digest").and_then(Value::as_str) != Some(digest.as_str()) {
        return Err(ReviewError::Stale.into());
    }
    let blocked = s.blocked_terms();
    if !blocked.is_empty() {
        return Err(ReviewError::Protected(blocked.join(", ")).into());
    }
    if !listened {
        return Err(ReviewError::NotListened.into());
    }
    let mut marks = Vec::new();
    for other in &state.suggestions {
        if other.cue == s.cue && other.status() == "approved" {
            let mut other = other.clone();
            other.data.insert("status", "superseded");
            marks.push(other.mark());
        }
    }
    let mut s = s.clone();
    s.data.insert("status", "approved");
    s.data.insert("faithfulness_confirmed", true);
    s.data.insert("approved_at", now);
    let mut bound = Object::new();
    bound.insert("cue", item.index);
    bound.insert("before", s.before());
    bound.insert("after", s.after());
    bound.insert("source_digest", digest.as_str());
    bound.insert(
        "protected",
        s.data
            .get("protected")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    );
    s.data.insert(
        "approval_digest",
        json::fingerprint(&Value::Object(bound)).unwrap_or_default(),
    );
    marks.push(s.mark());
    Ok(marks)
}

/// The Readable text with each used wording suggestion in place of its
/// line's words (1.1.1 `polishing.polished_text`). The lines keep their
/// words.
#[must_use]
pub fn polished_readable(lines: &[ReviewLine], state: &ReviewState) -> String {
    let digest = source_digest(lines);
    let mut texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    for s in &state.suggestions {
        if s.status() == "approved"
            && s.data.get("source_digest").and_then(Value::as_str) == Some(digest.as_str())
            && let Some(i) = lines.iter().position(|l| l.cue == s.cue)
        {
            texts[i] = s.after();
        }
    }
    let paras = paragraphs(
        lines
            .iter()
            .zip(texts)
            .map(|(l, t)| (seconds_ms(l.start), t)),
        PARAGRAPH_CHARS,
    );
    readable_text(&paras)
}

fn seconds_ms(seconds: f64) -> ss_core::Millis {
    ss_core::Millis::from_secs_f64(seconds).unwrap_or_default()
}

/// The list for a cut, with its progress.
#[derive(Debug, Clone, PartialEq)]
pub struct Passages {
    pub items: Vec<ReviewItem>,
    /// Checked, and how many there are.
    pub progress: (usize, usize),
}

impl Editor {
    /// The lines with their times as 1.1.1 stored them (whole milliseconds
    /// for lines made here).
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn review_lines(&self) -> Result<Vec<ReviewLine>, TranscriptError> {
        let exact: HashMap<i64, (f64, f64)> = self
            .reader
            .cue_seconds(self.cut)?
            .into_iter()
            .map(|(id, a, b)| (id, (a, b)))
            .collect();
        Ok(self
            .transcript
            .cues()
            .iter()
            .map(|c| {
                let (start, end) = exact
                    .get(&c.id)
                    .copied()
                    .unwrap_or((c.start.as_secs_f64(), c.end.as_secs_f64()));
                ReviewLine {
                    cue: c.id,
                    start,
                    end,
                    text: c.text.clone(),
                }
            })
            .collect())
    }

    /// The cut's marks: 1.1.1's kept marks with the saved rows in front.
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn review_state(&self, lines: &[ReviewLine]) -> Result<ReviewState, TranscriptError> {
        let legacy = self.reader.cut_legacy_state(self.cut)?;
        let rows = self.reader.review_items(self.cut)?;
        Ok(ReviewState::from_parts(legacy.as_ref(), &rows, lines))
    }

    /// Passages to check, in time order, with the progress.
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn passages(&self, find: FindReferences<'_>) -> Result<Passages, TranscriptError> {
        let lines = self.review_lines()?;
        let state = self.review_state(&lines)?;
        let items = items(&lines, &state, find);
        Ok(Passages {
            progress: progress(&items),
            items,
        })
    }

    /// The Readable text with each used wording suggestion in place
    /// ([`polished_readable`]).
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn polished_readable(&self) -> Result<String, TranscriptError> {
        let lines = self.review_lines()?;
        let state = self.review_state(&lines)?;
        Ok(polished_readable(&lines, &state))
    }

    /// Does `action` and saves it as one undo step. Returns the item acted
    /// on (as it was), if any.
    ///
    /// # Errors
    ///
    /// As [`plan`], and store errors; a refused save changes nothing.
    pub fn review(
        &mut self,
        store: &ss_store::Store,
        find: FindReferences<'_>,
        action: &ReviewAction,
    ) -> Result<Option<ReviewItem>, TranscriptError> {
        let lines = self.review_lines()?;
        let state = self.review_state(&lines)?;
        let now = now_seconds();
        let plan = plan(&lines, &state, find, action, now, ss_core::ids::new_hex_id)?;
        if plan.changes.is_empty() && plan.marks.is_empty() {
            return Ok(plan.item);
        }
        let edits = plan
            .changes
            .edits
            .iter()
            .map(|e| ss_store::CueEdit {
                cue: e.cue,
                before: Some(e.before.clone()),
                text: Some(e.after.clone()),
                times: None,
            })
            .collect();
        self.save(
            store,
            ss_store::Change::Review {
                cut: self.cut,
                kind: EditKind::Review.as_str().to_owned(),
                edits,
                marks: plan.marks,
            },
        )?;
        tracing::debug!(cut = self.cut, "passage checked");
        Ok(plan.item)
    }
}

/// Seconds since 1970, as 1.1.1's `time.time()`.
fn now_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_are_found_as_1_1_1_finds_them() {
        assert!(is_unclear("And then [inaudible] came."));
        assert!(is_unclear("[Unclear: two words] here"));
        assert!(is_unclear("it was INAUDIBLE"));
        assert!(!is_unclear("[unclear but never closed"));
        assert!(!is_unclear("the inaudibles"));
        assert!(!is_unclear("unclear on its own"));
    }

    #[test]
    fn numbers_follow_the_pattern() {
        assert_eq!(numbers("John 3:16 and 4"), ["3:16", "4"]);
        assert_eq!(numbers("3:16a and x12 and 7:"), ["3", "7"]);
        assert_eq!(numbers("12abc"), Vec::<String>::new());
    }
}
