//! The Transcript page's commands over a real store: lines as shown, edits
//! saved row by row with the lines' own white space kept, Undo and Redo,
//! Readable, versions, the spelling check, and the save cadence when the
//! app is killed during typing.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use ss_core::SermonMetadata;
use ss_core::json::Value;
use ss_store::{
    Change, Durability, NewCut, NewProject, RecognisedCue, RecognisedWord, SourceFile, Store,
};

use super::*;

const PROJECT: &str = "job_0123456789abcdef0123456789abcdef";

fn recognised(start: i64, text: &str, unsure: &str) -> RecognisedCue {
    let pieces: Vec<&str> = text.split_whitespace().collect();
    RecognisedCue {
        start_ms: start,
        end_ms: start + 2_000,
        text: format!(" {text}"),
        words: pieces
            .iter()
            .enumerate()
            .map(|(i, w)| RecognisedWord {
                start_ms: start + i as i64 * 200,
                end_ms: start + i as i64 * 200 + 180,
                text: format!(" {w}"),
                probability: if *w == unsure { 0.2 } else { 0.9 },
            })
            .collect(),
    }
}

/// A library with one sermon of three lines, starting 60 s into the service.
fn library(path: &Path) -> Store {
    let store = Store::open(path).unwrap();
    store
        .apply(
            vec![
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
                        duration_ms: Some(600_000),
                        metadata: SermonMetadata::default(),
                    },
                },
                Change::SetProposals {
                    project: PROJECT.into(),
                    proposals: Value::Array(vec![]),
                    first_cut: Some(NewCut {
                        id: "cut_1".into(),
                        name: "Sermon".into(),
                        start_ms: 60_000,
                        end_ms: 400_000,
                    }),
                },
                Change::SetCutTranscript {
                    project: PROJECT.into(),
                    cut: "cut_1".into(),
                    text_bounds: (60_000, 400_000),
                    cues: vec![
                        recognised(0, "Grace and peace to you.", "peace"),
                        recognised(3_000, "We recieve the word with joy.", ""),
                        recognised(6_000, "Let us pray.", ""),
                    ],
                },
            ],
            Durability::Normal,
        )
        .unwrap();
    store
}

fn stored_texts(store: &Store, cut: i64) -> Vec<String> {
    store
        .reader()
        .unwrap()
        .cues(cut)
        .unwrap()
        .into_iter()
        .map(|c| c.text)
        .collect()
}

fn edit(text: &TranscriptView, line: usize, after: &str) -> LineEdit {
    LineEdit {
        id: text.lines[line].id,
        before: text.lines[line].text.clone(),
        after: after.to_owned(),
    }
}

#[test]
fn lines_are_shown_without_their_padding_and_saved_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let store = library(&dir.path().join("library.sqlite3"));
    let transcripts = Transcripts::default();
    let view = open_blocking(&transcripts, &store, PROJECT).unwrap();
    assert_eq!(view.offset, 60_000);
    assert_eq!(view.lines.len(), 3);
    let first = &view.lines[0];
    assert_eq!(first.text, "Grace and peace to you.");
    assert_eq!(first.heard.as_deref(), Some("Grace and peace to you."));
    // Word places count UTF-16 units of the line as shown; "peace" is unsure.
    assert_eq!((first.words[2].from, first.words[2].to), (10, 15));
    assert!(first.words[2].unsure);
    assert_eq!(first.words[2].start, Some(400));
    assert!(!first.words[0].unsure);
    assert_eq!(first.heard_words.len(), 5);
    assert!(first.heard_words[2].unsure);
    assert_eq!(view.history.undo, None);

    let cut = i64::from(view.cut);
    let before = stored_texts(&store, cut);
    let out = edit_blocking(
        &transcripts,
        &store,
        cut,
        EditSort::Typing,
        &[edit(&view, 1, "We receive the word with joy.")],
    )
    .unwrap();
    // Only that line was written, with its leading space kept.
    let after = stored_texts(&store, cut);
    assert_eq!(after[0], before[0]);
    assert_eq!(after[1], " We receive the word with joy.");
    assert_eq!(after[2], before[2]);
    assert_eq!(out.lines.len(), 1);
    assert_eq!(out.lines[0].text, "We receive the word with joy.");
    // The changed word has no time; the others keep theirs.
    assert_eq!(out.lines[0].words[1].start, None);
    assert_eq!(out.lines[0].words[2].start, Some(3_400));
    assert_eq!(out.lines[0].misspelt, None);
    assert_eq!(out.history.undo, Some(StepKind::Typing));

    // A line that no longer reads as the edit says is refused, nothing saved.
    assert!(
        edit_blocking(
            &transcripts,
            &store,
            cut,
            EditSort::Typing,
            &[edit(&view, 1, "Something else.")],
        )
        .is_err()
    );
    assert_eq!(stored_texts(&store, cut), after);

    let undone = undo_blocking(&transcripts, &store, cut, false).unwrap();
    assert_eq!(undone.lines[0].text, "We recieve the word with joy.");
    assert_eq!(undone.history.redo, Some(StepKind::Typing));
    assert_eq!(stored_texts(&store, cut), before);
    let redone = undo_blocking(&transcripts, &store, cut, true).unwrap();
    assert_eq!(redone.lines[0].text, "We receive the word with joy.");
}

#[test]
fn changes_made_elsewhere_are_picked_up_and_share_one_undo_history() {
    let dir = tempfile::tempdir().unwrap();
    let store = library(&dir.path().join("library.sqlite3"));
    let transcripts = Transcripts::default();
    let view = open_blocking(&transcripts, &store, PROJECT).unwrap();
    assert_eq!(view.cut_id, "cut_1");
    let cut = i64::from(view.cut);
    // Passages to check saves through its own editor.
    let mut other = Editor::open(&store, cut).unwrap();
    other
        .set_cue_text(
            &store,
            i64::from(view.lines[0].id),
            " Grace and mercy to you.",
        )
        .unwrap();
    let out = refresh_blocking(&transcripts, &store, cut).unwrap();
    assert_eq!(out.lines.len(), 1);
    assert_eq!(out.lines[0].text, "Grace and mercy to you.");
    assert_eq!(out.history.undo, Some(StepKind::Typing));
    // An edit made from the page's own words saves; Undo takes the latest step.
    edit_blocking(
        &transcripts,
        &store,
        cut,
        EditSort::Edit,
        &[LineEdit {
            id: view.lines[2].id,
            before: "Let us pray.".into(),
            after: "Let us all pray.".into(),
        }],
    )
    .unwrap();
    let undone = undo_blocking(&transcripts, &store, cut, false).unwrap();
    assert_eq!(undone.lines[0].text, "Let us pray.");
    let undone = undo_blocking(&transcripts, &store, cut, false).unwrap();
    assert_eq!(undone.lines[0].text, "Grace and peace to you.");
}

#[test]
fn padding_is_put_back_around_the_line_as_shown() {
    assert_eq!(restore_padding(" Grace.", "Peace."), " Peace.");
    assert_eq!(restore_padding(" Grace. ", "Peace."), " Peace. ");
    assert_eq!(restore_padding("Grace.", "Peace."), "Peace.");
    assert_eq!(restore_padding("   ", "Peace."), "   Peace.");
    assert_eq!(restore_padding(" Grace.", ""), "");
    assert_eq!(utf16_at("é😀a", "é😀".len()), 3);
}

#[test]
fn the_commands_answer_through_the_bridge() {
    let dir = tempfile::tempdir().unwrap();
    library(&dir.path().join(crate::LIBRARY_FILE))
        .close()
        .unwrap();
    let app = crate::tests::app(&dir);
    let window = crate::tests::window(&app, "main");
    let view: TranscriptView = serde_json::from_value(
        crate::tests::invoke(
            &window,
            "transcript_open",
            serde_json::json!({ "id": PROJECT }),
        )
        .unwrap(),
    )
    .unwrap();
    let cut = view.cut;
    let spelling = crate::tests::invoke(
        &window,
        "transcript_spelling",
        serde_json::json!({ "cut": cut }),
    )
    .unwrap();
    let spelling: Vec<LineSpelling> = serde_json::from_value(spelling).unwrap();
    assert_eq!(spelling.len(), 1);
    assert_eq!(spelling[0].id, view.lines[1].id);
    assert_eq!(spelling[0].misspelt, [Span { from: 3, to: 10 }]);

    let out: EditOutcome = serde_json::from_value(
        crate::tests::invoke(
            &window,
            "transcript_edit",
            serde_json::json!({
                "cut": cut,
                "sort": "typing",
                "edits": [{ "id": view.lines[2].id, "before": "Let us pray.", "after": "Let us prey." }],
            }),
        )
        .unwrap(),
    )
    .unwrap();
    // Once loaded, every save checks the changed lines' spelling too.
    assert_eq!(out.lines[0].misspelt, Some(vec![]));

    let suggestions: Vec<String> = serde_json::from_value(
        crate::tests::invoke(
            &window,
            "transcript_suggest",
            serde_json::json!({ "word": "recieve" }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(suggestions.first().map(String::as_str), Some("receive"));
    crate::tests::invoke(
        &window,
        "transcript_add_word",
        serde_json::json!({ "cut": cut, "word": "recieve" }),
    )
    .unwrap();
    let spelling: Vec<LineSpelling> = serde_json::from_value(
        crate::tests::invoke(
            &window,
            "transcript_spelling",
            serde_json::json!({ "cut": cut }),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(spelling.is_empty());
    // Added to Added words, the library's list, not to Church names.
    let words: crate::vocabulary::VocabularyView = serde_json::from_value(
        crate::tests::invoke(&window, "vocabulary_get", serde_json::json!({ "cut": cut })).unwrap(),
    )
    .unwrap();
    assert_eq!(words.lists[0].name, "Church names");
    assert!(words.lists[0].terms.is_empty());
    assert_eq!(words.lists[4].name, "Added words");
    assert_eq!(words.lists[4].terms, ["recieve"]);

    let replaced: ReplaceOutcome = serde_json::from_value(
        crate::tests::invoke(
            &window,
            "transcript_replace_all",
            serde_json::json!({ "cut": cut, "find": "us", "replacement": "we", "matchCase": false, "wholeWord": true }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(replaced.count, 1);
    assert_eq!(replaced.outcome.history.undo, Some(StepKind::Replace));

    let paragraphs: Vec<ParagraphView> = serde_json::from_value(
        crate::tests::invoke(
            &window,
            "transcript_readable",
            serde_json::json!({ "cut": cut }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(paragraphs.len(), 1);
    assert_eq!(paragraphs[0].first, view.lines[0].id);
    assert!(paragraphs[0].text.ends_with("Let we prey."));

    let versions: Vec<VersionItem> = serde_json::from_value(
        crate::tests::invoke(
            &window,
            "transcript_version_save",
            serde_json::json!({ "cut": cut, "name": "Before the last fix" }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(versions.len(), 1);
    assert!(!versions[0].old);
    crate::tests::invoke(
        &window,
        "transcript_undo",
        serde_json::json!({ "cut": cut }),
    )
    .unwrap();
    let diff: Vec<LineDiffView> = serde_json::from_value(
        crate::tests::invoke(
            &window,
            "transcript_version_diff",
            serde_json::json!({ "cut": cut, "version": versions[0].id }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(diff.len(), 1);
    assert_eq!(diff[0].time, "0:06");
    assert_eq!(
        diff[0].pieces,
        [
            DiffPiece {
                side: DiffSide::Same,
                text: "Let".into()
            },
            DiffPiece {
                side: DiffSide::Removed,
                text: "we".into()
            },
            DiffPiece {
                side: DiffSide::Added,
                text: "us".into()
            },
            DiffPiece {
                side: DiffSide::Same,
                text: "prey.".into()
            },
        ]
    );
    let back: EditOutcome = serde_json::from_value(
        crate::tests::invoke(
            &window,
            "transcript_version_go_back",
            serde_json::json!({ "cut": cut, "version": versions[0].id }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(back.lines[0].text, "Let we prey.");
    assert_eq!(back.history.undo, Some(StepKind::GoBack));

    // Delete the version, and Undo brings it back; the text never changes.
    let call = |cmd: &str| -> Vec<VersionItem> {
        serde_json::from_value(
            crate::tests::invoke(
                &window,
                cmd,
                serde_json::json!({ "cut": cut, "version": versions[0].id }),
            )
            .unwrap(),
        )
        .unwrap()
    };
    assert!(call("transcript_version_delete").is_empty());
    assert!(
        crate::tests::invoke(
            &window,
            "transcript_version_diff",
            serde_json::json!({ "cut": cut, "version": versions[0].id }),
        )
        .is_err()
    );
    assert_eq!(call("transcript_version_restore"), versions);
    let reopened: TranscriptView = serde_json::from_value(
        crate::tests::invoke(
            &window,
            "transcript_open",
            serde_json::json!({ "id": PROJECT }),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(reopened.lines.iter().any(|l| l.text == "Let we prey."));
    crate::tests::invoke(
        &window,
        "transcript_close",
        serde_json::json!({ "cut": cut }),
    )
    .unwrap();
}

// ---------------------------------------------------------------------------
// Killed during typing
// ---------------------------------------------------------------------------

const CHILD_DIR: &str = "SS_TYPING_CHILD_DIR";
const TYPED: &str = " and so the farmer waits for the precious fruit of the earth";

fn typed(n: usize) -> String {
    format!("Let us pray{}", &TYPED[..n])
}

/// The child: types into the third line one keystroke at a time, as the
/// interface sends them (each saved before the next is sent), saying
/// `typing n` before each save and `saved n` once it is committed. Runs
/// only when the test below starts it.
#[test]
#[ignore = "started by typing_killed_loses_at_most_the_keystroke_being_saved"]
fn typing_child() {
    let Some(dir) = std::env::var_os(CHILD_DIR) else {
        return;
    };
    let store = Store::open(&Path::new(&dir).join("library.sqlite3")).unwrap();
    let transcripts = Transcripts::default();
    let view = open_blocking(&transcripts, &store, PROJECT).unwrap();
    let mut out = std::io::stdout().lock();
    let mut before = "Let us pray.".to_owned();
    for n in 1..=TYPED.len() {
        let after = format!("{}.", typed(n));
        writeln!(out, "typing {n}").unwrap();
        out.flush().unwrap();
        edit_blocking(
            &transcripts,
            &store,
            i64::from(view.cut),
            EditSort::Typing,
            &[LineEdit {
                id: view.lines[2].id,
                before: before.clone(),
                after: after.clone(),
            }],
        )
        .unwrap();
        writeln!(out, "saved {n}").unwrap();
        out.flush().unwrap();
        before = after;
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    // Wait to be killed.
    std::thread::sleep(std::time::Duration::from_secs(60));
}

/// A kill during typing loses at most the keystroke being saved: every
/// keystroke acknowledged is in the store after a restart, and the store
/// is at most one keystroke behind the last one typed.
#[test]
fn typing_killed_loses_at_most_the_keystroke_being_saved() {
    // Killed just after a save, and while a keystroke is being saved.
    for (kill_after, while_saving) in [(1usize, false), (17, true), (40, true), (55, false)] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite3");
        library(&path).close().unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "transcript::tests::typing_child",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_DIR, dir.path())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let (mut typing, mut saved) = (0usize, 0usize);
        let mut killed = false;
        for line in lines.by_ref() {
            let line = line.unwrap();
            if let Some(n) = line.rsplit_once("typing ").map(|(_, n)| n) {
                typing = n.parse().unwrap();
            } else if let Some(n) = line.rsplit_once("saved ").map(|(_, n)| n) {
                saved = n.parse().unwrap();
            }
            if (if while_saving { typing } else { saved }) >= kill_after {
                child.kill().unwrap();
                killed = true;
                break;
            }
        }
        // What the child wrote before it died is still in the pipe. (The
        // test harness may print its own words before the first line.)
        for line in lines {
            let Ok(line) = line else { break };
            if let Some(n) = line.rsplit_once("typing ").map(|(_, n)| n) {
                typing = typing.max(n.parse().unwrap());
            } else if let Some(n) = line.rsplit_once("saved ").map(|(_, n)| n) {
                saved = saved.max(n.parse().unwrap());
            }
        }
        child.wait().unwrap();
        assert!(killed, "the child never saved {kill_after} keystrokes");

        let store = Store::open(&path).unwrap();
        let cut = store.reader().unwrap().cuts(PROJECT).unwrap()[0].key;
        let text = stored_texts(&store, cut)[2].clone();
        let kept = (0..=TYPED.len())
            .find(|&n| {
                text == if n == 0 {
                    " Let us pray.".to_owned()
                } else {
                    format!(" {}.", typed(n))
                }
            })
            .unwrap_or_else(|| panic!("unexpected text after the kill: {text:?}"));
        assert!(
            kept >= saved,
            "an acknowledged keystroke was lost: saved {saved}, kept {kept}, typing {typing}"
        );
        assert!(
            typing.saturating_sub(kept) <= 1 && kept <= typing,
            "typed {typing}, kept {kept}: more than the last keystroke lost"
        );
        eprintln!(
            "killed (while saving: {while_saving}): typed {typing}, saved {saved}, kept {kept}"
        );
        // The undo history survived too.
        let editor = Editor::open(&store, cut).unwrap();
        assert!(editor.undo_state().unwrap().can_undo());
    }
}
