//! Names and words over a real store: lists and Added words, Add common
//! Bible names, the corrections and their policy, Show what would change,
//! Apply and Undo through the sermon's one undo history, and importing and
//! exporting a list in 1.1.1's format.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;

use ss_core::SermonMetadata;
use ss_core::json::Value;
use ss_store::{Change, Durability, NewCut, NewProject, RecognisedCue, SourceFile, Store};
use tauri::Manager;

use super::*;
use crate::transcript::{EditSort, LineEdit, StepKind, edit_blocking, open_blocking};

const PROJECT: &str = "job_0123456789abcdef0123456789abcdef";

fn line(start: i64, text: &str) -> RecognisedCue {
    RecognisedCue {
        start_ms: start,
        end_ms: start + 2_000,
        text: format!(" {text}"),
        words: Vec::new(),
    }
}

/// A library with one sermon of three lines.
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
                        start_ms: 0,
                        end_ms: 400_000,
                    }),
                },
                Change::SetCutTranscript {
                    project: PROJECT.into(),
                    cut: "cut_1".into(),
                    text_bounds: (0, 400_000),
                    cues: vec![
                        line(0, "John met john and Johnson."),
                        line(3_000, "Habakuk waited, as Habakuk 3:17 says."),
                        line(65_000, "Let us pray."),
                    ],
                },
            ],
            Durability::Normal,
        )
        .unwrap();
    store
}

fn texts(store: &Store, cut: i64) -> Vec<(String, i64, i64)> {
    store
        .reader()
        .unwrap()
        .cues(cut)
        .unwrap()
        .into_iter()
        .map(|c| (c.text, c.start_ms, c.end_ms))
        .collect()
}

fn correction(find: &str, replace: &str) -> CorrectionView {
    CorrectionView {
        id: String::new(),
        find: find.into(),
        replace: replace.into(),
        approved: false,
        match_case: false,
        whole_word: true,
    }
}

fn list(view: &VocabularyView, kind: WordListKind) -> &[String] {
    &view.lists.iter().find(|l| l.kind == kind).unwrap().terms
}

#[test]
fn lists_and_added_words_are_kept_and_known_to_the_spelling_check() {
    let dir = tempfile::tempdir().unwrap();
    let store = library(&dir.path().join("library.sqlite3"));
    let transcripts = Transcripts::default();
    let cut = i64::from(open_blocking(&transcripts, &store, PROJECT).unwrap().cut);

    let view = view_blocking(&transcripts, &store, cut).unwrap();
    let names: Vec<&str> = view.lists.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Church names",
            "Preachers",
            "Bible names",
            "Church words",
            "Added words"
        ]
    );
    assert!(!view.hints);
    assert_eq!(view.policy, CorrectionPolicy::Suggest);

    let view = add_term_blocking(
        &transcripts,
        &store,
        cut,
        WordListKind::Church,
        "Grace Chapel",
    )
    .unwrap();
    assert_eq!(list(&view, WordListKind::Church), ["Grace Chapel"]);
    let view =
        add_term_blocking(&transcripts, &store, cut, WordListKind::Added, "Zarephath").unwrap();
    assert_eq!(list(&view, WordListKind::Added), ["Zarephath"]);
    // Added words is the library's: it is not in the sermon's lists.
    assert!(list(&view, WordListKind::Church).len() == 1);
    assert_eq!(
        store.reader().unwrap().added_words().unwrap(),
        ["Zarephath"]
    );

    let view = add_bible_names_blocking(&transcripts, &store, cut).unwrap();
    assert_eq!(list(&view, WordListKind::Bible), words::BIBLICAL_TERMS);
    // Twice adds nothing more.
    let view = add_bible_names_blocking(&transcripts, &store, cut).unwrap();
    assert_eq!(list(&view, WordListKind::Bible).len(), 6);

    let view =
        remove_term_blocking(&transcripts, &store, cut, WordListKind::Bible, "Habakkuk").unwrap();
    assert_eq!(list(&view, WordListKind::Bible).len(), 5);
    let view =
        remove_term_blocking(&transcripts, &store, cut, WordListKind::Added, "Zarephath").unwrap();
    assert!(list(&view, WordListKind::Added).is_empty());

    let view = set_options_blocking(&transcripts, &store, cut, Some(true), None).unwrap();
    assert!(view.hints);
    assert_eq!(view.policy, CorrectionPolicy::Suggest);
    // The hint is kept where 1.1.1 keeps it.
    let manifest = store.reader().unwrap().legacy_manifest(PROJECT).unwrap();
    assert_eq!(
        manifest
            .get("vocabulary")
            .and_then(|v| v.get("hints_enabled")),
        Some(&Value::Bool(true))
    );
    assert!(add_term_blocking(&transcripts, &store, cut, WordListKind::Other, " ").is_err());
}

#[test]
fn corrections_are_previewed_applied_and_undone_without_moving_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let store = library(&dir.path().join("library.sqlite3"));
    let transcripts = Transcripts::default();
    let opened = open_blocking(&transcripts, &store, PROJECT).unwrap();
    let cut = i64::from(opened.cut);
    let before = texts(&store, cut);

    let view =
        set_correction_blocking(&transcripts, &store, cut, correction("john", "Paul")).unwrap();
    let id = view.corrections[0].id.clone();
    assert_eq!(id.len(), 32);
    assert_eq!(view.ready, 0);
    set_correction_blocking(&transcripts, &store, cut, correction("Habakuk", "Habakkuk")).unwrap();

    // Show what would change: both, approved or not, with the lines as shown.
    let preview = preview_blocking(&transcripts, &store, cut, false).unwrap();
    assert_eq!(preview.len(), 2);
    assert_eq!(preview[0].lines.len(), 1);
    assert_eq!(preview[0].lines[0].before, "John met john and Johnson.");
    assert_eq!(preview[0].lines[0].after, "Paul met Paul and Johnson.");
    assert_eq!(preview[0].lines[0].time, "0:00");
    assert!(
        preview_blocking(&transcripts, &store, cut, true)
            .unwrap()
            .is_empty()
    );

    // Only suggested: Apply is refused and nothing changes.
    let mut rule = view.corrections[0].clone();
    rule.approved = true;
    let view = set_correction_blocking(&transcripts, &store, cut, rule).unwrap();
    assert_eq!(view.corrections.len(), 2);
    assert_eq!(view.corrections[0].id, id);
    assert_eq!(view.ready, 1);
    let refused = apply_blocking(&transcripts, &store, cut).unwrap_err();
    assert!(
        refused.to_string().contains("only be suggested"),
        "{refused}"
    );
    assert_eq!(texts(&store, cut), before);

    set_options_blocking(
        &transcripts,
        &store,
        cut,
        None,
        Some(CorrectionPolicy::Approved),
    )
    .unwrap();
    let planned = preview_blocking(&transcripts, &store, cut, true).unwrap();
    assert_eq!(planned.len(), 1);
    let applied = apply_blocking(&transcripts, &store, cut).unwrap();
    assert_eq!(applied.outcome.lines.len(), 1);
    assert_eq!(applied.outcome.lines[0].text, "Paul met Paul and Johnson.");
    assert_eq!(applied.outcome.history.undo, Some(StepKind::Corrections));
    assert!(applied.view.can_undo);
    let after = texts(&store, cut);
    // Only that line, its leading space kept, no time moved.
    assert_eq!(after[0].0, " Paul met Paul and Johnson.");
    assert_eq!(after[1..], before[1..]);
    for (a, b) in after.iter().zip(&before) {
        assert_eq!((a.1, a.2), (b.1, b.2));
    }
    // The words as first heard are kept.
    let heard = store.reader().unwrap().cues(cut).unwrap()[0]
        .heard_text
        .clone();
    assert_eq!(heard.as_deref(), Some(" John met john and Johnson."));

    // A later edit: Undo last corrections is refused, and the edit stays.
    let view = open_blocking(&transcripts, &store, PROJECT).unwrap();
    edit_blocking(
        &transcripts,
        &store,
        cut,
        EditSort::Typing,
        &[LineEdit {
            id: view.lines[2].id,
            before: "Let us pray.".into(),
            after: "Let us pray together.".into(),
        }],
    )
    .unwrap();
    let refused = undo_blocking(&transcripts, &store, cut).unwrap_err();
    assert!(refused.to_string().contains("later changes"), "{refused}");
    assert_eq!(texts(&store, cut)[2].0, " Let us pray together.");
    crate::transcript::undo_blocking(&transcripts, &store, cut, false).unwrap();

    let undone = undo_blocking(&transcripts, &store, cut).unwrap();
    assert_eq!(undone.outcome.lines[0].text, "John met john and Johnson.");
    assert!(!undone.view.can_undo);
    assert_eq!(texts(&store, cut), before);
    assert!(
        undo_blocking(&transcripts, &store, cut)
            .unwrap_err()
            .to_string()
            .contains("no corrections")
    );

    let view = remove_correction_blocking(&transcripts, &store, cut, &id).unwrap();
    assert_eq!(view.corrections.len(), 1);
}

#[test]
fn a_list_is_exported_and_imported_in_the_legacy_format() {
    let dir = tempfile::tempdir().unwrap();
    let store = library(&dir.path().join("library.sqlite3"));
    let transcripts = Transcripts::default();
    let vocabularies = Vocabularies::default();
    let cut = i64::from(open_blocking(&transcripts, &store, PROJECT).unwrap().cut);
    add_term_blocking(&transcripts, &store, cut, WordListKind::Church, "Église").unwrap();
    add_term_blocking(&transcripts, &store, cut, WordListKind::Preachers, "René").unwrap();
    let mut rule = correction("john", "Paul");
    rule.approved = true;
    set_correction_blocking(&transcripts, &store, cut, rule).unwrap();
    set_options_blocking(
        &transcripts,
        &store,
        cut,
        Some(true),
        Some(CorrectionPolicy::Approved),
    )
    .unwrap();

    let target = dir.path().join("lists").join("names-and-words.json");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    let name = export_blocking(&store, None, cut, &target).unwrap();
    assert_eq!(name, "names-and-words.json");
    let text = std::fs::read_to_string(&target).unwrap();
    assert!(text.starts_with("{\n  \"church_terms\": [\n    \"Église\"\n  ],\n"));
    assert!(text.contains("\"hints_enabled\": true,\n  \"policy\": \"approved\",\n  \"rules\": ["));
    assert!(!text.ends_with('\n'));
    // Not inside the sermon's folder, and only as a list file.
    assert!(export_blocking(&store, None, cut, Path::new("/out/service_mp4/list.json")).is_err());
    assert!(export_blocking(&store, None, cut, &dir.path().join("list.txt")).is_err());

    // Another sermon's list, approved: it comes in not approved.
    let other = dir.path().join("other.json");
    std::fs::write(
        &other,
        r#"{"church_terms": ["Grace Chapel", "  "], "biblical_terms": ["Habakkuk"],
            "policy": "approved", "hints_enabled": true, "something": 1,
            "rules": [{"id": "r", "find": "Habakuk", "replace": "Habakkuk", "approved": true}]}"#,
    )
    .unwrap();
    let view = import_blocking(&transcripts, &vocabularies, &store, cut, &other).unwrap();
    assert_eq!(list(&view, WordListKind::Church), ["Grace Chapel"]);
    assert!(list(&view, WordListKind::Preachers).is_empty());
    assert!(!view.hints);
    assert_eq!(view.policy, CorrectionPolicy::Suggest);
    assert_eq!(view.corrections.len(), 1);
    assert!(!view.corrections[0].approved);
    assert!(view.corrections[0].whole_word);

    // Undo puts back what the sermon had.
    let view = undo_import_blocking(&transcripts, &vocabularies, &store, cut).unwrap();
    assert_eq!(list(&view, WordListKind::Church), ["Église"]);
    assert!(view.hints);
    assert_eq!(view.policy, CorrectionPolicy::Approved);
    assert!(view.corrections[0].approved);
    assert!(undo_import_blocking(&transcripts, &vocabularies, &store, cut).is_err());

    // A file that breaks a rule changes nothing.
    std::fs::write(
        &other,
        r#"{"rules": [{"id": "r", "find": "a", "replace": "b", "approved": "false"}]}"#,
    )
    .unwrap();
    assert!(import_blocking(&transcripts, &vocabularies, &store, cut, &other).is_err());
    std::fs::write(&other, b"not json").unwrap();
    let error = import_blocking(&transcripts, &vocabularies, &store, cut, &other).unwrap_err();
    assert!(error.to_string().contains("not a Names and words list"));
    let view = view_blocking(&transcripts, &store, cut).unwrap();
    assert_eq!(list(&view, WordListKind::Church), ["Église"]);
}

#[test]
fn the_commands_answer_through_the_bridge() {
    let dir = tempfile::tempdir().unwrap();
    library(&dir.path().join(crate::LIBRARY_FILE))
        .close()
        .unwrap();
    let app = crate::tests::app(&dir);
    let window = crate::tests::window(&app, "main");
    // Not in the library's folder: that is refused.
    let lists = tempfile::tempdir().unwrap();
    let exported = lists.path().join("exported.json");
    let pick = exported.clone();
    app.state::<Chooser>().set(Arc::new(move |what| match what {
        Ask::WordListSave { file_name } => {
            assert_eq!(file_name, EXPORT_NAME);
            Some(pick.clone())
        }
        Ask::WordListOpen => Some(pick.clone()),
        _ => None,
    }));
    let opened: crate::transcript::TranscriptView = serde_json::from_value(
        crate::tests::invoke(
            &window,
            "transcript_open",
            serde_json::json!({ "id": PROJECT }),
        )
        .unwrap(),
    )
    .unwrap();
    let cut = opened.cut;
    let call =
        |cmd: &str, body: serde_json::Value| crate::tests::invoke(&window, cmd, body).unwrap();
    let view: VocabularyView = serde_json::from_value(call(
        "vocabulary_add_term",
        serde_json::json!({ "cut": cut, "list": "bible", "term": "Habakkuk" }),
    ))
    .unwrap();
    assert_eq!(list(&view, WordListKind::Bible), ["Habakkuk"]);
    let view: VocabularyView = serde_json::from_value(call(
        "vocabulary_set_correction",
        serde_json::json!({ "cut": cut, "correction": {
            "id": "", "find": "Habakuk", "replace": "Habakkuk",
            "approved": true, "matchCase": false, "wholeWord": true } }),
    ))
    .unwrap();
    assert_eq!(view.ready, 1);
    call(
        "vocabulary_set_options",
        serde_json::json!({ "cut": cut, "hints": null, "policy": "approved" }),
    );
    let preview: Vec<CorrectionPreview> = serde_json::from_value(call(
        "vocabulary_preview",
        serde_json::json!({ "cut": cut, "approvedOnly": true }),
    ))
    .unwrap();
    assert_eq!(
        preview[0].lines[0].after,
        "Habakkuk waited, as Habakkuk 3:17 says."
    );
    let applied: CorrectionsOutcome =
        serde_json::from_value(call("vocabulary_apply", serde_json::json!({ "cut": cut })))
            .unwrap();
    assert_eq!(applied.outcome.lines.len(), 1);
    let undone: CorrectionsOutcome =
        serde_json::from_value(call("vocabulary_undo", serde_json::json!({ "cut": cut }))).unwrap();
    assert_eq!(
        undone.outcome.lines[0].text,
        "Habakuk waited, as Habakuk 3:17 says."
    );
    let name: Option<String> =
        serde_json::from_value(call("vocabulary_export", serde_json::json!({ "cut": cut })))
            .unwrap();
    assert_eq!(name.as_deref(), Some("exported.json"));
    let imported: Option<ImportedList> =
        serde_json::from_value(call("vocabulary_import", serde_json::json!({ "cut": cut })))
            .unwrap();
    let imported = imported.unwrap();
    assert_eq!(imported.file_name, "exported.json");
    assert!(!imported.view.corrections[0].approved);
    call("vocabulary_undo_import", serde_json::json!({ "cut": cut }));
    let view: VocabularyView =
        serde_json::from_value(call("vocabulary_get", serde_json::json!({ "cut": cut }))).unwrap();
    assert!(view.corrections[0].approved);
}
