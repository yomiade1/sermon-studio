//! Named versions: a name for the transcript as it is, what changed since,
//! and going back to it.
//!
//! A version is a change-log position. The transcript as it was is the
//! lines now with every later change of their words and times written back,
//! newest first. Going back is an ordinary edit (one undo step), so it can
//! itself be undone. 1.1.1 kept a full copy of the transcript in each
//! version instead.

use ss_core::Millis;
use ss_store::{Change, CueEdit, CueValue, Store, VersionRow};

use crate::TranscriptError;
use crate::align;
use crate::model::{Cue, EditKind, Editor};

/// A named version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub id: i64,
    pub name: String,
    pub created_at_ms: i64,
}

impl From<VersionRow> for Version {
    fn from(row: VersionRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            created_at_ms: row.created_at_ms,
        }
    }
}

/// A line's words and times at some point, and whether it was removed
/// (Edit lines and timings).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineState {
    pub text: String,
    pub start: Millis,
    pub end: Millis,
    pub removed: bool,
}

impl From<&Cue> for LineState {
    fn from(cue: &Cue) -> Self {
        Self {
            text: cue.text.clone(),
            start: cue.start,
            end: cue.end,
            removed: false,
        }
    }
}

/// A piece of a word-by-word comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffPart {
    /// Words in both.
    Same(String),
    /// Words only in the version.
    Removed(String),
    /// Words only in the transcript now.
    Added(String),
}

/// One line that differs between a version and now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineDiff {
    pub cue: i64,
    pub version: LineState,
    pub now: LineState,
    /// The words, compared.
    pub words: Vec<DiffPart>,
}

/// Compares two texts word by word.
#[must_use]
pub fn word_diff(before: &str, after: &str) -> Vec<DiffPart> {
    let a: Vec<&str> = align::words(before).collect();
    let b: Vec<&str> = align::words(after).collect();
    let mut out: Vec<DiffPart> = Vec::new();
    let mut push = |part: DiffPart| {
        let (text, joined) = match (out.last_mut(), &part) {
            (Some(DiffPart::Same(t)), DiffPart::Same(n))
            | (Some(DiffPart::Removed(t)), DiffPart::Removed(n))
            | (Some(DiffPart::Added(t)), DiffPart::Added(n)) => (Some(t), n.clone()),
            _ => (None, String::new()),
        };
        match text {
            Some(t) => {
                t.push(' ');
                t.push_str(&joined);
            }
            None => out.push(part),
        }
    };
    let (mut i, mut j) = (0, 0);
    let pairs = align::matches(&a, &b);
    for (pi, pj) in pairs.into_iter().chain(std::iter::once((a.len(), b.len()))) {
        for w in &a[i..pi] {
            push(DiffPart::Removed((*w).to_owned()));
        }
        for w in &b[j..pj] {
            push(DiffPart::Added((*w).to_owned()));
        }
        if pi < a.len() {
            push(DiffPart::Same(a[pi].to_owned()));
        }
        i = pi + 1;
        j = pj + 1;
    }
    out
}

impl Editor {
    /// The sermon's named versions, oldest first.
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn versions(&self) -> Result<Vec<Version>, TranscriptError> {
        Ok(self
            .reader
            .versions(self.cut)?
            .into_iter()
            .map(Version::from)
            .collect())
    }

    /// Names the transcript as it is now. The sermon then counts as edited,
    /// so new recognition never replaces it.
    ///
    /// # Errors
    ///
    /// Refused for an empty name or one over 200 characters; store errors.
    pub fn save_version(&mut self, store: &Store, name: &str) -> Result<Version, TranscriptError> {
        self.save(
            store,
            Change::SaveVersion {
                cut: self.cut,
                name: name.to_owned(),
            },
        )?;
        self.versions()?.pop().ok_or(TranscriptError::NoSuchVersion)
    }

    /// Deletes a named version (the transcript does not change).
    /// [`Editor::restore_version`] brings it back.
    ///
    /// # Errors
    ///
    /// [`TranscriptError::NoSuchVersion`]; store errors.
    pub fn delete_version(&mut self, store: &Store, version: i64) -> Result<(), TranscriptError> {
        self.row(version)?;
        store.apply(
            vec![Change::DeleteVersion { version }],
            ss_store::Durability::Normal,
        )?;
        Ok(())
    }

    /// Brings back a named version deleted from this sermon (Undo), as it
    /// was.
    ///
    /// # Errors
    ///
    /// [`TranscriptError::NoSuchVersion`] if it is not a deleted version of
    /// this sermon; refused once the history it needs was trimmed; store
    /// errors.
    pub fn restore_version(&mut self, store: &Store, version: i64) -> Result<(), TranscriptError> {
        if self.row(version).is_ok() {
            return Ok(());
        }
        // Only a version of this sermon: the store checks it was deleted.
        let project = self.reader.cut_project(self.cut)?;
        let mine = self
            .reader
            .version_cut(version)?
            .is_some_and(|(p, c)| p == project && c == Some(self.cut));
        if !mine {
            return Err(TranscriptError::NoSuchVersion);
        }
        store
            .apply(
                vec![Change::RestoreVersion { version }],
                ss_store::Durability::Normal,
            )
            .map_err(|e| match e {
                ss_store::StoreError::NotFound { .. } => TranscriptError::NoSuchVersion,
                other => other.into(),
            })?;
        Ok(())
    }

    fn row(&self, version: i64) -> Result<VersionRow, TranscriptError> {
        self.reader
            .versions(self.cut)?
            .into_iter()
            .find(|v| v.id == version)
            .ok_or(TranscriptError::NoSuchVersion)
    }

    /// Every line now, those a person removed too, in order.
    #[must_use]
    pub fn lines_now(&self) -> Vec<(i64, LineState)> {
        self.order
            .iter()
            .filter_map(|&id| {
                if let Some(c) = self.transcript.cue(id) {
                    return Some((id, LineState::from(c)));
                }
                self.removed.iter().find(|c| c.id == id).map(|c| {
                    (
                        id,
                        LineState {
                            removed: true,
                            ..LineState::from(c)
                        },
                    )
                })
            })
            .collect()
    }

    /// `shown` (the lines now shown, in order, as at some point) with the
    /// removed lines put back in their places as they are now.
    pub(crate) fn with_removed(&self, shown: Vec<(i64, LineState)>) -> Vec<(i64, LineState)> {
        if self.removed.is_empty() {
            return shown;
        }
        let mut shown: std::collections::HashMap<i64, LineState> = shown.into_iter().collect();
        self.lines_now()
            .into_iter()
            .map(|(id, now)| (id, shown.remove(&id).unwrap_or(now)))
            .collect()
    }

    /// Every line as it was when the version was named, in order, those
    /// removed since (or removed then) too.
    ///
    /// # Errors
    ///
    /// [`TranscriptError::NoSuchVersion`]; store errors.
    pub fn version_lines(&self, version: i64) -> Result<Vec<(i64, LineState)>, TranscriptError> {
        let row = self.row(version)?;
        let mut lines = self.lines_now();
        let position: std::collections::HashMap<i64, usize> = lines
            .iter()
            .enumerate()
            .map(|(i, (id, _))| (*id, i))
            .collect();
        let changes = self.reader.cue_changes(self.cut, row.change_seq)?;
        for change in changes.iter().rev() {
            let Some(&position) = position.get(&change.cue) else {
                continue;
            };
            let line = &mut lines[position].1;
            match &change.before {
                CueValue::Text(text) => line.text.clone_from(text),
                CueValue::Times(start, end) => {
                    line.start = Millis::from_millis(*start);
                    line.end = Millis::from_millis(*end);
                }
                CueValue::Removed(removed) => line.removed = *removed,
            }
        }
        Ok(lines)
    }

    /// The lines that differ between a version and now, with their words
    /// compared.
    ///
    /// # Errors
    ///
    /// As [`Editor::version_lines`].
    pub fn version_diff(&self, version: i64) -> Result<Vec<LineDiff>, TranscriptError> {
        Ok(self.diff_with(self.version_lines(version)?))
    }

    /// The lines that differ between `lines` (every line, in order, as at
    /// some point, as [`Editor::lines_now`] lists them) and now. A line
    /// removed in one and not the other has all its words removed or added.
    pub(crate) fn diff_with(&self, lines: Vec<(i64, LineState)>) -> Vec<LineDiff> {
        lines
            .into_iter()
            .zip(self.lines_now())
            .filter_map(|((cue, then), (_, now))| {
                if then == now || (then.removed && now.removed) {
                    return None;
                }
                let shown = |l: &LineState| {
                    if l.removed {
                        String::new()
                    } else {
                        l.text.clone()
                    }
                };
                Some(LineDiff {
                    cue,
                    words: word_diff(&shown(&then), &shown(&now)),
                    version: then,
                    now,
                })
            })
            .collect()
    }

    /// Puts every line back as it was when the version was named, as one
    /// edit that Undo reverses. Returns the lines that changed.
    ///
    /// # Errors
    ///
    /// As [`Editor::version_lines`]; refused, with nothing changed, if a
    /// line changed meanwhile.
    pub fn go_back(&mut self, store: &Store, version: i64) -> Result<Vec<i64>, TranscriptError> {
        let lines = self.version_lines(version)?;
        self.go_back_to(store, lines)
    }

    /// Puts every line back as in `lines` (every line, in order), as one
    /// edit of kind [`EditKind::GoBack`]. Returns the lines that changed.
    pub(crate) fn go_back_to(
        &mut self,
        store: &Store,
        lines: Vec<(i64, LineState)>,
    ) -> Result<Vec<i64>, TranscriptError> {
        let mut shown = Vec::new();
        let edits: Vec<CueEdit> = lines
            .into_iter()
            .zip(self.lines_now())
            .filter_map(|((cue, then), (_, now))| {
                if then.removed != now.removed {
                    shown.push((cue, !then.removed));
                }
                let text = (then.text != now.text).then(|| then.text.clone());
                let times = ((then.start, then.end) != (now.start, now.end))
                    .then(|| (then.start.as_millis(), then.end.as_millis()));
                (text.is_some() || times.is_some()).then(|| CueEdit {
                    cue,
                    before: Some(now.text.clone()),
                    text,
                    times,
                })
            })
            .collect();
        if edits.is_empty() && shown.is_empty() {
            return Ok(Vec::new());
        }
        let kind = EditKind::GoBack.as_str().to_owned();
        let change = if shown.is_empty() {
            Change::EditCues {
                cut: self.cut,
                kind,
                merge_ms: 0,
                edits,
            }
        } else {
            Change::EditLines {
                cut: self.cut,
                kind,
                edits,
                added: None,
                shown,
            }
        };
        self.save(store, change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_compared_in_runs() {
        assert_eq!(
            word_diff("grace and hope remain", "grace and peace remain now"),
            [
                DiffPart::Same("grace and".into()),
                DiffPart::Removed("hope".into()),
                DiffPart::Added("peace".into()),
                DiffPart::Same("remain".into()),
                DiffPart::Added("now".into()),
            ]
        );
        assert!(word_diff("", "").is_empty());
    }
}
