//! Undo and Redo from the change log.
//!
//! Each saved edit is one undo step in the store (`edit_steps`), written
//! back from the log's before and after values. Steps are kept with the
//! lines, so they survive closing the app or a crash, and there is no limit
//! but the change log's own cap: a step whose log entries were compacted
//! away can no longer be undone. 1.1.1 kept 100 steps in memory and lost
//! them on closing.

use ss_store::{Change, Durability, Store};

use crate::TranscriptError;
use crate::model::{EditKind, Editor};

/// How many undo steps each sermon keeps; named versions are always kept
/// (owner, 2026-11-30).
pub const UNDO_STEPS: i64 = 1_000;

/// What Undo and Redo would do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UndoState {
    /// The kind of edit Undo would reverse, if any.
    pub undo: Option<EditKind>,
    /// The kind of edit Redo would make again, if any.
    pub redo: Option<EditKind>,
}

impl UndoState {
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.undo.is_some()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.redo.is_some()
    }
}

impl Editor {
    /// What Undo and Redo would do now. A step saved with a kind this build
    /// does not know reads as [`EditKind::Edit`].
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn undo_state(&self) -> Result<UndoState, TranscriptError> {
        let state = self.reader.history_state(self.cut)?;
        let kind = |k: &str| EditKind::parse(k).unwrap_or(EditKind::Edit);
        Ok(UndoState {
            undo: state.undo.map(|s| kind(&s.kind)),
            redo: state.redo.map(|s| kind(&s.kind)),
        })
    }

    /// Reverses the latest edit not yet undone. Returns the lines that
    /// changed (none when there is nothing to undo).
    ///
    /// # Errors
    ///
    /// Store errors; refused, with nothing changed, when a line it would
    /// write has changed since.
    pub fn undo(&mut self, store: &Store) -> Result<Vec<i64>, TranscriptError> {
        self.save(store, Change::UndoEdit { cut: self.cut })
    }

    /// Makes the earliest undone edit again. Returns the lines that changed.
    ///
    /// # Errors
    ///
    /// As [`Editor::undo`].
    pub fn redo(&mut self, store: &Store) -> Result<Vec<i64>, TranscriptError> {
        self.save(store, Change::RedoEdit { cut: self.cut })
    }

    /// Forgets the change log beyond each of the project's sermons' newest
    /// `steps` undo steps ([`UNDO_STEPS`] in the app), keeping everything
    /// named versions need. Returns whether anything could be dropped.
    /// Writes, so it never runs on the interface thread.
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn compact_history(&self, store: &Store, steps: i64) -> Result<bool, TranscriptError> {
        let project = self.reader.cut_project(self.cut)?;
        let Some(floor) = self.reader.undo_floor(&project, steps)? else {
            return Ok(false);
        };
        let latest = self.reader.latest_change(&project)?;
        store.apply(
            vec![Change::CompactChanges {
                project,
                keep: latest - floor + 1,
            }],
            Durability::Normal,
        )?;
        Ok(true)
    }
}
