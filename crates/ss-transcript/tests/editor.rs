//! The editor over a real store: row-level saves, Undo and Redo from the
//! change log (also after a crash), named versions, and the speed of
//! Replace all.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::{Duration, Instant};

use common::{PROJECT, long_lines, service_a_lines, store_with};
use ss_core::Millis;
use ss_store::{Change, Durability, Store};
use ss_transcript::{EditKind, Editor, Find, TranscriptError};

fn texts(editor: &Editor) -> Vec<String> {
    editor
        .transcript()
        .cues()
        .iter()
        .map(|c| c.text.clone())
        .collect()
}

fn times(editor: &Editor) -> Vec<(Millis, Millis)> {
    editor
        .transcript()
        .cues()
        .iter()
        .map(|c| (c.start, c.end))
        .collect()
}

/// What the store holds for the cut, read afresh.
fn stored(store: &Store, cut: i64) -> Vec<(i64, i64, String, bool)> {
    store
        .reader()
        .unwrap()
        .cues(cut)
        .unwrap()
        .into_iter()
        .map(|c| (c.start_ms, c.end_ms, c.text, c.human_edited))
        .collect()
}

#[test]
fn an_edit_saves_only_the_lines_it_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), service_a_lines());
    let mut editor = Editor::open(&store, cut).unwrap();
    let before = stored(&store, cut);
    let heard: Vec<_> = editor
        .transcript()
        .cues()
        .iter()
        .map(|c| c.heard.clone())
        .collect();
    let ids: Vec<i64> = editor.transcript().cues().iter().map(|c| c.id).collect();
    let since = store.reader().unwrap().latest_change(PROJECT).unwrap();

    // Two lines shown, edited across the break between them.
    let shown = format!(
        "{}\n{}",
        editor.transcript().cues()[3].display_text(),
        editor.transcript().cues()[4].display_text()
    );
    let edited = shown
        .replace("to God.", "to God!")
        .replace("\nLet us pray.", " Let us pray now.");
    let changed = editor.edit_lines(&store, ids[3], ids[4], &edited).unwrap();
    assert_eq!(changed, [ids[3], ids[4]]);

    let after = stored(&store, cut);
    for (i, (b, a)) in before.iter().zip(&after).enumerate() {
        assert_eq!((a.0, a.1), (b.0, b.1), "times never move");
        if i == 3 || i == 4 {
            assert!(a.3, "marked as edited by a person");
        } else {
            assert_eq!(a, b, "line {i} untouched");
        }
    }
    assert!(after[3].2.ends_with("to God!"));
    assert!(after[4].2.starts_with("Let us pray now."));
    // One logged change per line, and the words as heard are kept.
    let log = store
        .reader()
        .unwrap()
        .changes(PROJECT, since, 100)
        .unwrap();
    assert_eq!(log.len(), 2);
    assert!(log.iter().all(|c| c.kind == "cue.text"));
    let reopened = Editor::open(&store, cut).unwrap();
    assert_eq!(reopened.transcript(), editor.transcript());
    let heard_now: Vec<_> = reopened
        .transcript()
        .cues()
        .iter()
        .map(|c| c.heard.clone())
        .collect();
    assert_eq!(heard_now, heard);
}

#[test]
fn undo_and_redo_walk_the_history_and_keep_times() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), service_a_lines());
    let mut editor = Editor::open(&store, cut).unwrap();
    let original = texts(&editor);
    let original_times = times(&editor);
    let ids: Vec<i64> = editor.transcript().cues().iter().map(|c| c.id).collect();
    assert!(!editor.undo_state().unwrap().can_undo());

    // Typing in one line is one step.
    for text in ["I", "In", "In t", "In the beginning"] {
        editor.set_cue_text(&store, ids[0], text).unwrap();
    }
    let (count, replaced) = editor
        .replace_all(&store, &Find::new("lord"), "LORD")
        .unwrap();
    assert!(count > 3);
    let after_replace = texts(&editor);
    let state = editor.undo_state().unwrap();
    assert_eq!(state.undo, Some(EditKind::ReplaceAll));

    assert_eq!(editor.undo(&store).unwrap(), replaced);
    assert_eq!(editor.undo_state().unwrap().undo, Some(EditKind::Typing));
    assert_eq!(editor.undo(&store).unwrap(), [ids[0]]);
    assert_eq!(texts(&editor), original);
    assert!(
        editor.undo(&store).unwrap().is_empty(),
        "nothing more to undo"
    );
    assert_eq!(editor.redo(&store).unwrap(), [ids[0]]);
    assert_eq!(editor.transcript().cues()[0].text, "In the beginning");
    editor.redo(&store).unwrap();
    assert_eq!(texts(&editor), after_replace);
    assert_eq!(times(&editor), original_times);
    // The store agrees with the editor's copy.
    let fresh = Editor::open(&store, cut).unwrap();
    assert_eq!(fresh.transcript(), editor.transcript());
}

#[test]
fn a_stale_edit_is_refused_and_the_editor_catches_up() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), service_a_lines());
    let mut first = Editor::open(&store, cut).unwrap();
    let mut second = Editor::open(&store, cut).unwrap();
    let id = first.transcript().cues()[2].id;
    first
        .set_cue_text(&store, id, "From the first window.")
        .unwrap();
    // The second still has the old words: its edit is refused, not lost
    // over the first.
    let error = second
        .set_cue_text(&store, id, "From the second.")
        .unwrap_err();
    assert!(matches!(error, TranscriptError::Store(_)));
    assert!(error.to_string().contains("changed while you were editing"));
    assert_eq!(second.refresh().unwrap(), [id]);
    assert_eq!(
        second.transcript().cue(id).unwrap().text,
        "From the first window."
    );
    assert!(matches!(
        second.set_cue_text(&store, -1, "x"),
        Err(TranscriptError::NoSuchLine)
    ));
}

#[test]
fn versions_diff_and_go_back() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), service_a_lines());
    let mut editor = Editor::open(&store, cut).unwrap();
    let ids: Vec<i64> = editor.transcript().cues().iter().map(|c| c.id).collect();
    editor.set_cue_text(&store, ids[1], "Be patient.").unwrap();
    let checked = editor.save_version(&store, "Checked once").unwrap();
    assert_eq!(checked.name, "Checked once");
    let checked_text = texts(&editor);
    assert!(editor.version_diff(checked.id).unwrap().is_empty());

    editor
        .set_cue_text(&store, ids[1], "Be very patient.")
        .unwrap();
    editor
        .set_cue_text(&store, ids[5], "Something new.")
        .unwrap();
    // A retimed line (as Lines and timings will do) goes back too.
    store
        .apply(
            vec![Change::SetCueTimes {
                cue: ids[6],
                start_ms: 1,
                end_ms: 2,
            }],
            Durability::Normal,
        )
        .unwrap();
    editor.refresh().unwrap();

    let diff = editor.version_diff(checked.id).unwrap();
    assert_eq!(
        diff.iter().map(|d| d.cue).collect::<Vec<_>>(),
        [ids[1], ids[5], ids[6]]
    );
    assert_eq!(diff[0].version.text, "Be patient.");
    assert_eq!(diff[0].now.text, "Be very patient.");
    assert_eq!(
        diff[0].words,
        [
            ss_transcript::DiffPart::Same("Be".into()),
            ss_transcript::DiffPart::Added("very".into()),
            ss_transcript::DiffPart::Same("patient.".into()),
        ]
    );

    let changed = editor.go_back(&store, checked.id).unwrap();
    assert_eq!(changed, [ids[1], ids[5], ids[6]]);
    assert_eq!(texts(&editor), checked_text);
    assert!(editor.version_diff(checked.id).unwrap().is_empty());
    let fresh = Editor::open(&store, cut).unwrap();
    assert_eq!(fresh.transcript(), editor.transcript());
    // Going back is one step Undo reverses.
    assert_eq!(editor.undo_state().unwrap().undo, Some(EditKind::GoBack));
    editor.undo(&store).unwrap();
    assert_eq!(
        editor.transcript().cue(ids[5]).unwrap().text,
        "Something new."
    );
    assert_eq!(
        editor.transcript().cue(ids[6]).unwrap().start,
        Millis::from_millis(1)
    );

    // Names are checked; removing a version keeps the text.
    assert!(editor.save_version(&store, " ").is_err());
    editor.delete_version(&store, checked.id).unwrap();
    assert!(editor.versions().unwrap().is_empty());
    assert!(matches!(
        editor.version_diff(checked.id),
        Err(TranscriptError::NoSuchVersion)
    ));
    // Undo brings it back as it was, and it compares as before.
    editor.restore_version(&store, checked.id).unwrap();
    assert_eq!(editor.versions().unwrap(), std::slice::from_ref(&checked));
    assert!(editor.version_diff(checked.id).is_ok());
    // Bringing back one that is listed changes nothing; an unknown one is
    // not found.
    editor.restore_version(&store, checked.id).unwrap();
    assert!(matches!(
        editor.restore_version(&store, checked.id + 100),
        Err(TranscriptError::NoSuchVersion)
    ));
}

#[test]
fn heard_words_give_each_corrected_word_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), service_a_lines());
    let mut editor = Editor::open(&store, cut).unwrap();
    let cue = editor.transcript().cues()[0].clone();
    assert!(!cue.words.is_empty());
    // " Our Scripture reading this morning is from James chapter five, ..."
    let text = cue
        .text
        .replace("Scripture reading", "Bible reading, read")
        .replace("James", "james");
    editor.set_cue_text(&store, cue.id, &text).unwrap();
    let cue = editor.transcript().cues()[0].clone();
    let timed = cue.timed_words();
    let word = |t: &ss_transcript::TimedWord| &cue.text[t.range.clone()];
    assert_eq!(word(&timed[0]), "Our");
    assert_eq!(timed[0].start, Some(cue.words[0].start));
    assert_eq!(word(&timed[1]), "Bible");
    assert_eq!(timed[1].start, None, "a new word has no time of its own");
    assert_eq!(timed[1].play_from, cue.words[0].start);
    let james = timed.iter().find(|t| word(t) == "james").unwrap();
    assert!(james.start.is_some(), "capitals do not matter");
    for t in &timed {
        assert!(t.play_from >= cue.start && t.play_from <= cue.end);
    }
}

/// The child half of [`undo_survives_a_crash`]: edits, then aborts.
#[test]
fn crash_child() {
    let Ok(dir) = std::env::var("SS_TRANSCRIPT_CRASH_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let store = Store::open(&dir.join("library.sqlite3")).unwrap();
    let cut = store.reader().unwrap().cuts(PROJECT).unwrap()[0].key;
    let mut editor = Editor::open(&store, cut).unwrap();
    let ids: Vec<i64> = editor.transcript().cues().iter().map(|c| c.id).collect();
    editor.set_cue_text(&store, ids[0], "First edit.").unwrap();
    editor
        .replace_all(&store, &Find::new("lord"), "LORD")
        .unwrap();
    // No close, no flush: as if the app were killed.
    std::process::abort();
}

#[test]
fn undo_survives_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), service_a_lines());
    let original = texts(&Editor::open(&store, cut).unwrap());
    store.close().unwrap();

    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_child", "--nocapture"])
        .env("SS_TRANSCRIPT_CRASH_DIR", dir.path())
        .status()
        .unwrap();
    assert!(!status.success(), "the child aborts");

    let store = Store::open(&dir.path().join("library.sqlite3")).unwrap();
    let mut editor = Editor::open(&store, cut).unwrap();
    assert_eq!(editor.transcript().cues()[0].text, "First edit.");
    assert!(texts(&editor).iter().any(|t| t.contains("LORD")));
    assert_eq!(
        editor.undo_state().unwrap().undo,
        Some(EditKind::ReplaceAll)
    );
    editor.undo(&store).unwrap();
    editor.undo(&store).unwrap();
    assert_eq!(texts(&editor), original);
    editor.redo(&store).unwrap();
    assert_eq!(editor.transcript().cues()[0].text, "First edit.");
}

fn best_of<T>(runs: usize, mut f: impl FnMut() -> T) -> (Duration, T) {
    let mut best = Duration::MAX;
    let mut out = None;
    for _ in 0..runs {
        let start = Instant::now();
        let value = f();
        best = best.min(start.elapsed());
        out = Some(value);
    }
    (best, out.unwrap())
}

/// The speed budget is 100 ms on the budget laptop for the optimised build.
/// Unoptimised test builds on slow CI runners get headroom; the measured
/// times are printed.
fn budget() -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_millis(1_000)
    } else {
        Duration::from_millis(100)
    }
}

#[test]
fn replace_all_over_60000_characters_is_fast() {
    let dir = tempfile::tempdir().unwrap();
    let lines = long_lines(1_500);
    let chars: usize = lines.iter().map(|l| l.text.chars().count()).sum();
    assert!(chars > 60_000, "{chars} characters");
    let (store, cut) = store_with(dir.path(), lines);
    let mut editor = Editor::open(&store, cut).unwrap();

    // Working out the change alone.
    let find = Find::new("the");
    let (compute, (changes, count)) = best_of(5, || editor.transcript().replace_all(&find, "THE"));
    assert!(count > 1_000 && changes.edits.len() > 1_000, "{count}");

    // The whole command: work out, save every changed line and its log
    // entry in one transaction, and bring the editor up to date.
    let mut total = Duration::ZERO;
    for (find, with) in [("the", "THE"), ("THE", "the"), ("lord", "Lord God")] {
        let start = Instant::now();
        let (count, lines) = editor.replace_all(&store, &Find::new(find), with).unwrap();
        let took = start.elapsed();
        assert!(count > 100 && !lines.is_empty());
        total = total.max(took);
    }
    // Undo of a 1,500-line step.
    let start = Instant::now();
    editor.undo(&store).unwrap();
    let undo = start.elapsed();
    println!(
        "replace all over {chars} characters, {count} matches: work out {compute:?}, with save (worst of 3) {total:?}, undo {undo:?}"
    );
    assert!(compute < budget() / 4, "{compute:?}");
    assert!(total < budget(), "{total:?}");
    assert!(undo < budget(), "{undo:?}");
}

#[test]
fn a_large_paste_across_all_lines_is_not_quadratic() {
    // Every line edited at once, with the line count changed, so the word
    // diff does the work: 1,500 lines, about 20,000 words.
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), long_lines(1_500));
    let editor = Editor::open(&store, cut).unwrap();
    let t = editor.transcript();
    let shown: Vec<&str> = t.cues().iter().map(|c| c.display_text()).collect();
    let mut edited = shown
        .join("\n")
        .replace("people", "folk")
        .replace("rain", "rains");
    edited = edited.replacen('\n', " ", 700);
    let (first, last) = (t.cues()[0].id, t.cues()[1_499].id);
    let (took, changes) = best_of(3, || t.edit_lines(first, last, &edited).unwrap());
    println!(
        "paste over 1,500 lines: {took:?}, {} lines changed",
        changes.edits.len()
    );
    assert!(changes.edits.len() > 300);
    for edit in &changes.edits {
        assert!(edit.after.contains("folk") || edit.after.contains("rains"));
    }
    assert!(took < budget(), "{took:?}");
}
