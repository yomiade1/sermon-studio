//! `sermon.vtt`: WebVTT captions.
//!
//! 1.1.1 (`publication.text_payloads`) made this file by rewriting the SRT
//! text: `WEBVTT`, a blank line, then every `HH:MM:SS,mmm` with a full stop
//! for the comma, wherever it appeared, in the words too. Here the file is
//! built from the captions: the same numbered cues and times, with `&`, `<`
//! and `>` in the words written as `&amp;`, `&lt;` and `&gt;` as WebVTT
//! requires (a bare `<` starts a tag and `-->` ends a cue's timing), and the
//! words never touched otherwise. For words with none of those characters
//! and no SRT-style time in them, the output is byte for byte 1.1.1's.

use crate::text::{CaptionOptions, TimedLine, captions};

/// The `sermon.vtt` text for the lines. No lines gives just the header.
#[must_use]
pub fn vtt(lines: &[TimedLine<'_>], options: CaptionOptions) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for (index, caption) in captions(lines, options).iter().enumerate() {
        out.push_str(&(index + 1).to_string());
        out.push('\n');
        out.push_str(&timestamp(caption.start));
        out.push_str(" --> ");
        out.push_str(&timestamp(caption.end));
        out.push('\n');
        for (i, line) in caption.lines.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            escape_into(line, &mut out);
        }
        out.push_str("\n\n");
    }
    out
}

/// `HH:MM:SS.mmm`: the SRT time with a full stop before the milliseconds.
fn timestamp(time: ss_core::Millis) -> String {
    time.srt_timestamp().replacen(',', ".", 1)
}

/// Caption text with WebVTT's three escapes.
fn escape_into(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::srt::srt;
    use crate::text::CaptionSplit;
    use ss_core::Millis;

    fn line(start: i64, end: i64, text: &str) -> TimedLine<'_> {
        TimedLine {
            start: Millis::from_millis(start),
            end: Millis::from_millis(end),
            text,
        }
    }

    /// 1.1.1's way: the SRT text with every `,mmm` after a time made `.mmm`.
    fn legacy(srt: &str) -> String {
        let mut out = String::from("WEBVTT\n\n");
        let bytes = srt.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let window = &bytes[i..bytes.len().min(i + 12)];
            let is_time = window.len() == 12
                && window.iter().enumerate().all(|(k, b)| match k {
                    2 | 5 => *b == b':',
                    8 => *b == b',',
                    _ => b.is_ascii_digit(),
                });
            if is_time {
                out.push_str(&srt[i..i + 8]);
                out.push('.');
                out.push_str(&srt[i + 9..i + 12]);
                i += 12;
            } else {
                let c = srt[i..].chars().next().unwrap();
                out.push(c);
                i += c.len_utf8();
            }
        }
        out
    }

    #[test]
    fn legacy_publication_test() {
        // tests/test_publication.py: "00:00:03.000" in the VTT.
        let out = vtt(
            &[line(3000, 4000, "Corrected words")],
            CaptionOptions::default(),
        );
        assert_eq!(
            out,
            "WEBVTT\n\n1\n00:00:03.000 --> 00:00:04.000\nCorrected words\n\n"
        );
    }

    #[test]
    fn plain_words_match_the_srt_rewrite() {
        let lines = [
            line(0, 1000, " First."),
            line(1500, 1500, "Second, third: 12:30."),
            line(3_600_000, 3_601_234, "Ünïcödé — “quotes”"),
        ];
        let options = CaptionOptions::default();
        assert_eq!(vtt(&lines, options), legacy(&srt(&lines, options)));
        assert_eq!(vtt(&[], options), "WEBVTT\n\n");
    }

    #[test]
    fn markup_characters_are_escaped() {
        let out = vtt(
            &[line(0, 1000, "Fish & chips <b>not bold</b> --> here")],
            CaptionOptions::default(),
        );
        assert_eq!(
            out,
            "WEBVTT\n\n1\n00:00:00.000 --> 00:00:01.000\n\
             Fish &amp; chips &lt;b&gt;not bold&lt;/b&gt; --&gt; here\n\n"
        );
    }

    #[test]
    fn times_in_the_words_are_left_alone() {
        // 1.1.1 changed this to "00:10:00.500" too.
        let out = vtt(
            &[line(0, 1000, "at 00:10:00,500")],
            CaptionOptions::default(),
        );
        assert!(out.ends_with("\nat 00:10:00,500\n\n"));
    }

    #[test]
    fn split_captions_keep_their_lines() {
        let options = CaptionOptions {
            split: Some(CaptionSplit::new(9, 2).unwrap()),
        };
        let out = vtt(&[line(0, 1000, "one & two three")], options);
        assert_eq!(
            out,
            "WEBVTT\n\n1\n00:00:00.000 --> 00:00:01.000\none &amp; two\nthree\n\n"
        );
    }
}
