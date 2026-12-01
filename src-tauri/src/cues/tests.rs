#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::transcript::{StepKind, open_blocking, undo_blocking};
use ss_core::SermonMetadata;
use ss_core::json::Value;
use ss_store::{Change, Durability, NewCut, NewProject, RecognisedCue, RecognisedWord, SourceFile};

const PROJECT: &str = "job_0123456789abcdef0123456789abcdef";

fn line(start: i64, end: i64, text: &str) -> RecognisedCue {
    let pieces: Vec<String> = text.split_whitespace().map(|w| format!(" {w}")).collect();
    let step = (end - start) / i64::try_from(pieces.len().max(1)).unwrap();
    RecognisedCue {
        start_ms: start,
        end_ms: end,
        text: format!(" {text}"),
        words: pieces
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let i = i64::try_from(i).unwrap();
                RecognisedWord {
                    start_ms: start + i * step,
                    end_ms: start + (i + 1) * step,
                    text: w.clone(),
                    probability: 0.9,
                }
            })
            .collect(),
    }
}

fn store(dir: &std::path::Path) -> Store {
    let store = Store::open(&dir.join("library.sqlite3")).unwrap();
    store
        .apply(
            vec![
                Change::AddProject {
                    project: NewProject {
                        id: PROJECT.into(),
                        folder: "/out/service".into(),
                        source: SourceFile {
                            path: "/in/service.mp4".into(),
                            size: 1,
                            mtime_ns: 1,
                            sha256: None,
                        },
                        duration_ms: Some(20_000),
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
                        end_ms: 20_000,
                    }),
                },
                Change::SetCutTranscript {
                    project: PROJECT.into(),
                    cut: "cut_1".into(),
                    text_bounds: (0, 20_000),
                    cues: vec![
                        line(0, 4_000, "We read Psalm 23 together."),
                        line(4_000, 8_000, "Grace is gonna carry us."),
                        line(8_000, 12_000, "Café — 😀 then amen."),
                    ],
                },
            ],
            Durability::Normal,
        )
        .unwrap();
    store
}

struct Open {
    _dir: tempfile::TempDir,
    store: Store,
    transcripts: Transcripts,
    cut: i64,
    ids: Vec<u32>,
}

fn open() -> Open {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let transcripts = Transcripts::default();
    let view = open_blocking(&transcripts, &store, PROJECT).unwrap();
    Open {
        _dir: dir,
        cut: i64::from(view.cut),
        ids: view.lines.iter().map(|l| l.id).collect(),
        store,
        transcripts,
    }
}

impl Open {
    fn act(&self, action: &LineAction) -> Result<CuesOutcome, LibraryError> {
        act_blocking(&self.transcripts, &self.store, self.cut, action)
    }

    fn texts(&self) -> Vec<String> {
        open_blocking(&self.transcripts, &self.store, PROJECT)
            .unwrap()
            .lines
            .into_iter()
            .map(|l| l.text)
            .collect()
    }
}

fn refused(message: &str) -> LibraryError {
    LibraryError::Unavailable {
        message: message.to_owned(),
    }
}

#[test]
fn utf16_places_become_byte_places() {
    let text = "Café — 😀 then";
    assert_eq!(byte_at(text, 0), Some(0));
    assert_eq!(byte_at(text, 4), Some(5));
    // The emoji is two UTF-16 units: inside it is no place.
    assert_eq!(byte_at(text, 8), None);
    assert_eq!(byte_at(text, 9), Some(text.find(" then").unwrap()));
    assert_eq!(byte_at(text, 14), Some(text.len()));
    assert_eq!(byte_at(text, 15), None);
}

#[test]
fn lines_are_joined_split_added_retimed_and_removed_each_one_undo_step() {
    let o = open();
    let joined = o
        .act(&LineAction::Join {
            lines: vec![o.ids[0], o.ids[1]],
        })
        .unwrap();
    assert_eq!(joined.message, "Joined 2 lines.");
    assert_eq!(joined.line, Some(o.ids[0]));
    assert_eq!(joined.history.undo, Some(StepKind::Lines));
    assert_eq!(
        o.texts(),
        [
            "We read Psalm 23 together. Grace is gonna carry us.",
            "Café — 😀 then amen."
        ]
    );
    undo_blocking(&o.transcripts, &o.store, o.cut, false).unwrap();
    assert_eq!(o.texts().len(), 3);

    // Split the third line after the emoji, counted as the editor counts.
    let split = o
        .act(&LineAction::Split {
            line: o.ids[2],
            at: 9,
        })
        .unwrap();
    assert_eq!(split.message, "Split the line in two.");
    assert_eq!(o.texts()[2..], ["Café — 😀", "then amen."]);
    let new_line = split.line.unwrap();
    assert!(!o.ids.contains(&new_line));
    let inside = o.act(&LineAction::Split {
        line: o.ids[2],
        at: 8,
    });
    assert_eq!(
        inside,
        Err(refused(
            "Put the cursor between two words to split the line."
        ))
    );

    let added = o
        .act(&LineAction::Add {
            start_ms: 13_000,
            end_ms: 15_000,
            text: "Let us pray.".into(),
        })
        .unwrap();
    assert_eq!(added.message, "Added a line.");
    assert_eq!(o.texts().last().unwrap(), "Let us pray.");
    let outside = o.act(&LineAction::Add {
        start_ms: 19_000,
        end_ms: 21_000,
        text: "Too late.".into(),
    });
    assert!(
        matches!(outside, Err(LibraryError::Unavailable { message }) if message.contains("inside the sermon"))
    );

    let retimed = o
        .act(&LineAction::Retime {
            line: added.line.unwrap(),
            start_ms: 13_500,
            end_ms: 16_000,
        })
        .unwrap();
    assert_eq!(retimed.message, "Changed the line's times.");
    let backwards = o.act(&LineAction::Retime {
        line: o.ids[0],
        start_ms: 3_000,
        end_ms: 2_000,
    });
    assert_eq!(
        backwards,
        Err(refused("The end time must come after the start time."))
    );

    let removed = o
        .act(&LineAction::Remove {
            lines: vec![o.ids[1]],
        })
        .unwrap();
    assert_eq!(removed.message, "Removed 1 line. Undo brings it back.");
    assert_eq!(removed.line, None);
    assert!(!o.texts().contains(&"Grace is gonna carry us.".to_owned()));
    undo_blocking(&o.transcripts, &o.store, o.cut, false).unwrap();
    assert!(o.texts().contains(&"Grace is gonna carry us.".to_owned()));
}

#[test]
fn a_sermon_made_here_has_nothing_to_tidy() {
    let o = open();
    let view = view_blocking(&o.transcripts, &o.store, o.cut).unwrap();
    assert!(!view.can_tidy);
    assert_eq!(view.length, 20_000);
    let tidied = tidy_blocking(&o.transcripts, &o.store, o.cut).unwrap();
    assert_eq!(tidied.message, "The paragraphs are already tidy.");
    assert_eq!(tidied.history.undo, None);
}
