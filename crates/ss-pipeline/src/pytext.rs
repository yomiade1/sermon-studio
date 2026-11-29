//! The parts of Python 3.11's text handling that 1.1.1's text analysis
//! depends on: `re`'s `\w`, `\d` and `\s` in a `str` pattern, `str.strip()`,
//! `str.split()`, `int()` of digits, and the characters `re.IGNORECASE`
//! matches to an ASCII letter.
//!
//! Rust's `regex` crate uses a newer Unicode version and other definitions
//! (its `\w` includes combining marks and leaves out `²`; its `\s` leaves out
//! U+001C to U+001F; with `(?i)`, `i` does not match `İ` or `ı`). So text is
//! not matched as it is: [`Haystack`] gives each character an ASCII stand-in
//! of the same Python class, the patterns run on that, and offsets and groups
//! are read back from the original text. The tables are checked against
//! `fixtures/golden/common/python_text_classes.json`, captured from Python.

use std::cmp::Ordering;
use std::ops::Range;

mod tables;

/// Python's `re` `\w`: `str.isalnum()` or `_` (Unicode 14.0).
pub(crate) fn is_word(c: char) -> bool {
    find(tables::WORD, c).is_some()
}

/// The value of a character Python's `re` `\d` matches (`str.isdecimal()`,
/// Unicode 14.0).
pub(crate) fn decimal_value(c: char) -> Option<u32> {
    let (lo, _) = find(tables::DECIMAL, c)?;
    // Decimal digits come in runs of ten, starting at zero.
    Some((u32::from(c) - lo) % 10)
}

/// Python's `str.isspace()`, which is also `re`'s `\s` (Unicode 14.0).
pub(crate) fn is_space(c: char) -> bool {
    find(tables::SPACE, c).is_some()
}

/// Python's `str.strip()` with no argument.
pub(crate) fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// The number of items Python's `str.split()` with no argument gives.
pub(crate) fn split_count(text: &str) -> usize {
    text.split(is_space).filter(|part| !part.is_empty()).count()
}

/// Python's `int()` of a string of decimal digits from any script, if it
/// fits.
pub(crate) fn decimal_int(text: &str) -> Option<u32> {
    let mut value: u32 = 0;
    let mut any = false;
    for c in text.chars() {
        value = value.checked_mul(10)?.checked_add(decimal_value(c)?)?;
        any = true;
    }
    any.then_some(value)
}

fn find(table: &[(u32, u32)], c: char) -> Option<(u32, u32)> {
    let cp = u32::from(c);
    let index = table
        .binary_search_by(|&(lo, hi)| {
            if hi < cp {
                Ordering::Less
            } else if lo > cp {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        })
        .ok()?;
    table.get(index).copied()
}

/// The character a pattern sees in place of `c`. ASCII characters stand for
/// themselves, except U+001C to U+001F, which Python counts as white space.
/// The non-ASCII characters the patterns name are kept. The four that
/// IGNORECASE matches to an ASCII letter become that letter. Anything else
/// becomes an ASCII character of the same Python class that no pattern names.
fn stand_in(c: char) -> char {
    match c {
        '\u{1c}'..='\u{1f}' => '\t',
        _ if c.is_ascii() => c,
        '♪' | '♫' | '\u{2013}' => c,
        '\u{130}' | '\u{131}' => 'i',
        '\u{17f}' => 's',
        '\u{212a}' => 'k',
        _ if decimal_value(c).is_some() => '0',
        _ if is_word(c) => '_',
        _ if is_space(c) => '\t',
        _ => '\u{1}',
    }
}

/// Text prepared for a pattern written for Python's `re`.
pub(crate) struct Haystack<'a> {
    original: &'a str,
    mapped: String,
    /// Byte offset of each character in `mapped`, then its length.
    mapped_at: Vec<usize>,
    /// Byte offset of each character in `original`, then its length.
    original_at: Vec<usize>,
}

impl<'a> Haystack<'a> {
    pub(crate) fn new(original: &'a str) -> Self {
        let mut mapped = String::with_capacity(original.len());
        let mut mapped_at = Vec::new();
        let mut original_at = Vec::new();
        for (at, c) in original.char_indices() {
            original_at.push(at);
            mapped_at.push(mapped.len());
            mapped.push(stand_in(c));
        }
        original_at.push(original.len());
        mapped_at.push(mapped.len());
        Self {
            original,
            mapped,
            mapped_at,
            original_at,
        }
    }

    /// The text the patterns run on.
    pub(crate) fn mapped(&self) -> &str {
        &self.mapped
    }

    /// The character index (a Python string index) of a byte offset in
    /// [`Self::mapped`].
    pub(crate) fn char_index(&self, mapped_byte: usize) -> usize {
        self.mapped_at.partition_point(|&at| at < mapped_byte)
    }

    /// The original text under a byte range of [`Self::mapped`].
    pub(crate) fn original(&self, mapped: Range<usize>) -> &'a str {
        let start = self.original_at.get(self.char_index(mapped.start));
        let end = self.original_at.get(self.char_index(mapped.end));
        match (start, end) {
            (Some(&start), Some(&end)) => self.original.get(start..end).unwrap_or_default(),
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_follow_python() {
        assert!(is_word('²') && !is_word('\u{301}') && !is_word('\u{203f}') && is_word('_'));
        assert_eq!(decimal_value('٣'), Some(3));
        assert_eq!(decimal_value('\u{1D7FF}'), Some(9));
        assert_eq!(decimal_value('²'), None);
        assert!(is_space('\u{1c}') && is_space('\u{a0}') && !is_space('\u{200b}'));
        assert_eq!(strip("\u{1f} a b\u{3000}"), "a b");
        assert_eq!(split_count(" a\u{1c}b  c "), 3);
        assert_eq!(decimal_int("٠٠٧"), Some(7));
        assert_eq!(decimal_int(""), None);
    }

    /// The tables are Python's, as captured in
    /// `fixtures/golden/common/python_text_classes.json`.
    #[test]
    fn tables_match_python() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/golden/common/python_text_classes.json"
        );
        let golden = ss_core::json::parse_slice(&std::fs::read(path).unwrap()).unwrap();
        let ranges = |key: &str| -> Vec<(u32, u32)> {
            ss_core::json::from_value(golden.get(key).unwrap()).unwrap()
        };
        assert_eq!(ranges("word"), tables::WORD);
        assert_eq!(ranges("decimal"), tables::DECIMAL);
        assert_eq!(ranges("space"), tables::SPACE);
        // The characters IGNORECASE matches to an ASCII letter stand in as
        // that letter; no other non-ASCII character becomes a letter.
        let letters: Vec<(u32, String)> =
            ss_core::json::from_value(golden.get("ignorecase_letters").unwrap()).unwrap();
        for cp in 0x80..=0x10_FFFF {
            let Some(c) = char::from_u32(cp) else {
                continue;
            };
            let expected = letters
                .iter()
                .find(|(l, _)| *l == cp)
                .map(|(_, s)| s.as_str());
            let s = stand_in(c);
            let actual = s.is_ascii_alphabetic().then(|| s.to_string());
            assert_eq!(actual.as_deref(), expected, "U+{cp:04X}");
        }
    }

    /// A stand-in has the Python classes of the character it replaces.
    #[test]
    fn stand_ins_keep_python_classes() {
        for cp in 0..=0x10_FFFF {
            let Some(c) = char::from_u32(cp) else {
                continue;
            };
            let s = stand_in(c);
            assert!(
                s.is_ascii() || matches!(s, '♪' | '♫' | '\u{2013}'),
                "U+{cp:04X}"
            );
            let word = s.is_ascii_alphanumeric() || s == '_';
            let space = s.is_ascii_whitespace() || s == '\u{b}';
            assert_eq!(word, is_word(c), "U+{cp:04X}");
            assert_eq!(s.is_ascii_digit(), decimal_value(c).is_some(), "U+{cp:04X}");
            assert_eq!(space, is_space(c), "U+{cp:04X}");
        }
    }

    #[test]
    fn haystack_keeps_offsets() {
        let hay = Haystack::new("İ é ſ² ♪ x\u{301}");
        assert_eq!(hay.mapped(), "i _ s_ ♪ x\u{1}");
        let at = hay.mapped().find('s').unwrap_or_default();
        assert_eq!(hay.char_index(at), 4);
        assert_eq!(hay.original(at..at + 2), "ſ²");
        assert_eq!(hay.original(0..hay.mapped().len()), "İ é ſ² ♪ x\u{301}");
    }
}
