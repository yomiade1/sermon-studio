//! The versions 1.1.1 kept, opened in Earlier versions beside the named
//! versions (owner, 2026-11-30).
//!
//! 1.1.1 kept each named version as a full copy of the transcript in the
//! sermon's `transcript_state.versions`, and the Readable text a person
//! shaped by hand in `transcript_state.readable`. The import keeps both
//! untouched in the sermon's 1.1.1 fields (they go back into
//! `job_manifest.json`); here they are read from there and offered as
//! versions that can be compared and gone back to, never changed.
//!
//! - A named version whose lines line up with the sermon's lines (as many,
//!   at the same times) gives each line its words and times.
//! - Otherwise, and for hand-shaped Readable text, its words are shared out
//!   over the lines as a whole-transcript draft is
//!   ([`crate::Transcript::reconcile_draft`]): times stay.

use ss_core::Millis;
use ss_core::json::Value;
use ss_store::Store;

use crate::TranscriptError;
use crate::model::Editor;
use crate::versions::{LineDiff, LineState};

/// Which 1.1.1 version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OldVersionKind {
    /// `transcript_state.versions[n]`.
    Named(usize),
    /// `transcript_state.readable`: Readable text shaped by hand.
    Readable,
}

impl OldVersionKind {
    /// How the store names it when a person deletes it here: its position,
    /// or `readable`.
    #[must_use]
    pub fn key(self) -> String {
        match self {
            Self::Named(n) => n.to_string(),
            Self::Readable => "readable".to_owned(),
        }
    }
}

/// A version 1.1.1 kept.
#[derive(Debug, Clone, PartialEq)]
pub struct OldVersion {
    pub kind: OldVersionKind,
    pub name: String,
    /// When it was saved, if 1.1.1 recorded it.
    pub created_at_ms: Option<i64>,
}

/// The name shown for 1.1.1's hand-shaped Readable text.
pub const READABLE_NAME: &str = "Readable text shaped in version 1.1.1";

/// Seconds as 1.1.1 stored them, in whole milliseconds.
fn millis(value: Option<&Value>) -> Option<Millis> {
    let seconds = value?.as_f64()?;
    if !seconds.is_finite() {
        return None;
    }
    // Rounded seconds of a recording fit easily.
    #[allow(clippy::cast_possible_truncation)]
    Some(Millis::from_millis((seconds * 1000.0).round() as i64))
}

impl Editor {
    /// This sermon's 1.1.1 `transcript_state`, if it has one.
    fn legacy_state(&self) -> Result<Option<Value>, TranscriptError> {
        let project = self.reader.cut_project(self.cut)?;
        let Some(position) = self
            .reader
            .cuts(&project)?
            .iter()
            .position(|c| c.key == self.cut)
        else {
            return Ok(None);
        };
        let manifest = self.reader.legacy_manifest(&project)?;
        Ok(manifest
            .get("cuts")
            .and_then(Value::as_array)
            .and_then(|cuts| cuts.get(position))
            .and_then(|cut| cut.get("transcript_state"))
            .cloned())
    }

    /// The versions 1.1.1 kept for this sermon, oldest first, then its
    /// hand-shaped Readable text; not those a person deleted here.
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn old_versions(&self) -> Result<Vec<OldVersion>, TranscriptError> {
        let hidden = self.reader.hidden_old_versions(self.cut)?;
        Ok(self
            .all_old_versions()?
            .into_iter()
            .filter(|v| !hidden.contains(&v.kind.key()))
            .collect())
    }

    /// Deletes one of the versions 1.1.1 kept, or brings it back
    /// (`hidden` false). It is only hidden here: 1.1.1's record of it is
    /// never changed.
    ///
    /// # Errors
    ///
    /// [`TranscriptError::NoSuchVersion`] if 1.1.1 kept no such version;
    /// store errors.
    pub fn hide_old_version(
        &mut self,
        store: &Store,
        kind: OldVersionKind,
        hidden: bool,
    ) -> Result<(), TranscriptError> {
        if !self.all_old_versions()?.iter().any(|v| v.kind == kind) {
            return Err(TranscriptError::NoSuchVersion);
        }
        store.apply(
            vec![ss_store::Change::SetOldVersionHidden {
                cut: self.cut,
                version: kind.key(),
                hidden,
            }],
            ss_store::Durability::Normal,
        )?;
        Ok(())
    }

    /// Every version 1.1.1 kept, hidden or not.
    fn all_old_versions(&self) -> Result<Vec<OldVersion>, TranscriptError> {
        let Some(state) = self.legacy_state()? else {
            return Ok(Vec::new());
        };
        let mut out: Vec<OldVersion> = state
            .get("versions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
            .filter(|(_, v)| v.get("snapshot").is_some())
            .map(|(i, v)| OldVersion {
                kind: OldVersionKind::Named(i),
                name: v
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|n| !n.trim().is_empty())
                    .map_or_else(|| format!("Version {}", i + 1), str::to_owned),
                created_at_ms: millis(v.get("at")).map(Millis::as_millis),
            })
            .collect();
        if state.get("readable").and_then(Value::as_str).is_some() {
            out.push(OldVersion {
                kind: OldVersionKind::Readable,
                name: READABLE_NAME.to_owned(),
                created_at_ms: None,
            });
        }
        Ok(out)
    }

    /// Every line as the 1.1.1 version has it, in order (lines removed
    /// since are as they are now).
    ///
    /// # Errors
    ///
    /// [`TranscriptError::NoSuchVersion`]; store errors.
    pub fn old_version_lines(
        &self,
        kind: OldVersionKind,
    ) -> Result<Vec<(i64, LineState)>, TranscriptError> {
        let state = self.legacy_state()?.ok_or(TranscriptError::NoSuchVersion)?;
        let cues = self.transcript.cues();
        let now: Vec<(i64, LineState)> = cues.iter().map(|c| (c.id, LineState::from(c))).collect();
        let draft = match kind {
            OldVersionKind::Readable => state
                .get("readable")
                .and_then(Value::as_str)
                .ok_or(TranscriptError::NoSuchVersion)?
                .to_owned(),
            OldVersionKind::Named(i) => {
                let snapshot = state
                    .get("versions")
                    .and_then(Value::as_array)
                    .and_then(|v| v.get(i))
                    .and_then(|v| v.get("snapshot"))
                    .ok_or(TranscriptError::NoSuchVersion)?;
                let segments: Vec<(Option<Millis>, Option<Millis>, &str)> = snapshot
                    .get("segments")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|s| {
                        (
                            millis(s.get("start")),
                            millis(s.get("end")),
                            s.get("text").and_then(Value::as_str).unwrap_or_default(),
                        )
                    })
                    .collect();
                let lined_up = segments.len() == cues.len()
                    && segments.iter().zip(cues).all(|((start, end, _), c)| {
                        start.is_some_and(|s| (s.as_millis() - c.start.as_millis()).abs() <= 1)
                            && end.is_some_and(|e| (e.as_millis() - c.end.as_millis()).abs() <= 1)
                    });
                if lined_up {
                    return Ok(self.with_removed(
                        now.into_iter()
                            .zip(segments)
                            .map(|((id, line), (_, _, text))| {
                                (
                                    id,
                                    LineState {
                                        text: text.to_owned(),
                                        ..line
                                    },
                                )
                            })
                            .collect(),
                    ));
                }
                segments
                    .iter()
                    .map(|(_, _, t)| *t)
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        };
        let changes = self.transcript.reconcile_draft(&draft);
        let mut lines = now;
        for edit in changes.edits {
            if let Some(position) = self.transcript.position(edit.cue) {
                lines[position].1.text = edit.after;
            }
        }
        Ok(self.with_removed(lines))
    }

    /// The lines that differ between a 1.1.1 version and now.
    ///
    /// # Errors
    ///
    /// As [`Editor::old_version_lines`].
    pub fn old_version_diff(&self, kind: OldVersionKind) -> Result<Vec<LineDiff>, TranscriptError> {
        Ok(self.diff_with(self.old_version_lines(kind)?))
    }

    /// Puts the lines back as the 1.1.1 version has them, as one edit Undo
    /// reverses. The 1.1.1 version itself is not changed.
    ///
    /// # Errors
    ///
    /// As [`Editor::old_version_lines`] and [`Editor::go_back`].
    pub fn go_back_to_old(
        &mut self,
        store: &Store,
        kind: OldVersionKind,
    ) -> Result<Vec<i64>, TranscriptError> {
        let lines = self.old_version_lines(kind)?;
        self.go_back_to(store, lines)
    }
}
