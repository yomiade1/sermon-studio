//! The guess equals 1.1.1 `diarize` on every case in
//! `fixtures/golden/common/speakers_cases.json`
//! (`tools/capture-golden/speakers_cases.py`): the speakers found, every
//! part's exact times and speaker, and the method; and the requests 1.1.1
//! refused are refused. Also the legacy tests in `tests/test_speakers.py`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use serde_json::Value;
use ss_transcript::speakers::{SpeakersError, diarize};

const AMP: i64 = 6000;

fn cases() -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/golden/common/speakers_cases.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// One stretch of a recording, as `speakers_cases.py` `piece` makes it.
fn piece(kind: &str, seconds: f64, rate: u32, arg: i64, seed: i64) -> Vec<i64> {
    let n = (seconds * f64::from(rate)) as i64;
    match kind {
        "silence" => vec![0; n as usize],
        "square" => (0..n)
            .map(|i| if i % arg < arg / 2 { AMP } else { -AMP })
            .collect(),
        "quiet" => (0..n)
            .map(|i| if i % arg < arg / 2 { 20 } else { -20 })
            .collect(),
        "saw" => (0..n)
            .map(|i| ((i % arg) * (2 * AMP)).div_euclid(arg) - AMP)
            .collect(),
        "noise" => {
            let mut state = seed;
            let raw: Vec<i64> = (0..n + arg)
                .map(|_| {
                    state = (state * 1_103_515_245 + 12_345) % 2_147_483_648;
                    (state >> 16) - 16_384
                })
                .collect();
            let mut sums = Vec::with_capacity(raw.len());
            let mut total = 0;
            for v in &raw {
                total += v;
                sums.push(total);
            }
            let k = arg as usize;
            (0..n as usize)
                .map(|i| (sums[i + k] - sums[i]).div_euclid(arg) * 2)
                .collect()
        }
        other => panic!("unknown piece {other}"),
    }
}

fn recording(spec: &Value, rate: u32) -> Vec<f32> {
    let spec = spec.as_array().unwrap();
    match spec[0].as_str() {
        Some("zeros") => vec![0.0; spec[1].as_u64().unwrap() as usize],
        Some("sines") => {
            let n = rate as usize * 8;
            let tone = |f: f64| {
                (0..n).map(move |i| {
                    let t = i as f64 / f64::from(rate);
                    (0.2 * (2.0 * std::f64::consts::PI * f * t).sin()) as f32
                })
            };
            tone(180.0).chain(tone(800.0)).collect()
        }
        _ => spec
            .iter()
            .flat_map(|p| {
                let p = p.as_array().unwrap();
                piece(
                    p[0].as_str().unwrap(),
                    p[1].as_f64().unwrap(),
                    rate,
                    p[2].as_i64().unwrap(),
                    p[3].as_i64().unwrap(),
                )
            })
            .map(|v| v.clamp(-32_768, 32_767) as i16 as f32 / 32_768.0)
            .collect(),
    }
}

#[test]
fn guesses_equal_the_golden_cases() {
    let all = cases();
    assert!(all.len() >= 15);
    for case in all {
        let name = case["name"].as_str().unwrap();
        let rate = case["rate"].as_u64().unwrap() as u32;
        let samples = recording(&case["recording"], rate);
        assert_eq!(
            samples.len() as u64,
            case["samples"].as_u64().unwrap(),
            "{name}"
        );
        let segments: Vec<(f64, f64)> = case["segments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s[0].as_f64().unwrap(), s[1].as_f64().unwrap()))
            .collect();
        let count = case["count"].as_u64().unwrap() as usize;
        let got = diarize(&samples, rate, &segments, count, &|| false);
        if let Some(error) = case.get("error") {
            let error = error.as_str().unwrap();
            match got {
                Err(e @ SpeakersError::BadRequest) => assert_eq!(e.to_string(), error, "{name}"),
                other => panic!("{name}: expected a refusal, got {other:?}"),
            }
            continue;
        }
        let got = got.unwrap();
        let want = &case["result"];
        assert_eq!(got.method, want["method"].as_str().unwrap(), "{name}");
        let labels: Vec<(String, String)> =
            got.labels().into_iter().map(|l| (l.key, l.name)).collect();
        let want_labels: Vec<(String, String)> = want["labels"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
            .collect();
        assert_eq!(labels, want_labels, "{name}");
        let turns: Vec<(f64, f64, String)> = got
            .turns
            .iter()
            .map(|t| {
                (
                    t.start,
                    t.end,
                    t.group
                        .map(|g| format!("speaker_{}", g + 1))
                        .unwrap_or_default(),
                )
            })
            .collect();
        let want_turns: Vec<(f64, f64, String)> = want["turns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                (
                    t[0].as_f64().unwrap(),
                    t[1].as_f64().unwrap(),
                    t[2].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        assert_eq!(turns, want_turns, "{name}");
        // Nothing is checked, nothing is talking over, no preacher.
        assert_eq!(want["preacher"], "", "{name}");
        assert_eq!(want["all_unverified"], true, "{name}");
    }
}

/// `test_unknown_silence_and_insufficient_evidence`.
#[test]
fn silence_is_not_known() {
    let guess = diarize(&vec![0.0; 64_000], 16_000, &[(0.0, 4.0)], 2, &|| false).unwrap();
    assert!(guess.labels().is_empty());
    assert!(guess.turns.iter().all(|t| t.group.is_none()));
    assert_eq!(guess.turns.len(), 2);
}

/// `test_local_clusters_are_recording_scoped_and_cancelable`.
#[test]
fn two_tones_are_two_speakers_and_a_guess_can_be_stopped() {
    let rate = 16_000;
    let samples = recording(&serde_json::json!(["sines"]), rate);
    let guess = diarize(&samples, rate, &[(0.0, 16.0)], 2, &|| false).unwrap();
    assert_eq!(guess.labels().len(), 2);
    let stopped = diarize(&samples, rate, &[(0.0, 16.0)], 2, &|| true);
    assert!(matches!(stopped, Err(SpeakersError::Stopped)));
}

/// Fed in uneven pieces, as FFmpeg gives them, and told only the range
/// the length is in (as the app is), the guess is the same, for every case.
#[test]
fn streaming_in_pieces_gives_the_same_guess() {
    for case in cases() {
        if case.get("error").is_some() || case["recording"][0] == "sines" {
            continue;
        }
        let name = case["name"].as_str().unwrap();
        let rate = case["rate"].as_u64().unwrap() as u32;
        let count = case["count"].as_u64().unwrap() as usize;
        let samples = recording(&case["recording"], rate);
        let segments: Vec<(f64, f64)> = case["segments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s[0].as_f64().unwrap(), s[1].as_f64().unwrap()))
            .collect();
        let whole = diarize(&samples, rate, &segments, count, &|| false).unwrap();
        let n = samples.len();
        for (low, high) in [(n, n), (n - 9, n + 6), (n - 15, n), (n, n + 1_700)] {
            let mut d = ss_transcript::Diarizer::new(rate, &segments, count, low, high).unwrap();
            let mut at = 0;
            let mut size = 1;
            while at < n {
                let end = (at + size).min(n);
                d.feed(&samples[at..end], &|| false).unwrap();
                at = end;
                size = size * 7 % 40_009 + 1;
            }
            assert_eq!(d.finish(&|| false).unwrap(), whole, "{name} {low}..{high}");
        }
    }
}
