//! The versions 1.1.1 kept (named versions and hand-shaped Readable text)
//! opened in Earlier versions, and the undo history's cap.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ss_store::legacy::LegacySource;
use ss_store::{PageQuery, Store};
use ss_transcript::earlier::READABLE_NAME;
use ss_transcript::{Editor, OldVersionKind};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// The clean 1.1.1 library, imported, and its `service-a` sermon's cut.
fn imported(dir: &Path) -> (Store, i64) {
    let legacy = fixtures().join("legacy/clean");
    let store = Store::open(&dir.join("library.sqlite3")).unwrap();
    let source = LegacySource::new(legacy.join("app"))
        .moved("/tmp/ss-legacy-fixtures/clean", &legacy)
        .moved("/tmp/ss-legacy-fixtures/media", fixtures().join("media"));
    store.import_legacy(&source).unwrap();
    let reader = store.reader().unwrap();
    let page = reader
        .project_page(&PageQuery {
            search: Some("patient".into()),
            limit: 1,
            ..PageQuery::default()
        })
        .unwrap();
    let cut = reader.cuts(&page.items[0].id).unwrap()[0].key;
    (store, cut)
}

#[test]
fn old_versions_are_offered_compared_and_gone_back_to() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = imported(dir.path());
    let mut editor = Editor::open(&store, cut).unwrap();
    let old = editor.old_versions().unwrap();
    let names: Vec<&str> = old.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["Checked once", READABLE_NAME]);
    assert!(old[0].created_at_ms.is_some());
    // As imported, the transcript is as the named version.
    assert!(editor.old_version_diff(old[0].kind).unwrap().is_empty());

    let first = editor.transcript().cues()[3].clone();
    editor
        .set_cue_text(&store, first.id, " Changed after the import.")
        .unwrap();
    let diff = editor.old_version_diff(old[0].kind).unwrap();
    assert_eq!(diff.len(), 1);
    assert_eq!(diff[0].cue, first.id);
    assert_eq!(diff[0].version.text, first.text);
    // Hand-shaped Readable text shares its words out over the lines.
    let readable = editor.old_version_diff(OldVersionKind::Readable).unwrap();
    assert!(readable.len() <= 2, "{readable:#?}");
    assert!(readable.iter().any(|d| d.cue == first.id));

    let changed = editor.go_back_to_old(&store, old[0].kind).unwrap();
    assert_eq!(changed, [first.id]);
    assert_eq!(editor.transcript().cues()[3].text, first.text);
    // Going back is one step Undo reverses; times never move.
    editor.undo(&store).unwrap();
    assert_eq!(
        editor.transcript().cues()[3].text,
        " Changed after the import."
    );
    assert_eq!(editor.transcript().cues()[3].start, first.start);
    // The 1.1.1 version itself is unchanged.
    assert_eq!(editor.old_versions().unwrap(), old);
    assert!(matches!(
        editor.old_version_diff(OldVersionKind::Named(9)),
        Err(ss_transcript::TranscriptError::NoSuchVersion)
    ));
}

#[test]
fn a_deleted_old_version_is_only_hidden_and_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = imported(dir.path());
    let mut editor = Editor::open(&store, cut).unwrap();
    let reader = store.reader().unwrap();
    let project = reader.cut_project(cut).unwrap();
    let manifest = reader.legacy_manifest(&project).unwrap();
    let old = editor.old_versions().unwrap();
    assert_eq!(old.len(), 2);

    editor.hide_old_version(&store, old[0].kind, true).unwrap();
    assert_eq!(editor.old_versions().unwrap(), [old[1].clone()]);
    editor
        .hide_old_version(&store, OldVersionKind::Readable, true)
        .unwrap();
    assert!(editor.old_versions().unwrap().is_empty());
    // 1.1.1's record of them is unchanged.
    assert_eq!(reader.legacy_manifest(&project).unwrap(), manifest);

    // Undo: back as they were.
    editor.hide_old_version(&store, old[0].kind, false).unwrap();
    editor
        .hide_old_version(&store, OldVersionKind::Readable, false)
        .unwrap();
    assert_eq!(editor.old_versions().unwrap(), old);
    assert!(matches!(
        editor.hide_old_version(&store, OldVersionKind::Named(9), true),
        Err(ss_transcript::TranscriptError::NoSuchVersion)
    ));
}

#[test]
fn history_keeps_the_newest_steps_and_every_named_version() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = imported(dir.path());
    let mut editor = Editor::open(&store, cut).unwrap();
    let ids: Vec<i64> = editor.transcript().cues().iter().map(|c| c.id).collect();
    let original: Vec<String> = editor
        .transcript()
        .cues()
        .iter()
        .map(|c| c.text.clone())
        .collect();
    // Steps in different lines never join.
    for (i, &id) in ids.iter().take(6).enumerate() {
        editor
            .apply(
                &store,
                &editor
                    .transcript()
                    .set_cue_text(id, &format!(" Step {i}."))
                    .unwrap(),
                ss_transcript::EditKind::Edit,
            )
            .unwrap();
    }
    assert!(!editor.compact_history(&store, 10).unwrap());
    assert!(editor.compact_history(&store, 4).unwrap());
    let mut undone = 0;
    while editor.undo_state().unwrap().can_undo() {
        editor.undo(&store).unwrap();
        undone += 1;
    }
    assert_eq!(undone, 4);
    assert_eq!(editor.transcript().cues()[1].text, " Step 1.");
    // Steps 2 to 5 were undone, back to the words as imported.
    assert_eq!(editor.transcript().cues()[2].text, original[2]);
}
