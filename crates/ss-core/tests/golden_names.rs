//! `core/fileutil.py` cases captured from 1.1.1
//! (`fixtures/golden/common/fileutil_cases.json`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashSet;
use std::path::Path;

use ss_core::json::{self, Value};
use ss_core::names;

fn cases() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/golden/common/fileutil_cases.json");
    json::parse_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn text<'a>(case: &'a Value, key: &str) -> &'a str {
    case.get(key).and_then(Value::as_str).unwrap()
}

/// Where the rebuild adds a `_` that 1.1.1 does not, so that no name it
/// makes is a Windows device name: (input, max length, rebuild output).
/// Proposed in `fixtures/golden/DIFFERENCES.md`.
const PROPOSED: &[(&str, u64, &str)] = &[
    ("COM0", 80, "_COM0"),
    ("COM0", 10, "_COM0"),
    ("COM0", 3, "_CO"),
    ("COM0", 1, "_"),
    ("AUX_1", 3, "_AU"),
    ("PRN .mp3", 80, "_PRN .mp3"),
    ("PRN .mp3", 10, "_PRN .mp3"),
    ("PRN .mp3", 3, "_PR"),
    ("PRN .mp3", 1, "_"),
    ("CONIN$", 80, "_CONIN$"),
    ("CONIN$", 10, "_CONIN$"),
    ("CONIN$", 3, "_CO"),
    ("CONIN$", 1, "_"),
    ("nul\0char", 3, "_nu"),
];

#[test]
fn safe_name_cases() {
    let cases = cases();
    let cases = cases.get("safe_name").unwrap().as_array().unwrap();
    let mut differences = Vec::new();
    for case in cases {
        let input = text(case, "input");
        let max_length = case.get("max_length").and_then(Value::as_u64).unwrap();
        let expected = text(case, "output");
        let actual = names::safe_name(input, usize::try_from(max_length).unwrap());
        assert!(
            !names::is_windows_reserved(&actual),
            "{input:?} ({max_length}) gave a device name {actual:?}"
        );
        if actual != expected {
            differences.push((input.to_owned(), max_length, actual));
        }
    }
    let proposed: Vec<_> = PROPOSED
        .iter()
        .map(|(i, m, o)| ((*i).to_owned(), *m, (*o).to_owned()))
        .collect();
    assert_eq!(differences, proposed);
    assert!(cases.len() > 200);
}

#[test]
fn job_folder_name_cases() {
    let cases = cases();
    for case in cases.get("job_folder_name").unwrap().as_array().unwrap() {
        let input = text(case, "input");
        let file_name = match text(case, "path_flavour") {
            "windows" => input.rsplit(['/', '\\']).next().unwrap(),
            "posix" => input.rsplit('/').next().unwrap(),
            other => panic!("unknown flavour {other}"),
        };
        assert_eq!(
            names::job_folder_name_for(file_name),
            text(case, "output"),
            "{input:?}"
        );
        if text(case, "path_flavour") == if cfg!(windows) { "windows" } else { "posix" } {
            assert_eq!(
                names::job_folder_name(Path::new(input)),
                text(case, "output")
            );
        }
    }
}

#[test]
fn is_supported_cases() {
    let cases = cases();
    for case in cases.get("is_supported").unwrap().as_array().unwrap() {
        let input = text(case, "input");
        let expected = case.get("output").and_then(Value::as_bool).unwrap();
        assert_eq!(names::is_supported_name(input), expected, "{input:?}");
        assert_eq!(names::is_supported(Path::new(input)), expected, "{input:?}");
    }
}

#[test]
fn unique_folder_cases() {
    let cases = cases();
    for case in cases.get("unique_folder").unwrap().as_array().unwrap() {
        let existing: HashSet<&str> = case
            .get("existing")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let name = names::unique_name(text(case, "base"), |n| existing.contains(n));
        assert_eq!(name, text(case, "output"));

        let dir = tempfile::tempdir().unwrap();
        for folder in &existing {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
        }
        assert_eq!(
            names::unique_folder(dir.path(), text(case, "base")),
            dir.path().join(text(case, "output"))
        );
    }
}
