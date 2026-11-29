//! Text analysis against what 1.1.1 produced (`fixtures/golden/`, see its
//! README): Bible references, cues, section labels and boundary proposals.
//!
//! The fixture files are compared byte for byte, written the way 1.1.1
//! writes JSON. The synthetic cases in `common/text_analysis_cases.json` are
//! compared value by value. The only differences allowed are the ones in
//! `fixtures/golden/DIFFERENCES.md` (P2-04), and each is checked here.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use serde::Serialize;
use ss_core::json::{self, Value};
use ss_pipeline::bibleref::{BibleRef, find_references};
use ss_pipeline::detector::{MAX_CANDIDATES, Proposal, TextSegment, find_cues, propose};
use ss_pipeline::structure::analyze;

const FIXTURES: [&str; 4] = ["service-a", "service-b", "short-clip", "speech-clip"];

fn golden_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden")
}

fn read_bytes(relative: &str) -> Vec<u8> {
    std::fs::read(golden_root().join(relative)).unwrap()
}

fn read_golden(relative: &str) -> Value {
    json::parse_slice(&read_bytes(relative)).unwrap()
}

/// The text 1.1.1's capture writes: `json.dumps(indent=2, ensure_ascii=False)`
/// and a newline.
fn as_written<T: Serialize + ?Sized>(value: &T) -> String {
    format!(
        "{}\n",
        json::python_indented_json(&json::to_value(value).unwrap(), 2)
    )
}

fn segments_of(value: &Value) -> Vec<TextSegment> {
    json::from_value(value).unwrap()
}

/// A reference as the capture writes it, with its label.
#[derive(Serialize)]
struct RefJson {
    start: usize,
    end: usize,
    text: String,
    book: String,
    chapter: u32,
    verse: Option<u32>,
    label: String,
}

fn refs_json(text: &str) -> Vec<RefJson> {
    find_references(text)
        .into_iter()
        .map(|r: BibleRef| RefJson {
            label: r.label(),
            start: r.start,
            end: r.end,
            text: r.text,
            book: r.book,
            chapter: r.chapter,
            verse: r.verse,
        })
        .collect()
}

fn assert_same_text(relative: &str, actual: &str) {
    let expected = String::from_utf8(read_bytes(relative)).unwrap();
    assert!(
        expected == actual,
        "{relative} differs from 1.1.1\n--- expected\n{expected}\n--- actual\n{actual}"
    );
}

#[test]
fn fixtures_match_byte_for_byte() {
    for fixture in FIXTURES {
        let segments = segments_of(&read_golden(&format!("{fixture}/service_segments.json")));
        let probe = read_golden(&format!("{fixture}/probe.json"));
        let duration = probe.get("job_duration").and_then(Value::as_f64).unwrap();

        assert_same_text(
            &format!("{fixture}/service_cues.json"),
            &as_written(&find_cues(&segments)),
        );
        assert_same_text(
            &format!("{fixture}/section_labels.json"),
            &as_written(&analyze(&segments, duration)),
        );
        assert_same_text(
            &format!("{fixture}/proposals.json"),
            &as_written(&propose(&segments, duration, MAX_CANDIDATES)),
        );

        #[derive(Serialize)]
        struct Line {
            start: f64,
            text: String,
            references: Vec<RefJson>,
        }
        let lines: Vec<Line> = segments
            .iter()
            .filter(|s| !find_references(&s.text).is_empty())
            .map(|s| Line {
                start: s.start,
                text: s.text.clone(),
                references: refs_json(&s.text),
            })
            .collect();
        assert_same_text(
            &format!("{fixture}/bible_references.json"),
            &as_written(&lines),
        );
    }
}

#[test]
fn stored_proposals_read_back() {
    let stored = read_golden("service-a/proposals.json");
    let proposals: Vec<Proposal> = json::from_value(&stored).unwrap();
    assert_eq!(json::to_value(&proposals).unwrap(), stored);
}

/// Equal as 1.1.1 values: numbers compare by value, because Python keeps an
/// integer input as an integer where the port always gives a float
/// (`min(210, 210.0)` is `210`).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.iter().count() == y.iter().count()
                && x.iter()
                    .zip(y.iter())
                    .all(|((kx, vx), (ky, vy))| kx == ky && same(vx, vy))
        }
        (Value::Int(_) | Value::Float(_), Value::Int(_) | Value::Float(_)) => {
            a.as_f64() == b.as_f64()
        }
        _ => a == b,
    }
}

/// The characters that make 1.1.1's book lookup raise `StopIteration`
/// (DIFFERENCES.md, P2-04 entry 2).
fn stops_1_1_1(text: &str) -> bool {
    text.contains(['\u{17f}', '\u{130}', '\u{131}'])
}

#[test]
fn bibleref_cases() {
    let cases = read_golden("common/bibleref_cases.json");
    let cases = cases.get("references").and_then(Value::as_array).unwrap();
    for case in cases {
        let text = case.get("text").and_then(Value::as_str).unwrap();
        let actual = json::to_value(&refs_json(text)).unwrap();
        assert!(
            same(&actual, case.get("references").unwrap()),
            "{text:?}: {actual:?}"
        );
    }
    assert_eq!(cases.len(), 44);
}

#[test]
fn reference_cases() {
    let cases = read_golden("common/text_analysis_cases.json");
    let cases = cases.get("references").and_then(Value::as_array).unwrap();
    let (mut matched, mut raised) = (0, 0);
    for case in cases {
        let text = case.get("text").and_then(Value::as_str).unwrap();
        let actual = json::to_value(&refs_json(text)).unwrap();
        if let Some(expected) = case.get("result") {
            assert!(same(&actual, expected), "{text:?}: {actual:?}");
            matched += 1;
        } else {
            assert!(stops_1_1_1(text), "{text:?} raised in 1.1.1");
            raised += 1;
        }
    }
    assert!(matched > 400, "{matched} cases");
    println!("references: {matched} equal, {raised} where 1.1.1 raised");
}

#[test]
fn cue_cases() {
    let cases = read_golden("common/text_analysis_cases.json");
    let cases = cases.get("cues").and_then(Value::as_array).unwrap();
    let (mut matched, mut raised) = (0, 0);
    for case in cases {
        let segments = segments_of(case.get("segments").unwrap());
        let actual = json::to_value(&find_cues(&segments)).unwrap();
        if let Some(expected) = case.get("result") {
            assert!(same(&actual, expected), "{segments:?}");
            matched += 1;
        } else {
            assert!(segments.iter().any(|s| stops_1_1_1(&s.text)));
            raised += 1;
        }
    }
    assert!(matched > 0);
    println!("cues: {matched} lines equal, {raised} where 1.1.1 raised");
}

/// 1.1.1's proposals with the clamp applied (DIFFERENCES.md, P2-04 entry 1):
/// a run end after the recording becomes the recording's length, and an end
/// after it becomes that length rounded to 0.01 as 1.1.1 rounds every end,
/// or the length itself where rounding would pass it.
fn clamped(expected: &Value, duration: f64) -> Value {
    let rounded: f64 = format!("{duration:.2}").parse().unwrap();
    let mut value = expected.clone();
    for proposal in value.as_array_mut().unwrap() {
        let proposal = proposal.as_object_mut().unwrap();
        for (key, limit) in [("end", rounded.min(duration)), ("run_end", duration)] {
            let field = proposal.get_mut(key).unwrap();
            if field.as_f64().unwrap() > duration {
                *field = Value::Float(limit);
            }
        }
    }
    value
}

#[test]
fn service_cases() {
    let cases = read_golden("common/text_analysis_cases.json");
    let cases = cases.get("services").and_then(Value::as_array).unwrap();
    let mut clamped_cases = Vec::new();
    for case in cases {
        let name = case.get("name").and_then(Value::as_str).unwrap();
        let duration = case.get("duration").and_then(Value::as_f64).unwrap();
        let max = case.get("max_candidates").and_then(Value::as_u64).unwrap();
        let segments = segments_of(case.get("segments").unwrap());

        let regions = json::to_value(&analyze(&segments, duration)).unwrap();
        let expected = case.get("regions").and_then(|o| o.get("result")).unwrap();
        assert!(same(&regions, expected), "{name}: section labels differ");

        let proposals = propose(&segments, duration, usize::try_from(max).unwrap());
        assert!(
            proposals
                .iter()
                .all(|p| 0.0 <= p.start && p.start < p.end && p.end <= duration),
            "{name}: a proposal lies outside the recording"
        );
        let actual = json::to_value(&proposals).unwrap();
        let expected = case.get("proposals").and_then(|o| o.get("result")).unwrap();
        if same(&actual, expected) {
            continue;
        }
        let mut expected = clamped(expected, duration);
        if name == "a line starts after the recording ends" {
            // 1.1.1 takes "Go in peace." after the end of the recording as
            // the end cue. The rebuild looks for cues inside the recording
            // only, so the last cue it finds is the "Amen." before it.
            let ours = &proposals[0];
            assert_eq!(ours.evidence.last().map(|e| e.text.as_str()), Some("Amen."));
            assert!(ours.reasons[3].starts_with("It ends with: amen / end of prayer."));
            let without = |value: &Value| {
                let mut value = value.clone();
                for p in value.as_array_mut().unwrap() {
                    let p = p.as_object_mut().unwrap();
                    *p.get_mut("reasons").unwrap() = Value::Null;
                    *p.get_mut("evidence").unwrap() = Value::Null;
                }
                value
            };
            expected = without(&expected);
            assert!(
                same(&without(&actual), &expected),
                "{name}: differs beyond the end cue"
            );
        } else {
            assert!(
                same(&actual, &expected),
                "{name}: proposals differ beyond the clamp\nexpected {expected:?}\nactual {actual:?}"
            );
        }
        clamped_cases.push(name.to_string());
    }
    // The end-of-recording cases: 1.1.1 proposes an end after the recording.
    assert_eq!(
        clamped_cases,
        [
            "last line ends after the recording",
            "a line starts after the recording ends",
            "float drift, ties and unsorted lines",
        ],
    );
    println!(
        "services: {} equal, {} equal once clamped",
        cases.len() - clamped_cases.len(),
        clamped_cases.len()
    );
}
