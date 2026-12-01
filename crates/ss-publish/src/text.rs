//! The text exports and the captions behind SRT and VTT (1.1.1
//! `core/exporters.py` and `core/publication.py` `text_payloads`).
//!
//! - [`easy_to_read`]: `transcript.txt`, the Readable paragraphs separated
//!   by blank lines.
//! - [`word_for_word`]: `verbatim.txt`, each line's words as corrected, one
//!   line each.
//! - [`as_heard`]: `recognized.txt`, the words as first recognised, one line
//!   each. They are read, never changed.
//! - [`timestamped`]: `transcript_timestamped.txt`, `[HH:MM:SS] words` per
//!   line.
//! - [`captions`]: the numbered captions [`crate::srt`] and [`crate::vtt`]
//!   write, with long captions split as an option ([`CaptionSplit`]).
//!
//! Every function is pure: it builds the file's text and writes nothing.
//! With [`CaptionOptions::default`] (no splitting) each output is byte for
//! byte what 1.1.1 writes for the same lines.

use ss_core::Millis;

/// What can go wrong building an export. Messages are written for
/// volunteers.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExportError {
    /// A line starts before the sermon, ends after it, or ends before it
    /// starts (1.1.1 `publication.text_payloads`).
    #[error(
        "Some caption times are outside the sermon. Check them in Edit lines and timings (timed cues)."
    )]
    TimesOutsideSermon,
    /// A caption size of zero characters or zero lines.
    #[error("Captions need at least one line of at least one character.")]
    BadCaptionSize,
}

/// One timed line of the transcript: its times from the start of the sermon
/// and its words as corrected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimedLine<'a> {
    pub start: Millis,
    pub end: Millis,
    pub text: &'a str,
}

/// Python's `str.isspace()`, which 1.1.1's `\s` and `strip()` use: Unicode
/// white space and the separators U+001C to U+001F.
#[must_use]
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// 1.1.1 `exporters.clean`: runs of white space become one space, and the
/// ends are trimmed.
#[must_use]
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split(is_space).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// `transcript.txt` (easy to read): the paragraphs, each trimmed, with
/// empty ones left out, separated by a blank line and with no newline at
/// the end (1.1.1 `exporters.readable_text`).
///
/// The paragraphs are the Readable view's, made by the transcript model.
#[must_use]
pub fn easy_to_read<I, S>(paragraphs: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = String::new();
    for paragraph in paragraphs {
        let text = paragraph.as_ref().trim_matches(is_space);
        if text.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(text);
    }
    out
}

/// `verbatim.txt` (word for word, with corrections): every line's words as
/// corrected, one per line, empty lines included, with no newline at the
/// end.
///
/// 1.1.1 cleans the white space of every line once a person has edited the
/// sermon (`synchronize_cut_text`, which runs before every export), and
/// leaves the recogniser's text as it is otherwise. `edited_by_person`
/// keeps that rule, so the file is the same as 1.1.1's even though the
/// rebuild keeps each line's text as stored.
#[must_use]
pub fn word_for_word<I, S>(lines: I, edited_by_person: bool) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = String::new();
    for (i, line) in lines.into_iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if edited_by_person {
            out.push_str(&clean(line.as_ref()));
        } else {
            out.push_str(line.as_ref());
        }
    }
    out
}

/// `recognized.txt` (word for word, as heard): the words as first
/// recognised, exactly as stored, one line each, with no newline at the
/// end. Nothing a person typed reaches this file.
#[must_use]
pub fn as_heard<I, S>(heard: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    word_for_word(heard, false)
}

/// The lines that are shown: each line's words cleaned, lines with no
/// words left out (1.1.1 `exporters.segment_lines`).
fn shown<'a>(lines: &'a [TimedLine<'a>]) -> impl Iterator<Item = (&'a TimedLine<'a>, String)> {
    lines.iter().filter_map(|line| {
        let text = clean(line.text);
        (!text.is_empty()).then_some((line, text))
    })
}

/// `transcript_timestamped.txt`: `[HH:MM:SS] words` for each line with
/// words, the start cut to the whole second, each ending with a newline
/// (1.1.1 `exporters.timestamped_text`).
#[must_use]
pub fn timestamped(lines: &[TimedLine<'_>]) -> String {
    let mut out = String::new();
    for (line, text) in shown(lines) {
        out.push('[');
        out.push_str(&line.start.timestamp());
        out.push_str("] ");
        out.push_str(&text);
        out.push('\n');
    }
    out
}

/// Checks that every line lies inside the sermon: it starts at or after
/// zero, ends after it starts, and ends by `length` (1.1.1
/// `publication.text_payloads`, which refuses to publish otherwise).
///
/// # Errors
///
/// [`ExportError::TimesOutsideSermon`] if any line does not.
pub fn check_times(lines: &[TimedLine<'_>], length: Millis) -> Result<(), ExportError> {
    if lines
        .iter()
        .all(|l| Millis::ZERO <= l.start && l.start < l.end && l.end <= length)
    {
        Ok(())
    } else {
        Err(ExportError::TimesOutsideSermon)
    }
}

// ---------------------------------------------------------------------------
// Captions
// ---------------------------------------------------------------------------

/// How long captions are split: at most `max_lines` lines of at most
/// `max_line_chars` characters each. A single word longer than a line is
/// kept whole on a line of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptionSplit {
    max_line_chars: usize,
    max_lines: usize,
}

impl CaptionSplit {
    /// Two lines of 42 characters, the usual limit for subtitles.
    pub const USUAL: Self = Self {
        max_line_chars: 42,
        max_lines: 2,
    };

    /// # Errors
    ///
    /// [`ExportError::BadCaptionSize`] if either limit is zero.
    pub fn new(max_line_chars: usize, max_lines: usize) -> Result<Self, ExportError> {
        if max_line_chars == 0 || max_lines == 0 {
            return Err(ExportError::BadCaptionSize);
        }
        Ok(Self {
            max_line_chars,
            max_lines,
        })
    }

    #[must_use]
    pub const fn max_line_chars(self) -> usize {
        self.max_line_chars
    }

    #[must_use]
    pub const fn max_lines(self) -> usize {
        self.max_lines
    }
}

impl Default for CaptionSplit {
    fn default() -> Self {
        Self::USUAL
    }
}

/// Choices for the SRT and VTT files. The default is 1.1.1's output: one
/// caption per line, however long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CaptionOptions {
    /// Split long captions by length and line count. Off (`None`) for
    /// output identical to 1.1.1.
    pub split: Option<CaptionSplit>,
}

/// One caption: its times and its text lines (one line unless split).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caption {
    pub start: Millis,
    pub end: Millis,
    pub lines: Vec<String>,
}

/// The captions for the lines, in order, to be numbered from 1.
///
/// Each line with words gives one caption, its words cleaned. A caption
/// always lasts at least a millisecond (1.1.1 `max(end, start + 0.001)`).
/// With [`CaptionOptions::split`], a line longer than one caption is
/// wrapped at spaces and shared out over several captions, each given a
/// part of the line's time in proportion to its characters.
#[must_use]
pub fn captions(lines: &[TimedLine<'_>], options: CaptionOptions) -> Vec<Caption> {
    let mut out = Vec::new();
    for (line, text) in shown(lines) {
        let start = line.start;
        let end = line.end.max(start.saturating_add(Millis::from_millis(1)));
        match options.split {
            None => out.push(Caption {
                start,
                end,
                lines: vec![text],
            }),
            Some(split) => split_caption(start, end, &text, split, &mut out),
        }
    }
    out
}

/// Wraps `text` (already cleaned) into lines and groups them into captions.
fn split_caption(
    start: Millis,
    end: Millis,
    text: &str,
    split: CaptionSplit,
    out: &mut Vec<Caption>,
) {
    let wrapped = wrap(text, split.max_line_chars);
    let groups: Vec<Vec<String>> = wrapped
        .chunks(split.max_lines)
        .map(<[String]>::to_vec)
        .collect();
    if groups.len() <= 1 {
        out.push(Caption {
            start,
            end,
            lines: groups.into_iter().next().unwrap_or_default(),
        });
        return;
    }
    tracing::debug!(parts = groups.len(), "split a long caption");
    // Characters of each caption, counting one between its lines.
    let sizes: Vec<i128> = groups
        .iter()
        .map(|g| {
            let chars: usize = g.iter().map(|l| l.chars().count()).sum();
            i128::try_from(chars + g.len().saturating_sub(1)).unwrap_or(i128::MAX)
        })
        .collect();
    let total: i128 = sizes.iter().sum::<i128>().max(1);
    let duration = i128::from(end.as_millis()) - i128::from(start.as_millis());
    let count = groups.len();
    let mut done: i128 = 0;
    let mut from = start;
    for (i, (lines, size)) in groups.into_iter().zip(sizes).enumerate() {
        done += size;
        let to = if i + 1 == count {
            end
        } else {
            // The nearest millisecond, halves rounded up.
            let offset = (2 * duration * done + total) / (2 * total);
            let ms = i128::from(start.as_millis()) + offset;
            Millis::from_millis(i64::try_from(ms).unwrap_or(i64::MAX))
        };
        // Every caption lasts at least a millisecond, even when the line is
        // too short to share out.
        let to = to.max(from.saturating_add(Millis::from_millis(1)));
        out.push(Caption {
            start: from,
            end: to,
            lines,
        });
        from = to;
    }
}

/// Greedy wrap at spaces: as many words as fit in `width` characters per
/// line; a longer word gets a line of its own.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = 0usize;
    for word in text.split(' ').filter(|w| !w.is_empty()) {
        let size = word.chars().count();
        if chars > 0 && chars + 1 + size > width {
            lines.push(std::mem::take(&mut current));
            chars = 0;
        }
        if chars > 0 {
            current.push(' ');
            chars += 1;
        }
        current.push_str(word);
        chars += size;
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: i64) -> Millis {
        Millis::from_millis(v)
    }

    fn line(start: i64, end: i64, text: &str) -> TimedLine<'_> {
        TimedLine {
            start: ms(start),
            end: ms(end),
            text,
        }
    }

    fn split(chars: usize, lines: usize) -> CaptionOptions {
        CaptionOptions {
            split: Some(CaptionSplit::new(chars, lines).unwrap()),
        }
    }

    #[test]
    fn clean_uses_python_white_space() {
        assert_eq!(clean("  a\t\u{a0}b\u{1c}c\n "), "a b c");
        assert_eq!(clean("\u{200b}"), "\u{200b}");
        assert_eq!(clean(" \u{3000} "), "");
    }

    #[test]
    fn legacy_timestamped_test() {
        // tests/test_exporters.py test_timestamped_text
        let lines = [
            line(0, 5000, "First sentence."),
            line(5500, 10_000, "Second sentence."),
        ];
        assert_eq!(
            timestamped(&lines),
            "[00:00:00] First sentence.\n[00:00:05] Second sentence.\n"
        );
    }

    #[test]
    fn empty_lines_are_left_out_of_timed_files_but_kept_word_for_word() {
        let lines = [
            line(0, 1000, " one "),
            line(1000, 2000, "  "),
            line(2000, 3000, "two"),
        ];
        assert_eq!(timestamped(&lines), "[00:00:00] one\n[00:00:02] two\n");
        assert_eq!(captions(&lines, CaptionOptions::default()).len(), 2);
        let texts = lines.iter().map(|l| l.text);
        assert_eq!(word_for_word(texts.clone(), false), " one \n  \ntwo");
        assert_eq!(word_for_word(texts.clone(), true), "one\n\ntwo");
        assert_eq!(as_heard(texts), " one \n  \ntwo");
    }

    #[test]
    fn easy_to_read_trims_and_drops_empty_paragraphs() {
        assert_eq!(easy_to_read([" a ", "", "\u{1f}", "b\n"]), "a\n\nb");
        assert_eq!(easy_to_read(Vec::<String>::new()), "");
    }

    #[test]
    fn captions_last_at_least_a_millisecond() {
        let c = captions(&[line(5000, 4000, "x")], CaptionOptions::default());
        assert_eq!((c[0].start, c[0].end), (ms(5000), ms(5001)));
    }

    #[test]
    fn times_outside_the_sermon_are_refused() {
        assert_eq!(check_times(&[line(0, 1000, "a")], ms(1000)), Ok(()));
        for bad in [line(-1, 10, "a"), line(10, 10, "a"), line(0, 1001, "a")] {
            assert_eq!(
                check_times(&[bad], ms(1000)),
                Err(ExportError::TimesOutsideSermon)
            );
        }
    }

    #[test]
    fn caption_split_needs_a_size() {
        assert_eq!(CaptionSplit::new(0, 2), Err(ExportError::BadCaptionSize));
        assert_eq!(CaptionSplit::new(42, 0), Err(ExportError::BadCaptionSize));
        assert_eq!(CaptionSplit::new(42, 2), Ok(CaptionSplit::USUAL));
        assert_eq!(CaptionSplit::default(), CaptionSplit::USUAL);
    }

    #[test]
    fn short_captions_are_not_split() {
        let c = captions(&[line(0, 2000, "Short words.")], split(42, 2));
        assert_eq!(
            c,
            vec![Caption {
                start: ms(0),
                end: ms(2000),
                lines: vec!["Short words.".into()]
            }]
        );
    }

    #[test]
    fn long_captions_are_wrapped_then_shared_out() {
        // Wrapped: "aaaa bbbb" "cccc dddd" "eeee ffff" "gggg".
        let c = captions(
            &[line(1000, 5000, "aaaa bbbb cccc dddd eeee ffff gggg")],
            split(10, 2),
        );
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].lines, ["aaaa bbbb", "cccc dddd"]);
        assert_eq!(c[1].lines, ["eeee ffff", "gggg"]);
        // 19 of 33 characters are in the first caption: 4000 * 19 / 33 = 2303.
        assert_eq!((c[0].start, c[0].end), (ms(1000), ms(3303)));
        assert_eq!((c[1].start, c[1].end), (c[0].end, ms(5000)));
    }

    #[test]
    fn a_long_word_keeps_its_own_line() {
        assert_eq!(wrap("a verylongword b", 5), ["a", "verylongword", "b"]);
    }

    #[test]
    fn a_line_too_short_to_share_still_gives_rising_times() {
        let c = captions(&[line(0, 1, "a b c")], split(1, 1));
        assert_eq!(c.len(), 3);
        for pair in c.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }
        assert!(c.iter().all(|c| c.start < c.end));
    }

    #[test]
    fn every_word_is_kept_when_split() {
        let text = "In due season. Not in our season, and not on our schedule, \
                    but in due season. That is a hard sentence.";
        for (chars, lines) in [(1, 1), (8, 1), (20, 2), (42, 2), (42, 3), (200, 1)] {
            let c = captions(&[line(0, 9000, text)], split(chars, lines));
            let words: Vec<&str> = c
                .iter()
                .flat_map(|c| c.lines.iter())
                .flat_map(|l| l.split(' '))
                .collect();
            assert_eq!(words.join(" "), text);
            assert!(c.iter().all(|c| c.lines.len() <= lines));
            assert!(c.iter().all(|c| c.start < c.end));
            assert_eq!((c[0].start, c[c.len() - 1].end), (ms(0), ms(9000)));
        }
    }
}
