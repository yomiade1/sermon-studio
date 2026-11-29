//! Section labels: what the transcript suggests is happening in each 30
//! seconds of the service.
//!
//! A port of 1.1.1 `core/structure.py`. The labels describe transcript
//! evidence, not verified activities or who is speaking, and never change an
//! approved cut. No model, network access or inferred word timing is used.

use std::cmp::Ordering;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::detector::{CueKind, TextSegment, find_cues};
use crate::pytext::Haystack;

/// The evidence version 1.1.1 records.
pub const VERSION: &str = "transcript-evidence-1";

/// Region length, in seconds.
const REGION: f64 = 30.0;

/// What a region may hold. More than one can apply at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SectionLabel {
    #[serde(rename = "speech")]
    Speech,
    #[serde(rename = "music")]
    Music,
    #[serde(rename = "announcements")]
    Announcements,
    #[serde(rename = "prayer")]
    Prayer,
    #[serde(rename = "Scripture")]
    Scripture,
    #[serde(rename = "preaching")]
    Preaching,
    #[serde(rename = "invitation")]
    Invitation,
    #[serde(rename = "dismissal")]
    Dismissal,
    #[serde(rename = "unknown")]
    Unknown,
}

/// Thirty seconds of the service and what the transcript suggests about it.
/// Field order and names are 1.1.1's `Region`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Region {
    /// Seconds from the start of the recording.
    pub start: f64,
    pub end: f64,
    pub labels: Vec<SectionLabel>,
    /// Labels a person might choose instead.
    pub alternatives: Vec<SectionLabel>,
    /// Plain sentences saying what was heard.
    pub evidence: Vec<String>,
    /// Always true: nothing here is calibrated.
    pub uncertain: bool,
    pub confidence_basis: String,
}

static MUSIC: LazyLock<Option<Regex>> =
    LazyLock::new(|| match Regex::new(r"(?i)[♪♫]|\[music\]|\[singing\]") {
        Ok(regex) => Some(regex),
        Err(error) => {
            tracing::error!(%error, "the music pattern does not compile");
            None
        }
    });

/// Cover the service with 30-second regions, each with every label its
/// evidence allows.
///
/// Lines outside `0..=duration`, or with an end not after the start, are
/// left out. Speech is measured as a union of intervals, so overlapping
/// lines cannot inflate it. Speaker changes are not known and never made up.
#[must_use]
pub fn analyze(segments: &[TextSegment], duration: f64) -> Vec<Region> {
    if !duration.is_finite() || duration <= 0.0 {
        return Vec::new();
    }
    let mut valid: Vec<&TextSegment> = segments
        .iter()
        .filter(|s| {
            s.start.is_finite()
                && s.end.is_finite()
                && 0.0 <= s.start
                && s.start < s.end
                && s.end <= duration
        })
        .collect();
    valid.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(Ordering::Equal));
    let owned: Vec<TextSegment> = valid.iter().map(|s| (*s).clone()).collect();
    let cues = find_cues(&owned);
    let music_marked = |text: &str| {
        MUSIC
            .as_ref()
            .is_some_and(|rx| rx.is_match(Haystack::new(text).mapped()))
    };

    let count = (duration / REGION).ceil();
    let mut result = Vec::new();
    let mut run = 0.0_f64;
    let mut index = 0.0_f64;
    while index < count {
        let start = index * REGION;
        let end = duration.min((index + 1.0) * REGION);
        index += 1.0;
        let active: Vec<&TextSegment> = valid
            .iter()
            .copied()
            .filter(|s| s.start < end && s.end > start)
            .collect();
        let mut labels: Vec<SectionLabel> = Vec::new();
        let mut evidence: Vec<String> = Vec::new();
        let mut intervals: Vec<(f64, f64)> = active
            .iter()
            .filter(|s| !music_marked(&s.text))
            .map(|s| (start.max(s.start), end.min(s.end)))
            .collect();
        intervals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
        let mut covered = 0.0_f64;
        let mut last = start;
        for (a, b) in intervals {
            covered += 0.0_f64.max(b - a.max(last));
            last = last.max(b);
        }
        if covered != 0.0 {
            labels.push(SectionLabel::Speech);
        }
        run = if covered / (end - start) >= 0.5 {
            run + covered
        } else {
            0.0
        };
        evidence.push(format!(
            "Speech heard for {covered:.0} of {:.0} seconds; longest stretch {run:.0} seconds",
            end - start
        ));
        for cue in &cues {
            // Keep evidence over its complete recognised cue interval.
            if !active
                .iter()
                .any(|s| s.start == cue.time && s.start < end && s.end > start)
            {
                continue;
            }
            let label = match cue.kind {
                CueKind::Music => Some(SectionLabel::Music),
                CueKind::Other => Some(SectionLabel::Announcements),
                CueKind::Prayer => Some(SectionLabel::Prayer),
                CueKind::Scripture => Some(SectionLabel::Scripture),
                CueKind::Start => Some(SectionLabel::Preaching),
                CueKind::End if cue.label == "Invitation" => Some(SectionLabel::Invitation),
                CueKind::End => Some(SectionLabel::Dismissal),
                CueKind::Amen => None,
            };
            if let Some(label) = label
                && !labels.contains(&label)
            {
                labels.push(label);
            }
            evidence.push(format!("{} at {:.3}s: {}", cue.label, cue.time, cue.text));
        }
        if run >= 120.0 && !labels.contains(&SectionLabel::Preaching) {
            labels.push(SectionLabel::Preaching);
            evidence.push(
                "Long speech like this is often preaching, but could be something else".to_string(),
            );
        }
        if labels.is_empty() {
            labels.push(SectionLabel::Unknown);
            evidence.push("Nothing recognised here. That does not mean it was silent".to_string());
        }
        let overlap = active.iter().enumerate().any(|(i, a)| {
            active
                .iter()
                .skip(i + 1)
                .any(|b| a.start < b.end && b.start < a.end)
        });
        if overlap {
            evidence
                .push("Lines overlap here, so more than one person may be speaking".to_string());
        }
        evidence.push("Who is speaking is not known".to_string());
        let alternatives = [
            SectionLabel::Unknown,
            SectionLabel::Speech,
            SectionLabel::Prayer,
            SectionLabel::Scripture,
            SectionLabel::Announcements,
        ]
        .into_iter()
        .filter(|label| !labels.contains(label))
        .collect();
        result.push(Region {
            start,
            end,
            labels,
            alternatives,
            evidence,
            uncertain: true,
            confidence_basis: "heuristic; uncalibrated".to_string(),
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use SectionLabel::*;

    fn seg(start: f64, end: f64, text: &str) -> TextSegment {
        TextSegment::new(start, end, text)
    }

    // tests/test_structure.py

    #[test]
    fn overlap_and_gaps_are_honest() {
        let regions = analyze(
            &[
                seg(0.0, 30.0, "Let us pray. [Music]"),
                seg(10.0, 25.0, "Heavenly Father"),
                seg(-1.0, 10.0, "announcements"),
                seg(60.0, f64::NAN, "bad"),
            ],
            65.0,
        );
        for label in [Prayer, Music, Speech] {
            assert!(regions[0].labels.contains(&label));
        }
        assert!(
            regions[0]
                .evidence
                .iter()
                .any(|e| e.contains("Lines overlap"))
        );
        assert_eq!(regions[1].labels, [Unknown]);
        assert_eq!(regions.last().map(|r| r.end), Some(65.0));
        assert!(
            regions
                .iter()
                .all(|r| r.uncertain && !r.alternatives.is_empty())
        );
        assert!(!regions[0].labels.contains(&Announcements));
    }

    #[test]
    fn continuity_is_not_double_counted() {
        let regions = analyze(
            &[
                seg(0.0, 90.0, "ordinary words"),
                seg(0.0, 90.0, "other words"),
            ],
            90.0,
        );
        assert!(regions.iter().all(|r| !r.labels.contains(&Preaching)));
        assert!(analyze(&[], f64::INFINITY).is_empty());
    }

    #[test]
    fn cues_all_categories() {
        let texts = [
            "Announcements next Sunday",
            "Let us pray",
            "Scripture reading from John 3:16",
            "Open your Bibles",
            "Come forward",
            "Go in peace",
            "[Music]",
        ];
        let segments: Vec<TextSegment> = (0_u32..)
            .zip(texts)
            .map(|(i, text)| seg(f64::from(i * 30), f64::from((i + 1) * 30), text))
            .collect();
        let regions = analyze(&segments, 210.0);
        let expected = [
            Announcements,
            Prayer,
            Scripture,
            Preaching,
            Invitation,
            Dismissal,
            Music,
        ];
        for (region, label) in regions.iter().zip(expected) {
            assert!(region.labels.contains(&label), "{label:?} in {region:?}");
        }
    }
}
