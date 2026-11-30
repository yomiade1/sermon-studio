//! The spelling check: which words of a line are not known, what to write
//! instead, and the words a person added.
//!
//! Two Hunspell dictionaries are compiled in (`vendor/dictionaries`:
//! American and British English, as 1.1.1's `pyspellchecker` accepted both),
//! so nothing is read from disk or the network. Besides them, every word in
//! any sermon's Names and words lists counts as known: Add to dictionary
//! puts a word in the sermon's Church names list
//! ([`ss_store::Change::AddVocabularyTerm`]), where Names and words (P3-08)
//! shows it and every sermon's spelling check finds it.
//!
//! Loading the dictionaries takes a moment, so it happens once, on first
//! use, off the interface thread ([`Speller::warm`]).

use std::collections::HashSet;
use std::ops::Range;
use std::sync::OnceLock;

use spellbook::Dictionary;

use crate::TranscriptError;

/// The Names and words list Add to dictionary adds to (1.1.1 "Church
/// names").
pub const DICTIONARY_LIST: &str = "church_terms";

/// The most suggestions offered for a word.
pub const MAX_SUGGESTIONS: usize = 5;

const US_AFF: &str = include_str!("../../../vendor/dictionaries/en_US/en_US.aff");
const US_DIC: &str = include_str!("../../../vendor/dictionaries/en_US/en_US.dic");
const GB_AFF: &str = include_str!("../../../vendor/dictionaries/en_GB/en_GB.aff");
const GB_DIC: &str = include_str!("../../../vendor/dictionaries/en_GB/en_GB.dic");

struct Dictionaries {
    us: Dictionary,
    gb: Dictionary,
}

static DICTIONARIES: OnceLock<Option<Dictionaries>> = OnceLock::new();

fn dictionaries() -> Option<&'static Dictionaries> {
    DICTIONARIES
        .get_or_init(|| {
            let started = std::time::Instant::now();
            let loaded = Dictionary::new(US_AFF, US_DIC)
                .and_then(|us| Dictionary::new(GB_AFF, GB_DIC).map(|gb| Dictionaries { us, gb }));
            match loaded {
                Ok(d) => {
                    tracing::debug!(
                        elapsed_ms = started.elapsed().as_millis(),
                        "spelling dictionaries loaded"
                    );
                    Some(d)
                }
                Err(error) => {
                    tracing::warn!(%error, "the spelling dictionaries could not be read");
                    None
                }
            }
        })
        .as_ref()
}

/// A word the spelling check does not know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misspelt {
    /// Where it is in the text, in bytes.
    pub range: Range<usize>,
    pub word: String,
}

/// The spelling check, with the words people added.
#[derive(Debug, Clone, Default)]
pub struct Speller {
    /// Added words, in lower case.
    known: HashSet<String>,
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '\u{2019}'
}

/// The words to check in `text`: runs of letters, with apostrophes inside
/// (`don't`, `Peter's`). A run touching a digit (`1st`, `v2`) is skipped,
/// and so is a single letter.
#[must_use]
pub fn words_to_check(text: &str) -> Vec<Range<usize>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].1.is_alphabetic() {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i;
        while end < chars.len() {
            let c = chars[end].1;
            let joins = is_apostrophe(c)
                && chars.get(end + 1).is_some_and(|&(_, n)| n.is_alphabetic())
                && end > start;
            if c.is_alphabetic() || joins {
                end += 1;
            } else {
                break;
            }
        }
        let before_digit = start > 0 && chars[start - 1].1.is_numeric();
        let after_digit = chars.get(end).is_some_and(|&(_, c)| c.is_numeric());
        if end - start > 1 && !before_digit && !after_digit {
            let from = chars[start].0;
            let to = chars.get(end).map_or(text.len(), |&(b, _)| b);
            out.push(from..to);
        }
        i = end.max(i + 1);
    }
    out
}

fn normalise(word: &str) -> String {
    word.replace('\u{2019}', "'")
}

impl Speller {
    /// A spelling check that also knows `words` (terms from Names and
    /// words; a term of several words adds each).
    pub fn new(words: impl IntoIterator<Item = String>) -> Self {
        let mut speller = Self::default();
        for term in words {
            speller.add(&term);
        }
        speller
    }

    /// Loads the dictionaries now, if they are not loaded yet. Returns
    /// whether they could be read. Slow the first time: call it off the
    /// interface thread.
    pub fn warm() -> bool {
        dictionaries().is_some()
    }

    /// Counts `term`'s words as known.
    pub fn add(&mut self, term: &str) {
        for range in words_to_check(term) {
            self.known.insert(normalise(&term[range]).to_lowercase());
        }
        let whole = normalise(term.trim()).to_lowercase();
        if !whole.is_empty() {
            self.known.insert(whole);
        }
    }

    /// Whether `word` is spelled right: added, or known to either
    /// dictionary. Every word counts as known when the dictionaries could
    /// not be read, so nothing is marked wrongly.
    #[must_use]
    pub fn knows(&self, word: &str) -> bool {
        let word = normalise(word);
        if self.known.contains(&word.to_lowercase()) {
            return true;
        }
        let Some(d) = dictionaries() else {
            return true;
        };
        if d.us.check(&word) || d.gb.check(&word) {
            return true;
        }
        // A possessive of a known word or name: "Zarephath's".
        word.strip_suffix("'s")
            .is_some_and(|stem| self.known.contains(&stem.to_lowercase()))
    }

    /// The words in `text` that are not known, left to right.
    #[must_use]
    pub fn check(&self, text: &str) -> Vec<Misspelt> {
        words_to_check(text)
            .into_iter()
            .filter(|r| !self.knows(&text[r.clone()]))
            .map(|range| Misspelt {
                word: text[range.clone()].to_owned(),
                range,
            })
            .collect()
    }

    /// Up to [`MAX_SUGGESTIONS`] words to write instead of `word`, most
    /// likely first, without repeats.
    ///
    /// # Errors
    ///
    /// [`TranscriptError::NoSpelling`] when the dictionaries could not be
    /// read.
    pub fn suggest(&self, word: &str) -> Result<Vec<String>, TranscriptError> {
        let d = dictionaries().ok_or(TranscriptError::NoSpelling)?;
        let word = normalise(word);
        let mut out: Vec<String> = Vec::new();
        for dict in [&d.us, &d.gb] {
            let mut found = Vec::new();
            dict.suggest(&word, &mut found);
            for s in found {
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        out.truncate(MAX_SUGGESTIONS);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        words_to_check(text).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn words_are_runs_of_letters_with_apostrophes_inside() {
        assert_eq!(
            found(" Don't fear, Peter’s 1st v2 a well-known 'word' "),
            ["Don't", "fear", "Peter’s", "well", "known", "word"]
        );
        assert!(found("12 34").is_empty());
    }

    #[test]
    fn both_spellings_and_added_words_are_known() {
        let mut speller = Speller::new(["Grace Chapel".to_owned()]);
        assert!(speller.knows("colour"));
        assert!(speller.knows("color"));
        assert!(speller.knows("Colour"));
        assert!(speller.knows("don’t"));
        assert!(speller.knows("chapel"));
        let wrong: Vec<String> = speller
            .check(" We recieve the Zarephath grace.")
            .into_iter()
            .map(|m| m.word)
            .collect();
        assert_eq!(wrong, ["recieve", "Zarephath"]);
        speller.add("Zarephath");
        assert!(speller.knows("zarephath"));
        assert!(speller.knows("Zarephath's"));
        let wrong = speller.check(" We recieve the Zarephath grace.");
        assert_eq!(wrong.len(), 1);
        assert_eq!(
            &" We recieve the Zarephath grace."[wrong[0].range.clone()],
            "recieve"
        );
    }

    #[test]
    fn suggestions_offer_the_likely_word_first() {
        let speller = Speller::default();
        let words = speller.suggest("recieve").unwrap();
        assert!(words.len() <= MAX_SUGGESTIONS);
        assert_eq!(words.first().map(String::as_str), Some("receive"));
    }
}
