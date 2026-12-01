//! P4-01: the text and caption exports against 1.1.1's golden files.
//!
//! For every golden cut (`fixtures/golden/*/cut_*`), each text file 1.1.1
//! wrote, in `export/` and in every package, is rebuilt from the cut's lines
//! after the review edits (`edited/sermon_cues.json`), its Readable
//! paragraphs (`edited/paragraphs.json`) and its words as first heard
//! (`transcript_state.json` `source`), and compared byte for byte with
//! long-caption splitting off. The inputs for each file are the ones
//! `tools/capture-golden/capture_golden.py` gave 1.1.1: `export_cut_artifacts`
//! and `publication.text_payloads` both write from the cut as it stands
//! after the edits.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use ss_core::Millis;
use ss_publish::text::{self, CaptionSplit};
use ss_publish::{CaptionOptions, TimedLine, srt, vtt};

fn golden() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden")
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

struct Line {
    start: Millis,
    end: Millis,
    text: String,
}

struct Cut {
    name: String,
    folder: PathBuf,
    lines: Vec<Line>,
    paragraphs: Vec<String>,
    heard: Vec<String>,
    edited_by_person: bool,
}

impl Cut {
    fn timed(&self) -> Vec<TimedLine<'_>> {
        self.lines
            .iter()
            .map(|l| TimedLine {
                start: l.start,
                end: l.end,
                text: &l.text,
            })
            .collect()
    }

    /// What this package's exporter makes for a golden file name.
    fn export(&self, name: &str) -> Option<String> {
        let timed = self.timed();
        let off = CaptionOptions::default();
        Some(match name {
            "transcript.txt" => text::easy_to_read(&self.paragraphs),
            "verbatim.txt" => text::word_for_word(
                self.lines.iter().map(|l| l.text.as_str()),
                self.edited_by_person,
            ),
            "recognized.txt" => text::as_heard(&self.heard),
            "transcript_timestamped.txt" => text::timestamped(&timed),
            "sermon.srt" => srt::srt(&timed, off),
            "sermon.vtt" => vtt::vtt(&timed, off),
            _ => return None,
        })
    }
}

fn seconds(v: &Value) -> Millis {
    Millis::from_secs_f64(v.as_f64().unwrap()).unwrap()
}

fn load_cuts() -> Vec<Cut> {
    let mut cuts = Vec::new();
    let mut fixtures: Vec<PathBuf> = fs::read_dir(golden())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("job_manifest").is_dir())
        .collect();
    fixtures.sort();
    for fixture in fixtures {
        let mut manifests: Vec<PathBuf> = fs::read_dir(fixture.join("job_manifest"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        manifests.sort();
        let manifest = json(manifests.last().unwrap());
        for cut in manifest["cuts"].as_array().unwrap() {
            let id = cut["id"].as_str().unwrap();
            let folder = fixture.join(id);
            let lines = json(&folder.join("edited/sermon_cues.json"))
                .as_array()
                .unwrap()
                .iter()
                .map(|c| Line {
                    start: seconds(&c["start"]),
                    end: seconds(&c["end"]),
                    text: c["text"].as_str().unwrap().to_owned(),
                })
                .collect();
            let state = json(&folder.join("transcript_state.json"));
            let mut paragraphs: Vec<String> = json(&folder.join("edited/paragraphs.json"))
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["text"].as_str().unwrap().to_owned())
                .collect();
            use_approved_suggestions(&state, &mut paragraphs);
            let heard = state["source"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["text"].as_str().unwrap().to_owned())
                .collect();
            cuts.push(Cut {
                name: format!("{}/{id}", fixture.file_name().unwrap().to_string_lossy()),
                folder,
                lines,
                paragraphs,
                heard,
                edited_by_person: cut["human_edited"].as_bool().unwrap(),
            });
        }
    }
    cuts
}

/// The Readable text has a used wording suggestion's words in place of its
/// line's (1.1.1 `polishing.polished_text`; the rebuild's
/// `ss_transcript::polish::polished_texts`), which `paragraphs.json` does
/// not show.
fn use_approved_suggestions(state: &Value, paragraphs: &mut [String]) {
    let Some(proposals) = state["polish_proposals"].as_array() else {
        return;
    };
    for p in proposals.iter().filter(|p| p["status"] == "approved") {
        let before = text::clean(p["before"].as_str().unwrap());
        let after = text::clean(p["after"].as_str().unwrap());
        let found: Vec<&mut String> = paragraphs
            .iter_mut()
            .filter(|t| t.contains(&before))
            .collect();
        assert_eq!(found.len(), 1, "suggestion for line {}", p["cue"]);
        for t in found {
            *t = t.replacen(&before, &after, 1);
        }
    }
}

/// Every golden text file of a cut, with where it is.
fn golden_files(cut: &Cut) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut folders = vec![cut.folder.join("export")];
    if let Ok(packages) = fs::read_dir(cut.folder.join("packages")) {
        folders.extend(packages.map(|e| e.unwrap().path()));
    }
    folders.sort();
    for folder in folders {
        let mut names: Vec<PathBuf> = fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        names.sort();
        files.extend(names);
    }
    files
}

#[test]
fn every_golden_text_export_is_reproduced_byte_for_byte() {
    let cuts = load_cuts();
    assert_eq!(cuts.len(), 5, "five golden cuts");
    let mut compared = 0;
    let mut failures = Vec::new();
    for cut in &cuts {
        for path in golden_files(cut) {
            let name = path.file_name().unwrap().to_str().unwrap();
            let Some(made) = cut.export(name) else {
                continue;
            };
            compared += 1;
            if made.as_bytes() != fs::read(&path).unwrap() {
                failures.push(path.strip_prefix(golden()).unwrap().display().to_string());
            }
        }
    }
    assert!(failures.is_empty(), "differ from 1.1.1: {failures:#?}");
    // 15 in export/ and 45 in packages.
    assert_eq!(compared, 60, "golden text files compared");
}

#[test]
fn every_kind_of_export_has_a_golden_file() {
    let cuts = load_cuts();
    for name in [
        "transcript.txt",
        "verbatim.txt",
        "recognized.txt",
        "transcript_timestamped.txt",
        "sermon.srt",
        "sermon.vtt",
    ] {
        let found = cuts.iter().any(|cut| {
            golden_files(cut)
                .iter()
                .any(|p| p.file_name().unwrap() == name)
        });
        assert!(found, "no golden {name}");
    }
}

/// The rebuild keeps the recogniser's leading space on lines no one edited,
/// even in an edited sermon (`fixtures/golden/DIFFERENCES.md`, P3-02 1);
/// 1.1.1 had cleaned every line of an edited sermon by the time it
/// exported. The word-for-word file is the same either way.
#[test]
fn word_for_word_is_the_same_from_the_rebuilds_lines() {
    for cut in load_cuts().iter().filter(|c| c.edited_by_person) {
        let kept: Vec<String> = cut.lines.iter().map(|l| format!(" {}", l.text)).collect();
        let golden_verbatim = golden_files(cut)
            .into_iter()
            .find(|p| p.file_name().unwrap() == "verbatim.txt")
            .unwrap();
        assert_eq!(
            text::word_for_word(&kept, true).as_bytes(),
            fs::read(golden_verbatim).unwrap(),
            "{}",
            cut.name
        );
        // The timed files clean each line too.
        let timed: Vec<TimedLine<'_>> = cut
            .lines
            .iter()
            .zip(&kept)
            .map(|(l, t)| TimedLine {
                start: l.start,
                end: l.end,
                text: t,
            })
            .collect();
        let export = cut.folder.join("export");
        assert_eq!(
            srt::srt(&timed, CaptionOptions::default()).as_bytes(),
            fs::read(export.join("sermon.srt")).unwrap()
        );
        assert_eq!(
            text::timestamped(&timed).as_bytes(),
            fs::read(export.join("transcript_timestamped.txt")).unwrap()
        );
    }
}

#[test]
fn the_as_heard_file_never_has_a_correction() {
    let cuts = load_cuts();
    let a = cuts.iter().find(|c| c.name == "service-a/cut_1").unwrap();
    let heard = text::as_heard(&a.heard);
    let corrected = text::word_for_word(a.lines.iter().map(|l| l.text.as_str()), true);
    assert!(heard.contains("small allotment") && !heard.contains("small community garden"));
    assert!(corrected.contains("small community garden"));
}

#[test]
fn golden_lines_are_inside_their_sermons() {
    for cut in load_cuts() {
        let timed = cut.timed();
        let last = timed.iter().map(|l| l.end).max().unwrap();
        assert_eq!(text::check_times(&timed, last), Ok(()), "{}", cut.name);
    }
}

/// With splitting on, the captions of a real-length sermon keep every word,
/// in order, within the size, and inside each line's time.
#[test]
fn split_captions_of_a_golden_sermon_stay_within_their_lines() {
    let cuts = load_cuts();
    let a = cuts.iter().find(|c| c.name == "service-a/cut_1").unwrap();
    let timed = a.timed();
    let split = CaptionSplit::USUAL;
    let options = CaptionOptions { split: Some(split) };
    let captions = text::captions(&timed, options);
    assert!(captions.len() > timed.len(), "long lines are split");
    let words: Vec<&str> = captions
        .iter()
        .flat_map(|c| c.lines.iter())
        .flat_map(|l| l.split(' '))
        .collect();
    let expected: Vec<String> = timed.iter().map(|l| text::clean(l.text)).collect();
    assert_eq!(words.join(" "), expected.join(" "));
    for c in &captions {
        assert!(c.lines.len() <= split.max_lines());
        assert!(c.start < c.end);
        let inside = timed.iter().any(|l| l.start <= c.start && c.end <= l.end);
        assert!(inside, "caption at {:?} outside its line", c.start);
        for line in &c.lines {
            let one_word = !line.contains(' ');
            assert!(line.chars().count() <= split.max_line_chars() || one_word);
        }
    }
    // The files number the split captions in turn.
    let srt = srt::srt(&timed, options);
    assert!(srt.contains(&format!("\n\n{}\n", captions.len())));
    let vtt = vtt::vtt(&timed, options);
    assert!(vtt.starts_with("WEBVTT\n\n1\n"));
    assert_eq!(vtt.matches(" --> ").count(), captions.len());
}
