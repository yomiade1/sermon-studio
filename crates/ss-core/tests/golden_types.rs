//! Ids, stages and sermon details read from the 1.1.1 project manifests in
//! `fixtures/golden/*/job_manifest/`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use ss_core::ids::{CutId, ProjectId};
use ss_core::json::{self, Value};
use ss_core::metadata::SermonMetadata;
use ss_core::stage::Stage;

fn manifests() -> Vec<(String, Value)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden");
    let mut out = Vec::new();
    for fixture in std::fs::read_dir(&root).unwrap() {
        let folder = fixture.unwrap().path().join("job_manifest");
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            let value = json::parse_slice(&std::fs::read(&path).unwrap()).unwrap();
            out.push((path.display().to_string(), value));
        }
    }
    out
}

#[test]
fn manifests_read_with_core_types() {
    let manifests = manifests();
    assert!(manifests.len() >= 20, "found {}", manifests.len());
    for (name, manifest) in manifests {
        let id = ProjectId::parse(manifest.get("id").and_then(Value::as_str).unwrap()).unwrap();
        assert!(id.is_standard(), "{name}");

        let stage = manifest.get("stage").and_then(Value::as_str).unwrap();
        assert_eq!(Stage::parse(stage).unwrap().as_str(), stage, "{name}");

        for cut in manifest.get("cuts").and_then(Value::as_array).unwrap() {
            let cut_id = CutId::parse(cut.get("id").and_then(Value::as_str).unwrap()).unwrap();
            assert_eq!(cut_id.is_first(), cut_id.folder_name().is_none());
        }

        let stored = manifest.get("metadata").unwrap();
        let details = SermonMetadata::from_legacy(stored);
        details.validate().unwrap();
        // Same object, same order, same fingerprint.
        assert_eq!(&details.to_value(), stored, "{name}");
        assert_eq!(
            json::fingerprint_of(&details).unwrap(),
            json::fingerprint(stored).unwrap()
        );
    }
}
