//! Canonical JSON and fingerprints against the files captured from 1.1.1
//! (`fixtures/golden/`, see its README).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::ser::{Serialize, SerializeMap, Serializer};
use ss_core::json::{self, JsonError, Value};

fn golden_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden")
}

fn read_golden(relative: &str) -> Value {
    let bytes = std::fs::read(golden_root().join(relative)).unwrap();
    json::parse_slice(&bytes).unwrap()
}

fn json_files(dir: &Path, root: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            json_files(&path, root, out);
        } else if path.extension().is_some_and(|e| e == "json") {
            let relative = path.strip_prefix(root).unwrap();
            let parts: Vec<_> = relative
                .components()
                .map(|c| c.as_os_str().to_str().unwrap().to_owned())
                .collect();
            out.push(parts.join("/"));
        }
    }
}

/// Every stored fingerprint, recomputed from the stored file.
#[test]
fn fingerprints_match_every_golden_file() {
    let root = golden_root();
    let table = read_golden("fingerprints.json");
    let table = table.as_object().unwrap();

    let mut on_disk = Vec::new();
    json_files(&root, &root, &mut on_disk);
    on_disk.retain(|p| p != "fingerprints.json");
    on_disk.sort();
    let mut listed: Vec<_> = table.keys().map(str::to_owned).collect();
    listed.sort();
    assert_eq!(
        on_disk, listed,
        "fingerprints.json and the golden folder disagree"
    );

    let mut checked = 0;
    for (relative, expected) in table.iter() {
        let value = read_golden(relative);
        let actual = json::fingerprint(&value).unwrap();
        assert_eq!(
            Some(actual.as_str()),
            expected.as_str(),
            "fingerprint of {relative}"
        );
        checked += 1;
    }
    assert!(checked >= 216, "only {checked} fingerprints checked");
    println!("fingerprint parity: {checked} of {}", table.len());
}

/// 1.1.1 writes these files with `json.dumps(indent=2, ensure_ascii=False)`;
/// writing the parsed value back gives the same bytes.
#[test]
fn indented_writer_reproduces_every_golden_file() {
    let root = golden_root();
    let mut files = Vec::new();
    json_files(&root, &root, &mut files);
    for relative in files {
        let text = std::fs::read_to_string(root.join(&relative)).unwrap();
        let value = json::parse(&text).unwrap();
        let written = json::python_indented_json(&value, 2);
        let stored = text.strip_suffix('\n').unwrap_or(&text);
        assert!(written == stored, "{relative} does not round-trip");
    }
}

struct FloatKeyMap(f64, &'static str);

impl Serialize for FloatKeyMap {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry(&self.0, self.1)?;
        map.end()
    }
}

/// Cases written as Python expressions, built here as the nearest Rust value.
/// `None` means the case cannot be expressed in Rust; see DIFFERENCES.md.
fn python_case(name: &str) -> Option<Result<Value, JsonError>> {
    Some(match name {
        "tuple becomes array" => json::to_value(&(1, 2.0, "x")),
        "float key is not normalised" => json::to_value(&FloatKeyMap(1.0, "a")),
        "int key becomes string" => json::to_value(&BTreeMap::from([(1, "a"), (2, "b")])),
        "bool stays bool" => json::to_value(&(true, false, 1, 0)),
        "negative zero" => json::to_value(&-0.0_f64),
        "infinity value" => json::to_value(&f64::INFINITY),
        "nan value" => json::to_value(&f64::NAN),
        // A Rust map has one key type, so mixed keys cannot be built.
        "mixed key types fail to sort" => return None,
        // A Rust string cannot hold a lone surrogate; the reader refuses one.
        "lone surrogate" => return None,
        other => panic!("unknown python_repr case {other:?}: add it to this test"),
    })
}

#[test]
fn canonical_json_cases() {
    let cases = read_golden("common/canonical_json_cases.json");
    let cases = cases.get("cases").unwrap().as_array().unwrap();
    let mut passed = 0;
    let mut not_expressible = Vec::new();
    for case in cases {
        let name = case.get("name").unwrap().as_str().unwrap();
        let built = if let Some(input) = case.get("input_json").and_then(Value::as_str) {
            json::parse(input)
        } else {
            match python_case(name) {
                Some(result) => result,
                None => {
                    not_expressible.push(name.to_owned());
                    continue;
                }
            }
        };
        let canonical = built.and_then(|value| json::canonical_json(&value));
        match (case.get("canonical"), case.get("error")) {
            (Some(expected), None) => {
                let canonical = canonical.unwrap_or_else(|e| panic!("{name}: {e}"));
                assert_eq!(Some(canonical.as_str()), expected.as_str(), "{name}");
                let sha = json::sha256_hex(canonical.as_bytes());
                assert_eq!(
                    Some(sha.as_str()),
                    case.get("sha256").unwrap().as_str(),
                    "{name}"
                );
            }
            (_, Some(_)) => assert!(canonical.is_err(), "{name} should fail"),
            _ => panic!("{name}: case has neither output nor error"),
        }
        passed += 1;
    }
    // The lone surrogate case is still checked: the reader refuses it.
    assert!(json::parse(r#""\ud800""#).is_err());
    assert_eq!(
        not_expressible,
        ["mixed key types fail to sort", "lone surrogate"]
    );
    assert_eq!(passed + not_expressible.len(), cases.len());
}

#[test]
fn receipt_fingerprint_from_typed_values() {
    #[derive(serde::Serialize)]
    struct Identity<'a> {
        path: &'a str,
        size: u64,
        mtime_ns: u64,
    }
    #[derive(serde::Serialize)]
    struct Inputs<'a> {
        algorithm: &'a str,
        source_identity: Identity<'a>,
    }
    #[derive(serde::Serialize)]
    struct Record<'a> {
        status: &'a str,
        provenance: &'a str,
        inputs: Inputs<'a>,
        artifacts: Vec<()>,
        data_fingerprint: Option<&'a str>,
    }
    let record = Record {
        status: "completed",
        provenance: "verified",
        inputs: Inputs {
            algorithm: "review-mp3-mono-16k-64k-v1",
            source_identity: Identity {
                path: "C:\\Users\\x\\a.mp3",
                size: 10,
                mtime_ns: 1_767_268_800_125_000_000,
            },
        },
        artifacts: vec![],
        data_fingerprint: None,
    };
    // Same record as the "receipt-like record" golden case.
    assert_eq!(
        json::fingerprint_of(&record).unwrap(),
        "f6a1432999fc1df268405983ec2fa16d73e76747f17718eb00d7c408ec38b5a2"
    );
}
