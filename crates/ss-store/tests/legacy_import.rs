//! Importing the 1.1.1 libraries in `fixtures/legacy/` (see its README).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ss_core::json::{self, Value};
use ss_store::legacy::{ImportReport, LegacySource, Level};
use ss_store::{PageQuery, Store, StoreError};

const ROOT: &str = "/tmp/ss-legacy-fixtures";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Every file under `root`: its bytes' SHA-256 and its modified time.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, (String, SystemTime)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let meta = entry.metadata().unwrap();
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                let bytes = std::fs::read(entry.path()).unwrap();
                out.insert(
                    entry.path(),
                    (json::sha256_hex(&bytes), meta.modified().unwrap()),
                );
            }
        }
    }
    out
}

struct Imported {
    _dir: tempfile::TempDir,
    legacy: PathBuf,
    store: Store,
    report: ImportReport,
    source: LegacySource,
}

fn source_for(name: &str, legacy: &Path) -> LegacySource {
    LegacySource::new(legacy.join("app"))
        .moved(format!("{ROOT}/{name}"), legacy)
        .moved(format!("{ROOT}/media"), fixtures().join("media"))
}

/// Copies a fixture library, imports it, and checks that no legacy file
/// changed (bytes and modified times).
fn import(name: &str) -> Imported {
    let dir = tempfile::tempdir().unwrap();
    let legacy = dir.path().join("legacy").join(name);
    copy_tree(&fixtures().join("legacy").join(name), &legacy);
    let before = snapshot(&legacy);
    let store = Store::open(&dir.path().join("store").join("library.sqlite3")).unwrap();
    let source = source_for(name, &legacy);
    let report = store.import_legacy(&source).unwrap();
    assert_eq!(snapshot(&legacy), before, "{name}: a legacy file changed");
    println!("--- {name} ---\n{}", report.to_text());
    Imported {
        _dir: dir,
        legacy,
        store,
        report,
        source,
    }
}

/// `snapshot_sha256` of every row of the 1.1.1 library, read from a copy
/// (with its WAL) so the fixture is not touched.
fn legacy_rows(legacy: &Path) -> BTreeMap<String, (i64, String, bool)> {
    let dir = tempfile::tempdir().unwrap();
    for name in ["library.sqlite3", "library.sqlite3-wal"] {
        let from = legacy.join("app").join(name);
        if from.exists() {
            std::fs::copy(from, dir.path().join(name)).unwrap();
        }
    }
    let conn = rusqlite::Connection::open(dir.path().join("library.sqlite3")).unwrap();
    let hidden: Vec<String> = conn
        .prepare("SELECT job_id FROM library_hidden")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut stmt = conn
        .prepare("SELECT id, revision, snapshot_sha256 FROM projects")
        .unwrap();
    stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
        ))
    })
    .unwrap()
    .map(Result::unwrap)
    .map(|(id, rev, sha)| {
        let h = hidden.contains(&id);
        (id, (rev, sha, h))
    })
    .collect()
}

fn file_fingerprint(path: &Path) -> String {
    json::fingerprint(&json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()).unwrap()
}

/// Exports every imported project back to the 1.1.1 manifest shape and
/// compares fingerprints with `expected`.
fn assert_round_trip(imported: &Imported, expected: &BTreeMap<String, String>) {
    let reader = imported.store.reader().unwrap();
    let page = reader
        .project_page(&PageQuery {
            include_hidden: true,
            limit: 100,
            ..PageQuery::default()
        })
        .unwrap();
    let ids: Vec<&str> = page.items.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids.len(), expected.len(), "projects: {ids:?}");
    for (id, sha) in expected {
        let manifest = reader.legacy_manifest(id).unwrap();
        let got = json::fingerprint(&manifest).unwrap();
        println!("{id}: exported {got}, expected {sha}");
        assert_eq!(&got, sha, "{id}");
    }
}

fn assert_settings_round_trip(imported: &Imported) {
    let reader = imported.store.reader().unwrap();
    let path = imported.legacy.join("app/settings.json");
    let got = reader.legacy_settings().unwrap().unwrap();
    assert_eq!(json::fingerprint(&got).unwrap(), file_fingerprint(&path));
    // Written the 1.1.1 way, it is the same file.
    assert_eq!(
        json::python_indented_json(&got, 2),
        std::fs::read_to_string(path).unwrap()
    );
}

fn expected_from_rows(legacy: &Path) -> BTreeMap<String, String> {
    legacy_rows(legacy)
        .into_iter()
        .map(|(id, (_, sha, _))| (id, sha))
        .collect()
}

fn kinds(report: &ImportReport) -> Vec<&str> {
    let mut k: Vec<&str> = report.kept.iter().map(|k| k.kind.as_str()).collect();
    k.sort_unstable();
    k
}

#[test]
fn clean_library() {
    let imported = import("clean");
    assert_round_trip(&imported, &expected_from_rows(&imported.legacy));
    assert_settings_round_trip(&imported);
    assert_eq!(imported.report.imported, 2);
    assert!(
        imported.report.kept.is_empty(),
        "{:?}",
        imported.report.kept
    );
    assert!(!imported.report.needs_review());
    // Only the newest three of the six saves of each project stay in the store.
    let reader = imported.store.reader().unwrap();
    for id in expected_from_rows(&imported.legacy).keys() {
        let kept: Vec<i64> = reader
            .legacy_revisions(id)
            .unwrap()
            .into_iter()
            .map(|(r, _)| r)
            .collect();
        assert_eq!(kept, vec![4, 5, 6]);
    }
    // Every save is still in the backup made before the import.
    let old = rusqlite::Connection::open_with_flags(
        imported.report.backup_folder.join("library.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    for id in expected_from_rows(&imported.legacy).keys() {
        let n: i64 = old
            .query_row(
                "SELECT COUNT(*) FROM project_revisions WHERE job_id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 6);
    }
    // The cue text and the words as first recognised are both there.
    let service = reader
        .project_page(&PageQuery {
            search: Some("patient farm".into()),
            limit: 10,
            ..PageQuery::default()
        })
        .unwrap();
    assert_eq!(service.items.len(), 1);
    assert_eq!(service.items[0].title, "The Patient Farmer");
    let cut = &reader.cuts(&service.items[0].id).unwrap()[0];
    let cues = reader.cues(cut.key).unwrap();
    assert!(cues.len() > 10);
    assert!(cues.iter().all(|c| c.heard_text.is_some()));
    assert!(
        cues.iter()
            .any(|c| c.text.contains("small community garden"))
    );
    assert!(cues.iter().any(|c| {
        c.heard_text
            .as_deref()
            .is_some_and(|h| h.contains("small allotment"))
    }));
}

#[test]
fn hidden_entries_settings_and_vocabulary() {
    let imported = import("hidden-and-settings");
    let rows = legacy_rows(&imported.legacy);
    assert_round_trip(&imported, &expected_from_rows(&imported.legacy));
    assert_settings_round_trip(&imported);
    let reader = imported.store.reader().unwrap();
    for (id, (_, _, hidden)) in &rows {
        let project = reader.project(id).unwrap().unwrap();
        assert_eq!(project.hidden, *hidden, "{id}");
        // 1.1.1 kept no time for a removal, so none is made up.
        assert_eq!(project.removed_at_ms, None, "{id}");
    }
    assert_eq!(rows.values().filter(|r| r.2).count(), 1);
    assert_eq!(reader.project_count(false).unwrap(), 2);
    assert_eq!(reader.project_count(true).unwrap(), 3);
    // Word lists, rules, the watched folder and the catalogue are rows.
    assert_eq!(reader.row_count("vocabulary").unwrap(), 6);
    assert_eq!(reader.row_count("corrections").unwrap(), 1);
    assert_eq!(reader.row_count("watched_folders").unwrap(), 1);
    assert_eq!(reader.row_count("import_catalogue").unwrap(), 2);
    assert_eq!(reader.row_count("import_receipts").unwrap(), 1);
    assert_eq!(
        reader.setting("future_option").unwrap().unwrap(),
        json::parse(r#"{"kept": true}"#).unwrap()
    );
    assert_eq!(
        reader.setting("theme").unwrap().unwrap(),
        Value::from("dark")
    );
    assert!(imported.report.kept.is_empty());
}

#[test]
fn damaged_library_loses_nothing() {
    let imported = import("damaged");
    let r = &imported.report;
    let mut expected = expected_from_rows(&imported.legacy);
    // The project the library lost is found through its folder.
    let lost = imported
        .legacy
        .join("output/speech-clip_flac_1/job_manifest.json");
    let lost_id = json::parse(&std::fs::read_to_string(&lost).unwrap())
        .unwrap()
        .get("id")
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned();
    expected.insert(lost_id, file_fingerprint(&lost));
    // The damaged row comes back from its last good revision, which is the
    // snapshot its stored checksum describes.
    assert_round_trip(&imported, &expected);
    assert_eq!(r.imported, 4);
    assert_eq!(
        kinds(r),
        ["hidden-entry", "library-row", "mirror", "recovery-draft"]
    );
    let text = r.to_text();
    for needle in [
        "The saved copy in the old library was damaged (it does not match its check). It was restored from its last good save (save 6).",
        "The copy in its project folder is damaged.",
        "Its project folder is missing.",
        "missing from the old library. It was added from its project folder.",
        "The old library hid a recording that is no longer there.",
        "could not be read. It was kept for you to review.",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }
    assert!(r.needs_review());
    // Kept bytes are the bytes that were found.
    let reader = imported.store.reader().unwrap();
    let items = reader.recovery_items().unwrap();
    assert_eq!(items.len(), r.kept.len());
    let mirror = items.iter().find(|i| i.kind == "mirror").unwrap();
    assert_eq!(
        reader.recovery_content(mirror.id).unwrap(),
        std::fs::read(
            imported
                .legacy
                .join("output/speech-clip_flac/job_manifest.json")
        )
        .unwrap()
    );
    let draft = items.iter().find(|i| i.kind == "recovery-draft").unwrap();
    let draft_path = std::fs::read_dir(imported.legacy.join("app/library-recovery"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(
        reader.recovery_content(draft.id).unwrap(),
        std::fs::read(draft_path).unwrap()
    );
}

#[test]
fn mid_save_library_finishes_the_interrupted_saves() {
    let imported = import("mid-save");
    let r = &imported.report;
    let rows = legacy_rows(&imported.legacy);
    let mut expected = expected_from_rows(&imported.legacy);
    // The draft newer than its snapshot is replayed.
    let mut replayed = None;
    for entry in std::fs::read_dir(imported.legacy.join("app/library-recovery")).unwrap() {
        let draft = json::parse(&std::fs::read_to_string(entry.unwrap().path()).unwrap()).unwrap();
        let id = draft.get("job_id").unwrap().as_str().unwrap().to_owned();
        if draft.get("base_revision").unwrap().as_i64() == Some(rows[&id].0) {
            expected.insert(
                id.clone(),
                draft
                    .get("snapshot_sha256")
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned(),
            );
            replayed = Some(id);
        }
    }
    let replayed = replayed.unwrap();
    assert_round_trip(&imported, &expected);
    let reader = imported.store.reader().unwrap();
    assert_eq!(
        reader.project(&replayed).unwrap().unwrap().title,
        "Sound check, edited before the power cut"
    );
    // The save that lived only in the WAL file is there.
    let titles: Vec<String> = reader
        .project_page(&PageQuery {
            limit: 10,
            ..PageQuery::default()
        })
        .unwrap()
        .items
        .into_iter()
        .map(|p| p.title)
        .collect();
    assert!(
        titles.contains(&"Sound check, saved just before a crash".to_owned()),
        "{titles:?}"
    );
    assert!(
        titles.contains(&"Spoken sample, edited".to_owned()),
        "{titles:?}"
    );
    assert_eq!(kinds(r), ["temporary-file"]);
    let text = r.to_text();
    for needle in [
        "saves that were not yet written into its main file",
        "A save was interrupted in the old version. It was finished now",
        "A leftover recovery draft was already saved.",
        "A save was cut short and left a temporary file (.job_manifest.json.k2w9x1q4.tmp).",
        "The copy in its project folder was an older save.",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }
    // The replayed draft joins the kept revisions.
    assert_eq!(
        reader
            .legacy_revisions(&replayed)
            .unwrap()
            .last()
            .unwrap()
            .0,
        7
    );
}

#[test]
fn importing_again_adds_nothing() {
    let imported = import("damaged");
    let reader = imported.store.reader().unwrap();
    let kept = reader.recovery_items().unwrap().len();
    let again = imported.store.import_legacy(&imported.source).unwrap();
    assert_eq!(again.imported, 0);
    assert_eq!(again.already_imported, 4);
    assert!(
        again.store_backup.as_ref().is_some_and(|p| p.exists()),
        "the store is backed up first"
    );
    assert_eq!(reader.recovery_items().unwrap().len(), kept);
    assert_eq!(reader.project_count(true).unwrap(), 4);
}

#[test]
fn an_edited_project_is_not_replaced_by_a_new_import() {
    let imported = import("clean");
    let reader = imported.store.reader().unwrap();
    let page = reader
        .project_page(&PageQuery {
            limit: 10,
            ..PageQuery::default()
        })
        .unwrap();
    let id = page.items[0].id.clone();
    let cut = &reader.cuts(&id).unwrap()[0];
    let cue = reader.cues(cut.key).unwrap()[0].id;
    imported
        .store
        .apply(
            vec![ss_store::Change::SetCueText {
                cue,
                text: "Changed here.".into(),
            }],
            ss_store::Durability::Normal,
        )
        .unwrap();
    let again = imported.store.import_legacy(&imported.source).unwrap();
    assert_eq!(again.already_imported, 1);
    assert!(
        again
            .notices
            .iter()
            .any(|n| n.level == Level::Kept && n.text.contains("was not replaced"))
    );
    assert_eq!(reader.cues(cut.key).unwrap()[0].text, "Changed here.");
}

#[test]
fn a_newer_legacy_library_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let legacy = dir.path().join("legacy");
    copy_tree(&fixtures().join("legacy/clean"), &legacy);
    {
        let conn = rusqlite::Connection::open(legacy.join("app/library.sqlite3")).unwrap();
        conn.pragma_update(None, "user_version", 3).unwrap();
    }
    let store = Store::open(&dir.path().join("store/library.sqlite3")).unwrap();
    let error = store
        .import_legacy(&source_for("clean", &legacy))
        .unwrap_err();
    assert!(
        matches!(error, StoreError::NewerLegacySchema { found: 3 }),
        "{error:?}"
    );
    assert!(error.to_string().contains("cannot be imported"));
    assert_eq!(store.reader().unwrap().project_count(true).unwrap(), 0);
}

#[test]
fn a_legacy_library_cannot_be_opened_as_a_store() {
    let dir = tempfile::tempdir().unwrap();
    let legacy = dir.path().join("legacy");
    copy_tree(&fixtures().join("legacy/clean"), &legacy);
    let path = legacy.join("app/library.sqlite3");
    let before = std::fs::read(&path).unwrap();
    assert!(matches!(
        Store::open(&path).unwrap_err(),
        StoreError::LegacyLibrary
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn fixtures_hold_only_what_the_generator_writes() {
    // Opening a WAL library, even read-only, can leave `-shm` and `-wal`
    // files beside it; they must not creep into the fixtures.
    for name in ["clean", "hidden-and-settings", "damaged", "mid-save"] {
        let app = fixtures().join("legacy").join(name).join("app");
        assert!(!app.join("library.sqlite3-shm").exists(), "{name}");
        assert_eq!(
            app.join("library.sqlite3-wal").exists(),
            name == "mid-save",
            "{name}"
        );
    }
}
