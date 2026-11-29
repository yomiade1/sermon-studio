//! Find spoken or written Bible references so a person can check them.
//!
//! A port of 1.1.1 `core/bibleref.py`. This only *flags* text such as
//! "John 3:16" or "Romans chapter 8 verse 28". It does not look anything up
//! and never claims a quotation is verified.
//!
//! The pattern is 1.1.1's, run through [`crate::pytext::Haystack`] so that
//! Python's character classes and case rules decide the match. Its one
//! negative lookahead, which `regex` does not support, is checked by hand
//! (see [`find_references`]).

use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};

use crate::pytext::{self, Haystack};

/// The books 1.1.1 recognises, in its order. Numbered books are named
/// without their number.
pub const BOOKS: [&str; 59] = [
    "Genesis",
    "Exodus",
    "Leviticus",
    "Numbers",
    "Deuteronomy",
    "Joshua",
    "Judges",
    "Ruth",
    "Samuel",
    "Kings",
    "Chronicles",
    "Ezra",
    "Nehemiah",
    "Esther",
    "Job",
    "Psalms",
    "Psalm",
    "Proverbs",
    "Ecclesiastes",
    "Song of Solomon",
    "Song of Songs",
    "Isaiah",
    "Jeremiah",
    "Lamentations",
    "Ezekiel",
    "Daniel",
    "Hosea",
    "Joel",
    "Amos",
    "Obadiah",
    "Jonah",
    "Micah",
    "Nahum",
    "Habakkuk",
    "Zephaniah",
    "Haggai",
    "Zechariah",
    "Malachi",
    "Matthew",
    "Mark",
    "Luke",
    "John",
    "Acts",
    "Romans",
    "Corinthians",
    "Galatians",
    "Ephesians",
    "Philippians",
    "Colossians",
    "Thessalonians",
    "Timothy",
    "Titus",
    "Philemon",
    "Hebrews",
    "James",
    "Peter",
    "Jude",
    "Revelation",
    "Revelations",
];

/// Books that take an ordinal ("1 John", "Second Timothy").
const NUMBERED_BOOKS: [&str; 8] = [
    "Samuel",
    "Kings",
    "Chronicles",
    "Corinthians",
    "Thessalonians",
    "Timothy",
    "Peter",
    "John",
];

const ONES: [(&str, u32); 19] = [
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("six", 6),
    ("seven", 7),
    ("eight", 8),
    ("nine", 9),
    ("ten", 10),
    ("eleven", 11),
    ("twelve", 12),
    ("thirteen", 13),
    ("fourteen", 14),
    ("fifteen", 15),
    ("sixteen", 16),
    ("seventeen", 17),
    ("eighteen", 18),
    ("nineteen", 19),
];

const TENS: [(&str, u32); 8] = [
    ("twenty", 20),
    ("thirty", 30),
    ("forty", 40),
    ("fifty", 50),
    ("sixty", 60),
    ("seventy", 70),
    ("eighty", 80),
    ("ninety", 90),
];

/// One reference found in a line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BibleRef {
    /// Where the reference starts and ends in the line, in characters
    /// (Unicode code points, as Python string indices count).
    pub start: usize,
    pub end: usize,
    /// The words as they appear in the line.
    pub text: String,
    /// The book, with its ordinal as written for a numbered book
    /// ("1 John", "Second Timothy").
    pub book: String,
    pub chapter: u32,
    pub verse: Option<u32>,
}

impl BibleRef {
    /// "John 3:16", or "Psalm 23" without a verse.
    #[must_use]
    pub fn label(&self) -> String {
        match self.verse {
            // 1.1.1 leaves out a verse of 0 (`if self.verse:`).
            Some(verse) if verse != 0 => format!("{} {}:{verse}", self.book, self.chapter),
            _ => format!("{} {}", self.book, self.chapter),
        }
    }
}

/// The 1.1.1 pattern, built the same way. Python's `\s+` lookahead after a
/// bare chapter (`(?!\s*:)`) is left out here and checked in
/// [`find_references`].
fn pattern() -> String {
    let ones: Vec<&str> = ONES.iter().map(|(word, _)| *word).collect();
    let tens: Vec<&str> = TENS.iter().map(|(word, _)| *word).collect();
    let compound = format!(
        r"(?:(?:{})(?:[-\s](?:{}))?)",
        tens.join("|"),
        ones.join("|")
    );
    let num = format!(r"(\d{{1,3}}|{compound}|{})", ones.join("|"));
    let ordinal = r"(?:(?:1st|2nd|3rd|first|second|third|[123]|I{1,3})\s+)";
    // Python sorts the escaped names by length, longest first; `re.escape`
    // turns each space into two characters. The sort is stable.
    let mut books: Vec<&str> = BOOKS.to_vec();
    books.sort_by_key(|book| std::cmp::Reverse(book.len() + book.matches(' ').count()));
    let book = books
        .iter()
        .map(|book| regex::escape(book))
        .collect::<Vec<_>>()
        .join("|");
    format!(
        r"(?i)\b(?P<ord>{ordinal})?(?P<book>{book})\b(?:\s+(?P<c1>\d{{1,3}})\s*:\s*(?P<v1>\d{{1,3}})(?:\s*[-\x{{2013}}]\s*(?P<v1b>\d{{1,3}}))?|,?\s+chapter\s+(?P<c2>{num})(?:,?\s+(?:and\s+)?verses?\s+(?P<v2>{num})(?:\s+(?:through|to|and)\s+(?P<v2b>{num}))?)?|\s+(?P<c3>\d{{1,3}})\b)"
    )
}

static PATTERN: LazyLock<Option<Regex>> = LazyLock::new(|| match Regex::new(&pattern()) {
    Ok(regex) => Some(regex),
    Err(error) => {
        tracing::error!(%error, "the Bible reference pattern does not compile");
        None
    }
});

/// After a bare chapter, 1.1.1 refuses the match if a colon follows
/// (`(?!\s*:)`).
static COLON_AHEAD: LazyLock<Option<Regex>> = LazyLock::new(|| match Regex::new(r"\A\s*:") {
    Ok(regex) => Some(regex),
    Err(error) => {
        tracing::error!(%error, "the colon pattern does not compile");
        None
    }
});

/// 1.1.1 `_num`: digits from any script, or number words up to ninety-nine.
fn number(value: &str) -> Option<u32> {
    let value = pytext::strip(value).to_lowercase();
    if !value.is_empty() && value.chars().all(|c| pytext::decimal_value(c).is_some()) {
        return pytext::decimal_int(&value);
    }
    let lookup = |table: &[(&str, u32)], word: &str| {
        table
            .iter()
            .find(|(name, _)| *name == word)
            .map(|(_, n)| *n)
    };
    // The pattern allows one `-` or space between the two words.
    let parts: Vec<&str> = value
        .split(|c: char| c == '-' || pytext::is_space(c))
        .collect();
    if let [tens, ones] = parts.as_slice()
        && let (Some(tens), Some(ones)) = (lookup(&TENS, tens), lookup(&ONES, ones))
    {
        return Some(tens + ones);
    }
    lookup(&ONES, &value).or_else(|| lookup(&TENS, &value))
}

/// References in `text`, in order.
///
/// Where 1.1.1 raises an error instead (a book spelt with `ſ`, `İ` or `ı`,
/// which its pattern matches but its book lookup does not), this names the
/// book; see `fixtures/golden/DIFFERENCES.md`.
#[must_use]
pub fn find_references(text: &str) -> Vec<BibleRef> {
    let (Some(pattern), Some(colon)) = (PATTERN.as_ref(), COLON_AHEAD.as_ref()) else {
        return Vec::new();
    };
    let hay = Haystack::new(text);
    let mapped = hay.mapped();
    let mut refs = Vec::new();
    let mut at = 0;
    while at <= mapped.len() {
        let Some(found) = pattern.captures_at(mapped, at) else {
            break;
        };
        let Some(whole) = found.get(0) else {
            break;
        };
        if let Some(c3) = found.name("c3")
            && mapped
                .get(c3.end()..)
                .is_some_and(|rest| colon.is_match(rest))
        {
            // Python's lookahead fails, and no other way through the pattern
            // matches at this position: try again one character later.
            at = next_char(mapped, whole.start());
            continue;
        }
        if let Some(reference) = reference(&hay, &found) {
            refs.push(reference);
        }
        // `finditer` never gives an empty match here; move on past this one.
        at = if whole.end() > whole.start() {
            whole.end()
        } else {
            next_char(mapped, whole.end())
        };
    }
    refs
}

fn next_char(text: &str, at: usize) -> usize {
    text.get(at..)
        .and_then(|rest| rest.chars().next())
        .map_or(text.len() + 1, |c| at + c.len_utf8())
}

fn reference(hay: &Haystack<'_>, found: &Captures<'_>) -> Option<BibleRef> {
    let whole = found.get(0)?;
    let group = |name: &str| found.name(name).map(|m| hay.original(m.range()));
    let chapter = group("c1")
        .or_else(|| group("c2"))
        .or_else(|| group("c3"))
        .and_then(number)?;
    if chapter == 0 || chapter > 150 {
        return None;
    }
    let verse = group("v1").or_else(|| group("v2")).and_then(number);
    // The matched book in the text the pattern saw: ASCII, so a plain
    // case-insensitive comparison finds it.
    let matched_book = found.name("book")?.as_str();
    let mut book = BOOKS
        .iter()
        .find(|name| name.eq_ignore_ascii_case(matched_book))?
        .to_string();
    let ordinal = pytext::strip(group("ord").unwrap_or_default());
    if !ordinal.is_empty() && NUMBERED_BOOKS.contains(&book.as_str()) {
        book = format!("{ordinal} {book}");
    }
    Some(BibleRef {
        start: hay.char_index(whole.start()),
        end: hay.char_index(whole.end()),
        text: hay.original(whole.range()).to_string(),
        book,
        chapter,
        verse,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/test_bibleref.py

    #[test]
    fn find_references_standard() {
        let refs =
            find_references("Please turn in your Bibles to John 3:16 for our reading today.");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].book, "John");
        assert_eq!(refs[0].chapter, 3);
        assert_eq!(refs[0].verse, Some(16));
        assert_eq!(refs[0].label(), "John 3:16");
    }

    #[test]
    fn find_references_numbered_books() {
        let refs = find_references("In 1 Corinthians 13:4, love is patient, love is kind.");
        assert_eq!(refs.len(), 1);
        assert!(refs[0].book.contains("Corinthians"));
        assert_eq!(refs[0].chapter, 13);
        assert_eq!(refs[0].verse, Some(4));
    }

    #[test]
    fn find_references_spoken_style() {
        let refs = find_references("Open your Bibles to Romans chapter eight verse twenty eight.");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].book, "Romans");
        assert_eq!(refs[0].chapter, 8);
        assert_eq!(refs[0].verse, Some(28));
    }

    #[test]
    fn no_false_positives() {
        assert!(
            find_references("We have three meetings scheduled on Thursday at 2:30 pm.").is_empty()
        );
    }

    // Behaviour that depends on Python's rules.

    #[test]
    fn patterns_compile() {
        assert!(PATTERN.is_some() && COLON_AHEAD.is_some());
    }

    #[test]
    fn a_bare_chapter_before_a_colon_is_refused() {
        assert!(find_references("John 3 :").is_empty());
        assert!(find_references("1 John 3 : and more").is_empty());
        let refs = find_references("Psalm 23 : John 4");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].label(), "John 4");
    }

    #[test]
    fn python_word_boundaries_and_digits() {
        // `²` is a word character in Python, so "3²" has no boundary.
        assert!(find_references("John 3²").is_empty());
        // A combining mark is not, so "3" ends at a boundary.
        let refs = find_references("John 3\u{301}");
        assert_eq!((refs[0].start, refs[0].end), (0, 6));
        // Digits from other scripts count, offsets are in characters.
        let refs = find_references("Read John ٣:١٦");
        assert_eq!(refs[0].label(), "John 3:16");
        assert_eq!(
            (refs[0].start, refs[0].end, refs[0].text.as_str()),
            (5, 14, "John ٣:١٦")
        );
    }

    #[test]
    fn spellings_that_stop_1_1_1_name_the_book() {
        assert_eq!(find_references("Pſalm 23")[0].label(), "Psalm 23");
        assert_eq!(find_references("İsaiah 40")[0].label(), "Isaiah 40");
        // Kelvin sign: 1.1.1 lowercases it to "k" and finds the book.
        assert_eq!(find_references("\u{212a}INGS 2")[0].label(), "Kings 2");
    }

    #[test]
    fn number_words() {
        assert_eq!(number("twenty-eight"), Some(28));
        assert_eq!(number("Twenty\u{a0}eight"), Some(28));
        assert_eq!(number("seven"), Some(7));
        assert_eq!(number("forty"), Some(40));
        assert_eq!(number("ſix"), None);
        assert_eq!(number("٠٠٧"), Some(7));
    }
}
