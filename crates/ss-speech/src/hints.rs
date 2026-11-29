//! The language option and vocabulary hints.
//!
//! A vocabulary hint is the engine's "initial prompt": text the engine reads
//! as if it had just heard it, so names from the word lists are spelt the
//! way the church spells them. 1.1.1 builds it in
//! `core/vocabulary.py:40-50`: every term from the four word lists, trimmed,
//! empty ones left out, repeats left out (first one kept), joined with ", ",
//! and cut to 2,000 characters. Hints are only used when the person turns
//! them on; that choice belongs to the caller.

/// The most characters of hint text, as 1.1.1.
pub const MAX_PROMPT_CHARS: usize = 2000;

/// The engine's initial prompt from the terms of the word lists, in order
/// (church, preachers, Bible names, other, as 1.1.1), or `None` when there is
/// no term.
pub fn initial_prompt<'a, I>(terms: I) -> Option<String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut seen = std::collections::HashSet::new();
    let mut prompt = String::new();
    for term in terms {
        let term = term.trim();
        if term.is_empty() || !seen.insert(term) {
            continue;
        }
        if !prompt.is_empty() {
            prompt.push_str(", ");
        }
        prompt.push_str(term);
    }
    if prompt.is_empty() {
        return None;
    }
    // Python's `[:2000]` counts code points, as `chars` does.
    if let Some((cut, _)) = prompt.char_indices().nth(MAX_PROMPT_CHARS) {
        prompt.truncate(cut);
    }
    Some(prompt)
}

/// Whether `code` is shaped like a language the engine can be asked for: a
/// two- or three-letter lower-case ISO 639 code ("en", "haw"), or "auto" to
/// let the engine decide. The engine checks the code itself is one it knows.
pub fn is_language_code(code: &str) -> bool {
    code == "auto"
        || ((2..=3).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_matches_legacy() {
        // tests/test_vocabulary.py::test_hints_require_opt_in_and_are_job_specific
        assert_eq!(
            initial_prompt(["Église", "René", "Habakkuk"]).as_deref(),
            Some("Église, René, Habakkuk")
        );
        // Trimmed, empty terms and repeats left out, first one kept.
        assert_eq!(
            initial_prompt(["  Melchizedek ", "", "   ", "Ebenezer", "Melchizedek"]).as_deref(),
            Some("Melchizedek, Ebenezer")
        );
        assert_eq!(initial_prompt(["", " "]), None);
        assert_eq!(initial_prompt(std::iter::empty()), None);
    }

    #[test]
    fn the_prompt_is_cut_to_2000_characters() {
        let terms: Vec<String> = (0..1000).map(|i| format!("Église{i}")).collect();
        let prompt = initial_prompt(terms.iter().map(String::as_str)).unwrap();
        assert_eq!(prompt.chars().count(), MAX_PROMPT_CHARS);
        assert!(prompt.starts_with("Église0, Église1, "));
    }

    #[test]
    fn language_codes() {
        for good in ["en", "fr", "haw", "auto"] {
            assert!(is_language_code(good), "{good}");
        }
        for bad in ["", "e", "EN", "english", "e\0", "en-US", "zh_", "ab12"] {
            assert!(!is_language_code(bad), "{bad:?}");
        }
    }
}
