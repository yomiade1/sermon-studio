//! Passages to check over a real store: 1.1.1's `tests/test_review_queue.py`
//! and `tests/test_passage_review.py`, every action undone and redone, and
//! a 1.1.1 project's own marks read as they were saved.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{golden, recognised, store_with};
use ss_core::Millis;
use ss_core::json::{self, Value};
use ss_store::Store;
use ss_transcript::review::{ItemKind, ReviewAction, ReviewError, ReviewItem, bible_tags};
use ss_transcript::{Editor, Reference, TranscriptError};

fn find(text: &str) -> Vec<Reference> {
    ss_pipeline::bibleref::find_references(text)
        .into_iter()
        .map(|r| Reference {
            start: r.start,
            label: r.label(),
            text: r.text,
            book: r.book,
        })
        .collect()
}

/// 1.1.1's `make_cut`.
fn make_cut(dir: &std::path::Path) -> (Store, Editor) {
    let (store, cut) = store_with(
        dir,
        vec![
            recognised(0, 4_000, "We read Psalm 23 together."),
            recognised(4_000, 8_000, "And then [inaudible] came."),
            recognised(8_000, 12_000, "Grace is gonna carry us."),
        ],
    );
    let editor = Editor::open(&store, cut).unwrap();
    (store, editor)
}

fn listed(editor: &Editor) -> Vec<ReviewItem> {
    editor.passages(&find).unwrap().items
}

fn progress(editor: &Editor) -> (usize, usize) {
    editor.passages(&find).unwrap().progress
}

fn cue(editor: &Editor, i: usize) -> i64 {
    editor.transcript().cues()[i].id
}

fn text(editor: &Editor, i: usize) -> String {
    editor.transcript().cues()[i].text.clone()
}

fn act(editor: &mut Editor, store: &Store, action: ReviewAction) -> Option<ReviewItem> {
    editor.review(store, &find, &action).unwrap()
}

fn refused(editor: &mut Editor, store: &Store, action: ReviewAction) -> ReviewError {
    match editor.review(store, &find, &action) {
        Err(TranscriptError::Review(e)) => e,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn suggest(editor: &mut Editor, store: &Store, i: usize, after: &str) -> String {
    let cue = cue(editor, i);
    act(
        editor,
        store,
        ReviewAction::Suggest {
            cue,
            after: after.into(),
        },
    );
    listed(editor)
        .into_iter()
        .rev()
        .find(|i| i.kind == ItemKind::WordingSuggestion && i.suggestion.as_deref() == Some(after))
        .unwrap()
        .id
}

#[test]
fn list_combines_hard_to_hear_lines_bible_references_and_wording_in_time_order() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut editor) = make_cut(dir.path());
    suggest(&mut editor, &store, 2, "Grace is going to carry us.");
    let items = listed(&editor);
    let kinds: Vec<_> = items.iter().map(|i| (i.kind, i.index)).collect();
    assert_eq!(
        kinds,
        [
            (ItemKind::BibleReference, 0),
            (ItemKind::HardToHear, 1),
            (ItemKind::WordingSuggestion, 2)
        ]
    );
    assert_eq!(progress(&editor), (0, 3));
}

#[test]
fn keep_and_change_resolve_items_and_undo_reverses_them() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut editor) = make_cut(dir.path());
    let items = listed(&editor);
    let (scripture, unclear) = (items[0].clone(), items[1].clone());
    act(
        &mut editor,
        &store,
        ReviewAction::Keep {
            id: scripture.id.clone(),
        },
    );
    assert_eq!(progress(&editor), (1, 2));
    act(
        &mut editor,
        &store,
        ReviewAction::Change {
            id: unclear.id.clone(),
            text: Some("And then the Spirit came.".into()),
            listened: false,
        },
    );
    assert_eq!(text(&editor, 1), "And then the Spirit came.");
    assert!(
        editor
            .transcript()
            .readable()
            .text
            .contains("the Spirit came.")
    );
    let line = &editor.transcript().cues()[1];
    assert_eq!(
        (line.start, line.end),
        (Millis::from_millis(4_000), Millis::from_millis(8_000))
    );
    // The words as first heard are kept.
    assert_eq!(line.heard.as_deref(), Some("And then [inaudible] came."));
    assert_eq!(progress(&editor), (1, 1));
    // One step reverses the correction and its checked mark.
    assert!(!editor.undo(&store).unwrap().is_empty());
    assert_eq!(text(&editor, 1), "And then [inaudible] came.");
    assert_eq!(progress(&editor), (1, 2));
    editor.undo(&store).unwrap();
    assert_eq!(progress(&editor), (0, 2));
    // And Redo makes them again.
    editor.redo(&store).unwrap();
    editor.redo(&store).unwrap();
    assert_eq!(text(&editor, 1), "And then the Spirit came.");
    assert_eq!(progress(&editor), (1, 1));
}

#[test]
fn wording_needs_a_listening_confirmation_and_keep_declines_it() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut editor) = make_cut(dir.path());
    let id = suggest(&mut editor, &store, 2, "Grace is going to carry us.");
    let change = |listened| ReviewAction::Change {
        id: id.clone(),
        text: None,
        listened,
    };
    assert_eq!(
        refused(&mut editor, &store, change(false)),
        ReviewError::NotListened
    );
    act(&mut editor, &store, change(true));
    assert!(
        editor
            .polished_readable()
            .unwrap()
            .contains("going to carry")
    );
    // The line keeps the words as corrected.
    assert_eq!(text(&editor, 2), "Grace is gonna carry us.");
    assert!(listed(&editor).iter().any(|i| i.id == id && i.resolved));

    let other = suggest(&mut editor, &store, 0, "We read Psalm 23 aloud together.");
    act(
        &mut editor,
        &store,
        ReviewAction::Keep { id: other.clone() },
    );
    let rows = store.reader().unwrap().review_items(editor.cut()).unwrap();
    let row = rows.iter().find(|r| r.key == other).unwrap();
    assert_eq!(row.state.get("status").unwrap().as_str(), Some("rejected"));
    assert!(listed(&editor).iter().any(|i| i.id == other && i.resolved));
}

#[test]
fn protected_wording_cannot_change() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut editor) = make_cut(dir.path());
    let id = suggest(&mut editor, &store, 2, "Mercy is gonna carry us.");
    let item = listed(&editor).into_iter().find(|i| i.id == id).unwrap();
    assert_eq!(item.blocked, ["grace"]);
    let error = refused(
        &mut editor,
        &store,
        ReviewAction::Change {
            id,
            text: None,
            listened: true,
        },
    );
    assert_eq!(error, ReviewError::Protected("grace".into()));
}

#[test]
fn a_changed_passage_must_be_reviewed_again_and_empty_corrections_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut editor) = make_cut(dir.path());
    let unclear = listed(&editor)[1].clone();
    let error = refused(
        &mut editor,
        &store,
        ReviewAction::Change {
            id: unclear.id.clone(),
            text: Some("   ".into()),
            listened: false,
        },
    );
    assert_eq!(error, ReviewError::NoWords);
    let line = cue(&editor, 1);
    editor
        .set_cue_text(&store, line, "Something else [inaudible].")
        .unwrap();
    let error = refused(&mut editor, &store, ReviewAction::Keep { id: unclear.id });
    assert_eq!(error, ReviewError::Changed);
}

#[test]
fn a_suggestion_made_before_an_edit_can_no_longer_be_used() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut editor) = make_cut(dir.path());
    let id = suggest(&mut editor, &store, 2, "Grace is going to carry us.");
    let line = cue(&editor, 0);
    editor
        .set_cue_text(&store, line, "We read Psalm 23.")
        .unwrap();
    assert!(!listed(&editor).iter().any(|i| i.id == id));
    let error = refused(
        &mut editor,
        &store,
        ReviewAction::Change {
            id,
            text: None,
            listened: true,
        },
    );
    assert_eq!(error, ReviewError::Changed);
}

#[test]
fn bible_tags_mark_references_from_the_service_passage() {
    let tags = bible_tags("We read Psalm 23:1 and John 3:16.", "Psalm 23", &find);
    let tags: Vec<_> = tags.iter().map(|t| (t.label.as_str(), t.matches)).collect();
    assert_eq!(tags, [("Psalm 23:1", true), ("John 3:16", false)]);
    // A passage with no reference in it names its book by its first word.
    let tags = bible_tags("Read John 3:16.", "John", &find);
    assert!(tags[0].matches);
}

#[test]
fn a_flagged_line_is_listed_until_its_words_change() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut editor) = make_cut(dir.path());
    let line = cue(&editor, 0);
    act(&mut editor, &store, ReviewAction::Flag { cue: line });
    assert!(
        listed(&editor)
            .iter()
            .any(|i| i.label == "Listener flagged")
    );
    let line = cue(&editor, 0);
    editor
        .set_cue_text(&store, line, "We read Psalm 23:1 together.")
        .unwrap();
    assert!(
        !listed(&editor)
            .iter()
            .any(|i| i.label == "Listener flagged")
    );
}

/// Everything a person can see: the list and the lines.
fn seen(editor: &Editor) -> (Vec<ReviewItem>, Vec<String>, String) {
    let texts = editor
        .transcript()
        .cues()
        .iter()
        .map(|c| c.text.clone())
        .collect();
    (listed(editor), texts, editor.polished_readable().unwrap())
}

/// Makes an action from the sermon and its list.
type MakeAction = dyn Fn(&Editor, &[ReviewItem]) -> ReviewAction;

#[test]
fn every_action_is_reversible() {
    // Each action on a fresh sermon whose Bible reference is kept, with two
    // suggestions for its last line, one of them already used (so using
    // the other replaces it).
    let actions: [&MakeAction; 9] = [
        &|_, items| ReviewAction::Keep {
            id: items[1].id.clone(),
        },
        &|_, items| ReviewAction::Change {
            id: items[1].id.clone(),
            text: Some("And then the Spirit came.".into()),
            listened: false,
        },
        &|_, items| ReviewAction::Change {
            id: items[0].id.clone(),
            text: Some("We read Psalm 23 aloud.".into()),
            listened: false,
        },
        &|_, items| ReviewAction::Change {
            id: items[3].id.clone(),
            text: None,
            listened: true,
        },
        &|_, items| ReviewAction::Keep {
            id: items[3].id.clone(),
        },
        &|editor, _| ReviewAction::Flag {
            cue: cue(editor, 0),
        },
        // The used suggestion, waiting again.
        &|_, items| ReviewAction::Reopen {
            id: items[2].id.clone(),
        },
        // The kept reference, checked again.
        &|_, items| ReviewAction::Reopen {
            id: items[0].id.clone(),
        },
        &|editor, _| ReviewAction::Suggest {
            cue: cue(editor, 1),
            after: "And then something came.".into(),
        },
    ];
    for make in actions {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut editor) = make_cut(dir.path());
        let used = suggest(&mut editor, &store, 2, "Grace is going to carry us.");
        act(
            &mut editor,
            &store,
            ReviewAction::Change {
                id: used,
                text: None,
                listened: true,
            },
        );
        suggest(&mut editor, &store, 2, "Grace will carry us.");
        let reference = listed(&editor)[0].id.clone();
        act(&mut editor, &store, ReviewAction::Keep { id: reference });
        let items = listed(&editor);
        assert_eq!(items.len(), 4);
        let action = make(&editor, &items);
        let before = seen(&editor);
        act(&mut editor, &store, action.clone());
        let after = seen(&editor);
        assert_ne!(before, after, "{action:?} changed nothing");
        editor.undo(&store).unwrap();
        assert_eq!(seen(&editor), before, "undo {action:?}");
        editor.redo(&store).unwrap();
        assert_eq!(seen(&editor), after, "redo {action:?}");
    }
}

/// A 1.1.1 project's own marks and suggestions, kept in its
/// `transcript_state`, are read as they were saved, with its lines' times
/// exactly as stored.
#[test]
fn a_1_1_1_project_lists_what_1_1_1_listed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite3");
    let manifest =
        std::fs::read_to_string(golden().join("service-a/job_manifest/05-after-review.json"))
            .unwrap();
    let manifest = json::parse(&manifest).unwrap();
    {
        let (conn, _) = ss_store::schema::open_writer(&path).unwrap();
        let rows = ss_store::legacy::project::ProjectRows::from_legacy(&manifest, "test").unwrap();
        rows.insert(&conn).unwrap();
    }
    let store = Store::open(&path).unwrap();
    let id = manifest.get("id").unwrap().as_str().unwrap();
    let cut = store.reader().unwrap().cuts(id).unwrap()[0].key;
    let mut editor = Editor::open(&store, cut).unwrap();
    let ours = Value::Array(listed(&editor).iter().map(ReviewItem::to_legacy).collect());
    let theirs =
        std::fs::read_to_string(golden().join("service-a/cut_1/review_after/review_items.json"))
            .unwrap();
    assert_eq!(
        format!("{}\n", json::python_indented_json(&ours, 2)),
        theirs
    );

    // Keeping a reference saves a row in front of 1.1.1's marks; Undo
    // takes it away again, and 1.1.1's own marks are never rewritten.
    let before = store.reader().unwrap().cut_legacy_state(cut).unwrap();
    let first = listed(&editor)[0].clone();
    assert!(!first.resolved);
    act(&mut editor, &store, ReviewAction::Keep { id: first.id });
    assert!(listed(&editor)[0].resolved);
    editor.undo(&store).unwrap();
    assert!(!listed(&editor)[0].resolved);
    assert_eq!(
        store.reader().unwrap().cut_legacy_state(cut).unwrap(),
        before
    );
}
