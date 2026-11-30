//! Properties of edits: no edit moves a line's times, adds or removes a
//! line, or changes a line it does not touch, and every word typed ends up
//! in some line, in order.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use proptest::prelude::*;
use ss_core::Millis;
use ss_transcript::align::{self, Find};
use ss_transcript::{ChangeSet, Cue, Transcript};

const WORDS: &[&str] = &[
    "grace", "hope", "faith", "and", "the", "Lord", "Café", "naïve", "🙏", "Psalm", "23:1",
    "again", "a", "aa", "LORD", "the.", "—", "Habakuk",
];
const GAPS: &[&str] = &[" ", "  ", "\u{a0}", "\u{2003}", "\t", "\u{1c}"];

fn line_text() -> impl Strategy<Value = String> {
    (
        prop::bool::ANY,
        prop::collection::vec(
            (prop::sample::select(WORDS), prop::sample::select(GAPS)),
            0..7,
        ),
    )
        .prop_map(|(lead, words)| {
            let mut text = String::new();
            if lead {
                text.push(' ');
            }
            for (i, (w, gap)) in words.into_iter().enumerate() {
                if i > 0 {
                    text.push_str(gap);
                }
                text.push_str(w);
            }
            text
        })
}

fn transcript() -> impl Strategy<Value = Transcript> {
    prop::collection::vec((line_text(), 0i64..5_000, 1i64..5_000), 1..25).prop_map(|lines| {
        let mut at = 0;
        Transcript::new(
            lines
                .into_iter()
                .enumerate()
                .map(|(i, (text, gap, length))| {
                    at += gap;
                    let start = at;
                    at += length;
                    Cue {
                        id: 100 + i as i64,
                        start: Millis::from_millis(start),
                        end: Millis::from_millis(at),
                        heard: Some(text.clone()),
                        text,
                        words: Vec::new(),
                        human_edited: false,
                        checked: false,
                    }
                })
                .collect(),
        )
    })
}

/// An edit of the text as a person might make it: typing, deleting or
/// pasting at some places, including line breaks.
#[derive(Debug, Clone)]
struct Mutation {
    at: prop::sample::Index,
    remove: usize,
    insert: String,
}

fn mutation() -> impl Strategy<Value = Mutation> {
    (
        any::<prop::sample::Index>(),
        0usize..30,
        prop::collection::vec(
            prop_oneof![
                prop::sample::select(WORDS).prop_map(str::to_owned),
                prop::sample::select(GAPS).prop_map(str::to_owned),
                Just("\n".to_owned()),
                Just("x".to_owned()),
            ],
            0..6,
        )
        .prop_map(|parts| parts.concat()),
    )
        .prop_map(|(at, remove, insert)| Mutation { at, remove, insert })
}

fn mutate(text: &str, mutations: &[Mutation]) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    for m in mutations {
        let at = m.at.index(chars.len() + 1);
        let end = (at + m.remove).min(chars.len());
        chars.splice(at..end, m.insert.chars());
    }
    chars.into_iter().collect()
}

/// Applies `changes` and checks what no edit may do.
fn check(before: &Transcript, changes: &ChangeSet) -> Transcript {
    let mut after = before.clone();
    after.apply(changes);
    assert_eq!(after.cues().len(), before.cues().len());
    let mut seen = Vec::new();
    for edit in &changes.edits {
        let cue = before.cue(edit.cue).expect("only lines of the transcript");
        assert_eq!(edit.before, cue.text, "made from the current words");
        assert_ne!(edit.before, edit.after, "only lines that change");
        assert!(!seen.contains(&edit.cue), "each line once");
        seen.push(edit.cue);
    }
    for (b, a) in before.cues().iter().zip(after.cues()) {
        assert_eq!(
            (a.id, a.start, a.end),
            (b.id, b.start, b.end),
            "times never move"
        );
        assert_eq!(a.heard, b.heard, "the words as heard are kept");
        if !seen.contains(&b.id) {
            assert_eq!(a.text, b.text, "untouched lines keep their text exactly");
        }
    }
    after
}

fn all_words(t: &Transcript) -> Vec<String> {
    t.cues()
        .iter()
        .flat_map(|c| align::words(&c.text).map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 400, ..ProptestConfig::default() })]

    #[test]
    fn editing_lines_never_moves_times(
        t in transcript(),
        first in any::<prop::sample::Index>(),
        span in 0usize..6,
        mutations in prop::collection::vec(mutation(), 0..4),
    ) {
        let n = t.cues().len();
        let a = first.index(n);
        let b = (a + span).min(n - 1);
        let shown: Vec<&str> = t.cues()[a..=b].iter().map(Cue::display_text).collect();
        let shown = shown.join("\n");
        let edited = mutate(&shown, &mutations);
        let changes = t.edit_lines(t.cues()[a].id, t.cues()[b].id, &edited).unwrap();
        let after = check(&t, &changes);
        // Lines outside the range are never touched.
        for edit in &changes.edits {
            let p = t.position(edit.cue).unwrap();
            prop_assert!((a..=b).contains(&p));
        }
        // Every word typed is in some line, in order; the rest are as they were.
        let mut expected: Vec<String> = Vec::new();
        expected.extend(t.cues()[..a].iter().flat_map(|c| align::words(&c.text).map(str::to_owned).collect::<Vec<_>>()));
        expected.extend(align::words(&edited).map(str::to_owned));
        expected.extend(t.cues()[b + 1..].iter().flat_map(|c| align::words(&c.text).map(str::to_owned).collect::<Vec<_>>()));
        prop_assert_eq!(all_words(&after), expected);
        // Nothing typed: nothing changes.
        if mutations.is_empty() {
            prop_assert!(changes.is_empty());
        }
    }

    #[test]
    fn a_whole_draft_never_moves_times(
        t in transcript(),
        mutations in prop::collection::vec(mutation(), 0..6),
    ) {
        let draft = mutate(&t.readable().text, &mutations);
        let changes = t.reconcile_draft(&draft);
        let after = check(&t, &changes);
        let expected: Vec<String> = align::words(&draft).map(str::to_owned).collect();
        prop_assert_eq!(all_words(&after), expected);
    }

    #[test]
    fn replace_all_never_moves_times(
        t in transcript(),
        find in prop::sample::select(WORDS),
        with in prop::sample::select(WORDS),
        match_case in prop::bool::ANY,
        whole_word in prop::bool::ANY,
    ) {
        let find = Find { text: find.to_owned(), match_case, whole_word };
        let (changes, count) = t.replace_all(&find, with);
        check(&t, &changes);
        if count == 0 {
            prop_assert!(changes.is_empty());
        }
        prop_assert!(changes.edits.len() <= count);
    }
}
