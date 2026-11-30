//! Edit lines and timings: join, split, add, remove and retime lines (1.1.1
//! `ui/cues_dialog.py` and `core/transcript.py` `replace_cues`).
//!
//! 1.1.1 edited every line in a table and replaced them all at once. Here
//! each operation is planned on the lines as they are ([`Transcript`]
//! methods, which touch nothing), then saved by the [`Editor`] as one undo
//! step on the sermon's one history ([`ss_store::Change::EditLines`]):
//!
//! - **Join**: two or more lines next to each other become the first, its
//!   words those of each in turn and its times from the earliest start to
//!   the latest end, as 1.1.1 does. The others are removed.
//! - **Split**: a line becomes two at a place between words (Enter in the
//!   editor). The time between them is when the next word was said, from
//!   the words as heard; no time is made up. Where no word near the place
//!   has a time, the split is refused and the person can add a line with
//!   its times instead.
//! - **Add**: a new line with its words and times, placed by its start.
//! - **Remove**: lines are hidden, never deleted, so Undo brings them back.
//! - **Retime**: a line's new start and end.
//!
//! 1.1.1's rules hold for every time: inside the sermon (from 0 to its
//! length), the end after the start, and the lines in order of their start
//! times (lines may overlap). The words as first heard are never changed:
//! a split or joined line keeps its own recognised words, and a removed
//! line keeps its row.

use ss_core::Millis;
use ss_store::{Change, CueEdit, NewLine, Store};

use crate::TranscriptError;
use crate::align;
use crate::model::{Cue, EditKind, Editor, Transcript};

/// Why a change of the lines was refused, for volunteers.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinesError {
    /// Join with fewer than two lines, or lines with others between them.
    #[error("Select two or more lines that are next to each other.")]
    NotNextToEachOther,
    /// Split at the start or end of a line, or inside a word.
    #[error("Put the cursor between two words to split the line.")]
    SplitPlace,
    /// Split where no word near the place has a time.
    #[error(
        "This line cannot be split there, because the time of those words is not known. Remove the words and add them as a new line with its times instead."
    )]
    NoSplitTime,
    /// An end at or before the start.
    #[error("The end time must come after the start time.")]
    Order,
    /// A time outside the sermon.
    #[error("Each line must start and end inside the sermon, between 0:00 and {0}.")]
    OutsideSermon(String),
    /// A start before the line before's, or after the line after's.
    #[error("Keep the lines in order of their start times. Lines may overlap.")]
    StartOrder,
    /// Removing every line.
    #[error("A sermon keeps at least one line. Change its words instead.")]
    LastLine,
    /// A new line with no words.
    #[error("Type the words for the new line.")]
    NoWords,
}

/// A planned change of the lines, saved as one undo step.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LinesPlan {
    /// New words and times for lines.
    pub edits: Vec<CueEdit>,
    /// A line to add.
    pub added: Option<NewLine>,
    /// Lines to remove (`false`) or bring back (`true`).
    pub shown: Vec<(i64, bool)>,
}

impl LinesPlan {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty() && self.added.is_none() && self.shown.is_empty()
    }
}

/// The white space a line's stored text starts with (1.1.1 keeps the
/// recogniser's leading space).
fn lead(text: &str) -> &str {
    &text[..text.len() - text.trim_start_matches(align::is_space).len()]
}

impl Transcript {
    /// The positions of `ids`, in order, if each is a line here.
    fn positions(&self, ids: &[i64]) -> Result<Vec<usize>, TranscriptError> {
        let mut out = ids
            .iter()
            .map(|&id| self.position(id).ok_or(TranscriptError::NoSuchLine))
            .collect::<Result<Vec<_>, _>>()?;
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    /// Joins lines next to each other into the first (1.1.1 Join lines).
    ///
    /// # Errors
    ///
    /// [`LinesError::NotNextToEachOther`]; [`TranscriptError::NoSuchLine`].
    pub fn plan_join(&self, ids: &[i64]) -> Result<LinesPlan, TranscriptError> {
        let positions = self.positions(ids)?;
        let (Some(&first), Some(&last)) = (positions.first(), positions.last()) else {
            return Err(LinesError::NotNextToEachOther.into());
        };
        if positions.len() < 2 || last - first + 1 != positions.len() {
            return Err(LinesError::NotNextToEachOther.into());
        }
        let lines = &self.cues()[first..=last];
        let words: Vec<&str> = lines
            .iter()
            .map(Cue::display_text)
            .filter(|t| !t.is_empty())
            .collect();
        let head = &lines[0];
        let text = format!("{}{}", lead(&head.text), words.join(" "));
        let start = lines.iter().map(|c| c.start).min().unwrap_or(head.start);
        let end = lines.iter().map(|c| c.end).max().unwrap_or(head.end);
        let mut edit = CueEdit {
            cue: head.id,
            before: Some(head.text.clone()),
            text: (text != head.text).then_some(text),
            times: None,
        };
        if (start, end) != (head.start, head.end) {
            edit.times = Some((start.as_millis(), end.as_millis()));
        }
        Ok(LinesPlan {
            edits: vec![edit],
            added: None,
            shown: lines[1..].iter().map(|c| (c.id, false)).collect(),
        })
    }

    /// Splits a line in two at `at`, a place in the line as shown
    /// ([`Cue::display_text`], in bytes). The first part keeps the line; the
    /// second is a new line after it, from when its first word was said.
    ///
    /// # Errors
    ///
    /// [`LinesError::SplitPlace`] at either end or inside a word;
    /// [`LinesError::NoSplitTime`]; [`TranscriptError::NoSuchLine`].
    pub fn plan_split(&self, cue: i64, at: usize) -> Result<LinesPlan, TranscriptError> {
        let line = self.cue(cue).ok_or(TranscriptError::NoSuchLine)?;
        let shown = line.display_text();
        let (Some(before), Some(after)) = (shown.get(..at), shown.get(at..)) else {
            return Err(LinesError::SplitPlace.into());
        };
        let joined = |a: Option<char>, b: Option<char>| {
            a.is_some_and(|c| !align::is_space(c)) && b.is_some_and(|c| !align::is_space(c))
        };
        if joined(before.chars().next_back(), after.chars().next()) {
            return Err(LinesError::SplitPlace.into());
        }
        let before = before.trim_end_matches(align::is_space);
        let after = after.trim_start_matches(align::is_space);
        if before.is_empty() || after.is_empty() {
            return Err(LinesError::SplitPlace.into());
        }
        // Where the place is in the stored text.
        let offset = lead(&line.text).len();
        let place = offset + at;
        let words = line.timed_words();
        let time = words
            .iter()
            .filter(|w| w.range.start >= place)
            .find_map(|w| w.start)
            .or_else(|| {
                words
                    .iter()
                    .rev()
                    .filter(|w| w.range.end <= place)
                    .find_map(|w| w.end)
            })
            .filter(|&t| t > line.start && t < line.end)
            .ok_or(LinesError::NoSplitTime)?;
        Ok(LinesPlan {
            edits: vec![CueEdit {
                cue,
                before: Some(line.text.clone()),
                text: Some(format!("{}{before}", lead(&line.text))),
                times: Some((line.start.as_millis(), time.as_millis())),
            }],
            added: Some(NewLine {
                after: Some(cue),
                start_ms: time.as_millis(),
                end_ms: line.end.as_millis(),
                text: after.to_owned(),
            }),
            shown: Vec::new(),
        })
    }

    /// Adds a line with `text` from `start` to `end`, after the last line
    /// that starts at or before it. `length` is the sermon's length.
    ///
    /// # Errors
    ///
    /// [`LinesError::NoWords`], or as [`check_times`].
    pub fn plan_add(
        &self,
        start: Millis,
        end: Millis,
        text: &str,
        length: Millis,
    ) -> Result<LinesPlan, TranscriptError> {
        let text = text.trim_matches(align::is_space);
        if text.is_empty() {
            return Err(LinesError::NoWords.into());
        }
        check_times(start, end, length)?;
        let after = self
            .cues()
            .iter()
            .take_while(|c| c.start <= start)
            .last()
            .map(|c| c.id);
        Ok(LinesPlan {
            edits: Vec::new(),
            added: Some(NewLine {
                after,
                start_ms: start.as_millis(),
                end_ms: end.as_millis(),
                text: text.to_owned(),
            }),
            shown: Vec::new(),
        })
    }

    /// Removes lines (hides them).
    ///
    /// # Errors
    ///
    /// [`LinesError::LastLine`] when every line would go;
    /// [`TranscriptError::NoSuchLine`].
    pub fn plan_remove(&self, ids: &[i64]) -> Result<LinesPlan, TranscriptError> {
        let positions = self.positions(ids)?;
        if positions.len() >= self.cues().len() {
            return Err(LinesError::LastLine.into());
        }
        Ok(LinesPlan {
            shown: positions
                .into_iter()
                .map(|p| (self.cues()[p].id, false))
                .collect(),
            ..LinesPlan::default()
        })
    }

    /// New times for a line. Its start must stay between the starts of the
    /// lines before and after it. `length` is the sermon's length.
    ///
    /// # Errors
    ///
    /// [`LinesError::StartOrder`], or as [`check_times`];
    /// [`TranscriptError::NoSuchLine`].
    pub fn plan_retime(
        &self,
        cue: i64,
        start: Millis,
        end: Millis,
        length: Millis,
    ) -> Result<LinesPlan, TranscriptError> {
        let position = self.position(cue).ok_or(TranscriptError::NoSuchLine)?;
        check_times(start, end, length)?;
        let lines = self.cues();
        let line = &lines[position];
        let earlier = position.checked_sub(1).map(|p| lines[p].start);
        let later = lines.get(position + 1).map(|c| c.start);
        if earlier.is_some_and(|s| start < s) || later.is_some_and(|s| start > s) {
            return Err(LinesError::StartOrder.into());
        }
        if (start, end) == (line.start, line.end) {
            return Ok(LinesPlan::default());
        }
        Ok(LinesPlan {
            edits: vec![CueEdit {
                cue,
                before: Some(line.text.clone()),
                text: None,
                times: Some((start.as_millis(), end.as_millis())),
            }],
            ..LinesPlan::default()
        })
    }
}

/// 1.1.1 `replace_cues`: each line must start at or after 0, end after it
/// starts, and end by the sermon's `length`.
///
/// # Errors
///
/// [`LinesError::Order`] or [`LinesError::OutsideSermon`].
pub fn check_times(start: Millis, end: Millis, length: Millis) -> Result<(), LinesError> {
    if end <= start {
        return Err(LinesError::Order);
    }
    if start.as_millis() < 0 || end > length {
        return Err(LinesError::OutsideSermon(length.clock()));
    }
    Ok(())
}

/// What a change of the lines did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LinesDone {
    /// Lines whose words or times changed, in order.
    pub lines: Vec<i64>,
    /// The line added, if any.
    pub added: Option<i64>,
}

impl Editor {
    /// How long the sermon's text is: line times run from 0 to this.
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn length(&self) -> Result<Millis, TranscriptError> {
        let project = self.reader.cut_project(self.cut)?;
        let detail = self
            .reader
            .cut_details(&project)?
            .into_iter()
            .find(|c| c.key == self.cut)
            .ok_or(TranscriptError::NoSuchLine)?;
        let (a, b) = detail
            .text_bounds
            .unwrap_or((detail.start_ms, detail.end_ms));
        Ok(Millis::from_millis((b - a).max(0)))
    }

    /// Saves a planned change of the lines as one undo step of `kind`.
    ///
    /// # Errors
    ///
    /// Store errors; a refused save changes nothing.
    pub fn apply_lines(
        &mut self,
        store: &Store,
        plan: LinesPlan,
        kind: EditKind,
    ) -> Result<LinesDone, TranscriptError> {
        if plan.is_empty() {
            return Ok(LinesDone::default());
        }
        let before: Vec<i64> = self.order.clone();
        let lines = self.save(
            store,
            Change::EditLines {
                cut: self.cut,
                kind: kind.as_str().to_owned(),
                edits: plan.edits,
                added: plan.added,
                shown: plan.shown,
            },
        )?;
        let added = self.order.iter().copied().find(|id| !before.contains(id));
        tracing::debug!(cut = self.cut, lines = lines.len(), "lines changed");
        Ok(LinesDone { lines, added })
    }

    /// [`Transcript::plan_join`], saved.
    ///
    /// # Errors
    ///
    /// As [`Transcript::plan_join`] and [`Editor::apply_lines`].
    pub fn join_lines(&mut self, store: &Store, ids: &[i64]) -> Result<LinesDone, TranscriptError> {
        let plan = self.transcript.plan_join(ids)?;
        self.apply_lines(store, plan, EditKind::Lines)
    }

    /// [`Transcript::plan_split`], saved.
    ///
    /// # Errors
    ///
    /// As [`Transcript::plan_split`] and [`Editor::apply_lines`].
    pub fn split_line(
        &mut self,
        store: &Store,
        cue: i64,
        at: usize,
    ) -> Result<LinesDone, TranscriptError> {
        let plan = self.transcript.plan_split(cue, at)?;
        self.apply_lines(store, plan, EditKind::Lines)
    }

    /// [`Transcript::plan_add`], saved.
    ///
    /// # Errors
    ///
    /// As [`Transcript::plan_add`] and [`Editor::apply_lines`].
    pub fn add_line(
        &mut self,
        store: &Store,
        start: Millis,
        end: Millis,
        text: &str,
    ) -> Result<LinesDone, TranscriptError> {
        let plan = self.transcript.plan_add(start, end, text, self.length()?)?;
        self.apply_lines(store, plan, EditKind::Lines)
    }

    /// [`Transcript::plan_remove`], saved.
    ///
    /// # Errors
    ///
    /// As [`Transcript::plan_remove`] and [`Editor::apply_lines`].
    pub fn remove_lines(
        &mut self,
        store: &Store,
        ids: &[i64],
    ) -> Result<LinesDone, TranscriptError> {
        let plan = self.transcript.plan_remove(ids)?;
        self.apply_lines(store, plan, EditKind::Lines)
    }

    /// [`Transcript::plan_retime`], saved.
    ///
    /// # Errors
    ///
    /// As [`Transcript::plan_retime`] and [`Editor::apply_lines`].
    pub fn retime_line(
        &mut self,
        store: &Store,
        cue: i64,
        start: Millis,
        end: Millis,
    ) -> Result<LinesDone, TranscriptError> {
        let plan = self
            .transcript
            .plan_retime(cue, start, end, self.length()?)?;
        self.apply_lines(store, plan, EditKind::Lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Word;

    fn cue(id: i64, start: i64, end: i64, text: &str) -> Cue {
        let pieces: Vec<&str> = text.split_whitespace().collect();
        let step = (end - start) / i64::try_from(pieces.len().max(1)).unwrap_or(1);
        Cue {
            id,
            start: Millis::from_millis(start),
            end: Millis::from_millis(end),
            text: format!(" {text}"),
            heard: Some(format!(" {text}")),
            words: pieces
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    let i = i64::try_from(i).unwrap_or(0);
                    Word {
                        start: Millis::from_millis(start + i * step),
                        end: Millis::from_millis(start + (i + 1) * step),
                        heard: format!(" {w}"),
                        probability: Some(0.9),
                    }
                })
                .collect(),
            human_edited: false,
            checked: false,
        }
    }

    fn sample() -> Transcript {
        Transcript::new(vec![
            cue(1, 0, 4_000, "We read the psalm"),
            cue(2, 4_000, 8_000, "and then we prayed."),
            cue(3, 8_000, 12_000, "Grace carries us."),
        ])
    }

    fn ms(n: i64) -> Millis {
        Millis::from_millis(n)
    }

    #[test]
    fn join_takes_the_words_in_turn_and_the_widest_times() {
        let plan = sample().plan_join(&[2, 1]).unwrap_or_default();
        assert_eq!(
            plan.edits,
            [CueEdit {
                cue: 1,
                before: Some(" We read the psalm".into()),
                text: Some(" We read the psalm and then we prayed.".into()),
                times: Some((0, 8_000)),
            }]
        );
        assert_eq!(plan.shown, [(2, false)]);
        assert!(matches!(
            sample().plan_join(&[1, 3]),
            Err(TranscriptError::Lines(LinesError::NotNextToEachOther))
        ));
        assert!(matches!(
            sample().plan_join(&[1]),
            Err(TranscriptError::Lines(LinesError::NotNextToEachOther))
        ));
    }

    #[test]
    fn split_uses_the_next_words_time() {
        // "We read | the psalm": "the" was said at 2,000 ms.
        let plan = sample().plan_split(1, 7).unwrap_or_default();
        assert_eq!(plan.edits[0].text.as_deref(), Some(" We read"));
        assert_eq!(plan.edits[0].times, Some((0, 2_000)));
        assert_eq!(
            plan.added,
            Some(NewLine {
                after: Some(1),
                start_ms: 2_000,
                end_ms: 4_000,
                text: "the psalm".into()
            })
        );
        let refused = |at| sample().plan_split(1, at);
        for at in [0, 5, 17, 99] {
            assert!(
                matches!(
                    refused(at),
                    Err(TranscriptError::Lines(LinesError::SplitPlace))
                ),
                "{at}"
            );
        }
    }

    #[test]
    fn split_needs_a_heard_time() {
        let mut typed = cue(1, 0, 4_000, "Words typed by hand");
        typed.words.clear();
        let t = Transcript::new(vec![typed]);
        assert!(matches!(
            t.plan_split(1, 5),
            Err(TranscriptError::Lines(LinesError::NoSplitTime))
        ));
    }

    #[test]
    fn times_follow_1_1_1s_rules() {
        let t = sample();
        let length = ms(20_000);
        assert!(t.plan_retime(2, ms(5_000), ms(9_000), length).is_ok());
        assert!(matches!(
            t.plan_retime(2, ms(9_000), ms(9_500), length),
            Err(TranscriptError::Lines(LinesError::StartOrder))
        ));
        assert!(matches!(
            t.plan_retime(2, ms(5_000), ms(5_000), length),
            Err(TranscriptError::Lines(LinesError::Order))
        ));
        assert!(matches!(
            t.plan_retime(3, ms(9_000), ms(21_000), length),
            Err(TranscriptError::Lines(LinesError::OutsideSermon(_)))
        ));
        assert!(
            t.plan_retime(2, ms(4_000), ms(8_000), length)
                .unwrap_or_default()
                .is_empty()
        );
        // Overlaps are allowed, as in 1.1.1.
        assert!(t.plan_retime(2, ms(3_000), ms(9_000), length).is_ok());
    }

    #[test]
    fn added_lines_go_by_their_start() {
        let t = sample();
        let length = ms(20_000);
        let add = |start| {
            t.plan_add(ms(start), ms(start + 500), "  Amen. ", length)
                .unwrap_or_default()
                .added
        };
        assert_eq!(add(9_000).and_then(|l| l.after), Some(3));
        assert_eq!(add(4_000).and_then(|l| l.after), Some(2));
        assert_eq!(add(0).and_then(|l| l.after), Some(1));
        assert_eq!(add(9_000).map(|l| l.text), Some("Amen.".into()));
        assert!(matches!(
            t.plan_add(ms(0), ms(1), " ", length),
            Err(TranscriptError::Lines(LinesError::NoWords))
        ));
    }

    #[test]
    fn the_last_line_stays() {
        let t = sample();
        assert_eq!(
            t.plan_remove(&[3, 1]).unwrap_or_default().shown,
            [(1, false), (3, false)]
        );
        assert!(matches!(
            t.plan_remove(&[1, 2, 3]),
            Err(TranscriptError::Lines(LinesError::LastLine))
        ));
    }
}
