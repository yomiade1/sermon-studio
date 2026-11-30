//! A person's edits as undo steps and named versions in the change log.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ss_store::legacy::LegacySource;
use ss_store::{Change, CueEdit, CueValue, Durability, PageQuery, Store, StoreError};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn store(dir: &Path) -> Store {
    let legacy = fixtures().join("legacy/clean");
    let store = Store::open(&dir.join("library.sqlite3")).unwrap();
    let source = LegacySource::new(legacy.join("app"))
        .moved("/tmp/ss-legacy-fixtures/clean", &legacy)
        .moved("/tmp/ss-legacy-fixtures/media", fixtures().join("media"));
    store.import_legacy(&source).unwrap();
    store
}

/// The `service-a` project, its first cut and that cut's lines.
fn service_a(store: &Store) -> (String, i64, Vec<i64>) {
    let reader = store.reader().unwrap();
    let page = reader
        .project_page(&PageQuery {
            search: Some("patient".into()),
            limit: 1,
            ..PageQuery::default()
        })
        .unwrap();
    let id = page.items[0].id.clone();
    let cut = reader.cuts(&id).unwrap()[0].key;
    let cues = reader.cues(cut).unwrap().iter().map(|c| c.id).collect();
    (id, cut, cues)
}

fn text_edit(cue: i64, before: Option<&str>, text: &str) -> CueEdit {
    CueEdit {
        cue,
        before: before.map(str::to_owned),
        text: Some(text.to_owned()),
        times: None,
    }
}

fn edit(store: &Store, cut: i64, kind: &str, merge_ms: i64, edits: Vec<CueEdit>) -> Option<i64> {
    store
        .apply(
            vec![Change::EditCues {
                cut,
                kind: kind.into(),
                merge_ms,
                edits,
            }],
            Durability::Normal,
        )
        .unwrap()
        .logged[0]
}

fn texts(store: &Store, cut: i64) -> Vec<String> {
    store
        .reader()
        .unwrap()
        .cues(cut)
        .unwrap()
        .into_iter()
        .map(|c| c.text)
        .collect()
}

fn one(store: &Store, change: Change) -> Result<Option<i64>, StoreError> {
    store
        .apply(vec![change], Durability::Normal)
        .map(|a| a.logged[0])
}

#[test]
fn an_edit_is_one_undo_step_over_the_lines_it_touches() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let (_, cut, cues) = service_a(&store);
    let original = texts(&store, cut);
    let reader = store.reader().unwrap();
    assert_eq!(reader.history_state(cut).unwrap(), Default::default());

    let seq = edit(
        &store,
        cut,
        "typing",
        0,
        vec![
            text_edit(cues[1], Some(&original[1]), "One."),
            text_edit(cues[3], Some(&original[3]), "Three."),
            // Unchanged: not logged, not part of the step.
            text_edit(cues[4], Some(&original[4]), &original[4]),
        ],
    );
    assert!(seq.is_some());
    let mut expected = original.clone();
    expected[1] = "One.".into();
    expected[3] = "Three.".into();
    assert_eq!(texts(&store, cut), expected);
    let state = reader.history_state(cut).unwrap();
    assert_eq!(state.undo.unwrap().kind, "typing");
    assert!(state.redo.is_none());

    assert!(one(&store, Change::UndoEdit { cut }).unwrap().is_some());
    assert_eq!(texts(&store, cut), original);
    let state = reader.history_state(cut).unwrap();
    assert!(state.undo.is_none());
    assert_eq!(state.redo.unwrap().kind, "typing");

    assert!(one(&store, Change::RedoEdit { cut }).unwrap().is_some());
    assert_eq!(texts(&store, cut), expected);
    // Nothing more to redo.
    assert_eq!(one(&store, Change::RedoEdit { cut }).unwrap(), None);

    // Undo, then a new edit: the undone step can no longer be redone.
    one(&store, Change::UndoEdit { cut }).unwrap();
    edit(
        &store,
        cut,
        "typing",
        0,
        vec![text_edit(cues[0], None, "Zero.")],
    );
    let state = reader.history_state(cut).unwrap();
    assert!(state.redo.is_none());
    one(&store, Change::UndoEdit { cut }).unwrap();
    assert_eq!(texts(&store, cut), original);
    assert_eq!(one(&store, Change::UndoEdit { cut }).unwrap(), None);
}

#[test]
fn typing_in_one_line_joins_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let (_, cut, cues) = service_a(&store);
    let original = texts(&store, cut);
    for text in ["G", "Gr", "Gra", "Grace"] {
        edit(
            &store,
            cut,
            "typing",
            60_000,
            vec![text_edit(cues[2], None, text)],
        );
    }
    // Another line starts a new step.
    edit(
        &store,
        cut,
        "typing",
        60_000,
        vec![text_edit(cues[5], None, "Peace")],
    );
    // So does another kind of edit.
    edit(
        &store,
        cut,
        "replace",
        60_000,
        vec![text_edit(cues[5], None, "Peace!")],
    );
    one(&store, Change::UndoEdit { cut }).unwrap();
    assert_eq!(texts(&store, cut)[5], "Peace");
    one(&store, Change::UndoEdit { cut }).unwrap();
    assert_eq!(texts(&store, cut)[5], original[5]);
    assert_eq!(texts(&store, cut)[2], "Grace");
    one(&store, Change::UndoEdit { cut }).unwrap();
    assert_eq!(texts(&store, cut), original);
}

#[test]
fn a_stale_edit_or_undo_is_refused_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let (project, cut, cues) = service_a(&store);
    let original = texts(&store, cut);
    let reader = store.reader().unwrap();
    let before = reader.latest_change(&project).unwrap();
    let error = one(
        &store,
        Change::EditCues {
            cut,
            kind: "typing".into(),
            merge_ms: 0,
            edits: vec![
                text_edit(cues[0], Some(&original[0]), "Fine."),
                text_edit(cues[1], Some("not what it says"), "Stale."),
            ],
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("changed while you were editing"));
    assert_eq!(texts(&store, cut), original);
    assert_eq!(reader.latest_change(&project).unwrap(), before);

    // A line of another cut is refused too.
    let other_cut = cut + 1_000_000;
    assert!(matches!(
        one(
            &store,
            Change::EditCues {
                cut: other_cut,
                kind: "typing".into(),
                merge_ms: 0,
                edits: vec![text_edit(cues[0], None, "x")],
            }
        ),
        Err(StoreError::NotFound { .. })
    ));

    // Undo refuses when a line changed outside the steps.
    edit(
        &store,
        cut,
        "typing",
        0,
        vec![text_edit(cues[0], None, "Mine.")],
    );
    one(
        &store,
        Change::SetCueText {
            cue: cues[0],
            text: "Someone else's.".into(),
        },
    )
    .unwrap();
    let error = one(&store, Change::UndoEdit { cut }).unwrap_err();
    assert!(error.to_string().contains("nothing was undone"));
    assert_eq!(texts(&store, cut)[0], "Someone else's.");
}

#[test]
fn undo_survives_closing_the_library() {
    let dir = tempfile::tempdir().unwrap();
    let (cut, original) = {
        let store = store(dir.path());
        let (_, cut, cues) = service_a(&store);
        let original = texts(&store, cut);
        edit(
            &store,
            cut,
            "typing",
            0,
            vec![text_edit(cues[0], None, "Kept.")],
        );
        // Dropped without closing, as after a crash of the app.
        drop(store);
        (cut, original)
    };
    let store = Store::open(&dir.path().join("library.sqlite3")).unwrap();
    assert_eq!(texts(&store, cut)[0], "Kept.");
    one(&store, Change::UndoEdit { cut }).unwrap();
    assert_eq!(texts(&store, cut), original);
    one(&store, Change::RedoEdit { cut }).unwrap();
    assert_eq!(texts(&store, cut)[0], "Kept.");
}

#[test]
fn times_are_undone_with_words() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let (_, cut, cues) = service_a(&store);
    let reader = store.reader().unwrap();
    let before = reader.cues(cut).unwrap()[0].clone();
    edit(
        &store,
        cut,
        "restore",
        0,
        vec![CueEdit {
            cue: cues[0],
            before: None,
            text: Some("New.".into()),
            times: Some((before.start_ms + 10, before.end_ms + 10)),
        }],
    );
    let after = reader.cues(cut).unwrap()[0].clone();
    assert_eq!(
        (after.start_ms, after.end_ms),
        (before.start_ms + 10, before.end_ms + 10)
    );
    one(&store, Change::UndoEdit { cut }).unwrap();
    let undone = reader.cues(cut).unwrap()[0].clone();
    assert_eq!(
        (undone.start_ms, undone.end_ms, undone.text),
        (before.start_ms, before.end_ms, before.text)
    );
}

#[test]
fn versions_are_log_positions_and_protect_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let (project, cut, cues) = service_a(&store);
    let reader = store.reader().unwrap();
    for name in ["", "   ", &"x".repeat(201)] {
        assert!(matches!(
            one(
                &store,
                Change::SaveVersion {
                    cut,
                    name: name.to_owned()
                }
            ),
            Err(StoreError::Refused(_))
        ));
    }
    let seq = one(
        &store,
        Change::SaveVersion {
            cut,
            name: "  Checked once ".into(),
        },
    )
    .unwrap()
    .unwrap();
    let versions = reader.versions(cut).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].name, "Checked once");
    assert_eq!(versions[0].change_seq, seq);
    assert!(reader.cuts(&project).unwrap()[0].human_edited);

    edit(
        &store,
        cut,
        "typing",
        0,
        vec![text_edit(cues[0], None, "After.")],
    );
    let changes = reader.cue_changes(cut, seq).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].cue, cues[0]);
    assert_eq!(changes[0].after, CueValue::Text("After.".into()));

    one(
        &store,
        Change::DeleteVersion {
            version: versions[0].id,
        },
    )
    .unwrap();
    assert!(reader.versions(cut).unwrap().is_empty());
    assert!(matches!(
        one(
            &store,
            Change::DeleteVersion {
                version: versions[0].id
            }
        ),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn a_deleted_version_comes_back_until_its_history_is_trimmed() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let (project, cut, cues) = service_a(&store);
    let reader = store.reader().unwrap();
    one(
        &store,
        Change::SaveVersion {
            cut,
            name: "Before".into(),
        },
    )
    .unwrap();
    let version = reader.versions(cut).unwrap()[0].clone();
    edit(
        &store,
        cut,
        "typing",
        0,
        vec![text_edit(cues[0], None, "A")],
    );

    // Deleted: no longer listed; Undo brings it back as it was.
    one(
        &store,
        Change::DeleteVersion {
            version: version.id,
        },
    )
    .unwrap();
    assert!(reader.versions(cut).unwrap().is_empty());
    one(
        &store,
        Change::RestoreVersion {
            version: version.id,
        },
    )
    .unwrap();
    assert_eq!(
        reader.versions(cut).unwrap(),
        std::slice::from_ref(&version)
    );
    // Bringing back one that is listed, or that never was, is not found.
    assert!(matches!(
        one(
            &store,
            Change::RestoreVersion {
                version: version.id
            }
        ),
        Err(StoreError::NotFound { .. })
    ));

    // Deleted again, the history is trimmed past it: it cannot come back,
    // and its row is gone.
    one(
        &store,
        Change::DeleteVersion {
            version: version.id,
        },
    )
    .unwrap();
    for i in 0..5 {
        edit(
            &store,
            cut,
            "typing",
            0,
            vec![text_edit(cues[1], None, &format!("B{i}"))],
        );
    }
    one(
        &store,
        Change::CompactChanges {
            project: project.clone(),
            keep: 2,
        },
    )
    .unwrap();
    assert!(matches!(
        one(
            &store,
            Change::RestoreVersion {
                version: version.id
            }
        ),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn a_1_1_1_version_is_hidden_and_shown_again_by_its_key() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let (_project, cut, _cues) = service_a(&store);
    let reader = store.reader().unwrap();
    let hide = |version: &str, hidden: bool| {
        one(
            &store,
            Change::SetOldVersionHidden {
                cut,
                version: version.into(),
                hidden,
            },
        )
    };
    hide("0", true).unwrap();
    hide("readable", true).unwrap();
    hide("0", true).unwrap();
    let mut hidden = reader.hidden_old_versions(cut).unwrap();
    hidden.sort();
    assert_eq!(hidden, ["0", "readable"]);
    hide("0", false).unwrap();
    assert_eq!(reader.hidden_old_versions(cut).unwrap(), ["readable"]);
    assert!(matches!(
        hide("not a version", true),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn compaction_keeps_what_versions_need_and_forgets_lost_steps() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let (project, cut, cues) = service_a(&store);
    let reader = store.reader().unwrap();
    for i in 0..10 {
        edit(
            &store,
            cut,
            "typing",
            0,
            vec![text_edit(cues[0], None, &format!("A{i}"))],
        );
    }
    let version = one(
        &store,
        Change::SaveVersion {
            cut,
            name: "Middle".into(),
        },
    )
    .unwrap()
    .unwrap();
    for i in 0..10 {
        edit(
            &store,
            cut,
            "typing",
            0,
            vec![text_edit(cues[1], None, &format!("B{i}"))],
        );
    }
    one(
        &store,
        Change::CompactChanges {
            project: project.clone(),
            keep: 3,
        },
    )
    .unwrap();
    // Everything from the version on is kept.
    let kept = reader.changes(&project, 0, 1000).unwrap();
    assert_eq!(kept.first().unwrap().seq, version);
    assert_eq!(kept.len(), 11);
    // So the ten later steps undo; the earlier ones were forgotten.
    for _ in 0..10 {
        assert!(one(&store, Change::UndoEdit { cut }).unwrap().is_some());
    }
    assert_eq!(one(&store, Change::UndoEdit { cut }).unwrap(), None);
    assert_eq!(texts(&store, cut)[0], "A9");

    // Without the version, only the newest entries are kept.
    one(
        &store,
        Change::DeleteVersion {
            version: reader.versions(cut).unwrap()[0].id,
        },
    )
    .unwrap();
    one(
        &store,
        Change::CompactChanges {
            project: project.clone(),
            keep: 3,
        },
    )
    .unwrap();
    assert_eq!(reader.changes(&project, 0, 1000).unwrap().len(), 3);
    assert!(reader.history_state(cut).unwrap().undo.is_none());
}

#[test]
fn the_undo_floor_keeps_each_cuts_newest_steps() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let (project, cut, cues) = service_a(&store);
    let reader = store.reader().unwrap();
    assert_eq!(reader.undo_floor(&project, 5).unwrap(), None);
    // Each step writes two lines, so two log entries.
    let mut firsts = Vec::new();
    for i in 0..8 {
        let seq = edit(
            &store,
            cut,
            "typing",
            0,
            vec![
                text_edit(cues[0], None, &format!("A{i}")),
                text_edit(cues[1], None, &format!("B{i}")),
            ],
        )
        .unwrap();
        firsts.push(seq);
    }
    assert_eq!(reader.undo_floor(&project, 8).unwrap(), None);
    let floor = reader.undo_floor(&project, 5).unwrap().unwrap();
    // A step's logged position is its last entry; it starts one before.
    assert_eq!(floor, firsts[3] - 1);
    let latest = reader.latest_change(&project).unwrap();
    one(
        &store,
        Change::CompactChanges {
            project: project.clone(),
            keep: latest - floor + 1,
        },
    )
    .unwrap();
    // Exactly the newest five steps undo.
    for _ in 0..5 {
        assert!(one(&store, Change::UndoEdit { cut }).unwrap().is_some());
    }
    assert_eq!(one(&store, Change::UndoEdit { cut }).unwrap(), None);
    assert_eq!(texts(&store, cut)[0], "A2");
}

#[test]
fn a_dictionary_word_joins_names_and_words_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let (project, _, _) = service_a(&store);
    let reader = store.reader().unwrap();
    let add = |list: &str, term: &str| {
        store.apply(
            vec![Change::AddVocabularyTerm {
                project: project.clone(),
                list: list.into(),
                term: term.into(),
            }],
            Durability::Normal,
        )
    };
    let before = reader.vocabulary_list(&project, "church_terms").unwrap();
    add("church_terms", "Zarephath").unwrap();
    add("church_terms", " zarephath ").unwrap();
    let after = reader.vocabulary_list(&project, "church_terms").unwrap();
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(after.last().unwrap(), "Zarephath");
    assert!(
        reader
            .vocabulary_terms()
            .unwrap()
            .contains(&"Zarephath".to_owned())
    );
    assert!(matches!(
        add("church_terms", " "),
        Err(StoreError::Refused(_))
    ));
    assert!(matches!(add("other", "x"), Err(StoreError::Refused(_))));
}
