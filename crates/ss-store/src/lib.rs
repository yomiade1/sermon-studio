//! SQLite schema version 3, migrations, row-level saves, change log and legacy import.
//!
//! Part of Sermon Studio. See `docs/PLAN.md`, sections 3.3 and 3.4.
//!
//! - [`Store`]: one library file. [`Store::open`] creates or opens it
//!   (refusing newer versions and backing up before a migration), starts
//!   the single writer thread, and [`Store::submit`] / [`Store::apply`]
//!   send it [`Change`]s that commit in batched transactions.
//! - [`Reader`]: read-only queries on their own connection, including the
//!   paged Library list ([`Reader::project_page`]) and the legacy manifest
//!   of a project ([`Reader::legacy_manifest`]).
//! - [`Reader::search`]: the Library for a filter, a sort order and search
//!   words, over titles, details and transcript lines ([`SearchQuery`]).
//! - [`Store::import_legacy`]: imports a 1.1.1 library from a copy, with a
//!   report written for volunteers ([`legacy::ImportReport`]).
//! - [`Reader::same_source`], [`Reader::recent_details`] and
//!   [`Change::AddProject`]: adding a new recording.
//! - [`hash`]: file identity and streaming SHA-256 for the hash cache.
//! - [`Change::EditCues`], [`Change::UndoEdit`], [`Change::RedoEdit`] and
//!   [`Change::SaveVersion`]: a person's edits as undo steps and named
//!   versions in the change log, read back with [`Reader::history_state`],
//!   [`Reader::versions`] and [`Reader::cue_changes`].
//! - [`Change::Review`]: marks made while checking passages, saved with the
//!   edits they go with as one undo step, read back with
//!   [`Reader::review_items`].
//! - [`Change::SetCutBounds`], [`Change::SetCutApproved`], [`Change::AddCut`],
//!   [`Change::RenameCut`], [`Change::DeleteCut`] and [`Change::MergeCutText`]:
//!   a recording's sections on the Boundaries page. Moving a boundary never
//!   discards a line: lines outside the bounds are hidden, not deleted.
//!
//! - [`Change::Speakers`]: who is speaking in a recording, saved row by row
//!   as one undo step on a sermon's history, read back with
//!   [`Reader::speakers`].
//!
//! Nothing here may run on the interface thread.
#![forbid(unsafe_code)]

mod cuts;
mod edits;
mod error;
mod flush;
pub mod hash;
pub mod legacy;
mod pipeline;
mod read;
mod review;
pub mod schema;
mod search;
mod sources;
mod speakers;
mod store;
mod vocabulary;
mod writer;

pub use cuts::{CutDetail, MAX_CUT_NAME, MIN_CUT_MS, MergeText};
pub use edits::{
    CueChange, CueEdit, CueValue, HistoryState, MAX_LIST_TERMS, MAX_TERM_CHARS, MAX_VERSION_NAME,
    NewLine, UndoStep, VOCABULARY_LISTS, VersionRow,
};
pub use error::{Result, StoreError};
pub use pipeline::{
    CutState, HashedFile, JobChoice, Line, NewCut, ProjectRecord, RecognisedCue, RecognisedWord,
    StoredWord,
};
pub use read::{
    ChangeRecord, Cue, CutSummary, MAX_PAGE, PageCursor, PageQuery, ProjectPage, ProjectSummary,
    Reader, RecoveryItem,
};
pub use review::{ReviewMark, ReviewRow};
pub use schema::SCHEMA_VERSION;
pub use search::{
    LINE_CHARS, LineMatch, LinePart, MAX_SEARCH_PAGE, SearchPage, SearchQuery, SearchRow, SortOrder,
};
pub use sources::{NewProject, RecentDetails, SourceFile, SourceMatch};
pub use speakers::{
    MAX_SPEAKER_NAME, SpeakerLabel, SpeakerRows, SpeakerTurn, SpeakerWrite, TurnValues,
};
pub use store::Store;
pub use vocabulary::{CorrectionRow, MAX_ADDED_WORDS, MAX_RULES, POLICIES, VocabularyRows};
pub use writer::{Applied, Change, Durability, Pending};
