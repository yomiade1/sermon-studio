//! Gate item 2: changing boundaries never loses text. P3-04's tests cover a
//! nudge of a second and back (`ss-store` `tests/cuts.rs`,
//! `nudging_a_boundary_and_back_leaves_the_transcript_identical`; the app's
//! `cuts::tests::moving_a_corrected_section_asks_first_and_never_touches_its_lines`;
//! and the browser's Boundaries test). These add, on the gate's 1,500-line
//! sermon and through the commands the interface uses:
//!
//! - a boundary moved across corrected lines, at both ends, and back;
//! - sections added, renamed and deleted beside the sermon;
//! - the boundaries moved out and back after every kind of edit.
//!
//! Approving starts the job that brings the text up to date with the new
//! bounds (`ss-pipeline` `queue/recording.rs`); the test library has no
//! audio, so the tests apply the same `MergeCutText` the job applies, with
//! the lines recognition would give for new audio.

use std::sync::Arc;

use serde_json::json;
use ss_pipeline::queue::recording::{StoreRef, StoreSource as _};
use ss_store::{Change, Cue, Durability, MergeText, RecognisedCue, RecognisedWord, StoredWord};
use tauri::Manager;
use tauri::test::MockRuntime;

use super::fixture::{self, CUT, PROJECT};
use crate::cuts::{ASK_MOVE, SectionChange};
use crate::library::Library;
use crate::tests::{app, invoke, window};
use crate::transcript::TranscriptView;

type App = tauri::App<MockRuntime>;
type Window = tauri::WebviewWindow<MockRuntime>;

fn store(app: &App) -> Arc<dyn StoreRef> {
    assert!(tauri::async_runtime::block_on(
        app.state::<Library>().warm()
    ));
    app.state::<Library>().handle().open().unwrap()
}

fn call(main: &Window, cmd: &str, body: serde_json::Value) -> serde_json::Value {
    invoke(main, cmd, body).unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

/// The app with the fixture's library, and the sermon open at Transcript.
fn opened() -> (tempfile::TempDir, App, Window, TranscriptView) {
    let dir = tempfile::tempdir().unwrap();
    fixture::add_to(&dir.path().join(crate::LIBRARY_FILE));
    let app = app(&dir);
    let main = window(&app, "main");
    let view: TranscriptView =
        serde_json::from_value(call(&main, "transcript_open", json!({ "id": PROJECT }))).unwrap();
    (dir, app, main, view)
}

/// Everything about the sermon's text: the shown lines (their rows, text,
/// the words as first heard, times and marks), their words, and the
/// hidden lines.
#[derive(Debug, PartialEq)]
struct Text {
    shown: Vec<Cue>,
    words: Vec<(i64, StoredWord)>,
    hidden: Vec<i64>,
}

fn text(app: &App) -> Text {
    let shared = store(app);
    let reader = shared.store().reader().unwrap();
    let key = reader.cuts(PROJECT).unwrap()[0].key;
    Text {
        shown: reader.cues(key).unwrap(),
        words: reader.cut_words(key).unwrap(),
        hidden: reader.hidden_cues(key).unwrap(),
    }
}

/// The sermon's bounds in the service.
fn bounds(app: &App) -> (i64, i64) {
    let shared = store(app);
    let reader = shared.store().reader().unwrap();
    let cut = reader
        .cut_details(PROJECT)
        .unwrap()
        .into_iter()
        .find(|c| c.id == CUT)
        .unwrap();
    (cut.start_ms, cut.end_ms)
}

/// Moves the sermon's bounds as the Boundaries page does: asked first,
/// since a person corrected it, then confirmed.
fn move_to(main: &Window, start: i64, end: i64) {
    let set = |confirmed: bool| -> SectionChange {
        serde_json::from_value(call(
            main,
            "cut_set_bounds",
            json!({ "id": PROJECT, "cut": CUT, "startMs": start, "endMs": end, "confirmed": confirmed }),
        ))
        .unwrap()
    };
    let asked = set(false);
    assert!(asked.ask && !asked.done, "{asked:?}");
    assert_eq!(asked.message.as_deref(), Some(ASK_MOVE));
    let moved = set(true);
    assert!(moved.done, "{moved:?}");
    let section = moved.sections.iter().find(|s| s.id == CUT).unwrap();
    assert_eq!(
        (i64::from(section.start_ms), i64::from(section.end_ms)),
        (start, end)
    );
}

/// What the job approving starts does once recognition has heard the new
/// audio (`new`, times from the new start): every line kept, those outside
/// the bounds hidden.
fn bring_up_to_date(app: &App, new: Vec<RecognisedCue>) {
    let shared = store(app);
    let state = shared
        .store()
        .reader()
        .unwrap()
        .cut_states(PROJECT)
        .unwrap()
        .into_iter()
        .find(|c| c.id == CUT)
        .unwrap();
    let (a, b) = state.text_bounds.unwrap();
    let held = state.held.unwrap_or((a, b));
    let bounds = (state.start_ms, state.end_ms);
    shared
        .store()
        .apply(
            vec![Change::MergeCutText {
                project: PROJECT.into(),
                cut: CUT.into(),
                merge: MergeText {
                    bounds,
                    held: (held.0.min(bounds.0), held.1.max(bounds.1)),
                    cues: new,
                    version: Some("Before the boundaries changed".into()),
                },
            }],
            Durability::Full,
        )
        .unwrap();
}

fn heard(start: i64, text: &str) -> RecognisedCue {
    RecognisedCue {
        start_ms: start,
        end_ms: start + 3_000,
        text: format!(" {text}"),
        words: text
            .split(' ')
            .enumerate()
            .map(|(i, w)| {
                let i = i64::try_from(i).unwrap();
                RecognisedWord {
                    start_ms: start + i * 300,
                    end_ms: start + i * 300 + 280,
                    text: format!(" {w}"),
                    probability: 0.9,
                }
            })
            .collect(),
    }
}

/// Types `extra` at the end of line `i` of the page as opened.
fn correct(main: &Window, view: &TranscriptView, i: usize, extra: &str) {
    let line = &view.lines[i];
    call(
        main,
        "transcript_edit",
        json!({ "cut": view.cut, "sort": "typing",
                "edits": [{ "id": line.id, "before": line.text, "after": format!("{}{extra}", line.text) }] }),
    );
}

#[test]
fn a_boundary_moved_across_corrected_lines_and_back_keeps_every_word() {
    let (_dir, app, main, view) = opened();
    for i in [0, 1, 750, 1_498, 1_499] {
        correct(&main, &view, i, " (corrected)");
    }
    let before = text(&app);
    assert_eq!(before.shown.len(), 1_500);
    assert!(before.hidden.is_empty());
    let (start, end) = bounds(&app);

    // The start moved past the first two lines, both corrected; the end
    // before the last two, also corrected.
    let past = i64::from(view.lines[1].end) + 500;
    let short = i64::from(view.lines[1_498].start) - 500;
    move_to(&main, start + past, start + short);
    // Moving alone touches no line.
    assert_eq!(
        text(&app),
        before,
        "lines untouched until the text is brought up to date"
    );
    bring_up_to_date(&app, Vec::new());
    let moved = text(&app);
    assert_eq!(moved.shown.len(), 1_496);
    let gone: Vec<i64> = [0, 1, 1_498, 1_499]
        .iter()
        .map(|&i| before.shown[i].id)
        .collect();
    assert_eq!(moved.hidden, gone, "hidden, not deleted");
    // The corrected line inside is still corrected, and still the same row.
    let middle = moved
        .shown
        .iter()
        .find(|c| c.id == before.shown[750].id)
        .unwrap();
    assert!(middle.text.ends_with(" (corrected)") && middle.human_edited);

    // And back: exactly as it was, corrections included.
    move_to(&main, start, end);
    bring_up_to_date(&app, Vec::new());
    assert_eq!(text(&app), before);
    let page: TranscriptView =
        serde_json::from_value(call(&main, "transcript_open", json!({ "id": PROJECT }))).unwrap();
    for i in [0, 1, 750, 1_498, 1_499] {
        assert!(page.lines[i].text.ends_with(" (corrected)"), "line {i}");
    }
}

#[test]
fn adding_renaming_and_deleting_sections_never_touches_the_sermons_text() {
    let (_dir, app, main, view) = opened();
    correct(&main, &view, 10, " indeed");
    let before = text(&app);
    let answer = |cmd: &str, body: serde_json::Value| -> SectionChange {
        serde_json::from_value(call(&main, cmd, body)).unwrap()
    };

    // Add a second section over the closing song, and rename both.
    let added = answer(
        "cut_add",
        json!({ "id": PROJECT, "name": "Closing song", "startMs": 79 * 60_000, "endMs": 90 * 60_000 }),
    );
    assert!(added.done, "{added:?}");
    let second = added
        .sections
        .iter()
        .find(|s| s.id != CUT)
        .unwrap()
        .id
        .clone();
    assert_eq!(text(&app), before);
    for (cut, name) in [(second.as_str(), "Last song"), (CUT, "Sunday sermon")] {
        let renamed = answer(
            "cut_rename",
            json!({ "id": PROJECT, "cut": cut, "name": name }),
        );
        assert!(renamed.done, "{renamed:?}");
        assert_eq!(text(&app), before, "renaming {cut}");
    }

    // The second section gets a transcript of its own; deleting it asks
    // first, and takes only its own lines.
    store(&app)
        .store()
        .apply(
            vec![Change::SetCutTranscript {
                project: PROJECT.into(),
                cut: second.clone(),
                text_bounds: (79 * 60_000, 90 * 60_000),
                cues: vec![heard(1_000, "Let us stand and sing.")],
            }],
            Durability::Full,
        )
        .unwrap();
    let asked = answer(
        "cut_delete",
        json!({ "id": PROJECT, "cut": second, "confirmed": false }),
    );
    assert!(asked.ask && !asked.done);
    assert_eq!(text(&app), before);
    let deleted = answer(
        "cut_delete",
        json!({ "id": PROJECT, "cut": second, "confirmed": true }),
    );
    assert!(deleted.done && deleted.sections.len() == 1, "{deleted:?}");
    assert_eq!(text(&app), before);
    let page: TranscriptView =
        serde_json::from_value(call(&main, "transcript_open", json!({ "id": PROJECT }))).unwrap();
    assert_eq!(page.lines.len(), 1_500);
    assert!(page.lines[10].text.ends_with(" indeed"));
}

#[test]
fn moving_the_boundaries_out_and_back_after_every_kind_of_edit_keeps_the_edits() {
    let (_dir, app, main, view) = opened();
    let cut = view.cut;
    // Typing.
    correct(&main, &view, 3, " today");
    // Lines and timings: a split and a join.
    let at = view.lines[20].text.find(' ').unwrap();
    call(
        &main,
        "cues_act",
        json!({ "cut": cut, "action": { "kind": "split", "line": view.lines[20].id, "at": at } }),
    );
    call(
        &main,
        "cues_act",
        json!({ "cut": cut, "action": { "kind": "join", "lines": [view.lines[40].id, view.lines[41].id] } }),
    );
    // Names and words: a correction applied.
    call(
        &main,
        "vocabulary_set_options",
        json!({ "cut": cut, "hints": null, "policy": "approved" }),
    );
    let rules = call(
        &main,
        "vocabulary_set_correction",
        json!({ "cut": cut, "correction": { "id": "", "find": "lantern", "replace": "lamp",
                "approved": false, "matchCase": false, "wholeWord": true } }),
    );
    let mut rule = rules["corrections"][0].clone();
    rule["approved"] = json!(true);
    call(
        &main,
        "vocabulary_set_correction",
        json!({ "cut": cut, "correction": rule }),
    );
    call(&main, "vocabulary_apply", json!({ "cut": cut }));
    // Passages to check: two lines marked hard to hear, one kept, one
    // changed. (The fixture has no `[inaudible]` and no Bible reference.)
    for line in [100, 200] {
        call(
            &main,
            "passages_act",
            json!({ "id": PROJECT, "cut": CUT, "action": { "action": "flag", "line": line } }),
        );
    }
    let list = call(&main, "passages_get", json!({ "id": PROJECT, "cut": CUT }));
    let items = list["items"].as_array().unwrap();
    call(
        &main,
        "passages_act",
        json!({ "id": PROJECT, "cut": CUT, "action": { "action": "keep", "id": items[0]["id"] } }),
    );
    call(
        &main,
        "passages_act",
        json!({ "id": PROJECT, "cut": CUT, "action": { "action": "change", "id": items[1]["id"],
                "text": "Heard again and written down.", "listened": false } }),
    );
    let before = text(&app);
    assert_eq!(before.shown.len(), 1_500, "one split, one join");
    assert!(before.shown.iter().any(|c| c.text.contains(" lamp")));
    let (start, end) = bounds(&app);

    // Out: a minute earlier and a minute later. Only the new audio gets
    // new lines; every old line is the same row, a minute later from the
    // new start.
    move_to(&main, start - 60_000, end + 60_000);
    let span = end - start;
    bring_up_to_date(
        &app,
        vec![
            heard(2_000, "Welcome, everyone."),
            heard(span + 60_000 + 5_000, "Let us pray."),
        ],
    );
    let out = text(&app);
    assert_eq!(out.shown.len(), 1_502);
    assert!(out.hidden.is_empty());
    for (now, was) in out.shown[1..1_501].iter().zip(&before.shown) {
        assert_eq!(now.id, was.id);
        assert_eq!(now.text, was.text);
        assert_eq!(now.heard_text, was.heard_text);
        assert_eq!(now.human_edited, was.human_edited);
        assert_eq!(now.start_ms, was.start_ms + 60_000);
    }

    // And back: the lines as they were, the new ones hidden, not deleted.
    move_to(&main, start, end);
    bring_up_to_date(&app, Vec::new());
    let back = text(&app);
    assert_eq!(back.shown, before.shown);
    assert_eq!(back.words, before.words);
    let new_rows = [out.shown[0].id, out.shown[1_501].id];
    assert_eq!(back.hidden, new_rows);
    // The page shows every edit, and Passages to check what was checked.
    let page: TranscriptView =
        serde_json::from_value(call(&main, "transcript_open", json!({ "id": PROJECT }))).unwrap();
    assert!(page.lines[3].text.ends_with(" today"));
    let after = call(&main, "passages_get", json!({ "id": PROJECT, "cut": CUT }));
    assert_eq!(after["done"], list["done"].as_u64().unwrap() + 1);
}
