//! Edit lines and timings over a real store (P3-09): join, split, add,
//! remove and retime, each one undo step on the sermon's one history, with
//! the words as first heard kept; versions that go back across them; and
//! the ported 1.1.1 tests of `tests/test_transcript_workflow.py`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{recognised, store_with};
use ss_core::Millis;
use ss_store::Store;
use ss_transcript::{EditKind, Editor, LinesError, TranscriptError};

fn ms(n: i64) -> Millis {
    Millis::from_millis(n)
}

fn lines() -> Vec<ss_store::RecognisedCue> {
    vec![
        recognised(0, 4_000, " Our reading is from James five."),
        recognised(4_000, 8_000, " Be patient until the coming"),
        recognised(8_000, 12_000, " of the Lord. See the farmer wait."),
        recognised(12_000, 16_000, " You also be patient."),
    ]
}

fn texts(editor: &Editor) -> Vec<String> {
    editor
        .transcript()
        .cues()
        .iter()
        .map(|c| c.display_text().to_owned())
        .collect()
}

fn times(editor: &Editor) -> Vec<(i64, i64)> {
    editor
        .transcript()
        .cues()
        .iter()
        .map(|c| (c.start.as_millis(), c.end.as_millis()))
        .collect()
}

fn ids(editor: &Editor) -> Vec<i64> {
    editor.transcript().cues().iter().map(|c| c.id).collect()
}

/// Every line's words as first heard, removed lines too, by id.
fn heard(store: &Store, cut: i64) -> Vec<(i64, Option<String>)> {
    let mut out: Vec<_> = store
        .reader()
        .unwrap()
        .cues_with_removed(cut)
        .unwrap()
        .into_iter()
        .map(|(c, _)| (c.id, c.heard_text))
        .collect();
    out.sort();
    out
}

fn refused(result: Result<ss_transcript::LinesDone, TranscriptError>) -> LinesError {
    match result {
        Err(TranscriptError::Lines(e)) => e,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn join_is_one_step_and_undo_brings_the_lines_back() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), lines());
    let mut editor = Editor::open(&store, cut).unwrap();
    let before = (texts(&editor), times(&editor));
    let heard_before = heard(&store, cut);
    let id = ids(&editor);

    let done = editor.join_lines(&store, &[id[2], id[1]]).unwrap();
    assert_eq!(done.added, None);
    assert_eq!(
        texts(&editor),
        [
            "Our reading is from James five.",
            "Be patient until the coming of the Lord. See the farmer wait.",
            "You also be patient."
        ]
    );
    assert_eq!(times(&editor)[1], (4_000, 12_000));
    assert_eq!(editor.removed().len(), 1);
    assert_eq!(editor.undo_state().unwrap().undo, Some(EditKind::Lines));
    // The joined line still plays its second part's words at their times.
    let joined = &editor.transcript().cues()[1];
    let of = joined
        .timed_words()
        .into_iter()
        .find(|w| &joined.text[w.range.clone()] == "farmer")
        .unwrap();
    assert!(of.start.is_some_and(|t| t >= ms(8_000)));

    // Read afresh, the store has the same.
    let reopened = Editor::open(&store, cut).unwrap();
    assert_eq!(texts(&reopened), texts(&editor));

    editor.undo(&store).unwrap();
    assert_eq!((texts(&editor), times(&editor)), before);
    assert!(editor.removed().is_empty());
    editor.redo(&store).unwrap();
    assert_eq!(texts(&editor).len(), 3);
    // The words as first heard are never changed.
    assert_eq!(heard(&store, cut), heard_before);
}

#[test]
fn split_takes_the_next_words_time_and_undo_joins_it_again() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), lines());
    let mut editor = Editor::open(&store, cut).unwrap();
    let before = (texts(&editor), times(&editor));
    let id = ids(&editor);
    let shape = editor.shape();

    // "Of the Lord. | See the farmer wait."
    let at = "of the Lord.".len();
    let done = editor.split_line(&store, id[2], at).unwrap();
    assert_ne!(editor.shape(), shape, "the lines are read again");
    let new = done.added.unwrap();
    assert_eq!(ids(&editor)[3], new);
    assert_eq!(texts(&editor)[2], "of the Lord.");
    assert_eq!(texts(&editor)[3], "See the farmer wait.");
    // Seven words over four seconds: "See" is the fourth, at 9,713 ms.
    let (a, b) = (times(&editor)[2], times(&editor)[3]);
    assert_eq!(a.0, 8_000);
    assert_eq!(a.1, b.0);
    assert_eq!(b.1, 12_000);
    assert!(b.0 > 8_000 && b.0 < 12_000);
    // The new line's words have their times.
    let line = &editor.transcript().cues()[3];
    assert!(line.timed_words().iter().all(|w| w.start.is_some()));
    assert_eq!(line.heard, None);

    // Between letters, or at an end, is refused.
    assert_eq!(
        refused(editor.split_line(&store, id[0], 2)),
        LinesError::SplitPlace
    );
    editor.undo(&store).unwrap();
    assert_eq!((texts(&editor), times(&editor)), before);
    // A removed line made by a split stays hidden after Undo.
    assert!(editor.transcript().cue(new).is_none());
}

#[test]
fn add_remove_and_retime_follow_1_1_1s_rules() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), lines());
    let mut editor = Editor::open(&store, cut).unwrap();
    let length = editor.length().unwrap();
    assert_eq!(length, ms(17_000));
    let id = ids(&editor);

    let added = editor
        .add_line(&store, ms(16_100), ms(16_900), "Amen.")
        .unwrap()
        .added
        .unwrap();
    assert_eq!(ids(&editor).last(), Some(&added));
    assert_eq!(texts(&editor).last().map(String::as_str), Some("Amen."));
    assert_eq!(
        refused(editor.add_line(&store, ms(16_000), ms(17_500), "Too late.")),
        LinesError::OutsideSermon("0:17".into())
    );

    editor
        .retime_line(&store, id[1], ms(3_500), ms(8_200))
        .unwrap();
    assert_eq!(times(&editor)[1], (3_500, 8_200));
    assert_eq!(
        refused(editor.retime_line(&store, id[1], ms(9_000), ms(9_500))),
        LinesError::StartOrder
    );
    assert_eq!(
        refused(editor.retime_line(&store, id[1], ms(5_000), ms(4_000))),
        LinesError::Order
    );

    editor.remove_lines(&store, &[id[0], added]).unwrap();
    assert_eq!(texts(&editor).len(), 3);
    let all: Vec<i64> = ids(&editor);
    assert_eq!(
        refused(editor.remove_lines(&store, &all)),
        LinesError::LastLine
    );
    // Three steps: remove, retime, add.
    for _ in 0..3 {
        editor.undo(&store).unwrap();
    }
    assert_eq!(ids(&editor), id);
    assert_eq!(times(&editor)[1], (4_000, 8_000));
    assert!(!editor.undo_state().unwrap().can_undo());
}

#[test]
fn going_back_to_a_version_brings_removed_lines_back() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), lines());
    let mut editor = Editor::open(&store, cut).unwrap();
    let before = (texts(&editor), times(&editor));
    let version = editor.save_version(&store, "Before joining").unwrap();
    let id = ids(&editor);
    editor.join_lines(&store, &[id[1], id[2]]).unwrap();
    editor
        .split_line(&store, id[0], "Our reading".len())
        .unwrap();

    let diff = editor.version_diff(version.id).unwrap();
    // The joined line, the line brought back, the split line and the new one.
    assert_eq!(diff.len(), 4, "{diff:#?}");
    assert!(diff.iter().any(|d| !d.version.removed && d.now.removed));
    editor.go_back(&store, version.id).unwrap();
    assert_eq!((texts(&editor), times(&editor)), before);
    assert!(editor.version_diff(version.id).unwrap().is_empty());
    assert_eq!(editor.undo_state().unwrap().undo, Some(EditKind::GoBack));
    editor.undo(&store).unwrap();
    assert_eq!(texts(&editor).len(), 4);
}

#[test]
fn a_boundary_move_never_brings_a_removed_line_back() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), lines());
    let mut editor = Editor::open(&store, cut).unwrap();
    let id = ids(&editor);
    editor.remove_lines(&store, &[id[3]]).unwrap();
    let details = store
        .reader()
        .unwrap()
        .cut_details(common::PROJECT)
        .unwrap();
    // Removed lines are not counted as hidden by the boundaries.
    assert_eq!(details[0].hidden_lines, 0);
    assert_eq!(details[0].lines, 3);
    store
        .apply(
            vec![ss_store::Change::MergeCutText {
                project: common::PROJECT.into(),
                cut: "cut_1".into(),
                merge: ss_store::MergeText {
                    bounds: (0, 17_000),
                    held: (0, 17_000),
                    cues: Vec::new(),
                    version: None,
                },
            }],
            ss_store::Durability::Normal,
        )
        .unwrap();
    let editor = Editor::open(&store, cut).unwrap();
    assert_eq!(texts(&editor).len(), 3);
    assert_eq!(editor.removed().len(), 1);
}

/// 1.1.1 `test_cross_cue_edits_preserve_source_and_record_alignment`: a
/// join across lines keeps the words as heard, and a time outside the
/// sermon is refused with nothing changed.
#[test]
fn ported_cross_cue_edits_preserve_source() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(
        dir.path(),
        vec![
            recognised(0, 4_000, "🙏 John speaks."),
            recognised(10_000, 15_000, " John speaks."),
        ],
    );
    let mut editor = Editor::open(&store, cut).unwrap();
    let source = heard(&store, cut);
    let id = ids(&editor);
    editor.join_lines(&store, &id).unwrap();
    editor
        .set_cue_text(&store, id[0], "🙏 Corrected across both cues.")
        .unwrap();
    assert_eq!(heard(&store, cut), source);
    assert_eq!(times(&editor), [(0, 15_000)]);
    // The second line's times are kept with it, hidden.
    assert_eq!(editor.removed()[0].start, ms(10_000));
    let length = editor.length().unwrap();
    assert!(
        editor
            .retime_line(&store, id[0], ms(20_000), ms(length.as_millis() + 1))
            .is_err()
    );
    assert_eq!(times(&editor), [(0, 15_000)]);
}

/// 1.1.1 `test_versions_restore_text_and_timing_across_restart`.
#[test]
fn ported_versions_restore_text_and_timing_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(
        dir.path(),
        vec![
            recognised(0, 4_000, "🙏 John speaks."),
            recognised(10_000, 15_000, " John speaks."),
        ],
    );
    let mut editor = Editor::open(&store, cut).unwrap();
    let before = (texts(&editor), times(&editor));
    let version = editor.save_version(&store, "Before correction").unwrap();
    let id = ids(&editor);
    editor.join_lines(&store, &id).unwrap();
    editor
        .retime_line(&store, id[0], ms(1_000), ms(15_000))
        .unwrap();
    editor
        .set_cue_text(&store, id[0], "Corrected wording")
        .unwrap();
    assert!(
        editor
            .version_diff(version.id)
            .unwrap()
            .iter()
            .any(|d| d.now.text == "Corrected wording")
    );
    editor.undo(&store).unwrap();
    editor.undo(&store).unwrap();
    assert_eq!(times(&editor)[0], (0, 15_000));
    editor.redo(&store).unwrap();
    assert_eq!(times(&editor)[0], (1_000, 15_000));
    drop(editor);
    // After closing, the version still restores the text and the times.
    let mut editor = Editor::open(&store, cut).unwrap();
    editor.go_back(&store, version.id).unwrap();
    assert_eq!((texts(&editor), times(&editor)), before);
}
