//! Durable recognition chunks, cut at silences and joined by word times.
//!
//! A recording is recognised in chunks of about five minutes, each with
//! five seconds of the chunks either side, and every chunk is saved as soon
//! as it is recognised. After a crash or a stop, only the chunk that was
//! being recognised is done again.
//!
//! What changes from 1.1.1 (`core/chunks.py:37-81`, `timing-ownership-v1`):
//!
//! - **Cut at silences.** A chunk ends at the quietest half second within
//!   [`SILENCE_SEARCH`] of the five-minute mark, from the waveform peaks,
//!   not at exactly 300 s.
//! - **Join by word times.** In each overlap, the join is placed in the
//!   longest pause between the earlier chunk's words; each word is kept by
//!   the chunk on its side of the join, judged by its midpoint. Nothing is
//!   merged by text, so a phrase the preacher really repeats is kept. 1.1.1
//!   kept whole lines by midpoint and folded repeated words by text, which
//!   lost or doubled words at joins (`docs/reference/ENGINE_DECISION.md`).
//! - The new rule is [`ALGORITHM`]. 1.1.1 chunk records are still honoured:
//!   finished 1.1.1 chunks are kept as they are, joined among themselves
//!   with 1.1.1's rule, and recognition goes on from where they end.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use ss_core::Millis;
use ss_core::json::{self, Object, Value};
use ss_speech::{CancelFlag, Recognizer, SampleRange, Segment, TranscribeOptions, Word};

use crate::checkpoints::{COMPLETED, CheckpointStore};
use crate::pytext;
use crate::stages::{AudioSource, PipelineError, Progress};

/// The rebuild's chunk rule.
pub const ALGORITHM: &str = "word-time-join-v1";
/// 1.1.1's chunk rule (`core/chunks.py:28`).
pub const LEGACY_ALGORITHM: &str = "timing-ownership-v1";

/// How long a chunk is meant to be: 300 s, as 1.1.1.
pub const CHUNK: Millis = Millis::from_millis(300_000);
/// How much of each neighbour a chunk also hears: 5 s, as 1.1.1.
pub const OVERLAP: Millis = Millis::from_millis(5_000);
/// How far from the five-minute mark a chunk may end, to end in silence.
pub const SILENCE_SEARCH: Millis = Millis::from_millis(20_000);
/// The stretch of sound measured for quiet.
pub const QUIET_WINDOW: Millis = Millis::from_millis(500);
/// A join is never placed this close to the edge of an overlap, where an
/// engine may hear only part of a word.
pub const EDGE_MARGIN: Millis = Millis::from_millis(1_000);
/// 1.1.1's legacy geometry in seconds.
const LEGACY_CHUNK_SECONDS: f64 = 300.0;
/// Peaks per second in `waveform_peaks.npy`.
const PEAKS_PER_SECOND: i64 = 10;

/// The part of the recording a chunk owns, in milliseconds from the start
/// of the recording. `end` is not included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: Millis,
    pub end: Millis,
}

impl Span {
    #[must_use]
    pub const fn new(start: Millis, end: Millis) -> Self {
        Self { start, end }
    }

    #[must_use]
    pub fn len(&self) -> Millis {
        self.end.saturating_sub(self.start)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    /// This span with [`OVERLAP`] either side, inside `within`.
    #[must_use]
    pub fn window(&self, within: Span) -> Span {
        Span {
            start: self.start.saturating_sub(OVERLAP).max(within.start),
            end: self.end.saturating_add(OVERLAP).min(within.end),
        }
    }
}

/// Where a chunk's words came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provenance {
    /// Recognised by this build, with word times.
    Verified,
    /// A finished 1.1.1 chunk: lines only, no word times.
    Legacy,
}

/// One recognised chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    /// What it owns.
    pub span: Span,
    /// What was recognised: `span` and its overlaps.
    pub window: Span,
    pub provenance: Provenance,
    /// Lines and words, in milliseconds from the start of the recording.
    pub segments: Vec<Segment>,
}

// ---------------------------------------------------------------------------
// Planning
// ---------------------------------------------------------------------------

/// Chunks from `from` to `to`, each ending at the quietest moment within
/// [`SILENCE_SEARCH`] of five minutes after it starts. `peaks` are the
/// recording's peaks at 10 a second (`waveform_peaks.npy`); without them
/// each chunk is five minutes long. The last chunk takes what is left, up
/// to five minutes and [`SILENCE_SEARCH`].
#[must_use]
pub fn plan_at_silences(from: Millis, to: Millis, peaks: &[f32]) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut start = from;
    while to.saturating_sub(start) > CHUNK.saturating_add(SILENCE_SEARCH) {
        let nominal = start.saturating_add(CHUNK);
        let end = quietest(nominal, peaks).unwrap_or(nominal);
        spans.push(Span::new(start, end));
        start = end;
    }
    if to > start {
        spans.push(Span::new(start, to));
    }
    spans
}

/// The middle of the quietest [`QUIET_WINDOW`] within [`SILENCE_SEARCH`]
/// of `nominal`. Ties go to the one nearest `nominal`, then the earlier.
fn quietest(nominal: Millis, peaks: &[f32]) -> Option<Millis> {
    let bin_ms = 1000 / PEAKS_PER_SECOND;
    let width = usize::try_from(QUIET_WINDOW.as_millis() / bin_ms)
        .ok()?
        .max(1);
    let first = (nominal.saturating_sub(SILENCE_SEARCH).as_millis() / bin_ms).max(0);
    let last = nominal.saturating_add(SILENCE_SEARCH).as_millis() / bin_ms - (width as i64);
    let mut best: Option<(f32, i64, Millis)> = None;
    for bin in first..=last {
        let at = usize::try_from(bin).ok()?;
        let Some(window) = peaks.get(at..at + width) else {
            break;
        };
        let loudness: f32 = window.iter().map(|p| p.abs()).sum();
        let centre = Millis::from_millis(bin * bin_ms + QUIET_WINDOW.as_millis() / 2);
        let distance = (centre.as_millis() - nominal.as_millis()).abs();
        let better = match best {
            None => true,
            Some((l, d, _)) => loudness < l || (loudness == l && distance < d),
        };
        if better {
            best = Some((loudness, distance, centre));
        }
    }
    best.map(|(_, _, centre)| centre)
}

/// 1.1.1's chunk geometry for a recording of `duration` seconds
/// (`core/chunks.py:38-41`): `(start, end)` of each chunk in seconds.
#[must_use]
pub fn legacy_geometry(duration: f64) -> Vec<(f64, f64)> {
    if !duration.is_finite() || duration <= 0.0 {
        return vec![(0.0, 0.0)];
    }
    let count = (duration / LEGACY_CHUNK_SECONDS).ceil().max(1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = count as usize;
    (0..count)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let i = i as f64;
            (
                i * LEGACY_CHUNK_SECONDS,
                duration.min((i + 1.0) * LEGACY_CHUNK_SECONDS),
            )
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Joining
// ---------------------------------------------------------------------------

fn midpoint(start: Millis, end: Millis) -> i64 {
    // Twice the midpoint, so no half milliseconds are lost.
    start.as_millis() + end.as_millis()
}

/// Where the join between `earlier` and the chunk after it goes, as twice
/// the time (so a midpoint between two whole milliseconds is exact).
fn join_point(earlier: &Chunk, boundary: Millis) -> i64 {
    if earlier.provenance == Provenance::Legacy {
        // 1.1.1 lines have no word times: the later chunk starts after
        // the last line the earlier one kept.
        let last_end = earlier
            .segments
            .iter()
            .map(|s| s.end)
            .max()
            .unwrap_or(boundary);
        return 2 * boundary.max(last_end).as_millis();
    }
    let lo = boundary.saturating_sub(OVERLAP);
    let hi = boundary.saturating_add(OVERLAP);
    let (search_lo, search_hi) = (
        2 * lo.saturating_add(EDGE_MARGIN).as_millis(),
        2 * hi.saturating_sub(EDGE_MARGIN).as_millis(),
    );
    let mut words: Vec<&Word> = earlier
        .segments
        .iter()
        .flat_map(|s| s.words.iter())
        .filter(|w| w.end >= lo && w.start <= hi)
        .collect();
    words.sort_by_key(|w| (w.start, w.end));
    let mut best: Option<(i64, i64)> = None;
    for pair in words.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let gap = b.start.as_millis() - a.end.as_millis();
        let mid2 = a.end.as_millis() + b.start.as_millis();
        if (search_lo..=search_hi).contains(&mid2) && best.is_none_or(|(g, _)| gap > g) {
            best = Some((gap, mid2));
        }
    }
    best.map_or(2 * boundary.as_millis(), |(_, mid2)| mid2)
}

/// The chunks' lines joined into one transcript: each word is kept by the
/// chunk on its side of the join. Chunks must be in order and each must
/// start where the one before it ends.
#[must_use]
pub fn join(chunks: &[Chunk]) -> Vec<Segment> {
    let cuts: Vec<i64> = chunks
        .windows(2)
        .map(|pair| join_point(&pair[0], pair[1].span.start))
        .collect();
    let mut out: Vec<Segment> = Vec::new();
    for (index, chunk) in chunks.iter().enumerate() {
        let from = if index == 0 {
            i64::MIN
        } else {
            cuts[index - 1]
        };
        let to = cuts.get(index).copied().unwrap_or(i64::MAX);
        let owns = |start: Millis, end: Millis| (from..to).contains(&midpoint(start, end));
        for segment in &chunk.segments {
            if chunk.provenance == Provenance::Legacy {
                // A 1.1.1 chunk owns its lines already; only the joins
                // between 1.1.1 chunks fold repeated words, as 1.1.1 did.
                legacy_push(&mut out, segment.clone());
                continue;
            }
            if segment.words.is_empty() {
                if owns(segment.start, segment.end) {
                    out.push(segment.clone());
                }
                continue;
            }
            let kept: Vec<Word> = segment
                .words
                .iter()
                .filter(|w| owns(w.start, w.end))
                .cloned()
                .collect();
            if kept.len() == segment.words.len() {
                out.push(segment.clone());
            } else if let (Some(first), Some(last)) = (kept.first(), kept.last()) {
                out.push(Segment {
                    start: first.start,
                    end: last.end,
                    text: kept.iter().map(|w| w.text.as_str()).collect(),
                    words: kept.clone(),
                });
            }
        }
    }
    out
}

/// 1.1.1's fold (`core/chunks.py:66-79`): a line that starts before the
/// previous one ends, and repeats its last words, is folded into it.
fn legacy_push(out: &mut Vec<Segment>, segment: Segment) {
    if let Some(previous) = out.last_mut()
        && previous.words.is_empty()
        && segment.start < previous.end
    {
        let before: Vec<&str> = py_split(&previous.text);
        let after: Vec<&str> = py_split(&segment.text);
        let fold = |w: &str| w.to_lowercase();
        let duplicate = (1..=before.len().min(after.len()))
            .rev()
            .find(|&n| {
                before[before.len() - n..]
                    .iter()
                    .map(|w| fold(w))
                    .eq(after[..n].iter().map(|w| fold(w)))
            })
            .unwrap_or(0);
        if duplicate > 0 {
            let rest = &after[duplicate..];
            let mut text = previous.text.trim_end_matches(pytext::is_space).to_owned();
            if !rest.is_empty() {
                text.push(' ');
                text.push_str(&rest.join(" "));
            }
            previous.text = text;
            previous.end = previous.end.max(segment.end);
            return;
        }
    }
    out.push(segment);
}

/// Python's `str.split()`.
fn py_split(text: &str) -> Vec<&str> {
    text.split(pytext::is_space)
        .filter(|w| !w.is_empty())
        .collect()
}

// ---------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------

fn ms(value: Millis) -> Value {
    Value::from(value.as_millis())
}

fn word_value(word: &Word) -> Value {
    let mut o = Object::new();
    o.insert("start_ms", ms(word.start));
    o.insert("end_ms", ms(word.end));
    o.insert("text", word.text.as_str());
    o.insert("probability", f64::from(word.probability));
    Value::Object(o)
}

fn segment_value(segment: &Segment) -> Value {
    let mut o = Object::new();
    o.insert("start_ms", ms(segment.start));
    o.insert("end_ms", ms(segment.end));
    o.insert("text", segment.text.as_str());
    o.insert(
        "words",
        Value::Array(segment.words.iter().map(word_value).collect()),
    );
    Value::Object(o)
}

fn get_ms(value: &Value, key: &str) -> Option<Millis> {
    value.get(key)?.as_i64().map(Millis::from_millis)
}

fn word_of(value: &Value) -> Option<Word> {
    #[allow(clippy::cast_possible_truncation)]
    Some(Word {
        start: get_ms(value, "start_ms")?,
        end: get_ms(value, "end_ms")?,
        text: value.get("text")?.as_str()?.to_owned(),
        probability: value.get("probability")?.as_f64()? as f32,
    })
}

fn segment_of(value: &Value) -> Option<Segment> {
    Some(Segment {
        start: get_ms(value, "start_ms")?,
        end: get_ms(value, "end_ms")?,
        text: value.get("text")?.as_str()?.to_owned(),
        words: value
            .get("words")?
            .as_array()?
            .iter()
            .map(word_of)
            .collect::<Option<_>>()?,
    })
}

/// A 1.1.1 line, `{start, end, text}` in seconds from `origin`.
fn legacy_segment_of(value: &Value, origin: Millis) -> Option<Segment> {
    let time = |key: &str| {
        let secs = value.get(key)?.as_f64()?;
        Millis::from_secs_f64(secs)
            .ok()
            .map(|t| t.saturating_add(origin))
    };
    Some(Segment {
        start: time("start")?,
        end: time("end")?,
        text: value.get("text")?.as_str()?.to_owned(),
        words: Vec::new(),
    })
}

/// A saved chunk and the record member it came from, written back as it
/// was.
#[derive(Debug, Clone)]
struct Entry {
    chunk: Chunk,
    raw: Value,
}

fn digest_ok(raw: &Value) -> bool {
    match (
        raw.get("segments"),
        raw.get("digest").and_then(Value::as_str),
    ) {
        (Some(segments), Some(digest)) => json::fingerprint(segments).is_ok_and(|d| d == digest),
        _ => false,
    }
}

fn entry_value(chunk: &Chunk) -> Result<Value, PipelineError> {
    let segments = Value::Array(chunk.segments.iter().map(segment_value).collect());
    let mut o = Object::new();
    o.insert("start_ms", ms(chunk.span.start));
    o.insert("end_ms", ms(chunk.span.end));
    o.insert(
        "window_ms",
        Value::Array(vec![ms(chunk.window.start), ms(chunk.window.end)]),
    );
    o.insert("provenance", "verified");
    o.insert("digest", json::fingerprint(&segments)?);
    o.insert("segments", segments);
    Ok(Value::Object(o))
}

/// A chunk this build saved, if its digest holds.
fn verified_entry(raw: &Value) -> Option<Entry> {
    if !digest_ok(raw) {
        return None;
    }
    let window = raw.get("window_ms")?.as_array()?;
    let chunk = Chunk {
        span: Span::new(get_ms(raw, "start_ms")?, get_ms(raw, "end_ms")?),
        window: Span::new(
            Millis::from_millis(window.first()?.as_i64()?),
            Millis::from_millis(window.get(1)?.as_i64()?),
        ),
        provenance: Provenance::Verified,
        segments: raw
            .get("segments")?
            .as_array()?
            .iter()
            .map(segment_of)
            .collect::<Option<_>>()?,
    };
    Some(Entry {
        chunk,
        raw: raw.clone(),
    })
}

/// A finished 1.1.1 chunk, if it has 1.1.1's geometry at `index` and its
/// digest holds. Its times are seconds from `legacy.origin`.
fn legacy_entry(raw: &Value, index: usize, legacy: &LegacyChunks, range: Span) -> Option<Entry> {
    let (start, end) = *legacy_geometry(legacy.duration_seconds).get(index)?;
    let close = |key: &str, want: f64| {
        raw.get(key)
            .and_then(Value::as_f64)
            .is_some_and(|got| (got - want).abs() < 0.0005)
    };
    if !close("start", start) || !close("end", end) || !digest_ok(raw) {
        return None;
    }
    let at = |secs: f64| {
        Millis::from_secs_f64(secs)
            .ok()
            .map(|t| t.saturating_add(legacy.origin).min(range.end))
    };
    let span = Span::new(at(start)?, at(end)?);
    let chunk = Chunk {
        span,
        window: span.window(range),
        provenance: Provenance::Legacy,
        segments: raw
            .get("segments")?
            .as_array()?
            .iter()
            .map(|s| legacy_segment_of(s, legacy.origin))
            .collect::<Option<_>>()?,
    };
    let mut kept = raw.as_object()?.clone();
    kept.insert("provenance", "legacy");
    Some(Entry {
        chunk,
        raw: Value::Object(kept),
    })
}

/// The chunks a record holds, in order, up to the first whose digest
/// does not hold: this build's and 1.1.1's. Used to read the service's
/// words for a sermon.
#[must_use]
pub fn saved_chunks(record: &Value, legacy_origin: Millis, range: Span) -> Vec<Chunk> {
    let Some(items) = record.get("chunks").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for raw in items {
        let entry = if raw.get("start_ms").is_some() {
            verified_entry(raw)
        } else {
            digest_ok(raw)
                .then(|| legacy_raw_chunk(raw, legacy_origin, range))
                .flatten()
        };
        match entry {
            Some(e) => out.push(e.chunk),
            None => break,
        }
    }
    out
}

/// The service's words with their times, read from a `service/chunks`
/// receipt over a recording of `duration` and joined as recognition joins
/// them. Lines from 1.1.1 chunks have no word times and give no words.
#[must_use]
pub fn service_words(record: &Value, duration: Millis) -> Vec<Word> {
    let chunks = saved_chunks(record, Millis::ZERO, Span::new(Millis::ZERO, duration));
    join(&chunks).into_iter().flat_map(|s| s.words).collect()
}

fn legacy_raw_chunk(raw: &Value, origin: Millis, range: Span) -> Option<Entry> {
    let at = |key: &str| {
        let secs = raw.get(key)?.as_f64()?;
        Millis::from_secs_f64(secs)
            .ok()
            .map(|t| t.saturating_add(origin).min(range.end))
    };
    let span = Span::new(at("start")?, at("end")?);
    Some(Entry {
        chunk: Chunk {
            span,
            window: span.window(range),
            provenance: Provenance::Legacy,
            segments: raw
                .get("segments")?
                .as_array()?
                .iter()
                .map(|s| legacy_segment_of(s, origin))
                .collect::<Option<_>>()?,
        },
        raw: raw.clone(),
    })
}

// ---------------------------------------------------------------------------
// Running
// ---------------------------------------------------------------------------

/// Where 1.1.1 chunk records may be honoured, and their geometry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LegacyChunks {
    /// What 1.1.1's times count from: 0 for the service, the cut start for
    /// a sermon (1.1.1 recognised `sermon.mp3`).
    pub origin: Millis,
    /// The length 1.1.1 chunked, in seconds (`len(samples) / 16000`).
    pub duration_seconds: f64,
}

/// How a saved chunk of this build may be used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reuse {
    /// Only for exactly the same span.
    Exact,
    /// For any span that lies inside what the chunk heard, give or take
    /// this much: its words are sliced to the new span. A chunk whose
    /// bounds move further is recognised again.
    Within(Millis),
}

/// One chunked recognition.
pub struct ChunkRun<'a> {
    /// The receipt key, such as `service/chunks` or `cut_1/chunks`.
    pub key: &'a str,
    /// What the chunks depend on. Its fingerprint is the record's
    /// identity: a record with another identity is not reused.
    pub inputs: Value,
    /// The part of the recording to recognise.
    pub range: Span,
    /// The audio a chunk may hear beyond `range`: the whole recording, so
    /// a sermon's first and last words are heard with what comes before
    /// and after them, and then cut by their midpoints.
    pub audible: Span,
    /// The chunks from a time to the end of `range`.
    pub planner: &'a dyn Fn(Millis) -> Vec<Span>,
    /// Where a 1.1.1 record may be honoured.
    pub legacy: Option<LegacyChunks>,
    pub reuse: Reuse,
}

impl std::fmt::Debug for ChunkRun<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChunkRun")
            .field("key", &self.key)
            .field("range", &self.range)
            .field("legacy", &self.legacy)
            .field("reuse", &self.reuse)
            .finish_non_exhaustive()
    }
}

/// What a run did.
#[derive(Debug, Clone, PartialEq)]
pub struct ChunkOutcome {
    /// Every chunk, in order.
    pub chunks: Vec<Chunk>,
    /// How many were recognised in this run.
    pub recognised: usize,
    /// How many came from 1.1.1.
    pub legacy: usize,
    /// The record's identity.
    pub identity: String,
}

/// Recognise `run.range` in chunks, reusing every saved chunk that still
/// fits and saving each new one as soon as it is recognised.
///
/// # Errors
///
/// [`PipelineError::Cancelled`] when `cancel` is set; any error from the
/// audio, the recognizer or the store. Chunks saved before the error are
/// kept.
pub fn transcribe_chunks<R: Recognizer>(
    run: &ChunkRun<'_>,
    store: &mut dyn CheckpointStore,
    audio: &mut dyn AudioSource,
    recognizer: &mut R,
    options: &TranscribeOptions,
    progress: &Progress,
    cancel: &CancelFlag,
) -> Result<ChunkOutcome, PipelineError> {
    let identity = json::fingerprint(&run.inputs)?;
    let saved = store.record(run.key)?;
    let (legacy_prefix, mut verified) = read_saved(saved.as_ref(), &identity, run);

    let mut plan: Vec<Span> = legacy_prefix.iter().map(|e| e.chunk.span).collect();
    let from = plan.last().map_or(run.range.start, |s| s.end);
    plan.extend((run.planner)(from).into_iter().filter(|s| !s.is_empty()));

    let mut slots: Vec<Option<Entry>> = Vec::with_capacity(plan.len());
    for (index, span) in plan.iter().enumerate() {
        if let Some(entry) = legacy_prefix.get(index) {
            slots.push(Some(entry.clone()));
            continue;
        }
        slots.push(take_reusable(&mut verified, *span, run.reuse));
    }
    let legacy_count = legacy_prefix.len();
    if legacy_count > 0 {
        tracing::info!(
            key = run.key,
            chunks = legacy_count,
            "keeping finished chunks from Sermon Studio 1"
        );
    }

    let todo: i64 = plan
        .iter()
        .zip(&slots)
        .filter(|(_, slot)| slot.is_none())
        .map(|(span, _)| span.len().as_millis())
        .sum();
    let total: i64 = plan.iter().map(|s| s.len().as_millis()).sum();
    let reused_ms = total - todo;
    let tracker = Tracker::new(progress.clone(), plan.len(), total, todo);
    tracker.report(reused_ms, 0, None);

    let mut recognised = 0;
    let mut done_ms = 0_i64;
    for index in 0..plan.len() {
        if slots[index].is_some() {
            continue;
        }
        if cancel.is_cancelled() {
            return Err(PipelineError::Cancelled);
        }
        let span = plan[index];
        let window = span.window(run.audible);
        let samples = audio.samples(window.start, window.end)?;
        let range = SampleRange {
            start: 0,
            end: samples.len(),
        };
        let in_chunk = tracker.in_chunk(reused_ms + done_ms, span.len().as_millis(), index);
        let heard = recognizer.transcribe(&samples, range, options, cancel, &in_chunk)?;
        if cancel.is_cancelled() {
            return Err(PipelineError::Cancelled);
        }
        let chunk = Chunk {
            span,
            window,
            provenance: Provenance::Verified,
            segments: heard
                .segments
                .into_iter()
                .map(|s| shift(s, window.start))
                .collect(),
        };
        let raw = entry_value(&chunk)?;
        slots[index] = Some(Entry { chunk, raw });
        save(store, run, &identity, &slots)?;
        recognised += 1;
        done_ms += span.len().as_millis();
        tracker.report(reused_ms + done_ms, index + 1, Some(done_ms));
    }
    if recognised == 0 && saved_differs(saved.as_ref(), run, &identity, &slots) {
        // Everything was reused, but from a 1.1.1 record or a record with
        // stale chunks: write the record this build would have written.
        save(store, run, &identity, &slots)?;
    }
    let chunks: Vec<Chunk> = slots.into_iter().flatten().map(|e| e.chunk).collect();
    Ok(ChunkOutcome {
        chunks,
        recognised,
        legacy: legacy_count,
        identity,
    })
}

/// The 1.1.1 chunks that can be kept, and this build's chunks that may be
/// reused, from a saved record.
fn read_saved(
    saved: Option<&Value>,
    identity: &str,
    run: &ChunkRun<'_>,
) -> (Vec<Entry>, Vec<Entry>) {
    let Some(record) = saved else {
        return (Vec::new(), Vec::new());
    };
    let items = record
        .get("chunks")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let ours = record.get("algorithm").and_then(Value::as_str) == Some(ALGORITHM);
    let mut legacy = Vec::new();
    let mut verified = Vec::new();
    if ours && record.get("identity").and_then(Value::as_str) == Some(identity) {
        for raw in items {
            if raw.get("start_ms").is_some() {
                if let Some(entry) = verified_entry(raw) {
                    verified.push(entry);
                }
            } else if verified.is_empty() {
                // The 1.1.1 chunks this build kept, at the front.
                let index = legacy.len();
                match run
                    .legacy
                    .and_then(|l| legacy_entry(raw, index, &l, run.range))
                {
                    Some(entry) => legacy.push(entry),
                    None => break,
                }
            }
        }
    } else if !ours
        && record.get("status").and_then(Value::as_str) == Some(COMPLETED)
        && let Some(geometry) = run.legacy
    {
        // A 1.1.1 record: its identity hashes 1.1.1's engine settings, which
        // this build cannot reproduce, so the geometry and digests are
        // checked instead. A damaged chunk ends what is kept, as in 1.1.1.
        for (index, raw) in items.iter().enumerate() {
            match legacy_entry(raw, index, &geometry, run.range) {
                Some(entry) => legacy.push(entry),
                None => break,
            }
        }
    }
    (legacy, verified)
}

fn take_reusable(saved: &mut Vec<Entry>, span: Span, reuse: Reuse) -> Option<Entry> {
    let position = saved.iter().position(|e| match reuse {
        Reuse::Exact => e.chunk.span == span,
        Reuse::Within(slack) => {
            let mid = midpoint(span.start, span.end);
            e.chunk.window.start.saturating_sub(slack) <= span.start
                && span.end <= e.chunk.window.end.saturating_add(slack)
                && (2 * e.chunk.span.start.as_millis()..2 * e.chunk.span.end.as_millis())
                    .contains(&mid)
        }
    })?;
    let mut entry = saved.remove(position);
    if entry.chunk.span != span {
        entry.chunk.span = span;
        if let Ok(raw) = entry_value(&entry.chunk) {
            entry.raw = raw;
        }
    }
    Some(entry)
}

fn record_value(run: &ChunkRun<'_>, identity: &str, slots: &[Option<Entry>]) -> Value {
    let mut record = Object::new();
    record.insert("status", COMPLETED);
    record.insert("identity", identity);
    record.insert("input_fingerprint", identity);
    record.insert("algorithm", ALGORITHM);
    record.insert("inputs", run.inputs.clone());
    record.insert(
        "chunks",
        Value::Array(slots.iter().flatten().map(|e| e.raw.clone()).collect()),
    );
    Value::Object(record)
}

fn saved_differs(
    saved: Option<&Value>,
    run: &ChunkRun<'_>,
    identity: &str,
    slots: &[Option<Entry>],
) -> bool {
    saved != Some(&record_value(run, identity, slots))
}

fn save(
    store: &mut dyn CheckpointStore,
    run: &ChunkRun<'_>,
    identity: &str,
    slots: &[Option<Entry>],
) -> Result<(), PipelineError> {
    store.save(run.key, &record_value(run, identity, slots))
}

fn shift(segment: Segment, by: Millis) -> Segment {
    Segment {
        start: segment.start.saturating_add(by),
        end: segment.end.saturating_add(by),
        text: segment.text,
        words: segment
            .words
            .into_iter()
            .map(|w| Word {
                start: w.start.saturating_add(by),
                end: w.end.saturating_add(by),
                ..w
            })
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------

/// Turns chunk progress into [`crate::stages::ProgressReport`]s with a
/// time-remaining estimate.
struct Tracker {
    progress: Progress,
    chunks: usize,
    total_ms: i64,
    todo_ms: i64,
    started: Instant,
}

impl Tracker {
    fn new(progress: Progress, chunks: usize, total_ms: i64, todo_ms: i64) -> Arc<Self> {
        Arc::new(Self {
            progress,
            chunks,
            total_ms,
            todo_ms,
            started: Instant::now(),
        })
    }

    /// `covered_ms` of the whole is done; `recognised_ms` of it was
    /// recognised in this run.
    fn report(&self, covered_ms: i64, chunk: usize, recognised_ms: Option<i64>) {
        #[allow(clippy::cast_precision_loss)]
        let fraction = if self.total_ms > 0 {
            (covered_ms as f64 / self.total_ms as f64).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let eta = recognised_ms.and_then(|done| {
            crate::stages::estimate_remaining(self.started.elapsed(), done, self.todo_ms)
        });
        (self.progress)(&crate::stages::ProgressReport {
            fraction,
            chunk,
            chunks: self.chunks,
            eta,
        });
    }

    /// A progress callback for the recognizer, for the chunk at `index`
    /// that is `chunk_ms` long, starting when `covered_ms` were done.
    fn in_chunk(
        self: &Arc<Self>,
        covered_ms: i64,
        chunk_ms: i64,
        index: usize,
    ) -> ss_speech::Progress {
        let this = Arc::clone(self);
        let reused = this.total_ms - this.todo_ms;
        let last = Arc::new(AtomicU32::new(0));
        Arc::new(move |fraction: f32| {
            let fraction = fraction.clamp(0.0, 1.0);
            // Only report when it moves by a whole per cent.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let percent = (fraction * 100.0) as u32;
            if last.swap(percent, Ordering::Relaxed) == percent {
                return;
            }
            #[allow(clippy::cast_possible_truncation)]
            let within = (f64::from(fraction) * chunk_ms as f64) as i64;
            let covered = covered_ms + within;
            this.report(covered, index, Some(covered - reused));
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(ms: i64) -> Millis {
        Millis::from_millis(ms)
    }

    fn word(start: i64, end: i64, text: &str) -> Word {
        Word {
            start: t(start),
            end: t(end),
            text: text.to_owned(),
            probability: 1.0,
        }
    }

    fn segment(words: Vec<Word>) -> Segment {
        Segment {
            start: words[0].start,
            end: words[words.len() - 1].end,
            text: words.iter().map(|w| w.text.as_str()).collect(),
            words,
        }
    }

    #[test]
    fn legacy_geometry_is_300_seconds() {
        assert_eq!(
            legacy_geometry(1223.6),
            vec![
                (0.0, 300.0),
                (300.0, 600.0),
                (600.0, 900.0),
                (900.0, 1200.0),
                (1200.0, 1223.6)
            ]
        );
        assert_eq!(legacy_geometry(600.0).len(), 2);
        assert_eq!(legacy_geometry(5.0), vec![(0.0, 5.0)]);
    }

    #[test]
    fn plans_end_in_the_quietest_place() {
        // Loud everywhere except a quiet half second at 290.0 to 290.5 s.
        let mut peaks = vec![0.5_f32; 10 * 700];
        for p in &mut peaks[2900..2905] {
            *p = 0.0;
        }
        let spans = plan_at_silences(t(0), t(700_000), &peaks);
        assert_eq!(spans[0], Span::new(t(0), t(290_250)));
        assert_eq!(spans.last().unwrap().end, t(700_000));
        for pair in spans.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }
        // Without peaks: five minutes each, and the rest in the last one.
        let flat = plan_at_silences(t(0), t(620_000), &[]);
        assert_eq!(
            flat,
            vec![
                Span::new(t(0), t(300_000)),
                Span::new(t(300_000), t(620_000))
            ]
        );
        assert_eq!(plan_at_silences(t(0), t(4_000), &[]).len(), 1);
        assert!(plan_at_silences(t(5), t(5), &[]).is_empty());
    }

    #[test]
    fn the_join_is_in_the_longest_pause_and_keeps_real_repeats() {
        let boundary = 300_000;
        // Both chunks heard "amen amen" either side of a long pause.
        let earlier = Chunk {
            span: Span::new(t(0), t(boundary)),
            window: Span::new(t(0), t(boundary + 5_000)),
            provenance: Provenance::Verified,
            segments: vec![segment(vec![
                word(297_000, 297_400, " amen"),
                word(297_500, 297_900, " amen"),
                word(301_500, 301_900, " amen"),
                word(302_000, 302_400, " again"),
            ])],
        };
        let later = Chunk {
            span: Span::new(t(boundary), t(600_000)),
            window: Span::new(t(boundary - 5_000), t(600_000)),
            provenance: Provenance::Verified,
            segments: vec![segment(vec![
                // A partial word at the very edge of the window.
                word(295_000, 295_100, " men"),
                word(297_020, 297_420, " amen"),
                word(297_520, 297_920, " amen"),
                word(301_480, 301_880, " amen"),
                word(301_990, 302_390, " again"),
                word(303_000, 303_400, " then"),
            ])],
        };
        let out = join(&[earlier, later]);
        let words: Vec<&str> = out
            .iter()
            .flat_map(|s| s.words.iter().map(|w| w.text.as_str()))
            .collect();
        assert_eq!(words, [" amen", " amen", " amen", " again", " then"]);
        assert_eq!(out[1].text, " amen again then");
    }

    #[test]
    fn service_words_are_read_from_the_receipt_with_their_times() {
        let chunk = Chunk {
            span: Span::new(t(0), t(10_000)),
            window: Span::new(t(0), t(10_000)),
            provenance: Provenance::Verified,
            segments: vec![segment(vec![
                word(1_000, 1_400, " Grace"),
                word(1_500, 2_300, " abounds."),
            ])],
        };
        let mut record = Object::new();
        record.insert("chunks", Value::Array(vec![entry_value(&chunk).unwrap()]));
        let words = service_words(&Value::Object(record), t(10_000));
        assert_eq!(
            words,
            [
                word(1_000, 1_400, " Grace"),
                word(1_500, 2_300, " abounds.")
            ]
        );

        // A 1.1.1 chunk: lines in seconds, no word times.
        let segments =
            json::parse(r#"[{"start": 1.0, "end": 2.3, "text": " Grace abounds."}]"#).unwrap();
        let mut old = Object::new();
        old.insert("start", 0.0);
        old.insert("end", 10.0);
        old.insert("digest", json::fingerprint(&segments).unwrap());
        old.insert("segments", segments);
        let mut legacy = Object::new();
        legacy.insert("chunks", Value::Array(vec![Value::Object(old)]));
        let legacy = Value::Object(legacy);
        assert_eq!(
            saved_chunks(&legacy, t(0), Span::new(t(0), t(10_000))).len(),
            1
        );
        assert!(service_words(&legacy, t(10_000)).is_empty());
        assert!(service_words(&Value::Null, t(10_000)).is_empty());
    }

    #[test]
    fn legacy_chunks_fold_as_1_1_1_and_hand_on_after_their_last_line() {
        let line = |s: i64, e: i64, text: &str| Segment {
            start: t(s),
            end: t(e),
            text: text.to_owned(),
            words: vec![],
        };
        let first = Chunk {
            span: Span::new(t(0), t(300_000)),
            window: Span::new(t(0), t(305_000)),
            provenance: Provenance::Legacy,
            segments: vec![line(296_000, 302_000, " We will wait")],
        };
        let second = Chunk {
            span: Span::new(t(300_000), t(600_000)),
            window: Span::new(t(295_000), t(605_000)),
            provenance: Provenance::Legacy,
            segments: vec![line(301_000, 304_000, " WAIT upon the Lord")],
        };
        let out = join(&[first.clone(), second]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, " We will wait upon the Lord");
        assert_eq!(out[0].end, t(304_000));

        // A chunk of this build after a 1.1.1 one keeps only words after
        // the 1.1.1 chunk's last line.
        let third = Chunk {
            span: Span::new(t(300_000), t(600_000)),
            window: Span::new(t(295_000), t(600_000)),
            provenance: Provenance::Verified,
            segments: vec![segment(vec![
                word(299_000, 299_500, " will"),
                word(301_000, 301_500, " wait"),
                word(302_500, 303_000, " upon"),
            ])],
        };
        let out = join(&[first, third]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].text, " upon");
    }
}
