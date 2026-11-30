//! Tidy paragraphs, the Readable text with used suggestions, and the
//! optional wording-suggestion feature (P3-09), with 1.1.1's
//! `tests/test_polishing.py` ported.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{recognised, store_with};
use ss_store::Store;
use ss_store::legacy::LegacySource;
use ss_transcript::polish::{
    Benchmark, LocalModel, PROTECTED, PolishError, Runner, protected_changes, protected_words,
};
use ss_transcript::review::{ReviewAction, ReviewError};
use ss_transcript::{EditKind, Editor, Reference, TranscriptError};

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

/// 1.1.1's `cut_fixture`: one line.
fn one_line(dir: &Path) -> (Store, Editor) {
    let (store, cut) = store_with(dir, vec![recognised(0, 10_000, "Jesus said this is grace")]);
    let editor = Editor::open(&store, cut).unwrap();
    (store, editor)
}

/// A runner that answers with set words, as a stand-in for the model.
struct Says(&'static str);

impl Runner for Says {
    fn suggest(
        &self,
        _text: &str,
        _protected: &[String],
        _stop: &dyn Fn() -> bool,
    ) -> Result<(String, Benchmark), PolishError> {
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

/// Asks `runner` for a suggestion for line 0, as the app does: the request
/// read first, the runner run with nothing locked, then the suggestion
/// added.
fn suggest(editor: &mut Editor, store: &Store, runner: &dyn Runner) -> String {
    let cue = editor.transcript().cues()[0].id;
    let request = editor.wording_request(cue, &[]).unwrap();
    let (after, benchmark) = runner
        .suggest(&request.text, &request.protected, &|| false)
        .unwrap();
    editor
        .add_suggestion(store, &find, &request, &after, Some(&benchmark))
        .unwrap()
}

fn readable(editor: &Editor) -> String {
    editor.readable_view().unwrap().text
}

/// 1.1.1 `test_no_unapproved_model_text_can_enter_presentation`.
#[test]
fn ported_no_unapproved_model_text_can_enter_the_readable_text() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut editor) = one_line(dir.path());
    let id = suggest(&mut editor, &store, &Says("A completely different meaning"));
    assert_eq!(readable(&editor), "Jesus said this is grace");
    assert_eq!(editor.undo_state().unwrap().undo, Some(EditKind::Review));
    let use_it = |id: &str, listened| ReviewAction::Change {
        id: id.to_owned(),
        text: None,
        listened,
    };
    // It changes protected words ("Jesus", "grace"), so it can never be used.
    assert!(matches!(
        editor.review(&store, &find, &use_it(&id, true)),
        Err(TranscriptError::Review(ReviewError::Protected(_)))
    ));
    let id = suggest(&mut editor, &store, &Says("Jesus said: this is grace."));
    assert!(matches!(
        editor.review(&store, &find, &use_it(&id, false)),
        Err(TranscriptError::Review(ReviewError::NotListened))
    ));
    editor.review(&store, &find, &use_it(&id, true)).unwrap();
    assert_eq!(readable(&editor), "Jesus said: this is grace.");
    assert_eq!(editor.readable_view().unwrap().suggestions_used, 1);
    // The line keeps the words as heard.
    assert_eq!(
        editor.transcript().cues()[0].text,
        "Jesus said this is grace"
    );
    editor
        .review(&store, &find, &ReviewAction::Reopen { id: id.clone() })
        .unwrap();
    editor
        .review(&store, &find, &ReviewAction::Keep { id: id.clone() })
        .unwrap();
    assert_eq!(readable(&editor), "Jesus said this is grace");
    editor.undo(&store).unwrap();
    editor.undo(&store).unwrap();
    assert!(readable(&editor).ends_with("grace."));
    // Read afresh, as after a restart.
    let editor = Editor::open(&store, editor.cut()).unwrap();
    assert!(readable(&editor).ends_with("grace."));
}

/// 1.1.1 `test_source_changes_invalidate_polishing_approval`.
#[test]
fn ported_source_changes_invalidate_approval() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut editor) = one_line(dir.path());
    let id = suggest(&mut editor, &store, &Says("Jesus said: this is grace."));
    let cue = editor.transcript().cues()[0].id;
    editor
        .set_cue_text(&store, cue, "Jesus said this is grace New correction")
        .unwrap();
    let result = editor.review(
        &store,
        &find,
        &ReviewAction::Change {
            id,
            text: None,
            listened: true,
        },
    );
    assert!(matches!(
        result,
        Err(TranscriptError::Review(
            ReviewError::Changed | ReviewError::Stale
        ))
    ));
    let protected = protected_words(&[]);
    assert!(!protected_changes("Read John 3:16", "Read Romans 3:16", &protected, &find).is_empty());
    assert!(!protected_changes("A statement", "A statement in 2026", &protected, &find).is_empty());
}

#[test]
fn a_persons_protected_words_block_a_suggestion() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = store_with(dir.path(), vec![recognised(0, 4_000, "We went up to Zion")]);
    let mut editor = Editor::open(&store, cut).unwrap();
    let cue = editor.transcript().cues()[0].id;
    let request = editor.wording_request(cue, &["Zion".into()]).unwrap();
    assert_eq!(request.protected.len(), PROTECTED.len() + 1);
    let id = editor
        .add_suggestion(&store, &find, &request, "We went up to the city.", None)
        .unwrap();
    let (_, s) = editor
        .suggestions()
        .unwrap()
        .into_iter()
        .find(|(_, s)| s.id == id)
        .unwrap();
    assert_eq!(s.blocked_terms(), ["Zion"]);
}

#[test]
fn a_suggestion_for_a_line_that_changed_meanwhile_is_not_kept() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut editor) = one_line(dir.path());
    let cue = editor.transcript().cues()[0].id;
    let request = editor.wording_request(cue, &[]).unwrap();
    // Another window edits the line while the model works.
    let mut other = Editor::open(&store, editor.cut()).unwrap();
    other
        .set_cue_text(&store, cue, "Jesus said this is grace indeed")
        .unwrap();
    let result = editor.add_suggestion(&store, &find, &request, "Jesus said: grace.", None);
    assert!(matches!(
        result,
        Err(TranscriptError::Polish(PolishError::LineChanged))
    ));
    assert!(editor.suggestions().unwrap().is_empty());
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// The clean 1.1.1 library, imported. Its `service-a` sermon has Readable
/// text, kept by 1.1.1 when a wording suggestion was used; with `shape`,
/// that text is changed by `shape` in the store after the import, as if a
/// person had shaped it by hand in 1.1.1.
fn imported(dir: &Path, shape: Option<&dyn Fn(&str) -> String>) -> (Store, i64) {
    let legacy = fixtures().join("legacy/clean");
    let store = Store::open(&dir.join("library.sqlite3")).unwrap();
    let source = LegacySource::new(legacy.join("app"))
        .moved("/tmp/ss-legacy-fixtures/clean", &legacy)
        .moved("/tmp/ss-legacy-fixtures/media", fixtures().join("media"));
    store.import_legacy(&source).unwrap();
    let reader = store.reader().unwrap();
    let page = reader
        .project_page(&ss_store::PageQuery {
            search: Some("patient".into()),
            limit: 1,
            ..ss_store::PageQuery::default()
        })
        .unwrap();
    let cut = reader.cuts(&page.items[0].id).unwrap()[0].key;
    if let Some(shape) = shape {
        let db = rusqlite::Connection::open(dir.join("library.sqlite3")).unwrap();
        let path = "$.rest.transcript_state.readable";
        let readable: String = db
            .query_row(
                "SELECT json_extract(extra, ?2) FROM cuts WHERE key = ?1",
                rusqlite::params![cut, path],
                |r| r.get(0),
            )
            .unwrap();
        db.execute(
            "UPDATE cuts SET extra = json_set(extra, ?2, ?3) WHERE key = ?1",
            rusqlite::params![cut, path, shape(&readable)],
        )
        .unwrap();
    }
    (store, cut)
}

#[test]
fn readable_kept_by_1_1_1_in_its_own_paragraphs_needs_no_tidying() {
    let dir = tempfile::tempdir().unwrap();
    let (store, cut) = imported(dir.path(), None);
    let mut editor = Editor::open(&store, cut).unwrap();
    let view = editor.readable_view().unwrap();
    assert!(!view.hand_shaped);
    // With the wording suggestion used in 1.1.1 in place.
    assert_eq!(view.suggestions_used, 1);
    assert!(view.text == editor.polished_readable().unwrap());
    assert!(!editor.tidy_paragraphs(&store).unwrap());
}

#[test]
fn hand_shaped_paragraphs_are_kept_until_tidied() {
    let dir = tempfile::tempdir().unwrap();
    // A person put a break after the reading, inside line 4, in 1.1.1.
    let shape = |t: &str| t.replacen("Thanks be to God. ", "Thanks be to God.\n\n", 1);
    let (store, cut) = imported(dir.path(), Some(&shape));
    let mut editor = Editor::open(&store, cut).unwrap();
    let shaped = editor.readable_view().unwrap();
    assert!(shaped.hand_shaped);
    // The new break moves to the start of the next line; 1.1.1's own
    // break after the prayer (line 6) stays.
    assert_eq!(shaped.paragraphs[0].cues, 0..4);
    assert_eq!(shaped.paragraphs[1].cues, 4..6);
    assert!(shaped.paragraphs[1].text.ends_with("In Jesus' name, amen."));
    let words = |t: &str| t.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let made = editor.polished_readable().unwrap();
    // Only the paragraph breaks differ, never the words.
    assert!(words(&shaped.text) == words(&made));
    assert!(shaped.text != made);

    assert!(editor.tidy_paragraphs(&store).unwrap());
    let tidied = editor.readable_view().unwrap();
    assert!(!tidied.hand_shaped);
    assert!(tidied.text == made);
    assert_eq!(editor.undo_state().unwrap().undo, Some(EditKind::Tidy));
    // Nothing more to tidy.
    assert!(!editor.tidy_paragraphs(&store).unwrap());
    editor.undo(&store).unwrap();
    assert_eq!(editor.readable_view().unwrap(), shaped);
    // The hand-shaped text itself is still in Earlier versions.
    assert!(
        editor
            .old_versions()
            .unwrap()
            .iter()
            .any(|v| v.name == ss_transcript::earlier::READABLE_NAME)
    );
}

#[test]
fn a_sermon_made_here_has_nothing_to_tidy() {
    let dir = tempfile::tempdir().unwrap();
    let (store, mut editor) = one_line(dir.path());
    assert!(!editor.readable_view().unwrap().hand_shaped);
    assert!(!editor.tidy_paragraphs(&store).unwrap());
    assert!(!editor.undo_state().unwrap().can_undo());
}

// ---------------------------------------------------------------------------
// The local runner, with a stand-in program (1.1.1
// `test_optional_runner_is_offline_explicit_and_measured`)
// ---------------------------------------------------------------------------

#[cfg(unix)]
fn program(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("llama-cli");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
fn local(dir: &Path, body: &str) -> LocalModel {
    let program = program(dir, body);
    let model = dir.join("model.gguf");
    std::fs::write(&model, b"GGUFtest model fixture").unwrap();
    let sha = |p: &Path| ss_store::hash::sha256_file(p).unwrap().1;
    LocalModel {
        program_sha256: sha(&program),
        model_sha256: sha(&model),
        program,
        model,
        model_bytes: 22,
        time_limit: Duration::from_secs(20),
    }
}

/// Checks what 1.1.1's test checks, then answers.
#[cfg(unix)]
const CHECKS: &str = r#"
case "$*" in *--offline*) ;; *) exit 3 ;; esac
case "$*" in *"--n-gpu-layers 0"*) ;; *) exit 4 ;; esac
case "$*" in *"Jesus said"*) exit 5 ;; esac
[ "$HF_HUB_OFFLINE" = 1 ] || exit 6
[ "$LLAMA_ARG_OFFLINE" = 1 ] || exit 7
[ -z "$LLAMA_ARG_MODEL" ] || exit 8
while [ $# -gt 0 ]; do
  if [ "$1" = "-f" ]; then grep -q "Transcript data" "$2" || exit 9; fi
  shift
done
echo '{"replacement": "Jesus said: this is grace."}'
"#;

#[cfg(unix)]
#[test]
fn ported_the_local_runner_is_offline_explicit_and_measured() {
    let dir = tempfile::tempdir().unwrap();
    let runner = local(dir.path(), CHECKS);
    let protected = protected_words(&[]);
    let (replacement, measured) = runner
        .suggest("Jesus said this is grace", &protected, &|| false)
        .unwrap();
    assert_eq!(replacement, "Jesus said: this is grace.");
    assert!(measured.elapsed_seconds >= 0.0);
    assert_eq!(measured.model_sha256, runner.model_sha256);
    // A changed model file is refused before anything runs.
    std::fs::write(&runner.model, b"GGUFchanged").unwrap();
    assert_eq!(
        runner.suggest("Jesus said this is grace", &protected, &|| false),
        Err(PolishError::Changed)
    );
}

#[cfg(unix)]
#[test]
fn the_runner_stops_when_asked_or_too_slow_and_refuses_chatty_answers() {
    let dir = tempfile::tempdir().unwrap();
    let words = protected_words(&[]);
    let mut slow = local(dir.path(), "sleep 30");
    slow.time_limit = Duration::from_millis(300);
    assert_eq!(
        slow.suggest("Grace is gonna carry us.", &words, &|| false),
        Err(PolishError::TooSlow)
    );
    slow.time_limit = Duration::from_secs(20);
    assert_eq!(
        slow.suggest("Grace is gonna carry us.", &words, &|| true),
        Err(PolishError::Stopped)
    );
    let dir = tempfile::tempdir().unwrap();
    let chatty = local(
        dir.path(),
        "echo 'Sure! Here it is: {\"replacement\": \"x\"}'",
    );
    assert_eq!(
        chatty.suggest("Grace is gonna carry us.", &words, &|| false),
        Err(PolishError::BadAnswer)
    );
    let dir = tempfile::tempdir().unwrap();
    let failing = local(dir.path(), "exit 1");
    assert_eq!(
        failing.suggest("Grace is gonna carry us.", &words, &|| false),
        Err(PolishError::Failed)
    );
    assert_eq!(
        failing.suggest(" ", &words, &|| false),
        Err(PolishError::BadLine)
    );
}
