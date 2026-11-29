//! Every golden 1.1.1 manifest goes into version 3 rows and comes back out
//! with the same canonical fingerprint.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ss_core::json::{self, Value};
use ss_store::legacy::project::{ProjectRows, compose};
use ss_store::schema::open_writer;

fn golden() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden")
}

fn manifests() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for fixture in std::fs::read_dir(golden()).unwrap() {
        let folder = fixture.unwrap().path().join("job_manifest");
        if folder.is_dir() {
            for file in std::fs::read_dir(folder).unwrap() {
                out.push(file.unwrap().path());
            }
        }
    }
    out.sort();
    out
}

fn round_trip(value: &Value) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let (conn, _) = open_writer(&dir.path().join("store.sqlite3")).unwrap();
    let rows = ProjectRows::from_legacy(value, "test").unwrap();
    rows.insert(&conn).unwrap();
    compose(&conn, &rows.project.id).unwrap()
}

#[test]
fn golden_manifests_round_trip() {
    let all = manifests();
    assert!(
        all.len() >= 20,
        "expected the golden manifests, found {}",
        all.len()
    );
    for path in all {
        let text = std::fs::read_to_string(&path).unwrap();
        let value = json::parse(&text).unwrap();
        let back = round_trip(&value);
        assert_eq!(
            json::fingerprint(&back).unwrap(),
            json::fingerprint(&value).unwrap(),
            "{}",
            path.display()
        );
        // Written the 1.1.1 way, the manifest is byte for byte the same.
        assert_eq!(
            json::python_indented_json(&back, 2),
            text,
            "{}",
            path.display()
        );
    }
}

#[test]
fn odd_shapes_are_kept() {
    let cases = [
        // Unknown members, at every level.
        r#"{"id": "j", "source_path": "/a", "folder": "/b", "future": [1, {"x": null}],
            "cuts": [{"id": "cut_1", "segments": [{"start": 0, "end": 1.5, "text": " a", "words": [1]}], "new": 2}],
            "metadata": {"title": "T", "subtitle": "S"}, "source_identity": {"path": "/a", "size": 3}}"#,
        // Missing members stay missing; wrong types are kept as they were.
        r#"{"id": "j", "source_path": "/a", "folder": "/b", "stage": 7, "duration": "long",
            "cuts": [{"name": 5, "start": "x", "approved": 1}, {"id": "cut_1"}, {"id": "cut_1"}],
            "service_segments": [{"start": 1e300, "text": null}],
            "metadata": "none", "processing_records": {"a": 1}, "revision": 2.5,
            "speakers": {"labels": {"s1": "Ann"}, "turns": [{"start": 1, "end": 2, "speaker": "s1", "x": 1}]},
            "vocabulary": {"church_terms": [], "biblical_terms": ["A", 1], "rules": [{"id": "r", "find": "a"}], "policy": "suggest"}}"#,
        // Floats that are not whole milliseconds, nulls and negative times.
        r#"{"id": "j", "source_path": "/a", "folder": "/b", "created_at": 1767268800.1234567, "duration": null,
            "cuts": [{"id": "c", "start": -1.0005, "end": 371.40999999999997, "audio_bounds": [0, 6.995438]},
                     {"id": "d", "audio_bounds": null}, {"id": "e", "audio_bounds": [1]}]}"#,
    ];
    for text in cases {
        let value = json::parse(text).unwrap();
        let back = round_trip(&value);
        assert_eq!(
            json::canonical_json(&back).unwrap(),
            json::canonical_json(&value).unwrap()
        );
    }
}

#[test]
fn a_manifest_without_identity_is_refused() {
    for text in [
        "[]",
        r#"{"id": "j"}"#,
        r#"{"id": 1, "source_path": "/a", "folder": "/b"}"#,
    ] {
        assert!(ProjectRows::from_legacy(&json::parse(text).unwrap(), "test").is_err());
    }
}
