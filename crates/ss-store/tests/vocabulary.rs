//! Names and words in the store: lists, corrections, the hint switch and the
//! policy, saved row by row and written back to the 1.1.1 manifest; Added
//! words; and moving words Add to dictionary put in Church names.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ss_core::SermonMetadata;
use ss_core::json::Value;
use ss_store::legacy::LegacySource;
use ss_store::{
    Change, CorrectionRow, Durability, NewProject, PageQuery, SourceFile, Store, StoreError,
    VocabularyRows,
};

const NEW: &str = "job_0123456789abcdef0123456789abcdef";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// A store with the clean 1.1.1 library imported and one project made here.
fn store(dir: &Path) -> Store {
    let legacy = fixtures().join("legacy/clean");
    let store = Store::open(&dir.join("library.sqlite3")).unwrap();
    let source = LegacySource::new(legacy.join("app"))
        .moved("/tmp/ss-legacy-fixtures/clean", &legacy)
        .moved("/tmp/ss-legacy-fixtures/media", fixtures().join("media"));
    store.import_legacy(&source).unwrap();
    one(
        &store,
        Change::AddProject {
            project: NewProject {
                id: NEW.into(),
                folder: "/out/service_mp4".into(),
                source: SourceFile {
                    path: "/in/service.mp4".into(),
                    size: 1,
                    mtime_ns: 1,
                    sha256: None,
                },
                duration_ms: Some(60_000),
                metadata: SermonMetadata::default(),
            },
        },
    )
    .unwrap();
    store
}

fn service_a(store: &Store) -> String {
    let page = store
        .reader()
        .unwrap()
        .project_page(&PageQuery {
            search: Some("patient".into()),
            limit: 1,
            ..PageQuery::default()
        })
        .unwrap();
    page.items[0].id.clone()
}

fn one(store: &Store, change: Change) -> Result<(), StoreError> {
    store.apply(vec![change], Durability::Normal).map(|_| ())
}

fn rule(id: &str, find: &str, replace: &str, approved: bool) -> CorrectionRow {
    CorrectionRow {
        rule_id: id.into(),
        find: find.into(),
        replace: replace.into(),
        approved,
        match_case: false,
        whole_word: true,
    }
}

fn manifest_vocabulary(store: &Store, project: &str) -> Value {
    store
        .reader()
        .unwrap()
        .legacy_manifest(project)
        .unwrap()
        .get("vocabulary")
        .cloned()
        .unwrap()
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn lists_rules_and_options_are_saved_and_exported() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let project = service_a(&store);
    let before = store.reader().unwrap().vocabulary(&project).unwrap();
    assert!(!before.hints_enabled);
    assert_eq!(before.policy, "suggest");
    assert!(before.rules.is_empty());

    for (list, term) in [
        ("church_terms", "Grace Chapel"),
        ("preacher_terms", "René"),
        ("biblical_terms", "Habakkuk"),
        ("theological_terms", "Eucharist"),
        ("biblical_terms", "Zephaniah"),
    ] {
        one(
            &store,
            Change::AddVocabularyTerm {
                project: project.clone(),
                list: list.into(),
                term: term.into(),
            },
        )
        .unwrap();
    }
    one(
        &store,
        Change::RemoveVocabularyTerm {
            project: project.clone(),
            list: "biblical_terms".into(),
            term: "Habakkuk".into(),
        },
    )
    .unwrap();
    one(
        &store,
        Change::SetCorrection {
            project: project.clone(),
            rule: rule("r1", "Habakuk", "Habakkuk", false),
        },
    )
    .unwrap();
    one(
        &store,
        Change::SetCorrection {
            project: project.clone(),
            rule: rule("r2", "john", "John", false),
        },
    )
    .unwrap();
    // Changing a rule keeps its place.
    one(
        &store,
        Change::SetCorrection {
            project: project.clone(),
            rule: rule("r1", "Habakuk", "Habakkuk", true),
        },
    )
    .unwrap();
    one(
        &store,
        Change::SetVocabularyOptions {
            project: project.clone(),
            hints_enabled: Some(true),
            policy: Some("approved".into()),
        },
    )
    .unwrap();

    let rows = store.reader().unwrap().vocabulary(&project).unwrap();
    assert!(rows.hints_enabled);
    assert_eq!(rows.policy, "approved");
    assert_eq!(rows.list("biblical_terms"), ["Zephaniah"]);
    assert_eq!(
        rows.terms().collect::<Vec<_>>(),
        ["Grace Chapel", "René", "Zephaniah", "Eucharist"]
    );
    assert_eq!(rows.rules.len(), 2);
    assert_eq!(rows.rules[0], rule("r1", "Habakuk", "Habakkuk", true));

    let v = manifest_vocabulary(&store, &project);
    assert_eq!(v.get("hints_enabled"), Some(&Value::Bool(true)));
    assert_eq!(v.get("policy").and_then(Value::as_str), Some("approved"));
    assert_eq!(strings(v.get("church_terms")), ["Grace Chapel"]);
    assert_eq!(strings(v.get("biblical_terms")), ["Zephaniah"]);
    let rules = v.get("rules").and_then(Value::as_array).unwrap();
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].get("id").and_then(Value::as_str), Some("r1"));
    assert_eq!(rules[0].get("approved"), Some(&Value::Bool(true)));

    one(
        &store,
        Change::RemoveCorrection {
            project: project.clone(),
            rule_id: "r1".into(),
        },
    )
    .unwrap();
    let rows = store.reader().unwrap().vocabulary(&project).unwrap();
    assert_eq!(rows.rules, [rule("r2", "john", "John", false)]);
}

#[test]
fn bad_values_are_refused_and_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let project = NEW.to_owned();
    let refused = |change: Change| {
        assert!(matches!(one(&store, change), Err(StoreError::Refused(_))));
    };
    refused(Change::SetCorrection {
        project: project.clone(),
        rule: rule("r", "", "x", false),
    });
    refused(Change::SetCorrection {
        project: project.clone(),
        rule: rule("r", "a", &"x".repeat(201), false),
    });
    refused(Change::SetVocabularyOptions {
        project: project.clone(),
        hints_enabled: None,
        policy: Some("always".into()),
    });
    refused(Change::RemoveVocabularyTerm {
        project: project.clone(),
        list: "other".into(),
        term: "x".into(),
    });
    let mut rows = VocabularyRows {
        policy: "suggest".into(),
        ..VocabularyRows::default()
    };
    rows.rules = vec![rule("same", "a", "b", false), rule("same", "c", "d", false)];
    refused(Change::ReplaceVocabulary {
        project: project.clone(),
        rows,
    });
    assert!(matches!(
        one(
            &store,
            Change::SetCorrection {
                project: "job_ffffffffffffffffffffffffffffffff".into(),
                rule: rule("r", "a", "b", false),
            }
        ),
        Err(StoreError::NotFound { .. })
    ));
    let rows = store.reader().unwrap().vocabulary(&project).unwrap();
    assert!(rows.rules.is_empty());
    assert_eq!(rows.policy, "suggest");
}

#[test]
fn replacing_the_whole_list_keeps_each_term_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let project = NEW.to_owned();
    one(
        &store,
        Change::AddVocabularyTerm {
            project: project.clone(),
            list: "church_terms".into(),
            term: "Old".into(),
        },
    )
    .unwrap();
    let rows = VocabularyRows {
        lists: vec![
            (
                "church_terms".into(),
                vec!["Église".into(), " Église ".into()],
            ),
            ("biblical_terms".into(), vec!["Habakkuk".into()]),
        ],
        rules: vec![rule("rule1", "john", "Paul", false)],
        hints_enabled: false,
        policy: "suggest".into(),
    };
    one(
        &store,
        Change::ReplaceVocabulary {
            project: project.clone(),
            rows,
        },
    )
    .unwrap();
    let read = store.reader().unwrap().vocabulary(&project).unwrap();
    assert_eq!(read.list("church_terms"), ["Église"]);
    assert_eq!(read.list("biblical_terms"), ["Habakkuk"]);
    assert!(read.list("preacher_terms").is_empty());
    assert_eq!(read.rules, [rule("rule1", "john", "Paul", false)]);
    let v = manifest_vocabulary(&store, &project);
    assert_eq!(v.get("policy").and_then(Value::as_str), Some("suggest"));
    assert_eq!(v.get("hints_enabled"), Some(&Value::Bool(false)));
}

#[test]
fn an_unchanged_import_still_exports_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let project = service_a(&store);
    let before = store.reader().unwrap().legacy_manifest(&project).unwrap();
    // Removing a word that is not there changes nothing.
    one(
        &store,
        Change::RemoveVocabularyTerm {
            project: project.clone(),
            list: "church_terms".into(),
            term: "Nowhere".into(),
        },
    )
    .unwrap();
    let after = store.reader().unwrap().legacy_manifest(&project).unwrap();
    assert_eq!(before, after);
}

#[test]
fn added_words_are_shared_and_kept_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    for word in ["Zarephath", " zarephath ", "Ebenezer"] {
        one(&store, Change::AddWord { term: word.into() }).unwrap();
    }
    assert_eq!(
        store.reader().unwrap().added_words().unwrap(),
        ["Zarephath", "Ebenezer"]
    );
    assert!(matches!(
        one(&store, Change::AddWord { term: "  ".into() }),
        Err(StoreError::Refused(_))
    ));
    one(
        &store,
        Change::RemoveWord {
            term: "Zarephath".into(),
        },
    )
    .unwrap();
    assert_eq!(store.reader().unwrap().added_words().unwrap(), ["Ebenezer"]);
}

#[test]
fn words_added_to_church_names_by_an_earlier_build_move_to_added_words() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite3");
    let imported = {
        let store = store(dir.path());
        let imported = service_a(&store);
        // Add to dictionary, as P3-05 built it: into Church names.
        for project in [NEW, imported.as_str()] {
            for word in ["Zarephath", "Ebenezer"] {
                one(
                    &store,
                    Change::AddVocabularyTerm {
                        project: project.into(),
                        list: "church_terms".into(),
                        term: word.into(),
                    },
                )
                .unwrap();
            }
        }
        one(
            &store,
            Change::AddVocabularyTerm {
                project: NEW.into(),
                list: "preacher_terms".into(),
                term: "René".into(),
            },
        )
        .unwrap();
        store.close().unwrap();
        imported
    };
    // A store from before Added words existed.
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch("DROP TABLE added_words").unwrap();
    }
    let store = Store::open(&path).unwrap();
    let reader = store.reader().unwrap();
    assert_eq!(reader.added_words().unwrap(), ["Zarephath", "Ebenezer"]);
    let made_here = reader.vocabulary(NEW).unwrap();
    assert!(made_here.list("church_terms").is_empty());
    assert_eq!(made_here.list("preacher_terms"), ["René"]);
    // In a 1.1.1 project they cannot be told from imported words: kept.
    let kept = reader.vocabulary(&imported).unwrap();
    assert!(kept.list("church_terms").iter().any(|t| t == "Zarephath"));
    store.close().unwrap();
    // Only once.
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.reader().unwrap().added_words().unwrap(),
        ["Zarephath", "Ebenezer"]
    );
}
