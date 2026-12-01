//! The Phase 3 gate's fixture in the store: a made-up 90-minute service
//! whose sermon, 26:00 to 74:00, has 1,500 lines with word times. The lines
//! are read from `fixtures/synthetic/service-90/sermon.json`, which the
//! interface's mock core gives too (`ui/src/lib/testing/service90.ts`; a
//! unit test there keeps the two equal), so the browser and Rust timing
//! tests measure the same sermon.
//!
//! The sermon is approved with its transcript to review, as it is when a
//! person opens it to correct it. The service's lines are the sermon's
//! lines between a line every 8 seconds for the rest of the service, as one
//! recognition of the whole service gives them.

use std::path::Path;

use serde::Deserialize;
use ss_core::json::Value;
use ss_core::{SermonMetadata, Stage};
use ss_store::{
    Change, Durability, Line, NewCut, NewProject, RecognisedCue, RecognisedWord, SourceFile, Store,
};

/// The fixture's recording.
pub const PROJECT: &str = "job_90000000000000000000000000001500";
/// Its one section, the sermon.
pub const CUT: &str = "cut_1";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileCue {
    start_ms: i64,
    end_ms: i64,
    text: String,
    /// Each word's start from the line's start.
    at: Vec<i64>,
    /// Places of the unsure words.
    unsure: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    service_ms: i64,
    sermon_start_ms: i64,
    sermon_end_ms: i64,
    cues: Vec<FileCue>,
}

/// The fixture as the store takes it.
pub struct Service90 {
    pub service_ms: i64,
    pub sermon: (i64, i64),
    /// Times from the sermon's start, as recognition gives them.
    pub cues: Vec<RecognisedCue>,
}

fn read() -> File {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/synthetic/service-90/sermon.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap()
}

/// The fixture's sermon lines with their words. A word ends where the next
/// starts, the last where its line ends; an unsure word was heard with low
/// confidence.
pub fn service90() -> Service90 {
    let file = read();
    let cues = file
        .cues
        .into_iter()
        .map(|c| {
            let words: Vec<&str> = c.text.split(' ').collect();
            assert_eq!(words.len(), c.at.len(), "{}", c.text);
            RecognisedCue {
                start_ms: c.start_ms,
                end_ms: c.end_ms,
                text: format!(" {}", c.text),
                words: words
                    .iter()
                    .enumerate()
                    .map(|(i, w)| RecognisedWord {
                        start_ms: c.start_ms + c.at[i],
                        end_ms: c.at.get(i + 1).map_or(c.end_ms, |a| c.start_ms + a),
                        text: format!(" {w}"),
                        probability: if c.unsure.contains(&i) { 0.2 } else { 0.9 },
                    })
                    .collect(),
            }
        })
        .collect();
    Service90 {
        service_ms: file.service_ms,
        sermon: (file.sermon_start_ms, file.sermon_end_ms),
        cues,
    }
}

const SAID: [&str; 4] = [
    " Good morning, everyone. It is good to see you.",
    " Let us stand and sing together.",
    " Please be seated.",
    " Thank you for coming today.",
];

/// The changes that add the fixture's recording to a library.
pub fn changes(fixture: &Service90) -> Vec<Change> {
    let (from, to) = fixture.sermon;
    let mut lines: Vec<Line> = (0..fixture.service_ms / 8_000)
        .map(|i| (i * 8_000, i * 8_000 + 7_000))
        .filter(|&(s, e)| e <= from || s >= to)
        .enumerate()
        .map(|(i, (start_ms, end_ms))| Line {
            start_ms,
            end_ms,
            text: SAID[i % SAID.len()].to_owned(),
        })
        .collect();
    lines.extend(fixture.cues.iter().map(|c| Line {
        start_ms: from + c.start_ms,
        end_ms: from + c.end_ms,
        text: c.text.clone(),
    }));
    lines.sort_by_key(|l| l.start_ms);
    vec![
        Change::AddProject {
            project: NewProject {
                id: PROJECT.into(),
                folder: "/synthetic/output/service-90".into(),
                source: SourceFile {
                    path: "/synthetic/services/2026-11-29 Ninety minute service.mp4".into(),
                    size: 1,
                    mtime_ns: 1,
                    sha256: None,
                },
                duration_ms: Some(fixture.service_ms),
                metadata: SermonMetadata {
                    title: "Ninety minutes, fifteen hundred lines".into(),
                    church: "Example Church".into(),
                    preacher: "Preacher One".into(),
                    service_date: "2026-11-29".into(),
                    ..SermonMetadata::default()
                },
            },
        },
        Change::SetServiceLines {
            project: PROJECT.into(),
            lines,
            duration_ms: Some(fixture.service_ms),
        },
        Change::SetProposals {
            project: PROJECT.into(),
            proposals: Value::Array(vec![]),
            first_cut: Some(NewCut {
                id: CUT.into(),
                name: "Main Sermon".into(),
                start_ms: from,
                end_ms: to,
            }),
        },
        Change::SetCutTranscript {
            project: PROJECT.into(),
            cut: CUT.into(),
            text_bounds: (from, to),
            cues: fixture.cues.clone(),
        },
        Change::SetCutApproved {
            project: PROJECT.into(),
            cut: CUT.into(),
            approved: true,
        },
        Change::SetJobStage {
            project: PROJECT.into(),
            stage: Stage::AwaitingTextReview,
            resume_stage: None,
            error_message: None,
        },
    ]
}

/// Adds the fixture's recording to the library at `path`, made if missing.
pub fn add_to(path: &Path) -> Service90 {
    let fixture = service90();
    let store = Store::open(path).unwrap();
    store.apply(changes(&fixture), Durability::Full).unwrap();
    store.close().unwrap();
    fixture
}

#[test]
fn the_fixture_is_a_90_minute_service_with_1500_lines_in_its_sermon() {
    let fixture = service90();
    assert_eq!(fixture.service_ms, 90 * 60_000);
    assert_eq!(fixture.sermon, (26 * 60_000, 74 * 60_000));
    assert_eq!(fixture.cues.len(), 1_500);
    let span = fixture.sermon.1 - fixture.sermon.0;
    assert!(fixture.cues.iter().all(|c| c.end_ms <= span));
    let words: usize = fixture.cues.iter().map(|c| c.words.len()).sum();
    assert!(words > 15_000, "{words} words");

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite3");
    add_to(&path);
    let store = Store::open(&path).unwrap();
    let reader = store.reader().unwrap();
    let cut = reader.cuts(PROJECT).unwrap()[0].key;
    assert_eq!(reader.cues(cut).unwrap().len(), 1_500);
}
