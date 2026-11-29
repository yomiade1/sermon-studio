//! `core/timeutil.py` cases captured from 1.1.1
//! (`fixtures/golden/common/timeutil_cases.json`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use ss_core::json::{self, Value, py_float_repr};
use ss_core::time::{self, legacy};

fn float_input(case: &Value) -> Option<f64> {
    match case.get("input_type").and_then(Value::as_str) {
        Some("none") => None,
        Some("int") => case.get("input").and_then(Value::as_f64),
        // A Python float repr; Rust reads `nan`, `inf` and `-inf` too.
        Some("float") => Some(
            case.get("input")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
                .unwrap(),
        ),
        other => panic!("unexpected input type {other:?}"),
    }
}

#[test]
fn every_timeutil_case() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/golden/common/timeutil_cases.json");
    let cases = json::parse_slice(&std::fs::read(path).unwrap()).unwrap();
    let cases = cases.get("cases").unwrap().as_array().unwrap();
    let mut checked = 0;
    for case in cases {
        let function = case.get("fn").and_then(Value::as_str).unwrap();
        let expected = case.get("output");
        let error = case
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str);
        // Text outputs, or the error message 1.1.1 gives.
        let result: Result<String, String> = match function {
            "to_seconds" => {
                let input = case.get("input").and_then(Value::as_str).unwrap();
                time::to_seconds(input)
                    .map(|s| s.to_string())
                    .map_err(|e| e.to_string())
            }
            "parse_time" => {
                let input = case.get("input").and_then(Value::as_str).unwrap();
                time::parse_time_secs(input)
                    .map(py_float_repr)
                    .map_err(|e| e.to_string())
            }
            "timestamp" => legacy::timestamp(float_input(case).unwrap()).map_err(|e| e.to_string()),
            "srt_timestamp" => {
                legacy::srt_timestamp(float_input(case).unwrap()).map_err(|e| e.to_string())
            }
            "human_duration" => {
                legacy::human_duration(float_input(case)).map_err(|e| e.to_string())
            }
            "clock" => legacy::clock(float_input(case).unwrap()).map_err(|e| e.to_string()),
            other => panic!("unknown function {other}"),
        };
        match (expected, error) {
            (Some(expected), None) => {
                let expected = match expected {
                    Value::Int(i) => i.to_string(),
                    Value::String(s) => s.clone(),
                    other => panic!("unexpected output {other:?}"),
                };
                assert_eq!(result, Ok(expected), "{function}({:?})", case.get("input"));
            }
            (None, Some(message)) => {
                let error_type = case
                    .get("error")
                    .and_then(|e| e.get("type"))
                    .and_then(Value::as_str);
                match (function, error_type) {
                    // Plain-language messages from to_seconds/parse_time are kept word for word.
                    ("to_seconds" | "parse_time", Some("ValueError")) => {
                        assert_eq!(
                            result,
                            Err(message.to_owned()),
                            "{function}({:?})",
                            case.get("input")
                        );
                    }
                    // Python's own overflow messages are not shown to people; any error will do.
                    _ => assert!(
                        result.is_err(),
                        "{function}({:?}) should fail",
                        case.get("input")
                    ),
                }
            }
            _ => panic!("case has neither output nor error"),
        }
        checked += 1;
    }
    assert_eq!(checked, cases.len());
    assert!(checked > 8000);
}
