//! Tidy paragraphs and the Readable text (1.1.1 `core/polishing.py`).
//!
//! The Readable text is made from the lines when asked, with each wording
//! suggestion a person used in place of its line's words
//! ([`polished_texts`]); the lines keep their words. Its paragraphs are made
//! 1.1.1's way (about 500 characters each, [`crate::paragraphs`]), except
//! for a sermon brought from 1.1.1 with Readable text a person shaped by
//! hand: there the paragraph breaks of that text are kept, each moved to
//! the start of the line its next word is in ([`shaped_paragraphs`]), until
//! the person chooses Tidy paragraphs. Tidy paragraphs is one undo step;
//! the hand-shaped text itself is never changed and stays in Earlier
//! versions ([`crate::earlier`]). 1.1.1's "Tidy paragraphs"
//! (`format_readable`) also dropped the wording suggestions a person had
//! used; here it changes the paragraphs only.
//!
//! 1.1.1's wording suggestions, made by a local language model through
//! `llama-cli`, were dropped (owner, 2026-11-30). Nothing here makes one.
//! Those in a sermon brought from 1.1.1 are still read: Passages to check
//! lists them ([`crate::review`]), and one a person used still reads in the
//! Readable text.

use ss_core::Millis;
use ss_core::json::{Object, Value};
use ss_store::{Change, ReviewMark, Store};

use crate::TranscriptError;
use crate::align;
use crate::model::{EditKind, Editor, PARAGRAPH_CHARS, Paragraph, paragraphs, readable_text};
use crate::review::{ReviewLine, ReviewState, source_digest};

// ---------------------------------------------------------------------------
// Readable and Tidy paragraphs
// ---------------------------------------------------------------------------

/// Each line's words for the Readable text: a used wording suggestion's
/// words in place of its line's, while the transcript is as it was when it
/// was used (1.1.1 `polishing.polished_text`).
#[must_use]
pub fn polished_texts(lines: &[ReviewLine], state: &ReviewState) -> Vec<String> {
    let mut texts: Vec<String> = lines.iter().map(|l| l.text.clone()).collect();
    if state.suggestions.is_empty() {
        return texts;
    }
    let digest = source_digest(lines);
    for s in &state.suggestions {
        if s.status() == "approved"
            && s.data.get("source_digest").and_then(Value::as_str) == Some(digest.as_str())
            && let Some(i) = lines.iter().position(|l| l.cue == s.cue)
        {
            s.after().clone_into(&mut texts[i]);
        }
    }
    texts
}

/// How words are compared: by letters and digits, any capitals.
fn key(word: &str) -> String {
    let key: String = word
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if key.is_empty() { word.to_owned() } else { key }
}

/// The paragraphs of hand-shaped Readable text: its parts between blank
/// lines.
fn hand_paragraphs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        if line.trim_matches(align::is_space).is_empty() {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(line);
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// The Readable paragraphs of `lines` (start and words), with the paragraph
/// breaks of `hand`, Readable text shaped by hand: a line starts a
/// paragraph when it has a word of a later paragraph of `hand` than any
/// line before it, so a break inside a line moves to the line's start.
/// Words are matched in order, so edits since keep every break whose words
/// are still there.
#[must_use]
pub fn shaped_paragraphs(hand: &str, lines: &[(Millis, &str)]) -> Vec<Paragraph> {
    let mut hand_keys = Vec::new();
    let mut hand_para = Vec::new();
    for (p, para) in hand_paragraphs(hand).iter().enumerate() {
        for w in align::words(para) {
            hand_keys.push(key(w));
            hand_para.push(p);
        }
    }
    let mut line_keys = Vec::new();
    let mut line_of = Vec::new();
    for (i, (_, text)) in lines.iter().enumerate() {
        for w in align::words(text) {
            line_keys.push(key(w));
            line_of.push(i);
        }
    }
    // The latest hand paragraph each line has a word of.
    let mut latest: Vec<Option<usize>> = vec![None; lines.len()];
    for (h, l) in align::matches(&hand_keys, &line_keys) {
        let line = line_of[l];
        latest[line] = latest[line].max(Some(hand_para[h]));
    }
    let mut out: Vec<Paragraph> = Vec::new();
    let mut current = String::new();
    let mut first: Option<(usize, Millis)> = None;
    let mut last = 0usize;
    let mut para = 0usize;
    for (index, (start, text)) in lines.iter().enumerate() {
        let sentence = align::clean(text);
        if sentence.is_empty() {
            continue;
        }
        let breaks = latest[index].is_some_and(|p| p > para);
        if let Some(p) = latest[index] {
            para = para.max(p);
        }
        if breaks && let Some((from, at)) = first.take() {
            out.push(Paragraph {
                text: std::mem::take(&mut current),
                start: at,
                cues: from..last + 1,
            });
        }
        if first.is_none() {
            first = Some((index, *start));
        } else {
            current.push(' ');
        }
        current.push_str(&sentence);
        last = index;
    }
    if let Some((from, at)) = first {
        out.push(Paragraph {
            text: current,
            start: at,
            cues: from..last + 1,
        });
    }
    out
}

/// The key of the Readable layout's mark (`review_items`, kind `layout`).
pub const LAYOUT_KEY: &str = "paragraphs";

/// The Readable text as shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadableView {
    pub paragraphs: Vec<Paragraph>,
    pub text: String,
    /// The paragraph breaks are those of 1.1.1 Readable text shaped by
    /// hand: Tidy paragraphs would make them again.
    pub hand_shaped: bool,
    /// How many lines read as a used wording suggestion.
    pub suggestions_used: usize,
}

impl Editor {
    /// The 1.1.1 hand-shaped Readable text, while Tidy paragraphs has not
    /// been chosen.
    fn hand_shaped(&self) -> Result<Option<String>, TranscriptError> {
        let tidied = self
            .reader
            .review_items(self.cut)?
            .iter()
            .any(|r| r.kind == "layout" && r.key == LAYOUT_KEY);
        if tidied {
            return Ok(None);
        }
        Ok(self
            .reader
            .cut_legacy_state(self.cut)?
            .and_then(|s| s.get("readable").and_then(Value::as_str).map(str::to_owned))
            .filter(|t| !t.trim().is_empty()))
    }

    /// The Readable text: each used wording suggestion in place, in
    /// paragraphs made from the lines, or with 1.1.1's hand-shaped breaks.
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn readable_view(&self) -> Result<ReadableView, TranscriptError> {
        let lines = self.review_lines()?;
        let state = self.review_state(&lines)?;
        let texts = polished_texts(&lines, &state);
        let suggestions_used = lines
            .iter()
            .zip(&texts)
            .filter(|(l, t)| l.text != **t)
            .count();
        let cues = self.transcript.cues();
        let pairs: Vec<(Millis, &str)> = cues
            .iter()
            .zip(&texts)
            .map(|(c, t)| (c.start, t.as_str()))
            .collect();
        let made = paragraphs(pairs.iter().copied(), PARAGRAPH_CHARS);
        // 1.1.1 also kept its own paragraphs as Readable text once a
        // suggestion was used: only breaks of its own count as shaped.
        let shaped = self
            .hand_shaped()?
            .map(|hand| shaped_paragraphs(&hand, &pairs))
            .filter(|shaped| {
                shaped.len() != made.len()
                    || shaped.iter().zip(&made).any(|(a, b)| a.cues != b.cues)
            });
        let hand_shaped = shaped.is_some();
        let paragraphs = shaped.unwrap_or(made);
        Ok(ReadableView {
            text: readable_text(&paragraphs),
            paragraphs,
            hand_shaped,
            suggestions_used,
        })
    }

    /// Tidy paragraphs: the Readable paragraphs are made again from the
    /// lines, as one undo step. Returns whether anything changed (only a
    /// sermon with 1.1.1 hand-shaped Readable text has paragraphs to tidy).
    ///
    /// # Errors
    ///
    /// Store errors.
    pub fn tidy_paragraphs(&mut self, store: &Store) -> Result<bool, TranscriptError> {
        if !self.readable_view()?.hand_shaped {
            return Ok(false);
        }
        let mut state = Object::new();
        state.insert("tidied", true);
        state.insert("at", now_seconds());
        self.save(
            store,
            Change::Review {
                cut: self.cut,
                kind: EditKind::Tidy.as_str().to_owned(),
                edits: Vec::new(),
                marks: vec![ReviewMark {
                    key: LAYOUT_KEY.to_owned(),
                    kind: "layout".to_owned(),
                    cue: None,
                    suggestion: None,
                    state: Some(Value::Object(state)),
                }],
            },
        )?;
        tracing::debug!(cut = self.cut, "paragraphs tidied");
        Ok(true)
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
    fn hand_shaped_breaks_move_to_line_starts() {
        let lines = [
            (Millis::from_millis(0), " We read the psalm."),
            (Millis::from_millis(1_000), " Then we prayed"),
            (Millis::from_millis(2_000), " together. Grace carries us."),
            (Millis::from_millis(3_000), " Amen."),
        ];
        // A break inside line 3 moves to its start; one after line 1 stays.
        let hand = "We read the psalm.\n\nThen we prayed together.\n\nGrace carries us. Amen.";
        let paras = shaped_paragraphs(hand, &lines);
        let ranges: Vec<_> = paras.iter().map(|p| p.cues.clone()).collect();
        assert_eq!(ranges, [0..1, 1..2, 2..4]);
        assert_eq!(paras[1].text, "Then we prayed");
        assert_eq!(paras[2].start, Millis::from_millis(2_000));
        // Edited since: an unknown word does not break a paragraph.
        let edited = [
            (Millis::from_millis(0), "Brand new words."),
            (Millis::from_millis(1_000), "Then we prayed"),
        ];
        let ranges: Vec<_> = shaped_paragraphs(hand, &edited)
            .iter()
            .map(|p| p.cues.clone())
            .collect();
        assert_eq!(ranges, [0..1, 1..2]);
        assert_eq!(shaped_paragraphs("", &edited).len(), 1);
    }
}
