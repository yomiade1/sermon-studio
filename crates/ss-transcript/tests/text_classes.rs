//! White space, word characters and IGNORECASE against Python 3.11's own
//! tables (`fixtures/golden/common/python_text_classes.json`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{golden, read_json};
use ss_transcript::align::{fold, is_space, is_word_char};

fn ranges(value: &serde_json::Value) -> Vec<(u32, u32)> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r[0].as_u64().unwrap() as u32, r[1].as_u64().unwrap() as u32))
        .collect()
}

fn contains(ranges: &[(u32, u32)], c: char) -> bool {
    // Sorted, not overlapping: the last range starting at or before `c`.
    let c = u32::from(c);
    let after = ranges.partition_point(|&(a, _)| a <= c);
    after > 0 && c <= ranges[after - 1].1
}

fn all_chars() -> impl Iterator<Item = char> {
    (0..=0x10_FFFF).filter_map(char::from_u32)
}

#[test]
fn white_space_is_pythons() {
    let classes = read_json(&golden().join("common/python_text_classes.json"));
    let space = ranges(&classes["space"]);
    for c in all_chars() {
        assert_eq!(is_space(c), contains(&space, c), "U+{:04X}", u32::from(c));
    }
}

#[test]
fn ignorecase_matches_ascii_letters_as_python_does() {
    let classes = read_json(&golden().join("common/python_text_classes.json"));
    let mut expected: Vec<(u32, char)> = classes["ignorecase_letters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p[0].as_u64().unwrap() as u32,
                p[1].as_str().unwrap().chars().next().unwrap(),
            )
        })
        .collect();
    expected.sort_unstable();
    let mut found = Vec::new();
    let letters: Vec<(char, char)> = ('a'..='z').map(|l| (fold(l), l)).collect();
    for c in all_chars().filter(|c| !c.is_ascii()) {
        let folded = fold(c);
        for &(f, letter) in &letters {
            if folded == f {
                found.push((u32::from(c), letter));
            }
        }
    }
    assert_eq!(found, expected);
    for letter in 'a'..='z' {
        assert_eq!(fold(letter.to_ascii_uppercase()), fold(letter));
    }
}

#[test]
fn word_characters_add_only_letter_marks_and_newer_letters_to_pythons() {
    let classes = read_json(&golden().join("common/python_text_classes.json"));
    let word = ranges(&classes["word"]);
    let mut only_python = Vec::new();
    let mut only_here = 0usize;
    let mut only_here_latin = Vec::new();
    for c in all_chars() {
        match (contains(&word, c), is_word_char(c)) {
            (true, false) => only_python.push(u32::from(c)),
            (false, true) => {
                only_here += 1;
                if u32::from(c) < 0x0370 {
                    only_here_latin.push(u32::from(c));
                }
            }
            _ => {}
        }
    }
    println!(
        "word characters: {} only in Python, {only_here} only here",
        only_python.len()
    );
    // Every Python word character is one here (Unicode only grows).
    assert!(only_python.is_empty(), "{only_python:X?}");
    // The extra ones before Greek are the combining marks that are
    // letters (Unicode `Alphabetic`): the iota subscript and the combining
    // Latin small letters. The rest are letters added after Unicode 14.
    let mut marks = vec![0x0345];
    marks.extend(0x0363..=0x036F);
    assert_eq!(only_here_latin, marks);
}
