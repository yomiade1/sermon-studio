//! The speech-model hint from Names and words: only when the person switches
//! it on, and only from that recording's lists (1.1.1
//! `tests/test_vocabulary.py::test_hints_require_opt_in_and_are_job_specific`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use ss_core::SermonMetadata;
use ss_pipeline::queue::recording::options_for;
use ss_store::{Change, Durability, NewProject, SourceFile, Store};

const FIRST: &str = "job_0123456789abcdef0123456789abcdef";
const SECOND: &str = "job_fedcba9876543210fedcba9876543210";

fn project(id: &str, n: i64) -> Change {
    Change::AddProject {
        project: NewProject {
            id: id.into(),
            folder: format!("/out/service_{n}"),
            source: SourceFile {
                path: format!("/in/service_{n}.mp4"),
                size: n,
                mtime_ns: n,
                sha256: None,
            },
            duration_ms: Some(60_000),
            metadata: SermonMetadata::default(),
        },
    }
}

fn term(list: &str, term: &str) -> Change {
    Change::AddVocabularyTerm {
        project: FIRST.into(),
        list: list.into(),
        term: term.into(),
    }
}

fn prompt(store: &Store, id: &str) -> Option<String> {
    let reader = store.reader().unwrap();
    let record = reader.project_record(id).unwrap().unwrap();
    options_for(&reader, &record).unwrap().initial_prompt
}

#[test]
fn hints_require_opt_in_and_are_for_one_recording() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("library.sqlite3")).unwrap();
    store
        .apply(
            vec![
                project(FIRST, 1),
                project(SECOND, 2),
                term("church_terms", "Église"),
                term("preacher_terms", "René"),
                term("biblical_terms", "Habakkuk"),
            ],
            Durability::Normal,
        )
        .unwrap();
    assert_eq!(prompt(&store, FIRST), None);
    store
        .apply(
            vec![Change::SetVocabularyOptions {
                project: FIRST.into(),
                hints_enabled: Some(true),
                policy: None,
            }],
            Durability::Normal,
        )
        .unwrap();
    assert_eq!(
        prompt(&store, FIRST).as_deref(),
        Some("Église, René, Habakkuk")
    );
    assert_eq!(prompt(&store, SECOND), None);
}
