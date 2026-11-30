//! Suggest where the sermon starts and ends, from the timed service
//! transcript.
//!
//! A port of 1.1.1 `core/detector.py`. All local and deterministic:
//!
//! 1. Split the service into 30-second windows and measure how much of each
//!    window has recognised speech, how many words, whether the recogniser
//!    marked music ("♪", "[Music]"), and whether lines repeat the way song
//!    lyrics do.
//! 2. Sermons are usually the longest stretch of continuous talking: find
//!    long runs of talking windows (short pauses allowed).
//! 3. Near each edge of a run, look for spoken cues: Scripture reading,
//!    "open your Bibles", prayer, "amen", invitation, closing song.
//! 4. The suggestion is deliberately wide: a prayer or reading next to the
//!    sermon is included and the reasons say so. A person approves every cut.
//!
//! There is no audio music classifier: music is inferred from transcript
//! markers and repeated lines only, and silence alone never decides a
//! boundary.
//!
//! Times are float seconds, as 1.1.1 stores them in `job_manifest.json`, and
//! the arithmetic follows 1.1.1 step by step so that the results are equal
//! to the bit. One thing differs on purpose: the recording's length is the
//! one authority, and every proposal is clamped to it (1.1.1 stretched the
//! length to the last line's end, so a proposal could end after the
//! recording and could not be approved). See `fixtures/golden/DIFFERENCES.md`.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use ss_core::Millis;

use crate::bibleref::find_references;
use crate::pytext::{self, Haystack};

/// Window length, in seconds.
pub const WINDOW: f64 = 30.0;
/// The shortest run of talking that can be a sermon, in seconds.
pub const MIN_SERMON: f64 = 10.0 * 60.0;
/// How far either side of a run's edge to look for cues, in seconds.
pub const EDGE_SEARCH: f64 = 5.0 * 60.0;
/// Seconds added before the start and after the end.
pub const PAD: f64 = 2.0;
/// How many candidates 1.1.1 proposes.
pub const MAX_CANDIDATES: usize = 3;

/// A recognised line with its times in seconds from the start of the
/// recording (1.1.1 `transcriber.Segment`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextSegment {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

impl TextSegment {
    #[must_use]
    pub fn new(start: f64, end: f64, text: impl Into<String>) -> Self {
        Self {
            start,
            end,
            text: text.into(),
        }
    }

    /// A line timed in whole milliseconds.
    #[must_use]
    pub fn from_millis(start: Millis, end: Millis, text: impl Into<String>) -> Self {
        Self::new(start.as_secs_f64(), end.as_secs_f64(), text)
    }
}

/// What a cue suggests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CueKind {
    /// The sermon may start here ("open your Bibles").
    Start,
    /// The sermon may end here (invitation, closing, benediction).
    End,
    Prayer,
    Scripture,
    /// "Amen" or "in Jesus' name": the end of a prayer.
    Amen,
    Music,
    /// Announcements and the offering.
    Other,
}

/// A spoken cue: the line it was heard in, and when that line starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    /// Seconds from the start of the recording.
    pub time: f64,
    pub label: String,
    pub kind: CueKind,
    /// The line, without the white space around it.
    pub text: String,
}

/// How sure the detector is. Uncalibrated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    High,
    Medium,
    Low,
}

/// A sermon candidate. Field order and names are 1.1.1's `Proposal`, which
/// `job_manifest.json` stores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    /// Seconds, rounded to 0.01 and within the recording.
    pub start: f64,
    pub end: f64,
    /// 0 to 1, rounded to 0.01.
    pub confidence: f64,
    pub level: Level,
    #[serde(default)]
    pub reasons: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    #[serde(default)]
    pub start_alternatives: Vec<Evidence>,
    #[serde(default)]
    pub end_alternatives: Vec<Evidence>,
    /// The run of talking the proposal grew from, in seconds.
    #[serde(default)]
    pub run_start: f64,
    #[serde(default)]
    pub run_end: f64,
}

impl Proposal {
    /// The start in whole milliseconds, or `None` if it is not a real time.
    #[must_use]
    pub fn start_millis(&self) -> Option<Millis> {
        Millis::from_secs_f64(self.start).ok()
    }

    /// The end in whole milliseconds, or `None` if it is not a real time.
    #[must_use]
    pub fn end_millis(&self) -> Option<Millis> {
        Millis::from_secs_f64(self.end).ok()
    }
}

/// The cue patterns: label, kind and pattern (1.1.1 `CUES`; its weights are
/// never used).
const CUES: [(&str, CueKind, &str); 8] = [
    (
        "Bible opening",
        CueKind::Start,
        r"\b(?:open|turn)\s+(?:with\s+me\s+)?(?:in\s+)?(?:your|our)\s+bibles?\b|\bif\s+you\s+have\s+your\s+bibles?\b|\bturn\s+with\s+me\s+to\b",
    ),
    (
        "Sermon text announced",
        CueKind::Start,
        r"\bour\s+(?:text|passage|scripture)\s+(?:this\s+morning|today|tonight|this\s+evening)\b|\b(?:the\s+)?(?:sermon|message)\s+(?:this\s+morning|today|tonight)\b|\bin\s+our\s+(?:series|study)\b",
    ),
    (
        "Scripture reading",
        CueKind::Scripture,
        r"\b(?:scripture\s+reading|reading\s+(?:from|of)\s+(?:the\s+)?|let'?s\s+read|hear\s+the\s+word\s+of\s+the\s+lord|this\s+is\s+the\s+word\s+of\s+the\s+lord|the\s+word\s+of\s+god\s+for\s+the\s+people\s+of\s+god)\b",
    ),
    (
        "Prayer",
        CueKind::Prayer,
        r"\blet'?s\s+pray\b|\blet\s+us\s+pray\b|\bbow\s+(?:your|our)\s+heads\b|\bpray\s+with\s+me\b|\bheavenly\s+father\b|\bdear\s+(?:lord|god|father)\b",
    ),
    (
        "Amen / end of prayer",
        CueKind::Amen,
        r"\bin\s+jesus'?\s*name\b|\bamen\b",
    ),
    (
        "Invitation",
        CueKind::End,
        r"\b(?:invitation|come\s+forward|respond\s+to\s+(?:the\s+lord|god|this)|if\s+you\s+(?:would\s+)?like\s+to\s+(?:talk|pray)\s+with\s+someone)\b",
    ),
    (
        "Closing / song / benediction",
        CueKind::End,
        r"\bas\s+we\s+close\b|\bin\s+closing\b|\bclosing\s+(?:hymn|song)\b|\bstand\s+(?:and|as\s+we)\s+sing\b|\blet'?s\s+stand\b|\bbenediction\b|\bmay\s+the\s+lord\s+bless\s+you\b|\bgo\s+in\s+peace\b",
    ),
    (
        "Announcements",
        CueKind::Other,
        r"\bannouncements?\b|\bthis\s+week\s+(?:we|at)\b|\bsign[-\s]?up\b|\bnext\s+sunday\b|\bpotluck\b|\bbulletin\b|\boffering\b|\btithes?\b",
    ),
];

const MUSIC_MARK: &str = r"(?i)♪|♫|\[(?:music|singing|applause)[^\]]*\]|\((?:music|singing)[^)]*\)";

struct Patterns {
    music: Regex,
    cues: Vec<(&'static str, CueKind, Regex)>,
}

static PATTERNS: LazyLock<Option<Patterns>> = LazyLock::new(|| {
    let build = || -> Result<Patterns, regex::Error> {
        let music = Regex::new(MUSIC_MARK)?;
        let cues = CUES
            .iter()
            .map(|&(label, kind, pattern)| {
                Ok((label, kind, Regex::new(&format!("(?i){pattern}"))?))
            })
            .collect::<Result<_, regex::Error>>()?;
        Ok(Patterns { music, cues })
    };
    match build() {
        Ok(patterns) => Some(patterns),
        Err(error) => {
            tracing::error!(%error, "the cue patterns do not compile");
            None
        }
    }
});

/// Whether the recogniser marked music in `text` (1.1.1 `MUSIC_MARK`).
fn is_music(hay: &Haystack<'_>) -> bool {
    PATTERNS
        .as_ref()
        .is_some_and(|p| p.music.is_match(hay.mapped()))
}

/// Every cue in the lines, in line order (1.1.1 `find_cues`). Within a line:
/// music first, then the cue patterns in order, then a Bible reference.
#[must_use]
pub fn find_cues(segments: &[TextSegment]) -> Vec<Evidence> {
    let Some(patterns) = PATTERNS.as_ref() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for seg in segments {
        let text = pytext::strip(&seg.text);
        let hay = Haystack::new(text);
        let cue = |label: &str, kind| Evidence {
            time: seg.start,
            label: label.to_string(),
            kind,
            text: text.to_string(),
        };
        if patterns.music.is_match(hay.mapped()) {
            found.push(cue("Music or singing", CueKind::Music));
        }
        for (label, kind, pattern) in &patterns.cues {
            if pattern.is_match(hay.mapped()) {
                found.push(cue(label, *kind));
            }
        }
        if !find_references(text).is_empty() {
            found.push(cue("Bible reference", CueKind::Scripture));
        }
    }
    found
}

/// Python's `a // b` for floats (CPython `float_floor_div`).
pub(crate) fn py_floordiv(a: f64, b: f64) -> f64 {
    let modulo = a % b;
    let mut div = (a - modulo) / b;
    if modulo != 0.0 && (b < 0.0) != (modulo < 0.0) {
        div -= 1.0;
    }
    if div != 0.0 {
        let floor = div.floor();
        if div - floor > 0.5 {
            floor + 1.0
        } else {
            floor
        }
    } else {
        0.0_f64.copysign(a / b)
    }
}

/// Python's `int(x // b)` for the finite, modest values used here.
#[allow(clippy::cast_possible_truncation)]
fn floor_index(a: f64, b: f64) -> i64 {
    py_floordiv(a, b) as i64
}

/// Python's `round(x, 2)`: the nearest float to `x` correctly rounded to two
/// decimals, ties to even. Rust's formatting rounds the exact value the same
/// way.
pub(crate) fn round2(x: f64) -> f64 {
    format!("{x:.2}").parse().unwrap_or(x)
}

#[derive(Debug, Default, Clone)]
struct Window {
    /// Seconds covered by recognised speech.
    speech: f64,
    words: usize,
    music: bool,
    repeated: usize,
    lines: usize,
}

impl Window {
    fn coverage(&self) -> f64 {
        (self.speech / WINDOW).min(1.0)
    }

    #[allow(clippy::cast_precision_loss)]
    fn talking(&self) -> bool {
        let song_like = self.lines >= 3 && self.repeated as f64 / self.lines.max(1) as f64 >= 0.5;
        (self.coverage() >= 0.35 || self.words >= 12) && !self.music && !song_like
    }
}

/// 1.1.1 `_norm`: lower case, only `a` to `z` and spaces, trimmed.
fn norm(text: &str) -> String {
    let kept: String = text
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_lowercase() || *c == ' ')
        .collect();
    kept.trim_matches(' ').to_string()
}

fn windows(segments: &[TextSegment], duration: f64) -> Vec<Window> {
    let n = usize::try_from(floor_index(duration, WINDOW).saturating_add(1))
        .unwrap_or(1)
        .max(1);
    let last = i64::try_from(n - 1).unwrap_or(i64::MAX);
    let mut wins = vec![Window::default(); n];
    let mut recent: HashMap<String, f64> = HashMap::new();
    for seg in segments {
        let text = pytext::strip(&seg.text);
        let i0 = floor_index(seg.start, WINDOW);
        let i1 = floor_index(seg.start.max(seg.end - 0.001), WINDOW);
        let words = pytext::split_count(text);
        let music = is_music(&Haystack::new(text));
        for i in i0.max(0)..=i1.min(last) {
            let Some(win) = usize::try_from(i).ok().and_then(|i| wins.get_mut(i)) else {
                continue;
            };
            #[allow(clippy::cast_precision_loss)]
            let (lo, hi) = (i as f64 * WINDOW, (i + 1) as f64 * WINDOW);
            win.speech += 0.0_f64.max(hi.min(seg.end) - lo.max(seg.start));
            win.words += words;
            win.lines += 1;
            if music {
                win.music = true;
            }
        }
        let key = norm(text);
        if key.len() > 8 {
            let index = usize::try_from(i0.max(0).min(last)).unwrap_or(0);
            if let Some(&seen) = recent.get(&key)
                && seg.start - seen < 300.0
                && let Some(win) = wins.get_mut(index)
            {
                win.repeated += 1;
            }
            recent.insert(key, seg.start);
        }
    }
    wins
}

/// Index ranges of talking windows, allowing gaps of up to `max_gap` windows.
fn runs(wins: &[Window], max_gap: usize) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut start: Option<usize> = None;
    let mut gap = 0;
    let mut last = 0;
    for (i, w) in wins.iter().enumerate() {
        if w.talking() {
            if start.is_none() {
                start = Some(i);
            }
            gap = 0;
            last = i;
        } else if let Some(s) = start {
            gap += 1;
            if gap > max_gap {
                runs.push((s, last));
                start = None;
                gap = 0;
            }
        }
    }
    if let Some(s) = start {
        runs.push((s, last));
    }
    runs
}

fn near<'c>(cues: &'c [Evidence], kinds: &[CueKind], lo: f64, hi: f64) -> Vec<&'c Evidence> {
    cues.iter()
        .filter(|c| kinds.contains(&c.kind) && lo <= c.time && c.time <= hi)
        .collect()
}

/// Python's `min(items, key=...)`: the first smallest.
fn earliest<'c>(items: &[&'c Evidence]) -> Option<&'c Evidence> {
    items.iter().copied().fold(None, |best, c| match best {
        Some(b) if b.time <= c.time => Some(b),
        _ => Some(c),
    })
}

/// Python's `max(items, key=...)`: the first largest.
fn latest<'c>(items: &[&'c Evidence]) -> Option<&'c Evidence> {
    items.iter().copied().fold(None, |best, c| match best {
        Some(b) if b.time >= c.time => Some(b),
        _ => Some(c),
    })
}

fn segment_at(segments: &[TextSegment], t: f64) -> Option<&TextSegment> {
    segments.iter().find(|s| s.start <= t && t <= s.end + 0.01)
}

/// A stable sort by time, as Python's `sorted(key=...)` (times are finite).
fn sorted_by_time(items: Vec<&Evidence>) -> Vec<Evidence> {
    let mut items: Vec<Evidence> = items.into_iter().cloned().collect();
    items.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(Ordering::Equal));
    items
}

/// Sermon candidates, best first; empty if nothing looks like one.
///
/// `duration` is the recording's length in seconds, the one authority for
/// where the recording ends: lines are measured against it and every
/// proposal ends at or before it. Without a known length (zero, negative or
/// not a number) nothing is proposed. Lines whose times are not numbers are
/// left out.
#[must_use]
pub fn propose(segments: &[TextSegment], duration: f64, max_candidates: usize) -> Vec<Proposal> {
    if !duration.is_finite() || duration <= 0.0 {
        return Vec::new();
    }
    let mut segments: Vec<TextSegment> = segments
        .iter()
        .filter(|s| s.start.is_finite() && s.end.is_finite())
        .cloned()
        .collect();
    segments.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(Ordering::Equal));
    if segments.is_empty() {
        return Vec::new();
    }
    let wins = windows(&segments, duration);
    let cues = find_cues(&segments);
    #[allow(clippy::cast_precision_loss)]
    let mut runs: Vec<(f64, f64)> = runs(&wins, 2)
        .into_iter()
        .map(|(a, b)| (a as f64 * WINDOW, (b + 1) as f64 * WINDOW))
        .map(|(a, b)| (a, b.min(duration)))
        .filter(|(a, b)| b - a >= MIN_SERMON)
        .collect();
    runs.sort_by(|a, b| {
        (b.1 - b.0)
            .partial_cmp(&(a.1 - a.0))
            .unwrap_or(Ordering::Equal)
    });

    let mut proposals = Vec::new();
    for (rank, &(run_start, run_end)) in runs.iter().take(max_candidates).enumerate() {
        if let Some(proposal) = candidate(
            &segments, &wins, &cues, &runs, rank, run_start, run_end, duration,
        ) {
            proposals.push(proposal);
        }
    }
    proposals.sort_by(|a, b| {
        (b.confidence, b.end - b.start)
            .partial_cmp(&(a.confidence, a.end - a.start))
            .unwrap_or(Ordering::Equal)
    });
    proposals
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn candidate(
    segments: &[TextSegment],
    wins: &[Window],
    cues: &[Evidence],
    runs: &[(f64, f64)],
    rank: usize,
    run_start: f64,
    run_end: f64,
    duration: f64,
) -> Option<Proposal> {
    use CueKind::{Amen, End, Music, Other, Prayer, Scripture, Start};
    let mut reasons: Vec<String> = Vec::new();
    let mut evidence: Vec<&Evidence> = Vec::new();
    let mut score = 0.0_f64;
    let length = run_end - run_start;
    let minutes = floor_index(length, 60.0);
    if (15.0 * 60.0..=75.0 * 60.0).contains(&length) {
        score += 0.35;
        reasons.push(format!(
            "About {minutes} minutes of talking, which is a typical sermon length."
        ));
    } else {
        score += 0.15;
        reasons.push(format!(
            "About {minutes} minutes of talking, which is unusual for a sermon."
        ));
    }

    // Start.
    let (lo, hi) = (
        0.0_f64.max(run_start - EDGE_SEARCH),
        duration.min(run_start + EDGE_SEARCH),
    );
    let start_cues = near(cues, &[Start, Scripture], lo, hi);
    let mut start = run_start;
    if let Some(first) = earliest(&start_cues) {
        // Conservative: the earliest cue, so a Scripture reading is kept.
        start = start.min(first.time);
        score += 0.25;
        evidence.push(first);
        reasons.push(format!("It starts with: {}.", first.label.to_lowercase()));
    } else {
        reasons.push("There is no clear start. Listen to check it.".to_string());
    }
    let prayers_before = near(cues, &[Prayer], start - 180.0, start);
    if let Some(prayer) = earliest(&prayers_before) {
        start = prayer.time;
        evidence.push(prayer);
        reasons.push(
            "A prayer right before the sermon is included. Move the start if you do not want it."
                .to_string(),
        );
    }
    let music_before = cues
        .iter()
        .any(|c| c.kind == Music && start - 300.0 <= c.time && c.time < start);
    let index = floor_index(start, WINDOW);
    let window_before = index > 0
        && usize::try_from(index - 1)
            .ok()
            .and_then(|i| wins.get(i))
            .is_some_and(|w| w.music);
    if music_before || window_before {
        score += 0.1;
        reasons.push("Music or singing comes just before the start.".to_string());
    }

    // End.
    let (lo, hi) = (
        0.0_f64.max(run_end - EDGE_SEARCH),
        duration.min(run_end + EDGE_SEARCH),
    );
    let end_cues = near(cues, &[End, Prayer, Amen], lo, hi);
    let mut end = run_end;
    if let Some(last) = latest(&end_cues) {
        score += 0.2;
        // Conservative: keep everything up to the last cue near the edge
        // (closing prayer, "amen", invitation), then include that line.
        let line_end = segment_at(segments, last.time).map_or(last.time, |s| s.end);
        end = end.max(line_end);
        evidence.push(last);
        reasons.push(format!(
            "It ends with: {}. Any closing prayer or invitation is included.",
            last.label.to_lowercase()
        ));
    } else {
        reasons.push("There is no clear end. Listen to check it.".to_string());
    }
    if cues
        .iter()
        .any(|c| c.kind == Music && end < c.time && c.time <= end + 300.0)
    {
        score += 0.1;
        reasons.push("Music or singing follows the end.".to_string());
    }

    // Ambiguity: another run of similar length lowers confidence.
    if runs
        .iter()
        .enumerate()
        .any(|(i, r)| i != rank && r.1 - r.0 >= 0.7 * length)
    {
        score -= 0.2;
        reasons.push(
            "Another long stretch of talking looks similar. Check this is the sermon.".to_string(),
        );
    }

    let inside = near(
        cues,
        &[Prayer, Scripture, Music, Other],
        start + 60.0,
        end - 60.0,
    );
    evidence.extend(inside.into_iter().take(6));

    let start = 0.0_f64.max(start - PAD);
    let end = duration.min(end + PAD);
    let score = score.clamp(0.0, 1.0);
    let level = if score >= 0.75 {
        Level::High
    } else if score >= 0.5 {
        Level::Medium
    } else {
        Level::Low
    };
    // The recording's length is the authority: rounding must not carry the
    // end past it, and a run that starts after it is no sermon.
    let end = round2(end).min(duration);
    let start = round2(start);
    if start >= end {
        tracing::debug!(
            start,
            end,
            duration,
            "a candidate lies outside the recording"
        );
        return None;
    }
    Some(Proposal {
        start,
        end,
        confidence: round2(score),
        level,
        reasons,
        evidence: sorted_by_time(evidence),
        start_alternatives: sorted_by_time(near(
            cues,
            &[Start, Scripture, Prayer, Music, Other],
            0.0_f64.max(run_start - EDGE_SEARCH),
            run_start + EDGE_SEARCH,
        )),
        end_alternatives: sorted_by_time(near(
            cues,
            &[End, Prayer, Amen, Music, Other],
            run_end - EDGE_SEARCH,
            run_end + EDGE_SEARCH,
        )),
        run_start,
        run_end,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: f64, end: f64, text: &str) -> TextSegment {
        TextSegment::new(start, end, text)
    }

    // tests/test_detector.py

    #[test]
    fn find_cues_kinds() {
        let segments = [
            seg(
                10.0,
                15.0,
                "Let us pray together. Heavenly Father, thank you.",
            ),
            seg(20.0, 25.0, "Please open your Bibles to Matthew 5:1."),
            seg(30.0, 35.0, "♪ Praise God from whom all blessings flow ♪"),
            seg(40.0, 45.0, "As we close, receive this benediction. Amen."),
        ];
        let kinds: Vec<CueKind> = find_cues(&segments).iter().map(|c| c.kind).collect();
        assert!(kinds.contains(&CueKind::Prayer));
        assert!(kinds.contains(&CueKind::Start) || kinds.contains(&CueKind::Scripture));
        assert!(kinds.contains(&CueKind::Music));
        assert!(kinds.contains(&CueKind::Amen) || kinds.contains(&CueKind::End));
    }

    fn legacy_service() -> Vec<TextSegment> {
        let mut segments = vec![
            seg(
                30.0,
                60.0,
                "Announcements this week: Wednesday prayer meeting.",
            ),
            seg(120.0, 240.0, "♪ Singing praises to the Lord ♪"),
            seg(300.0, 310.0, "Let's pray. Lord, bless this message."),
            seg(315.0, 330.0, "Turn with me in your Bibles to Romans 8."),
        ];
        for t in (330..2100).step_by(25) {
            segments.push(seg(
                f64::from(t),
                f64::from(t + 22),
                "Preaching the gospel of grace with faithfulness and clarity to everyone present today.",
            ));
        }
        segments.push(seg(
            2105.0,
            2130.0,
            "In Jesus' name, Amen. As we close today, go in peace.",
        ));
        segments.push(seg(2160.0, 2200.0, "♪ Final hymn singing ♪"));
        segments
    }

    #[test]
    fn propose_boundaries() {
        let proposals = propose(&legacy_service(), 2400.0, MAX_CANDIDATES);
        assert!(!proposals.is_empty());
        let top = &proposals[0];
        assert!(top.confidence >= 0.5);
        assert!(top.start <= 315.0);
        assert!(top.end >= 2105.0);
    }

    // The end of the recording.

    #[test]
    fn a_proposal_never_ends_after_the_recording() {
        let mut segments = legacy_service();
        segments.retain(|s| s.start < 2100.0);
        // The recogniser says the last line ends 3 s after the recording does.
        let last = segments.len() - 1;
        segments[last].end = 2100.0;
        let duration = 2097.0;
        let proposals = propose(&segments, duration, MAX_CANDIDATES);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].end, duration);
        assert!(proposals[0].run_end <= duration);
        assert_eq!(
            proposals[0].end_millis(),
            Some(Millis::from_millis(2_097_000))
        );
    }

    #[test]
    fn rounding_never_carries_the_end_past_the_recording() {
        let mut segments = legacy_service();
        segments.retain(|s| s.start < 2100.0);
        let duration = 2096.996;
        let proposals = propose(&segments, duration, MAX_CANDIDATES);
        // round(2096.996, 2) is 2097.0, after the recording.
        assert_eq!(proposals[0].end, duration);
    }

    #[test]
    fn nothing_is_proposed_without_a_length() {
        for duration in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(propose(&legacy_service(), duration, MAX_CANDIDATES).is_empty());
        }
    }

    #[test]
    fn lines_without_real_times_are_left_out() {
        let mut segments = legacy_service();
        segments.push(seg(f64::NAN, 10.0, "Let us pray."));
        segments.push(seg(5.0, f64::INFINITY, "Amen."));
        assert_eq!(
            propose(&segments, 2400.0, MAX_CANDIDATES),
            propose(&legacy_service(), 2400.0, MAX_CANDIDATES)
        );
    }

    #[test]
    fn python_floor_division() {
        // Python gives 9.0; dividing and then flooring gives 10.0.
        assert_eq!(py_floordiv(1.0, 0.1), 9.0);
        assert_eq!((1.0_f64 / 0.1).floor(), 10.0);
        assert_eq!(py_floordiv(-1.0, 30.0), -1.0);
        assert_eq!(py_floordiv(60.0, 30.0), 2.0);
        assert_eq!(py_floordiv(0.0, 30.0), 0.0);
    }

    #[test]
    fn python_rounding() {
        assert_eq!(round2(298.005), 298.0);
        assert_eq!(round2(0.125), 0.12);
        assert_eq!(round2(2.675), 2.67);
        assert_eq!(round2(0.9000000000000001), 0.9);
    }

    #[test]
    fn the_first_of_equal_cues_wins() {
        let a = Evidence {
            time: 1.0,
            label: "a".into(),
            kind: CueKind::Amen,
            text: String::new(),
        };
        let b = Evidence {
            label: "b".into(),
            ..a.clone()
        };
        assert_eq!(latest(&[&a, &b]).map(|c| c.label.as_str()), Some("a"));
        assert_eq!(earliest(&[&a, &b]).map(|c| c.label.as_str()), Some("a"));
    }
}
