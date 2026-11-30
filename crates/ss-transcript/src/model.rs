//! A sermon's lines (cues) and words, the Readable paragraphs, and edits.
//!
//! Each line has the words as corrected (`text`) and as first heard
//! (`heard`, never changed), and fixed start and end times. An edit is a
//! [`ChangeSet`]: new words for the lines it touches, and nothing else, so
//! no edit can move a line's times. [`Transcript`] makes change sets
//! without touching the store; [`Editor`] saves them row by row through
//! the store's writer and keeps its copy in step with the change log.

use std::collections::HashMap;
use std::ops::Range;

use ss_core::Millis;
use ss_store::{Change, CueEdit, CueValue, Durability, Reader, Store, StoredWord};

use crate::TranscriptError;
use crate::align::{self, Find};

/// 1.1.1's paragraph size (`exporters.PARAGRAPH_CHARS`): a paragraph ends at
/// the first line that brings it to this many characters.
pub const PARAGRAPH_CHARS: usize = 500;

/// How long typing in the same lines keeps joining one undo step.
pub const TYPING_MERGE_MS: i64 = 2_000;

/// A recognised word: its time and the words as heard.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub start: Millis,
    pub end: Millis,
    pub heard: String,
    pub probability: Option<f64>,
}

/// One line of the transcript.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    /// The store's id for the line (`cues.id`).
    pub id: i64,
    pub start: Millis,
    pub end: Millis,
    /// The words as corrected. For recognised text this keeps the
    /// recogniser's leading space, as 1.1.1 does.
    pub text: String,
    /// The words as first heard, when known. Never changed by an edit.
    pub heard: Option<String>,
    /// The recognised words with their times, as heard.
    pub words: Vec<Word>,
    pub human_edited: bool,
    pub checked: bool,
}

/// A word of a line's corrected text, with a time where it matches a
/// heard word.
#[derive(Debug, Clone, PartialEq)]
pub struct TimedWord {
    /// Where the word is in [`Cue::text`], in bytes.
    pub range: Range<usize>,
    /// The heard word it matches (an index into [`Cue::words`]).
    pub heard: Option<usize>,
    /// When it was said, if it matches a heard word.
    pub start: Option<Millis>,
    pub end: Option<Millis>,
    /// Where to start playing for it: its own start, else the start of the
    /// nearest earlier matched word, else the line's start.
    pub play_from: Millis,
}

/// How words are compared with heard words: by letters and digits, any
/// capitals; a word with neither (a dash) by itself.
fn word_key(word: &str) -> String {
    let key: String = word
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if key.is_empty() { word.to_owned() } else { key }
}

impl Cue {
    /// The line as shown: the words without white space at either end.
    #[must_use]
    pub fn display_text(&self) -> &str {
        self.text.trim_matches(align::is_space)
    }

    /// The corrected words, each matched to a heard word where the
    /// correction kept it, so the spoken word can be shown and played. Times
    /// come only from heard words; none is made up.
    #[must_use]
    pub fn timed_words(&self) -> Vec<TimedWord> {
        let ranges = align::word_ranges(&self.text);
        let mut ids: HashMap<String, u32> = HashMap::new();
        let mut id = |w: &str| -> u32 {
            let next = u32::try_from(ids.len()).unwrap_or(u32::MAX);
            *ids.entry(word_key(w)).or_insert(next)
        };
        let corrected: Vec<u32> = ranges.iter().map(|r| id(&self.text[r.clone()])).collect();
        let heard: Vec<u32> = self.words.iter().map(|w| id(w.heard.trim())).collect();
        let mut matched = vec![None; ranges.len()];
        for (h, c) in align::matches(&heard, &corrected) {
            matched[c] = Some(h);
        }
        let mut play_from = self.start;
        ranges
            .into_iter()
            .zip(matched)
            .map(|(range, heard)| {
                let word = heard.and_then(|h| self.words.get(h));
                if let Some(w) = word {
                    play_from = w.start;
                }
                TimedWord {
                    range,
                    heard,
                    start: word.map(|w| w.start),
                    end: word.map(|w| w.end),
                    play_from,
                }
            })
            .collect()
    }
}

/// A Readable paragraph: lines joined until about [`PARAGRAPH_CHARS`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paragraph {
    pub text: String,
    /// The start of its first line.
    pub start: Millis,
    /// The lines it holds (indexes into the transcript's lines).
    pub cues: Range<usize>,
}

/// 1.1.1 `exporters.paragraphs_from_segments`: each line's words (cleaned)
/// joined with spaces, a paragraph ending once it reaches `limit`
/// characters; lines with no words are skipped.
#[must_use]
pub fn paragraphs<'a>(
    lines: impl IntoIterator<Item = (Millis, &'a str)>,
    limit: usize,
) -> Vec<Paragraph> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut chars = 0usize;
    let mut first: Option<(usize, Millis)> = None;
    let mut last = 0usize;
    for (index, (start, text)) in lines.into_iter().enumerate() {
        let sentence = align::clean(text);
        if sentence.is_empty() {
            continue;
        }
        if first.is_none() {
            first = Some((index, start));
        } else {
            current.push(' ');
            chars += 1;
        }
        chars += sentence.chars().count();
        current.push_str(&sentence);
        last = index;
        if chars >= limit
            && let Some((from, start)) = first.take()
        {
            out.push(Paragraph {
                text: std::mem::take(&mut current),
                start,
                cues: from..index + 1,
            });
            chars = 0;
        }
    }
    if let Some((from, start)) = first {
        out.push(Paragraph {
            text: current,
            start,
            cues: from..last + 1,
        });
    }
    out
}

/// 1.1.1 `exporters.readable_text`: paragraphs separated by blank lines.
#[must_use]
pub fn readable_text(paragraphs: &[Paragraph]) -> String {
    let parts: Vec<&str> = paragraphs
        .iter()
        .map(|p| p.text.trim_matches(align::is_space))
        .filter(|t| !t.is_empty())
        .collect();
    parts.join("\n\n")
}

/// The Readable view, made from the lines whenever it is asked for (it is
/// never stored).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readable {
    pub paragraphs: Vec<Paragraph>,
    pub text: String,
}

/// New words for one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub cue: i64,
    /// The words the edit was made from; the save is refused if the line
    /// no longer has them.
    pub before: String,
    pub after: String,
}

/// An edit: new words for the lines it touches, and only those. It holds
/// no times, so it cannot move a line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChangeSet {
    pub edits: Vec<TextEdit>,
}

impl ChangeSet {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    /// The lines it changes.
    #[must_use]
    pub fn cues(&self) -> Vec<i64> {
        self.edits.iter().map(|e| e.cue).collect()
    }
}

/// What kind of edit, for undo steps ("Undo typing").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKind {
    /// Typing in the lines: steps within [`TYPING_MERGE_MS`] join.
    Typing,
    /// A cut, paste or other edit over several lines.
    Edit,
    /// Replace all.
    ReplaceAll,
    /// Going back to a named version.
    GoBack,
    /// Checking a passage: Keep, Change, Use the suggestion.
    Review,
    /// Who is speaking: speakers, parts, the preacher or a guess.
    Speakers,
    /// Apply approved corrections (Names and words).
    Corrections,
    /// Edit lines and timings: join, split, add, remove or retime lines.
    Lines,
    /// Tidy paragraphs: the Readable paragraphs made again from the lines.
    Tidy,
}

impl EditKind {
    /// The name kept with the undo step.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Typing => "typing",
            Self::Edit => "edit",
            Self::ReplaceAll => "replace",
            Self::GoBack => "restore",
            Self::Review => "review",
            Self::Speakers => "speakers",
            Self::Corrections => "corrections",
            Self::Lines => "lines",
            Self::Tidy => "tidy",
        }
    }

    /// The kind an undo step was saved with.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::Typing,
            Self::Edit,
            Self::ReplaceAll,
            Self::GoBack,
            Self::Review,
            Self::Speakers,
            Self::Corrections,
            Self::Lines,
            Self::Tidy,
        ]
        .into_iter()
        .find(|k| k.as_str() == text)
    }

    fn merge_ms(self) -> i64 {
        match self {
            Self::Typing => TYPING_MERGE_MS,
            _ => 0,
        }
    }
}

/// One sermon's lines in memory, and the edits made from them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Transcript {
    cues: Vec<Cue>,
    index: HashMap<i64, usize>,
}

impl Transcript {
    /// A transcript of `cues`, in order.
    #[must_use]
    pub fn new(cues: Vec<Cue>) -> Self {
        let index = cues.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
        Self { cues, index }
    }

    #[must_use]
    pub fn cues(&self) -> &[Cue] {
        &self.cues
    }

    /// The line with this id.
    #[must_use]
    pub fn cue(&self, id: i64) -> Option<&Cue> {
        self.index.get(&id).map(|&i| &self.cues[i])
    }

    /// Where the line with this id is.
    #[must_use]
    pub fn position(&self, id: i64) -> Option<usize> {
        self.index.get(&id).copied()
    }

    /// The Readable paragraphs and text.
    #[must_use]
    pub fn readable(&self) -> Readable {
        let paragraphs = paragraphs(
            self.cues.iter().map(|c| (c.start, c.text.as_str())),
            PARAGRAPH_CHARS,
        );
        let text = readable_text(&paragraphs);
        Readable { paragraphs, text }
    }

    fn edit_of(&self, position: usize, after: String) -> Option<TextEdit> {
        let cue = &self.cues[position];
        (cue.text != after).then(|| TextEdit {
            cue: cue.id,
            before: cue.text.clone(),
            after,
        })
    }

    /// New words for one line. Empty when they are its words already.
    ///
    /// # Errors
    ///
    /// [`TranscriptError::NoSuchLine`].
    pub fn set_cue_text(&self, cue: i64, text: &str) -> Result<ChangeSet, TranscriptError> {
        let position = self.position(cue).ok_or(TranscriptError::NoSuchLine)?;
        Ok(ChangeSet {
            edits: self
                .edit_of(position, text.to_owned())
                .into_iter()
                .collect(),
        })
    }

    /// An edit of the lines `first` to `last` (inclusive) as shown, one to
    /// a line without white space at the ends ([`Cue::display_text`]), into
    /// `new_text`. A line left as shown keeps its text exactly. If the
    /// number of lines changed (lines joined or split), each word goes to
    /// the line it came from ([`align::distribute`]).
    ///
    /// # Errors
    ///
    /// [`TranscriptError::NoSuchLine`] if a line is missing or `last` comes
    /// before `first`.
    pub fn edit_lines(
        &self,
        first: i64,
        last: i64,
        new_text: &str,
    ) -> Result<ChangeSet, TranscriptError> {
        let (Some(a), Some(b)) = (self.position(first), self.position(last)) else {
            return Err(TranscriptError::NoSuchLine);
        };
        if b < a {
            return Err(TranscriptError::NoSuchLine);
        }
        let range = a..b + 1;
        let shown: Vec<&str> = self.cues[range.clone()]
            .iter()
            .map(Cue::display_text)
            .collect();
        let edits = align::distribute(&shown, new_text, true)
            .into_iter()
            .zip(range)
            .filter_map(|(after, position)| after.and_then(|t| self.edit_of(position, t)))
            .collect();
        Ok(ChangeSet { edits })
    }

    /// Every match of `find` in every line replaced with `with`, and how
    /// many were replaced. A match never spans two lines.
    #[must_use]
    pub fn replace_all(&self, find: &Find, with: &str) -> (ChangeSet, usize) {
        let mut count = 0;
        let edits = self
            .cues
            .iter()
            .enumerate()
            .filter_map(|(position, cue)| {
                let (after, n) = find.replace_in(&cue.text, with);
                count += n;
                if n == 0 {
                    None
                } else {
                    self.edit_of(position, after)
                }
            })
            .collect();
        (ChangeSet { edits }, count)
    }

    /// A whole-transcript draft (1.1.1 `raw_text` of an edited sermon)
    /// mapped onto the lines, as 1.1.1 `synchronize_cut_text` does when a
    /// sermon is opened. Only lines whose words differ change; when the
    /// draft has the lines' words, nothing changes at all (1.1.1 cleaned
    /// every line here: `docs/STATUS.md`, P1-02).
    #[must_use]
    pub fn reconcile_draft(&self, draft: &str) -> ChangeSet {
        let same = self
            .cues
            .iter()
            .flat_map(|c| align::words(&c.text))
            .eq(align::words(draft));
        if same || self.cues.is_empty() {
            return ChangeSet::default();
        }
        let old: Vec<&str> = self.cues.iter().map(|c| c.text.as_str()).collect();
        let edits = align::distribute(&old, draft, false)
            .into_iter()
            .enumerate()
            .filter_map(|(position, after)| after.and_then(|t| self.edit_of(position, t)))
            .collect();
        ChangeSet { edits }
    }

    /// Applies a change set here only (the store is not touched). Edits of
    /// lines not in the transcript are skipped.
    pub fn apply(&mut self, changes: &ChangeSet) {
        for edit in &changes.edits {
            if let Some(&i) = self.index.get(&edit.cue) {
                self.cues[i].text.clone_from(&edit.after);
                self.cues[i].human_edited = true;
            }
        }
    }

    /// Sets a line's words or times from the change log. A line removed or
    /// brought back cannot be set here: the caller reads the lines again.
    pub(crate) fn set_value(&mut self, cue: i64, value: &CueValue) -> bool {
        let Some(&i) = self.index.get(&cue) else {
            return false;
        };
        let line = &mut self.cues[i];
        match value {
            CueValue::Removed(_) => return false,
            CueValue::Text(text) => {
                line.text.clone_from(text);
                line.human_edited = true;
            }
            CueValue::Times(start, end) => {
                line.start = Millis::from_millis(*start);
                line.end = Millis::from_millis(*end);
            }
        }
        true
    }
}

/// A sermon open for editing: its lines in memory, saved row by row
/// through the store's writer. Every method that saves waits for the
/// commit, so none may run on the interface thread.
#[derive(Debug)]
pub struct Editor {
    pub(crate) reader: Reader,
    pub(crate) cut: i64,
    pub(crate) transcript: Transcript,
    /// Lines a person removed (Edit lines and timings), kept hidden.
    pub(crate) removed: Vec<Cue>,
    /// Every line's id, shown or removed, in order.
    pub(crate) order: Vec<i64>,
    /// How many times the lines were read again because lines were added,
    /// removed or brought back.
    pub(crate) shape: u64,
    /// The newest change-log position the lines reflect.
    pub(crate) seen: i64,
}

/// A cut's lines as read from the store: those shown, those removed, and
/// every id in order.
struct Loaded {
    shown: Vec<Cue>,
    removed: Vec<Cue>,
    order: Vec<i64>,
}

/// Reads a cut's lines and their words. A line that a person added, or
/// that has a removed line within its times (lines joined or split), also
/// gets the recognised words of other lines said within its times, so its
/// words can still be shown and played; none is moved in the store.
fn load(reader: &Reader, cut: i64) -> Result<Loaded, TranscriptError> {
    let mut words: HashMap<i64, Vec<Word>> = HashMap::new();
    for (cue, w) in reader.cut_words(cut)? {
        words.entry(cue).or_default().push(word_of(w));
    }
    let rows = reader.cues_with_removed(cut)?;
    let removed_spans: Vec<(i64, Millis, Millis)> = rows
        .iter()
        .filter(|(_, removed)| *removed)
        .map(|(c, _)| {
            (
                c.id,
                Millis::from_millis(c.start_ms),
                Millis::from_millis(c.end_ms),
            )
        })
        .collect();
    let all_words: Vec<(i64, Word)> = if removed_spans.is_empty()
        && rows
            .iter()
            .all(|(c, _)| c.heard_text.is_some() || !c.human_edited)
    {
        Vec::new()
    } else {
        words
            .iter()
            .flat_map(|(&cue, ws)| ws.iter().map(move |w| (cue, w.clone())))
            .collect()
    };
    let mut out = Loaded {
        shown: Vec::new(),
        removed: Vec::new(),
        order: Vec::with_capacity(rows.len()),
    };
    for (c, removed) in rows {
        let start = Millis::from_millis(c.start_ms);
        let end = Millis::from_millis(c.end_ms);
        let mut own = words.remove(&c.id).unwrap_or_default();
        let reshaped = !removed
            && ((c.heard_text.is_none() && c.human_edited)
                || removed_spans
                    .iter()
                    .any(|&(id, a, b)| id != c.id && a < end && b > start));
        if reshaped {
            let mut borrowed: Vec<Word> = all_words
                .iter()
                .filter(|(cue, w)| *cue != c.id && w.start >= start && w.start < end)
                .map(|(_, w)| w.clone())
                .collect();
            if !borrowed.is_empty() {
                own.append(&mut borrowed);
                own.sort_by_key(|w| (w.start, w.end));
                own.dedup();
            }
        }
        out.order.push(c.id);
        let cue = Cue {
            words: own,
            id: c.id,
            start,
            end,
            text: c.text,
            heard: c.heard_text,
            human_edited: c.human_edited,
            checked: c.checked,
        };
        if removed {
            out.removed.push(cue);
        } else {
            out.shown.push(cue);
        }
    }
    Ok(out)
}

impl Editor {
    /// Opens a cut (`cuts.key`) of the store for editing.
    ///
    /// # Errors
    ///
    /// Store errors, or [`ss_store::StoreError::NotFound`] for no such cut.
    pub fn open(store: &Store, cut: i64) -> Result<Self, TranscriptError> {
        let reader = store.reader()?;
        let project = reader.cut_project(cut)?;
        let seen = reader.latest_change(&project)?;
        let loaded = load(&reader, cut)?;
        tracing::debug!(cut, "transcript opened");
        Ok(Self {
            reader,
            cut,
            transcript: Transcript::new(loaded.shown),
            removed: loaded.removed,
            order: loaded.order,
            shape: 0,
            seen,
        })
    }

    /// How many times lines were added, removed or brought back since the
    /// sermon was opened here. When it changes, every line's place may have
    /// changed: show the lines afresh.
    #[must_use]
    pub fn shape(&self) -> u64 {
        self.shape
    }

    /// Lines a person removed, kept hidden, in order.
    #[must_use]
    pub fn removed(&self) -> &[Cue] {
        &self.removed
    }

    /// Reads every line again.
    fn reload(&mut self) -> Result<(), TranscriptError> {
        let loaded = load(&self.reader, self.cut)?;
        self.transcript = Transcript::new(loaded.shown);
        self.removed = loaded.removed;
        self.order = loaded.order;
        self.shape += 1;
        Ok(())
    }

    /// The cut (`cuts.key`).
    #[must_use]
    pub fn cut(&self) -> i64 {
        self.cut
    }

    /// The lines as saved.
    #[must_use]
    pub fn transcript(&self) -> &Transcript {
        &self.transcript
    }

    /// Saves an edit as one undo step of `kind`, and returns the lines that
    /// changed. Nothing is saved for an empty change set.
    ///
    /// # Errors
    ///
    /// Store errors; a refused save changes nothing (a line that changed
    /// since the edit was made is refused).
    pub fn apply(
        &mut self,
        store: &Store,
        changes: &ChangeSet,
        kind: EditKind,
    ) -> Result<Vec<i64>, TranscriptError> {
        if changes.is_empty() {
            return Ok(Vec::new());
        }
        let edits = changes
            .edits
            .iter()
            .map(|e| CueEdit {
                cue: e.cue,
                before: Some(e.before.clone()),
                text: Some(e.after.clone()),
                times: None,
            })
            .collect();
        self.save(
            store,
            Change::EditCues {
                cut: self.cut,
                kind: kind.as_str().to_owned(),
                merge_ms: kind.merge_ms(),
                edits,
            },
        )
    }

    /// Sends one change and brings the lines up to date with the log.
    pub(crate) fn save(
        &mut self,
        store: &Store,
        change: Change,
    ) -> Result<Vec<i64>, TranscriptError> {
        store.apply(vec![change], Durability::Normal)?;
        self.refresh()
    }

    /// New words for one line, saved as typing.
    ///
    /// # Errors
    ///
    /// As [`Transcript::set_cue_text`] and [`Editor::apply`].
    pub fn set_cue_text(
        &mut self,
        store: &Store,
        cue: i64,
        text: &str,
    ) -> Result<Vec<i64>, TranscriptError> {
        let changes = self.transcript.set_cue_text(cue, text)?;
        self.apply(store, &changes, EditKind::Typing)
    }

    /// [`Transcript::edit_lines`], saved as typing when it stays in one
    /// line.
    ///
    /// # Errors
    ///
    /// As [`Transcript::edit_lines`] and [`Editor::apply`].
    pub fn edit_lines(
        &mut self,
        store: &Store,
        first: i64,
        last: i64,
        new_text: &str,
    ) -> Result<Vec<i64>, TranscriptError> {
        let changes = self.transcript.edit_lines(first, last, new_text)?;
        let kind = if first == last {
            EditKind::Typing
        } else {
            EditKind::Edit
        };
        self.apply(store, &changes, kind)
    }

    /// Replace all, saved as one undo step. Returns how many were replaced
    /// and the lines that changed.
    ///
    /// # Errors
    ///
    /// [`TranscriptError::EmptyFind`], or as [`Editor::apply`].
    pub fn replace_all(
        &mut self,
        store: &Store,
        find: &Find,
        with: &str,
    ) -> Result<(usize, Vec<i64>), TranscriptError> {
        if find.text.is_empty() {
            return Err(TranscriptError::EmptyFind);
        }
        let (changes, count) = self.transcript.replace_all(find, with);
        let cues = self.apply(store, &changes, EditKind::ReplaceAll)?;
        tracing::debug!(cut = self.cut, count, lines = cues.len(), "replaced all");
        Ok((count, cues))
    }

    /// Brings the lines up to date with the change log (after another
    /// window or command changed them) and returns those that changed, in
    /// order.
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn refresh(&mut self) -> Result<Vec<i64>, TranscriptError> {
        // Read the position first: anything saved after it is still in
        // the changes read next.
        let project = self.reader.cut_project(self.cut)?;
        let latest = self.reader.latest_change(&project)?;
        let mut changed = Vec::new();
        let mut reshaped = false;
        for change in self.reader.cue_changes(self.cut, self.seen)? {
            self.seen = self.seen.max(change.seq);
            if matches!(change.after, CueValue::Removed(_)) {
                reshaped = true;
            } else if !self.transcript.set_value(change.cue, &change.after)
                && self.order.contains(&change.cue)
            {
                // A removed line changed (going back to a version).
                reshaped = true;
            }
            if !changed.contains(&change.cue) {
                changed.push(change.cue);
            }
        }
        // Logged changes of other kinds (a version's name) move the
        // position too.
        self.seen = self.seen.max(latest);
        if reshaped {
            self.reload()?;
        }
        changed.retain(|&cue| self.transcript.position(cue).is_some());
        changed.sort_by_key(|&cue| self.transcript.position(cue));
        Ok(changed)
    }
}

fn word_of(w: StoredWord) -> Word {
    Word {
        start: Millis::from_millis(w.start_ms),
        end: Millis::from_millis(w.end_ms),
        heard: w.text,
        probability: w.probability,
    }
}
