#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use ss_core::SermonMetadata;
use ss_store::{Line, NewCut, NewProject, RecognisedCue, SourceFile};

const PROJECT: &str = "job_0123456789abcdef0123456789abcdef";
const SECONDS: i64 = 24;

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
                        duration_ms: Some(SECONDS * 1000),
                        metadata: SermonMetadata::default(),
                    },
                },
                Change::SetServiceLines {
                    project: PROJECT.into(),
                    lines: vec![Line {
                        start_ms: 0,
                        end_ms: SECONDS * 1000,
                        text: " Words.".into(),
                    }],
                    duration_ms: Some(SECONDS * 1000),
                },
                Change::SetProposals {
                    project: PROJECT.into(),
                    proposals: ss_core::json::Value::Array(vec![]),
                    first_cut: Some(NewCut {
                        id: "cut_1".into(),
                        name: "Sermon".into(),
                        start_ms: 6_000,
                        end_ms: 18_000,
                    }),
                },
                Change::SetCutTranscript {
                    project: PROJECT.into(),
                    cut: "cut_1".into(),
                    text_bounds: (6_000, 18_000),
                    cues: vec![RecognisedCue {
                        start_ms: 0,
                        end_ms: 4_000,
                        text: " Good morning.".into(),
                        words: Vec::new(),
                    }],
                },
            ],
            Durability::Normal,
        )
        .unwrap();
    store
}

/// Two voices taking turns every 6 seconds: a square wave and noise.
struct TwoVoices {
    calls: std::sync::atomic::AtomicU32,
}

impl Audio for TwoVoices {
    fn stream(&self, sink: &mut dyn SampleSink, cancel: &Cancel) -> Result<(), MediaError> {
        self.calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut state: i64 = 7;
        let total = usize::try_from(SECONDS).unwrap() * 16_000;
        let mut block = Vec::new();
        for i in 0..total {
            let second = i / 16_000;
            let v = if (second / 6) % 2 == 0 {
                if i % 80 < 40 { 6000 } else { -6000 }
            } else {
                state = (state * 1_103_515_245 + 12_345) % 2_147_483_648;
                (state >> 16) - 16_384
            };
            block.push(v as f32 / 32_768.0);
            if block.len() == 8_000 {
                if cancel.is_cancelled() {
                    return Err(MediaError::Cancelled);
                }
                sink.samples(&block)?;
                block.clear();
            }
        }
        sink.samples(&block)
    }
}

fn voices() -> TwoVoices {
    TwoVoices {
        calls: std::sync::atomic::AtomicU32::new(0),
    }
}

#[test]
fn changes_are_saved_and_undone_one_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let empty = get(&store, PROJECT, "cut_1").unwrap();
    assert_eq!(empty.summary, "No parts yet");
    assert_eq!(
        (empty.sermon_start_ms, empty.sermon_end_ms),
        (6_000, 18_000)
    );
    assert_eq!(empty.duration_ms, Some(24_000));
    assert_eq!(empty.undo, None);

    let added = change(
        &store,
        PROJECT,
        "cut_1",
        &SpeakerChange::AddSpeaker {
            name: " Pastor Ann ".into(),
        },
    )
    .unwrap();
    assert_eq!(added.message, "Speaker added.");
    assert_eq!(added.focus.as_deref(), Some("speaker_1"));
    assert_eq!(added.view.speakers[0].name, "Pastor Ann");
    assert_eq!(added.view.undo.as_deref(), Some("Undo speaker change"));

    let part = change(
        &store,
        PROJECT,
        "cut_1",
        &SpeakerChange::AddPart { start_ms: 7_000 },
    )
    .unwrap();
    let id = part.view.parts[0].id;
    assert_eq!(part.focus, Some(id.to_string()));
    assert_eq!(
        (part.view.parts[0].start_ms, part.view.parts[0].end_ms),
        (7_000, 9_000)
    );
    let set = change(
        &store,
        PROJECT,
        "cut_1",
        &SpeakerChange::SetPart {
            id,
            start_ms: 7_000,
            end_ms: 9_500,
            speaker: "speaker_1".into(),
            overlap: false,
            checked: true,
        },
    )
    .unwrap();
    assert_eq!(set.message, "Part saved: Pastor Ann.");
    assert_eq!(set.view.summary, "1 part, 1 checked");
    assert_eq!(set.view.speakers[0].parts, 1);
    let preacher = change(
        &store,
        PROJECT,
        "cut_1",
        &SpeakerChange::ChoosePreacher {
            key: "speaker_1".into(),
        },
    )
    .unwrap();
    assert_eq!(preacher.message, "Pastor Ann is the preacher.");
    assert_eq!(preacher.view.preacher, "speaker_1");

    // A part past the end of the recording is refused; nothing changes.
    let refused = change(
        &store,
        PROJECT,
        "cut_1",
        &SpeakerChange::SetPart {
            id,
            start_ms: 7_000,
            end_ms: 25_000,
            speaker: String::new(),
            overlap: false,
            checked: false,
        },
    );
    assert!(matches!(refused, Err(SpeakerError::Refused { .. })));
    assert_eq!(get(&store, PROJECT, "cut_1").unwrap(), preacher.view);

    let undone = undo(&store, PROJECT, "cut_1").unwrap();
    assert_eq!(undone.message, "Undone: speaker change.");
    assert_eq!(undone.view.preacher, "");
    let removed = change(&store, PROJECT, "cut_1", &SpeakerChange::RemovePart { id }).unwrap();
    assert_eq!(removed.message, "Part removed.");
    assert!(removed.view.parts.is_empty());
    for _ in 0..3 {
        undo(&store, PROJECT, "cut_1").unwrap();
    }
    let back = undo(&store, PROJECT, "cut_1").unwrap();
    assert!(back.view.speakers.is_empty());
    assert_eq!(
        undo(&store, PROJECT, "cut_1").unwrap().message,
        "There is nothing to undo."
    );
}

#[test]
fn a_guess_finds_two_voices_and_is_undone_whole() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let guesses = Guesses::default();
    let audio = voices();
    let outcome = guess(&store, Some(&audio), &guesses, PROJECT, "cut_1", 2).unwrap();
    assert_eq!(
        outcome.message,
        "Guesses are ready: 2 speakers. Listen to each part and correct any that are wrong."
    );
    let view = &outcome.view;
    assert!(view.guessed);
    assert_eq!(view.parts.len(), 12);
    let pattern: String = view
        .parts
        .iter()
        .map(|p| match p.speaker.as_str() {
            "speaker_1" => '1',
            "speaker_2" => '2',
            _ => '.',
        })
        .collect();
    assert_eq!(pattern, "111222111222");
    assert!(view.parts.iter().all(|p| !p.checked && !p.overlap));
    assert_eq!(view.undo.as_deref(), Some("Undo speaker change"));
    let undone = undo(&store, PROJECT, "cut_1").unwrap();
    assert!(undone.view.parts.is_empty());
    assert!(!undone.view.guessed);

    // Asking for too many or none is refused before the audio is read.
    for count in [0, 13] {
        assert!(matches!(
            guess(&store, Some(&audio), &guesses, PROJECT, "cut_1", count),
            Err(SpeakerError::Refused { .. })
        ));
    }
    assert_eq!(audio.calls.load(std::sync::atomic::Ordering::Relaxed), 1);
}

#[test]
fn a_stopped_guess_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let cancel = Cancel::new();
    cancel.cancel();
    let stopped = run_guess(&voices(), &[(0.0, 24.0)], 24_000, 2, &cancel);
    assert_eq!(stopped, Err(SpeakerError::Stopped));
    // Only one guess runs at a time.
    let guesses = Guesses::default();
    let running = guesses.start().unwrap();
    assert!(matches!(
        guess(&store, Some(&voices()), &guesses, PROJECT, "cut_1", 2),
        Err(SpeakerError::Refused { .. })
    ));
    assert!(guesses.stop());
    assert!(running.is_cancelled());
    guesses.finish();
    assert!(!guesses.stop());
    assert!(get(&store, PROJECT, "cut_1").unwrap().parts.is_empty());
}

#[test]
fn audio_of_another_length_is_not_used() {
    let cancel = Cancel::new();
    // The library says 60 seconds; the audio has 24.
    let wrong = run_guess(&voices(), &[(0.0, 24.0)], 60_000, 2, &cancel);
    assert!(matches!(wrong, Err(SpeakerError::Unavailable { .. })));
}
