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
    fn act(&self, wording: &Wording, action: &LineAction) -> Result<CuesOutcome, LibraryError> {
        act_blocking(&self.transcripts, wording, &self.store, self.cut, action)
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
    let wording = Wording::shipped();
    let joined = o
        .act(
            &wording,
            &LineAction::Join {
                lines: vec![o.ids[0], o.ids[1]],
            },
        )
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
        .act(
            &wording,
            &LineAction::Split {
                line: o.ids[2],
                at: 9,
            },
        )
        .unwrap();
    assert_eq!(split.message, "Split the line in two.");
    assert_eq!(o.texts()[2..], ["Café — 😀", "then amen."]);
    let new_line = split.line.unwrap();
    assert!(!o.ids.contains(&new_line));
    let inside = o.act(
        &wording,
        &LineAction::Split {
            line: o.ids[2],
            at: 8,
        },
    );
    assert_eq!(
        inside,
        Err(refused(
            "Put the cursor between two words to split the line."
        ))
    );

    let added = o
        .act(
            &wording,
            &LineAction::Add {
                start_ms: 13_000,
                end_ms: 15_000,
                text: "Let us pray.".into(),
            },
        )
        .unwrap();
    assert_eq!(added.message, "Added a line.");
    assert_eq!(o.texts().last().unwrap(), "Let us pray.");
    let outside = o.act(
        &wording,
        &LineAction::Add {
            start_ms: 19_000,
            end_ms: 21_000,
            text: "Too late.".into(),
        },
    );
    assert!(
        matches!(outside, Err(LibraryError::Unavailable { message }) if message.contains("inside the sermon"))
    );

    let retimed = o
        .act(
            &wording,
            &LineAction::Retime {
                line: added.line.unwrap(),
                start_ms: 13_500,
                end_ms: 16_000,
            },
        )
        .unwrap();
    assert_eq!(retimed.message, "Changed the line's times.");
    let backwards = o.act(
        &wording,
        &LineAction::Retime {
            line: o.ids[0],
            start_ms: 3_000,
            end_ms: 2_000,
        },
    );
    assert_eq!(
        backwards,
        Err(refused("The end time must come after the start time."))
    );

    let removed = o
        .act(
            &wording,
            &LineAction::Remove {
                lines: vec![o.ids[1]],
            },
        )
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
    let wording = Wording::shipped();
    let view = view_blocking(&o.transcripts, &wording, &o.store, o.cut).unwrap();
    assert!(!view.can_tidy);
    assert_eq!(view.length, 20_000);
    let tidied = tidy_blocking(&o.transcripts, &wording, &o.store, o.cut).unwrap();
    assert_eq!(tidied.message, "The paragraphs are already tidy.");
    assert_eq!(tidied.history.undo, None);
}

/// Answers with set words, as a stand-in for the helper.
struct Says(&'static str);

impl Runner for Says {
    fn suggest(
        &self,
        _text: &str,
        _protected: &[String],
        stop: &dyn Fn() -> bool,
    ) -> Result<(String, Benchmark), PolishError> {
        if stop() {
            return Err(PolishError::Stopped);
        }
        Ok((
            self.0.to_owned(),
            Benchmark {
                elapsed_seconds: 0.5,
                input_characters: 24,
                model_bytes: 22,
                backend: "test".into(),
                runner_sha256: "r".into(),
                model_sha256: "m".into(),
            },
        ))
    }
}

fn turn_on(store: &Store) {
    store
        .apply(
            vec![Change::SetSetting {
                key: WORDING_SETTING.into(),
                value: Value::Bool(true),
            }],
            Durability::Normal,
        )
        .unwrap();
}

#[test]
fn wording_suggestions_are_off_and_not_included_by_default() {
    let o = open();
    let shipped = Wording::shipped();
    let view = view_blocking(&o.transcripts, &shipped, &o.store, o.cut).unwrap();
    assert_eq!(
        view.wording,
        WordingState::Unavailable {
            message: TURNED_OFF.into()
        }
    );
    let fake = Wording::with(Some(Arc::new(Says("x"))));
    // Even with a helper, nothing runs while the setting is off.
    assert_eq!(
        request_blocking(&o.transcripts, &fake, &o.store, o.cut, o.ids[1]),
        Err(refused(TURNED_OFF))
    );
    turn_on(&o.store);
    let view = view_blocking(&o.transcripts, &shipped, &o.store, o.cut).unwrap();
    assert_eq!(
        view.wording,
        WordingState::Unavailable {
            message: NOT_INCLUDED.into()
        }
    );
    assert_eq!(
        request_blocking(&o.transcripts, &shipped, &o.store, o.cut, o.ids[1]),
        Err(refused(NOT_INCLUDED))
    );
}

#[test]
fn a_suggestion_goes_to_passages_to_check_and_changes_no_words() {
    let o = open();
    turn_on(&o.store);
    let wording = Wording::with(Some(Arc::new(Says("Grace is going to carry us."))));
    let view = view_blocking(&o.transcripts, &wording, &o.store, o.cut).unwrap();
    assert_eq!(view.wording, WordingState::Ready);
    let request = request_blocking(&o.transcripts, &wording, &o.store, o.cut, o.ids[1]).unwrap();
    let (after, benchmark) = run_blocking(&wording, &request).unwrap();
    let kept = keep_blocking(
        &o.transcripts,
        &wording,
        &o.store,
        o.cut,
        &request,
        &after,
        &benchmark,
    )
    .unwrap();
    assert!(kept.message.starts_with("A wording suggestion was added"));
    assert_eq!(kept.history.undo, Some(StepKind::Review));
    assert_eq!(o.texts()[1], "Grace is gonna carry us.");
    let session = o.transcripts.session(&o.store, o.cut).unwrap();
    let suggestions = session.lock().unwrap().editor.suggestions().unwrap();
    assert_eq!(suggestions.len(), 1);
    assert_eq!(suggestions[0].0, 1);

    // The line changed while the helper worked: the suggestion is not kept.
    let request = request_blocking(&o.transcripts, &wording, &o.store, o.cut, o.ids[0]).unwrap();
    crate::transcript::edit_blocking(
        &o.transcripts,
        &o.store,
        o.cut,
        crate::transcript::EditSort::Edit,
        &[crate::transcript::LineEdit {
            id: o.ids[0],
            before: "We read Psalm 23 together.".into(),
            after: "We read Psalm 23.".into(),
        }],
    )
    .unwrap();
    let late = keep_blocking(
        &o.transcripts,
        &wording,
        &o.store,
        o.cut,
        &request,
        "We read it.",
        &benchmark,
    );
    assert_eq!(late, Err(refused(PolishError::LineChanged.to_string())));
}

#[test]
fn one_suggestion_at_a_time_and_stop_stops_it() {
    let wording = Wording::with(Some(Arc::new(Says("x"))));
    assert!(wording.start());
    assert!(!wording.start());
    wording.stop.store(true, Ordering::SeqCst);
    let request = WordingRequest {
        cue: 1,
        text: "Grace is gonna carry us.".into(),
        protected: Vec::new(),
    };
    assert_eq!(
        run_blocking(&wording, &request),
        Err(refused(PolishError::Stopped.to_string()))
    );
    wording.finish();
    assert!(wording.start());
    // A new suggestion starts with Stop cleared.
    assert!(!wording.stop.load(Ordering::SeqCst));
}
