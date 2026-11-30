//! Transcript editing model, cue alignment, review queue, vocabulary, speakers and versions.
//!
//! Part of Sermon Studio. See `docs/PLAN.md`, section 3.2, for what belongs here.
//!
//! - [`model`]: lines ([`Cue`]) with corrected and heard words, the
//!   Readable paragraphs (made when asked, never stored), and edits as
//!   [`ChangeSet`]s that touch only the lines they change and never their
//!   times. [`Transcript`] makes change sets in memory; [`Editor`] saves
//!   them row by row through the store and keeps in step with its change
//!   log.
//! - [`align`]: which words of an edit go to which line, by a word diff
//!   that is never quadratic, and find and replace as 1.1.1 does it.
//! - [`undo`]: Undo and Redo from the change log, kept across closing.
//! - [`versions`]: named versions, what changed since, and going back.
//! - [`earlier`]: the versions 1.1.1 kept, offered beside them.
//! - [`spelling`]: the spelling check, with the words people added.
//! - [`review`]: Passages to check (hard-to-hear lines, Bible references
//!   and wording suggestions), and their Keep, Change and Use the
//!   suggestion, each saved as an undo step.
//! - [`speakers`]: who is speaking. 1.1.1's guess (`cepstral-clusters-v1`)
//!   and the speakers, parts and preacher as changes on the sermon's undo
//!   history.
//! - [`vocabulary`]: Names and words: the word lists, corrections (Show
//!   what would change, Apply approved corrections and Undo last
//!   corrections) and the list file 1.1.1 imports and exports.
//! - [`cues`]: Edit lines and timings: join, split, add, remove and retime
//!   lines, each saved as an undo step.
//! - [`polish`]: Tidy paragraphs and the Readable text, and the optional
//!   local wording-suggestion feature (protected words, a verified local
//!   runner, never online).
//!
//! The editor's commands map onto [`Editor`]: [`Editor::edit_lines`] and
//! [`Editor::set_cue_text`] (apply an edit), [`Editor::replace_all`],
//! [`Editor::undo`], [`Editor::redo`], [`Editor::save_version`],
//! [`Editor::version_diff`], [`Editor::go_back`] and
//! [`Transcript::readable`]. Each that saves waits for the commit, so none
//! runs on the interface thread.
#![forbid(unsafe_code)]

pub mod align;
pub mod cues;
pub mod earlier;
pub mod model;
pub mod polish;
pub mod review;
pub mod speakers;
pub mod spelling;
pub mod undo;
pub mod versions;
pub mod vocabulary;

pub use align::Find;
pub use cues::{LinesDone, LinesError, LinesPlan};
pub use earlier::{OldVersion, OldVersionKind};
pub use model::{
    ChangeSet, Cue, EditKind, Editor, PARAGRAPH_CHARS, Paragraph, Readable, TextEdit, TimedWord,
    Transcript, Word, paragraphs, readable_text,
};
pub use review::{
    BibleTag, FindReferences, ItemKind, PassageItem, Passages, Reference, ReviewAction,
    ReviewError, ReviewItem, ReviewLine, ReviewState, Source, Suggestion,
};
pub use speakers::{Diarizer, Guess, GuessTurn, Speakers, SpeakersError, TurnEdit};
pub use spelling::{Misspelt, Speller};
pub use undo::{UNDO_STEPS, UndoState};
pub use versions::{DiffPart, LineDiff, LineState, Version};
pub use vocabulary::{Policy, Profile, Rule, RuleChanges, VocabularyError};

/// What can go wrong editing a transcript. Messages are written for
/// volunteers.
#[derive(Debug, thiserror::Error)]
pub enum TranscriptError {
    /// Reading or saving failed, or the save was refused.
    #[error(transparent)]
    Store(#[from] ss_store::StoreError),
    /// An edit named a line that is not in this sermon.
    #[error("That line is not in this sermon. Open the sermon again and try again.")]
    NoSuchLine,
    /// A version that is not in this sermon.
    #[error("That version is not in this sermon.")]
    NoSuchVersion,
    /// Replace all with nothing to find.
    #[error("Type the words to find.")]
    EmptyFind,
    /// The spelling dictionaries could not be read.
    #[error("Spelling cannot be checked: the dictionary could not be read.")]
    NoSpelling,
    /// Checking a passage was refused.
    #[error(transparent)]
    Review(#[from] review::ReviewError),
    /// Names and words refused a list or a correction.
    #[error(transparent)]
    Vocabulary(#[from] vocabulary::VocabularyError),
    /// A change of the lines was refused.
    #[error(transparent)]
    Lines(#[from] cues::LinesError),
    /// A wording suggestion could not be made.
    #[error(transparent)]
    Polish(#[from] polish::PolishError),
}
