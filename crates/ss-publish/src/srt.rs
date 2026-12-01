//! `sermon.srt`: SubRip subtitles (1.1.1 `exporters.srt_text`).
//!
//! Numbered blocks, `HH:MM:SS,mmm --> HH:MM:SS,mmm`, the caption's text and
//! a blank line, with times from the start of the sermon. SubRip has no
//! escaping, so text is written as it is (cleaned of extra white space).

use crate::text::{CaptionOptions, TimedLine, captions};

/// The `sermon.srt` text for the lines. With [`CaptionOptions::default`]
/// it is byte for byte what 1.1.1 writes; no lines gives an empty file.
#[must_use]
pub fn srt(lines: &[TimedLine<'_>], options: CaptionOptions) -> String {
    let mut out = String::new();
    for (index, caption) in captions(lines, options).iter().enumerate() {
        out.push_str(&(index + 1).to_string());
        out.push('\n');
        out.push_str(&caption.start.srt_timestamp());
        out.push_str(" --> ");
        out.push_str(&caption.end.srt_timestamp());
        out.push('\n');
        out.push_str(&caption.lines.join("\n"));
        out.push_str("\n\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::CaptionSplit;
    use ss_core::Millis;

    fn line(start: i64, end: i64, text: &str) -> TimedLine<'_> {
        TimedLine {
            start: Millis::from_millis(start),
            end: Millis::from_millis(end),
            text,
        }
    }

    #[test]
    fn legacy_srt_test() {
        // tests/test_exporters.py test_srt_text
        let lines = [
            line(0, 3250, "First subtitle line."),
            line(4000, 8500, "Second subtitle line."),
        ];
        assert_eq!(
            srt(&lines, CaptionOptions::default()),
            "1\n00:00:00,000 --> 00:00:03,250\nFirst subtitle line.\n\n\
             2\n00:00:04,000 --> 00:00:08,500\nSecond subtitle line.\n\n"
        );
    }

    #[test]
    fn no_lines_give_an_empty_file() {
        assert_eq!(srt(&[], CaptionOptions::default()), "");
        assert_eq!(srt(&[line(0, 1, " ")], CaptionOptions::default()), "");
    }

    #[test]
    fn numbers_skip_empty_lines_and_text_is_kept_as_typed() {
        let lines = [
            line(0, 1000, ""),
            line(1000, 2000, " Fish & <chips> "),
            line(360_000_000, 360_000_000, "late"),
        ];
        assert_eq!(
            srt(&lines, CaptionOptions::default()),
            "1\n00:00:01,000 --> 00:00:02,000\nFish & <chips>\n\n\
             2\n100:00:00,000 --> 100:00:00,001\nlate\n\n"
        );
    }

    #[test]
    fn split_captions_are_numbered_in_turn() {
        let options = CaptionOptions {
            split: Some(CaptionSplit::new(5, 1).unwrap()),
        };
        let lines = [line(0, 2000, "one two"), line(2000, 3000, "six")];
        assert_eq!(
            srt(&lines, options),
            "1\n00:00:00,000 --> 00:00:01,000\none\n\n\
             2\n00:00:01,000 --> 00:00:02,000\ntwo\n\n\
             3\n00:00:02,000 --> 00:00:03,000\nsix\n\n"
        );
    }
}
