//! The golden cue and paragraph outputs of 1.1.1 (`fixtures/golden/*/cut_*`):
//! paragraphs and Readable text straight after recognition, and the lines,
//! paragraphs and text after each fixture's review edits, made here through
//! the transcript model.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;

use common::{golden, golden_cues, ms, read_json};
use ss_transcript::{Find, Transcript};

/// The cuts with golden text.
const CUTS: [&str; 5] = [
    "service-a/cut_1",
    "service-b/cut_1",
    "service-b/cut_2",
    "short-clip/cut_1",
    "speech-clip/cut_1",
];

fn check_paragraphs(transcript: &Transcript, folder: &Path) {
    let readable = transcript.readable();
    let expected = read_json(&folder.join("paragraphs.json"));
    let expected = expected.as_array().unwrap();
    assert_eq!(
        readable.paragraphs.len(),
        expected.len(),
        "{}",
        folder.display()
    );
    for (ours, theirs) in readable.paragraphs.iter().zip(expected) {
        assert_eq!(
            ours.text,
            theirs["text"].as_str().unwrap(),
            "{}",
            folder.display()
        );
        assert_eq!(ours.start, ms(&theirs["start"]), "{}", folder.display());
        assert_eq!(theirs["kind"], "paragraph");
    }
    let raw = std::fs::read_to_string(folder.join("raw_text.txt")).unwrap();
    assert_eq!(readable.text, raw, "{}", folder.display());
}

fn position_of(transcript: &Transcript, words: &str) -> usize {
    transcript
        .cues()
        .iter()
        .position(|c| c.text.contains(words))
        .unwrap()
}

/// Makes the fixture's review edits (`tools/capture-golden/capture_golden.py`,
/// `Scenario.edits`) and returns the lines they touched.
fn review_edits(cut: &str, transcript: &mut Transcript) -> Vec<usize> {
    let mut touched = Vec::new();
    let correct =
        |t: &mut Transcript, touched: &mut Vec<usize>, words: &str, from: &str, to: &str| {
            // `correct_cue_text` with the line's words changed and trimmed.
            let i = position_of(t, words);
            let cue = &t.cues()[i];
            let text = cue.text.replace(from, to).trim().to_owned();
            let changes = t.set_cue_text(cue.id, &text).unwrap();
            assert_eq!(changes.edits.len(), 1);
            t.apply(&changes);
            touched.push(i);
        };
    match cut {
        "service-a/cut_1" => {
            correct(
                transcript,
                &mut touched,
                "small allotment",
                "small allotment",
                "small community garden",
            );
            correct(
                transcript,
                &mut touched,
                "flasks of tea",
                "flasks of tea",
                "flasks of coffee",
            );
        }
        "service-b/cut_1" => {
            // An approved vocabulary rule: Habakuk → Habakkuk, any capitals,
            // whole words.
            let (changes, count) = transcript.replace_all(&Find::new("Habakuk"), "Habakkuk");
            assert_eq!(count, 2);
            touched.extend(
                changes
                    .cues()
                    .iter()
                    .map(|&id| transcript.position(id).unwrap()),
            );
            transcript.apply(&changes);
            correct(
                transcript,
                &mut touched,
                "[inaudible]",
                "[inaudible]",
                "You can",
            );
            // "Format readable" changes only white space; Readable is made
            // from the lines here, so there is nothing to do.
        }
        _ => {}
    }
    touched
}

#[test]
fn paragraphs_after_recognition_match() {
    for cut in CUTS {
        let folder = golden().join(cut).join("recognized");
        let transcript = Transcript::new(golden_cues(&folder.join("sermon_cues.json")));
        check_paragraphs(&transcript, &folder);
    }
}

#[test]
fn lines_and_paragraphs_after_review_edits_match() {
    let mut kept_space = 0;
    for cut in CUTS {
        let folder = golden().join(cut);
        let mut transcript =
            Transcript::new(golden_cues(&folder.join("recognized/sermon_cues.json")));
        let touched = review_edits(cut, &mut transcript);
        let expected = golden_cues(&folder.join("edited/sermon_cues.json"));
        assert_eq!(transcript.cues().len(), expected.len());
        for (i, (ours, theirs)) in transcript.cues().iter().zip(&expected).enumerate() {
            // Edits never move a line.
            assert_eq!(
                (ours.start, ours.end),
                (theirs.start, theirs.end),
                "{cut} line {i}"
            );
            if ours.text == theirs.text {
                continue;
            }
            // 1.1.1 strips the leading space from every line when an edited
            // sermon is reopened (`docs/STATUS.md`, P1-02); here a line no
            // one touched keeps its text (DIFFERENCES.md, P3-02).
            assert_eq!(cut, "service-a/cut_1", "line {i}");
            assert!(!touched.contains(&i), "line {i}");
            assert_eq!(
                ours.text.strip_prefix(' '),
                Some(theirs.text.as_str()),
                "line {i}"
            );
            kept_space += 1;
        }
        check_paragraphs(&transcript, &folder.join("edited"));
    }
    // Every line of service-a but the one corrected.
    assert_eq!(kept_space, 71);
}

#[test]
fn a_whole_draft_with_the_same_words_changes_no_line() {
    for cut in CUTS {
        let folder = golden().join(cut);
        let transcript = Transcript::new(golden_cues(&folder.join("recognized/sermon_cues.json")));
        let raw = std::fs::read_to_string(folder.join("recognized/raw_text.txt")).unwrap();
        // 1.1.1's reopen of an edited sermon: same words, so nothing changes
        // (1.1.1 cleaned every line here).
        assert!(transcript.reconcile_draft(&raw).is_empty(), "{cut}");
        // A draft with a changed word changes only that line.
        let draft = raw.replacen("the ", "THE ", 1);
        if draft != raw {
            let changes = transcript.reconcile_draft(&draft);
            assert_eq!(changes.edits.len(), 1, "{cut}");
            assert!(changes.edits[0].after.contains("THE "));
        }
    }
}
