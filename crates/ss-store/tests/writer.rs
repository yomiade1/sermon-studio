//! The writer thread: row-level saves, batching, the change log, the hash
//! cache, closing, and the speed of a one-cue save.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ss_core::json::{self, Value};
use ss_core::{SermonMetadata, Stage};
use ss_store::legacy::LegacySource;
use ss_store::legacy::project::ProjectRows;
use ss_store::{Change, Durability, PageQuery, Store, StoreError};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// A store holding the `clean` fixture library (`service-a` and `short-clip`).
fn store_with_projects(dir: &Path) -> Store {
    store_on_slow_disk(dir, Duration::ZERO)
}

/// [`store_with_projects`], with each sync of a full-durability commit
/// slowed by `delay`.
fn store_on_slow_disk(dir: &Path, delay: Duration) -> Store {
    let legacy = fixtures().join("legacy/clean");
    let store = Store::open_with_flush_delay(&dir.join("library.sqlite3"), delay).unwrap();
    // The fixture is only read: the importer copies it first.
    let source = LegacySource::new(legacy.join("app"))
        .moved("/tmp/ss-legacy-fixtures/clean", &legacy)
        .moved("/tmp/ss-legacy-fixtures/media", fixtures().join("media"));
    store.import_legacy(&source).unwrap();
    store
}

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
    let cues = reader
        .cues(cut)
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect();
    (id, cut, cues)
}

#[test]
fn a_cue_save_is_row_level_and_logged() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_with_projects(dir.path());
    let (id, cut, cues) = service_a(&store);
    let reader = store.reader().unwrap();
    let before = reader.cues(cut).unwrap();
    let applied = store
        .apply(
            vec![Change::SetCueText {
                cue: cues[2],
                text: "A person typed this.".into(),
            }],
            Durability::Normal,
        )
        .unwrap();
    let seq = applied.logged[0].unwrap();
    let after = reader.cues(cut).unwrap();
    assert_eq!(after[2].text, "A person typed this.");
    assert!(after[2].human_edited);
    // The words as first recognised are untouched, and so is every other cue.
    assert_eq!(after[2].heard_text, before[2].heard_text);
    for (i, (a, b)) in before.iter().zip(&after).enumerate() {
        if i != 2 {
            assert_eq!(a, b);
        }
    }
    let log = reader.changes(&id, seq - 1, 10).unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].kind, "cue.text");
    assert_eq!(
        log[0].before.as_deref(),
        Some(
            json::canonical_json(&Value::from(before[2].text.as_str()))
                .unwrap()
                .as_str()
        )
    );
    // The same text again changes nothing and logs nothing.
    let again = store
        .apply(
            vec![Change::SetCueText {
                cue: cues[2],
                text: "A person typed this.".into(),
            }],
            Durability::Normal,
        )
        .unwrap();
    assert_eq!(again.logged, vec![None]);
    // Written back in the 1.1.1 shape, the edit is there and the cut is
    // marked as edited by a person.
    let manifest = reader.legacy_manifest(&id).unwrap();
    let cut = &manifest.get("cuts").unwrap().as_array().unwrap()[0];
    assert_eq!(cut.get("human_edited"), Some(&Value::Bool(true)));
    let segment = &cut.get("segments").unwrap().as_array().unwrap()[2];
    assert_eq!(
        segment.get("text").unwrap().as_str(),
        Some("A person typed this.")
    );
}

#[test]
fn batched_changes_commit_independently() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_with_projects(dir.path());
    let (_, cut, cues) = service_a(&store);
    // Queue many requests without waiting, with a bad one in the middle.
    let mut pending = Vec::new();
    for (i, cue) in cues.iter().enumerate().take(40) {
        pending.push(
            store
                .submit(
                    vec![Change::SetCueText {
                        cue: *cue,
                        text: format!("Line {i}"),
                    }],
                    Durability::Normal,
                )
                .unwrap(),
        );
        if i == 20 {
            pending.push(
                store
                    .submit(
                        vec![
                            Change::SetCueText {
                                cue: cues[0],
                                text: "Not saved".into(),
                            },
                            Change::SetCueText {
                                cue: -1,
                                text: "No such line".into(),
                            },
                        ],
                        Durability::Normal,
                    )
                    .unwrap(),
            );
        }
    }
    let results: Vec<_> = pending.into_iter().map(|p| p.wait()).collect();
    assert_eq!(results.iter().filter(|r| r.is_err()).count(), 1);
    assert!(matches!(
        results[21],
        Err(StoreError::NotFound { what: "line" })
    ));
    let saved = store.reader().unwrap().cues(cut).unwrap();
    for (i, cue) in saved.iter().enumerate().take(40) {
        assert_eq!(
            cue.text,
            format!("Line {i}"),
            "a refused request undid nothing else"
        );
    }
}

#[test]
fn removing_records_when_and_putting_back_clears_it() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_with_projects(dir.path());
    let (id, _, _) = service_a(&store);
    let hide = |hidden: bool| {
        store
            .apply(
                vec![Change::SetHidden {
                    project: id.clone(),
                    hidden,
                }],
                Durability::Normal,
            )
            .unwrap();
        store.reader().unwrap().project(&id).unwrap().unwrap()
    };
    let now = || {
        i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis(),
        )
        .unwrap()
    };
    assert_eq!(
        store
            .reader()
            .unwrap()
            .project(&id)
            .unwrap()
            .unwrap()
            .removed_at_ms,
        None
    );
    let before = now();
    let removed = hide(true);
    let at = removed.removed_at_ms.unwrap();
    assert!(removed.hidden && (before..=now()).contains(&at));
    // Removing again keeps the first time.
    std::thread::sleep(Duration::from_millis(5));
    assert_eq!(hide(true).removed_at_ms, Some(at));
    let back = hide(false);
    assert!(!back.hidden);
    assert_eq!(back.removed_at_ms, None);
}

#[test]
fn details_stage_hidden_settings_and_times() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_with_projects(dir.path());
    let (id, cut, cues) = service_a(&store);
    let metadata = SermonMetadata {
        title: "A new title".into(),
        service_date: "2026-03-22".into(),
        ..SermonMetadata::default()
    };
    store
        .apply(
            vec![
                Change::SetMetadata {
                    project: id.clone(),
                    metadata: metadata.clone(),
                },
                Change::SetStage {
                    project: id.clone(),
                    stage: Stage::AwaitingTextReview,
                },
                Change::SetHidden {
                    project: id.clone(),
                    hidden: true,
                },
                Change::SetSetting {
                    key: "theme".into(),
                    value: Value::from("light"),
                },
                Change::SetCueTimes {
                    cue: cues[0],
                    start_ms: 100,
                    end_ms: 2_345,
                },
            ],
            Durability::Full,
        )
        .unwrap();
    let reader = store.reader().unwrap();
    let p = reader.project(&id).unwrap().unwrap();
    assert_eq!(
        (p.title.as_str(), p.stage(), p.hidden),
        ("A new title", Stage::AwaitingTextReview, true)
    );
    assert_eq!(reader.setting("theme").unwrap(), Some(Value::from("light")));
    let cue = &reader.cues(cut).unwrap()[0];
    assert_eq!((cue.start_ms, cue.end_ms), (100, 2_345));
    let manifest = reader.legacy_manifest(&id).unwrap();
    assert_eq!(manifest.get("metadata").unwrap(), &metadata.to_value());
    assert_eq!(
        manifest.get("stage").unwrap().as_str(),
        Some("awaiting_text_review")
    );
    let segment = &manifest.get("cuts").unwrap().as_array().unwrap()[0]
        .get("segments")
        .unwrap()
        .as_array()
        .unwrap()[0];
    assert_eq!(
        json::canonical_json(segment.get("end").unwrap()).unwrap(),
        "2.345"
    );
    // Refused details save nothing.
    let long = SermonMetadata {
        passage: "x".repeat(201),
        ..SermonMetadata::default()
    };
    let error = store
        .apply(
            vec![Change::SetMetadata {
                project: id.clone(),
                metadata: long,
            }],
            Durability::Normal,
        )
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "The passage must be 200 characters or fewer."
    );
    let error = store
        .apply(
            vec![Change::SetCueTimes {
                cue: cues[0],
                start_ms: 5,
                end_ms: 5,
            }],
            Durability::Normal,
        )
        .unwrap_err();
    assert!(matches!(error, StoreError::Refused(_)));
}

#[test]
fn the_change_log_is_compacted_but_versions_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_with_projects(dir.path());
    let (id, _, cues) = service_a(&store);
    for i in 0..30 {
        store
            .apply(
                vec![Change::SetCueText {
                    cue: cues[0],
                    text: format!("Edit {i}"),
                }],
                Durability::Normal,
            )
            .unwrap();
    }
    let reader = store.reader().unwrap();
    let all = reader.changes(&id, 0, 1000).unwrap();
    assert_eq!(all.len(), 31, "the import and 30 edits");
    store
        .apply(
            vec![Change::CompactChanges {
                project: id.clone(),
                keep: 10,
            }],
            Durability::Normal,
        )
        .unwrap();
    let kept = reader.changes(&id, 0, 1000).unwrap();
    assert_eq!(kept.len(), 10);
    assert_eq!(kept.last(), all.last());
}

#[test]
fn the_hash_cache_skips_unchanged_files() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_with_projects(dir.path());
    let reader = store.reader().unwrap();
    let file = dir.path().join("recording.wav");
    std::fs::copy(fixtures().join("media/short-clip.wav"), &file).unwrap();
    let sha = store.file_sha256(&reader, &file).unwrap();
    // The value the 1.1.1 import catalogue recorded for the same bytes.
    assert_eq!(
        sha,
        "c10e95fbf5d7bfd00320b9512d6b7d52b760d1ed22e5f3feb2db52b10b36a661"
    );
    let identity = ss_store::hash::identity(&file).unwrap();
    assert_eq!(
        reader
            .cached_hash(&file.to_string_lossy(), identity.size, identity.mtime_ns)
            .unwrap(),
        Some(sha.clone())
    );
    // A changed file is hashed again.
    std::fs::write(&file, b"different").unwrap();
    assert_ne!(store.file_sha256(&reader, &file).unwrap(), sha);
}

#[test]
fn closing_folds_the_wal_into_the_library() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_with_projects(dir.path());
    let (_, cut, cues) = service_a(&store);
    store
        .apply(
            vec![Change::SetCueText {
                cue: cues[1],
                text: "Kept after closing.".into(),
            }],
            Durability::Normal,
        )
        .unwrap();
    let path = store.path().to_owned();
    store.close().unwrap();
    let wal = PathBuf::from(format!("{}-wal", path.display()));
    assert!(!wal.exists() || std::fs::metadata(&wal).unwrap().len() == 0);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.reader().unwrap().cues(cut).unwrap()[1].text,
        "Kept after closing."
    );
}

#[test]
fn a_store_backup_is_a_full_copy() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_with_projects(dir.path());
    let backup = store.backup("manual").unwrap();
    assert!(
        backup
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("library.manual-")
    );
    let copy = ss_store::Reader::open(&backup).unwrap();
    assert_eq!(copy.project_count(true).unwrap(), 2);
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let at = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[at]
}

/// Plan section 8: a save after an edit is under 5 ms. Measured through
/// the writer thread (submit, commit, acknowledge), one cue per save.
#[test]
fn one_cue_save_is_under_5_ms() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_with_projects(dir.path());
    let (_, _, cues) = service_a(&store);
    let mut times = Vec::with_capacity(2_000);
    for i in 0..2_000 {
        let cue = cues[i % cues.len()];
        let started = Instant::now();
        store
            .apply(
                vec![Change::SetCueText {
                    cue,
                    text: format!("Edited line {i}, as a person types it."),
                }],
                Durability::Normal,
            )
            .unwrap();
        times.push(started.elapsed());
    }
    let slowest = (0..times.len()).max_by_key(|&i| times[i]).unwrap_or(0);
    println!(
        "slowest save: number {slowest}; first three {:?}",
        &times[..3]
    );
    times.sort();
    let (p50, p95, p99) = (
        percentile(&times, 0.5),
        percentile(&times, 0.95),
        percentile(&times, 0.99),
    );
    println!(
        "one-cue save over {} saves: p50 {p50:?}, p95 {p95:?}, p99 {p99:?}, max {:?}",
        times.len(),
        times[times.len() - 1]
    );
    // The budget is 5 ms; the measured p95 is far below it (see the
    // P1-05 report), which leaves room for a slow CI disk.
    assert!(p95 < Duration::from_millis(5), "p95 {p95:?}");
}

/// The Library list for P1-08: 1,000 projects, read a page at a time.
#[test]
fn a_thousand_projects_page_quickly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite3");
    let template = json::parse(
        &std::fs::read_to_string(
            fixtures().join("golden/short-clip/job_manifest/06-exported.json"),
        )
        .unwrap(),
    )
    .unwrap();
    {
        let (mut conn, _) = ss_store::schema::open_writer(&path).unwrap();
        let tx = conn.transaction().unwrap();
        for i in 0..1_000 {
            let mut data = template.clone();
            let object = data.as_object_mut().unwrap();
            object.insert("id", format!("job_{i:04}"));
            object.insert(
                "updated_at",
                Value::Float(1_767_268_800.0 + f64::from(i % 250)),
            );
            let metadata = object.get_mut("metadata").unwrap().as_object_mut().unwrap();
            metadata.insert("title", format!("Sermon {i}"));
            let mut rows = ProjectRows::from_legacy(&data, "test").unwrap();
            rows.project.hidden = i % 100 == 0;
            rows.insert(&tx).unwrap();
        }
        tx.commit().unwrap();
    }
    let store = Store::open(&path).unwrap();
    let reader = store.reader().unwrap();
    assert_eq!(reader.project_count(false).unwrap(), 990);
    let mut seen = Vec::new();
    let mut query = PageQuery {
        limit: 100,
        ..PageQuery::default()
    };
    let started = Instant::now();
    let first = reader.project_page(&query).unwrap();
    let first_page = started.elapsed();
    let mut page = first;
    loop {
        seen.extend(page.items.iter().map(|p| (p.updated_at_ms, p.id.clone())));
        match page.next {
            Some(next) => {
                query.after = Some(next);
                page = reader.project_page(&query).unwrap();
            }
            None => break,
        }
    }
    let all_pages = started.elapsed();
    println!("1,000 projects: first page of 100 in {first_page:?}, all 10 pages in {all_pages:?}");
    assert_eq!(seen.len(), 990);
    let mut sorted = seen.clone();
    sorted.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    sorted.dedup();
    assert_eq!(seen, sorted, "newest first, each once");
    assert!(first_page < Duration::from_millis(50));
    // Search narrows the list.
    let found = reader
        .project_page(&PageQuery {
            search: Some("sermon 99".into()),
            limit: 50,
            ..PageQuery::default()
        })
        .unwrap();
    assert!(found.items.iter().any(|p| p.title == "Sermon 99"));
    assert!(found.items.iter().all(|p| p.title.starts_with("Sermon 99")));
}

#[test]
fn a_receipt_save_replaces_one_row_in_place_and_is_not_logged() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_with_projects(dir.path());
    let (id, _, _) = service_a(&store);
    let reader = store.reader().unwrap();
    let keys_of = |manifest: &Value| -> Vec<String> {
        manifest
            .get("processing_records")
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .map(str::to_owned)
            .collect()
    };
    let keys = keys_of(&reader.legacy_manifest(&id).unwrap());
    let old = reader.receipt(&id, "service/chunks").unwrap().unwrap();
    assert_eq!(old.get("status").unwrap().as_str(), Some("completed"));
    let log_before = reader.changes(&id, 0, 1000).unwrap().len();

    let record =
        json::parse(r#"{"status": "completed", "input_fingerprint": "ab", "chunks": []}"#).unwrap();
    let applied = store
        .apply(
            vec![Change::SetReceipt {
                project: id.clone(),
                key: "service/chunks".into(),
                record: record.clone(),
            }],
            Durability::Full,
        )
        .unwrap();
    assert_eq!(applied.logged, vec![None]);
    assert_eq!(reader.receipt(&id, "service/chunks").unwrap(), Some(record));
    assert_eq!(reader.changes(&id, 0, 1000).unwrap().len(), log_before);
    // The key keeps its place among the project's receipts.
    assert_eq!(keys_of(&reader.legacy_manifest(&id).unwrap()), keys);

    // A new key goes last; an unknown project is refused.
    store
        .apply(
            vec![Change::SetReceipt {
                project: id.clone(),
                key: "cut_9/chunks".into(),
                record: json::parse("{}").unwrap(),
            }],
            Durability::Normal,
        )
        .unwrap();
    assert!(reader.receipt(&id, "cut_9/chunks").unwrap().is_some());
    assert_eq!(
        keys_of(&reader.legacy_manifest(&id).unwrap())
            .last()
            .map(String::as_str),
        Some("cut_9/chunks")
    );
    assert!(reader.receipt(&id, "cut_8/chunks").unwrap().is_none());
    let refused = store.apply(
        vec![Change::SetReceipt {
            project: "job_missing".into(),
            key: "service/chunks".into(),
            record: json::parse("{}").unwrap(),
        }],
        Durability::Normal,
    );
    assert!(matches!(refused, Err(StoreError::NotFound { .. })));
}

/// Plan section 8 while a recording is processed: its stage boundaries
/// (receipts, [`Durability::Full`]) are synced continuously on a disk where
/// a sync takes 50 ms, as on the Windows CI runners. A person's one-line
/// save never waits for those syncs, and each receipt is answered only
/// after its sync.
#[test]
fn a_save_does_not_wait_for_a_slow_sync_of_a_stage_boundary() {
    const SYNC: Duration = Duration::from_millis(50);
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(store_on_slow_disk(dir.path(), SYNC));
    let (id, _, cues) = service_a(&store);
    let stop = Arc::new(AtomicBool::new(false));

    // Two pipelines' worth of receipts, back to back.
    let receipts: Vec<_> = (0..2)
        .map(|n| {
            let (store, stop, id) = (Arc::clone(&store), Arc::clone(&stop), id.clone());
            std::thread::spawn(move || {
                let mut answered = Vec::new();
                let mut i = 0;
                while !stop.load(Ordering::Relaxed) {
                    let record =
                        json::parse(&format!(r#"{{"status": "completed", "n": {i}}}"#)).unwrap();
                    let started = Instant::now();
                    store
                        .apply(
                            vec![Change::SetReceipt {
                                project: id.clone(),
                                key: format!("cut_{n}/chunk_{}", i % 20),
                                record,
                            }],
                            Durability::Full,
                        )
                        .unwrap();
                    answered.push(started.elapsed());
                    i += 1;
                }
                answered
            })
        })
        .collect();

    let mut saves = Vec::with_capacity(400);
    for i in 0..400 {
        let cue = cues[i % cues.len()];
        let started = Instant::now();
        store
            .apply(
                vec![Change::SetCueText {
                    cue,
                    text: format!("Edited line {i} while the recording is processed."),
                }],
                Durability::Normal,
            )
            .unwrap();
        saves.push(started.elapsed());
        // A person does not save without a pause.
        std::thread::sleep(Duration::from_millis(2));
    }
    stop.store(true, Ordering::Relaxed);
    let answered: Vec<Duration> = receipts
        .into_iter()
        .flat_map(|t| t.join().unwrap())
        .collect();

    // A refused stage boundary has nothing to sync and is answered at once.
    let started = Instant::now();
    let refused = store.apply(
        vec![Change::SetReceipt {
            project: "job_missing".into(),
            key: "service/chunks".into(),
            record: json::parse("{}").unwrap(),
        }],
        Durability::Full,
    );
    assert!(matches!(refused, Err(StoreError::NotFound { .. })));
    assert!(started.elapsed() < SYNC, "{:?}", started.elapsed());

    saves.sort();
    let (p95, max) = (percentile(&saves, 0.95), saves[saves.len() - 1]);
    println!(
        "{} saves beside {} receipts synced in 50 ms: save p95 {p95:?}, max {max:?}; \
         receipts answered after {:?} at the least",
        saves.len(),
        answered.len(),
        answered.iter().min().unwrap()
    );
    // The receipts kept coming the whole time, and none was answered
    // before its sync.
    assert!(answered.len() >= 10, "{} receipts", answered.len());
    assert!(answered.iter().all(|t| *t >= SYNC), "{answered:?}");
    assert!(p95 < Duration::from_millis(5), "p95 {p95:?}");
}
