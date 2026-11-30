//! Details heard in the recording (1.1.1 `core/passage_review.py`
//! `candidates`).
//!
//! A line such as "Our sermon is titled Grace." or "Read Romans 8:28." may
//! say a detail the person has not typed yet. Each one found is offered in
//! the details sheet with the words and the time they were said. Nothing
//! heard is used until a person chooses it; these are suggestions only, and
//! never Bible text.
//!
//! The patterns are 1.1.1's, case-insensitive, and a value is trimmed and cut
//! to 200 characters as there. Bible passages come from [`find_references`].

use std::sync::LazyLock;

use regex::Regex;

use crate::bibleref::find_references;
use crate::pytext;

/// Which detail a line seems to say. The names are 1.1.1's field names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeardField {
    Title,
    Preacher,
    Series,
    Topics,
    ServiceDate,
    Passage,
}

impl HeardField {
    /// The 1.1.1 field name: `title`, `service_date` and so on.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Preacher => "preacher",
            Self::Series => "series",
            Self::Topics => "topics",
            Self::ServiceDate => "service_date",
            Self::Passage => "passage",
        }
    }
}

/// One detail heard in a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeardDetail {
    pub field: HeardField,
    /// What was said for it, trimmed, at most 200 characters.
    pub value: String,
    /// The line it was said in.
    pub start_ms: i64,
    pub end_ms: i64,
    /// The whole line.
    pub evidence: String,
}

/// Longest value kept, in characters, as 1.1.1.
const MAX_VALUE: usize = 200;

/// 1.1.1's `PATTERNS`, in its order.
const PATTERNS: [(HeardField, &str); 5] = [
    (
        HeardField::Title,
        r"\b(?:message|sermon)\s+(?:is\s+)?(?:titled|entitled|called)\s+(.+?)(?:[.!?]|$)",
    ),
    (
        HeardField::Preacher,
        r"\b(?:my name is|our preacher (?:today )?is)\s+(.+?)(?:[.!?]|$)",
    ),
    (
        HeardField::Series,
        r"\b(?:our|this)\s+series\s+(?:is\s+)?(?:called|titled|entitled)\s+(.+?)(?:[.!?]|$)",
    ),
    (
        HeardField::Topics,
        r"\b(?:our|the)\s+topic(?:s)?\s+(?:today\s+)?(?:is|are)\s+(.+?)(?:[.!?]|$)",
    ),
    (
        HeardField::ServiceDate,
        r"\b(?:today is|service date)\s+(\d{4}-\d{2}-\d{2})\b",
    ),
];

static COMPILED: LazyLock<Vec<(HeardField, Regex)>> = LazyLock::new(|| {
    PATTERNS
        .iter()
        .filter_map(|(field, pattern)| match Regex::new(&format!("(?i){pattern}")) {
            Ok(regex) => Some((*field, regex)),
            Err(error) => {
                tracing::error!(%error, field = field.as_str(), "a heard-details pattern does not compile");
                None
            }
        })
        .collect()
});

/// `text` trimmed as Python's `str.strip()`, then cut to 200 characters.
fn tidy(text: &str) -> String {
    pytext::strip(text).chars().take(MAX_VALUE).collect()
}

/// Every detail heard in `lines` (start, end and text of each), in the
/// order of the lines; within a line, the patterns first, in 1.1.1's
/// order, then the Bible passages.
#[must_use]
pub fn candidates<'a>(lines: impl IntoIterator<Item = (i64, i64, &'a str)>) -> Vec<HeardDetail> {
    let mut found = Vec::new();
    for (start_ms, end_ms, text) in lines {
        let mut values: Vec<(HeardField, String)> = Vec::new();
        for (field, regex) in COMPILED.iter() {
            for captures in regex.captures_iter(text) {
                if let Some(value) = captures.get(1) {
                    values.push((*field, tidy(value.as_str())));
                }
            }
        }
        values.extend(
            find_references(text)
                .into_iter()
                .map(|reference| (HeardField::Passage, reference.label())),
        );
        found.extend(values.into_iter().map(|(field, value)| HeardDetail {
            field,
            value,
            start_ms,
            end_ms,
            evidence: text.to_owned(),
        }));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1.1.1 `test_metadata_candidates_are_not_approved_or_inserted_text`.
    #[test]
    fn every_kind_of_detail_is_heard_as_in_1_1_1() {
        let line = "My name is John Doe. Our sermon is titled Grace. Our series is called Hope. Our topic today is faith. Today is 2026-10-27. Read Romans 8:28.";
        let found = candidates([(0, 20_000, line)]);
        let pairs: Vec<(&str, &str)> = found
            .iter()
            .map(|d| (d.field.as_str(), d.value.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("title", "Grace"),
                ("preacher", "John Doe"),
                ("series", "Hope"),
                ("topics", "faith"),
                ("service_date", "2026-10-27"),
                ("passage", "Romans 8:28"),
            ]
        );
        assert!(
            found
                .iter()
                .all(|d| d.evidence == line && d.end_ms == 20_000)
        );
    }

    #[test]
    fn lines_with_nothing_give_nothing_and_values_are_cut() {
        assert!(candidates([(0, 1, "Welcome, everyone, to the service.")]).is_empty());
        let long = format!("The sermon is called {}.", "word ".repeat(80));
        let found = candidates([(5, 9, long.as_str())]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].value.chars().count(), MAX_VALUE);
        assert_eq!(found[0].start_ms, 5);
        // To the end of the line when there is no stop, and in any case.
        let found = candidates([(0, 1, "OUR PREACHER TODAY IS Sam Example")]);
        assert_eq!(found[0].value, "Sam Example");
        // A date must be a whole date.
        assert!(candidates([(0, 1, "Today is 2026-10-277")]).is_empty());
    }

    #[test]
    fn several_lines_keep_their_times() {
        let found = candidates([
            (1_000, 2_000, "Turn with me to John 3:16."),
            (3_000, 4_000, "And Psalm 23"),
        ]);
        assert_eq!(found.len(), 2);
        assert_eq!(
            (found[0].start_ms, found[0].value.as_str()),
            (1_000, "John 3:16")
        );
        assert_eq!(
            (found[1].start_ms, found[1].value.as_str()),
            (3_000, "Psalm 23")
        );
    }
}
