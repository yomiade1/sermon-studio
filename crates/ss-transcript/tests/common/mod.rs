//! Helpers shared by the transcript tests.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use std::path::{Path, PathBuf};

use ss_core::json::Value;
use ss_core::{Millis, SermonMetadata};
use ss_store::{
    Change, Durability, NewCut, NewProject, RecognisedCue, RecognisedWord, SourceFile, Store,
};
use ss_transcript::Cue;

pub const PROJECT: &str = "job_0123456789abcdef0123456789abcdef";

pub fn golden() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden")
}

pub fn read_json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Seconds as 1.1.1 stored them, in whole milliseconds.
pub fn ms(seconds: &serde_json::Value) -> Millis {
    Millis::from_millis((seconds.as_f64().unwrap() * 1000.0).round() as i64)
}

/// Golden cues (`sermon_cues.json`) as lines, heard as recognised.
pub fn golden_cues(path: &Path) -> Vec<Cue> {
    read_json(path)
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, c)| Cue {
            id: i as i64 + 1,
            start: ms(&c["start"]),
            end: ms(&c["end"]),
            text: c["text"].as_str().unwrap().to_owned(),
            heard: Some(c["text"].as_str().unwrap().to_owned()),
            words: Vec::new(),
            human_edited: false,
            checked: false,
        })
        .collect()
}

/// A recognised line with its words spread over its time, each with a
/// leading space as whisper.cpp gives them.
pub fn recognised(start: i64, end: i64, text: &str) -> RecognisedCue {
    let pieces: Vec<String> = text.split_whitespace().map(|w| format!(" {w}")).collect();
    let step = (end - start) / pieces.len().max(1) as i64;
    RecognisedCue {
        start_ms: start,
        end_ms: end,
        text: text.into(),
        words: pieces
            .iter()
            .enumerate()
            .map(|(i, w)| RecognisedWord {
                start_ms: start + i as i64 * step,
                end_ms: start + (i as i64 + 1) * step,
                text: w.clone(),
                probability: 0.9,
            })
            .collect(),
    }
}

/// A store with one project whose first cut holds `cues`. Returns the store
/// and the cut's key.
pub fn store_with(dir: &Path, cues: Vec<RecognisedCue>) -> (Store, i64) {
    let store = Store::open(&dir.join("library.sqlite3")).unwrap();
    let end = cues.last().map_or(1_000, |c| c.end_ms + 1_000);
    let changes = vec![
        Change::AddProject {
            project: NewProject {
                id: PROJECT.into(),
                folder: "/out/service_mp4".into(),
                source: SourceFile {
                    path: "/in/service.mp4".into(),
                    size: 1,
                    mtime_ns: 1,
                    sha256: None,
                },
                duration_ms: Some(end),
                metadata: SermonMetadata::default(),
            },
        },
        Change::SetProposals {
            project: PROJECT.into(),
            proposals: Value::Array(vec![]),
            first_cut: Some(NewCut {
                id: "cut_1".into(),
                name: "Sermon".into(),
                start_ms: 0,
                end_ms: end,
            }),
        },
        Change::SetCutTranscript {
            project: PROJECT.into(),
            cut: "cut_1".into(),
            text_bounds: (0, end),
            cues,
        },
    ];
    store.apply(changes, Durability::Normal).unwrap();
    let cut = store.reader().unwrap().cuts(PROJECT).unwrap()[0].key;
    (store, cut)
}

/// The recognised lines of the golden `service-a` sermon.
pub fn service_a_lines() -> Vec<RecognisedCue> {
    golden_cues(&golden().join("service-a/cut_1/recognized/sermon_cues.json"))
        .into_iter()
        .map(|c| recognised(c.start.as_millis(), c.end.as_millis(), &c.text))
        .collect()
}

/// About `chars` characters of sermon-like lines, 40 to 80 characters
/// each, a second apart.
pub fn long_lines(lines: usize) -> Vec<RecognisedCue> {
    const PHRASES: [&str; 8] = [
        " And the Lord said to them, go and tell the people what you have seen.",
        " We wait for the harvest the way the farmer waits for the rain.",
        " Be patient, and strengthen your hearts, for the coming of the Lord is near.",
        " Think of the prophets, who spoke in the name of the Lord.",
        " The fig tree does not blossom, and there is no fruit on the vine.",
        " Yet I will rejoice in the Lord, I will be joyful in God my Saviour.",
        " Grace and peace to you from God our Father.",
        " Let us pray together before we read the next passage.",
    ];
    (0..lines)
        .map(|i| {
            let start = i as i64 * 3_000;
            recognised(start, start + 2_500, PHRASES[i % PHRASES.len()])
        })
        .collect()
}
