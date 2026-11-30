//! The processing stages after the working audio: recognising the service
//! once, proposing boundaries, and the sermon transcript.
//!
//! - [`transcribe_service`] recognises the whole service once, in durable
//!   chunks with word times ([`crate::chunks`]), and writes
//!   `service_timestamps.txt` and the `service/transcript` receipt.
//! - [`propose_boundaries`] runs [`crate::detector::propose`] against the
//!   one authoritative length, the working audio's
//!   (`ss_media::WorkingAudio::duration`), and writes `service/proposals`.
//! - [`sermon_transcript`] makes a sermon's transcript from the service's
//!   words inside its approved bounds. Nothing is recognised again where
//!   the service has word times. Where it has none (a service recognised
//!   by 1.1.1), the sermon is recognised in chunks, and a later change of
//!   bounds recognises again only the chunks whose bounds moved by more
//!   than [`REUSE_THRESHOLD`]. Text a person edited is never replaced.
//! - [`sermon_merge`] brings a sermon's text up to date when its bounds
//!   move after it was written: every line is kept, and only audio the
//!   sermon never had lines for is heard (never, when the new bounds are
//!   inside what it holds). The store hides the lines now outside.
//!
//! Receipts keep 1.1.1's shape and key names (`core/pipeline.py`), so a
//! project folder stays readable by 1.1.1. Progress goes only to the
//! [`Progress`] callback, never to the store or the change log.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ss_core::Millis;
use ss_core::json::{self, JsonError, Object, Value};
use ss_media::decode::{Artifact, PEAKS_ALGORITHM, REVIEW_AUDIO_ALGORITHM};
use ss_media::{Cancel, Ffmpeg, MediaError, WorkingAudio};
use ss_speech::models::PinnedModel;
use ss_speech::{CancelFlag, Recognizer, SAMPLE_RATE, Segment, SpeechError, TranscribeOptions};

use crate::checkpoints::{
    CheckpointStore, artifact_receipt, first_artifact_sha256, stage_record, stage_valid,
};
use crate::chunks::{
    self, ALGORITHM, CHUNK, ChunkRun, LegacyChunks, OVERLAP, Reuse, SILENCE_SEARCH, Span,
};
use crate::detector::{MAX_CANDIDATES, Proposal, TextSegment, propose};
use crate::pytext;

/// Receipt keys, as 1.1.1 names them.
pub mod keys {
    pub const SERVICE_AUDIO: &str = "service/audio";
    pub const SERVICE_WAVEFORM: &str = "service/waveform";
    pub const SERVICE_CHUNKS: &str = "service/chunks";
    pub const SERVICE_TRANSCRIPT: &str = "service/transcript";
    pub const SERVICE_PROPOSALS: &str = "service/proposals";

    /// `cut_1/chunks` and so on.
    #[must_use]
    pub fn cut(cut: &str, stage: &str) -> String {
        format!("{cut}/{stage}")
    }
}

/// 1.1.1's file of the service's lines.
pub const SERVICE_TRANSCRIPT_FILE: &str = "service_timestamps.txt";
/// 1.1.1's receipt id for proposals (`core/pipeline.py:189`).
pub const PROPOSALS_ALGORITHM: &str = "boundary-cues-v1";
/// The receipt id for a sermon made from the service's words.
pub const SERMON_SLICE_ALGORITHM: &str = "sermon-slice-v1";
/// The receipt id for a sermon recognised on its own, in chunks.
pub const SERMON_CHUNKS_ALGORITHM: &str = "sermon-chunks-v1";
/// 1.1.1's recognition receipt id (`core/checkpoints.py:118`).
pub const LEGACY_RECOGNITION_ALGORITHM: &str = "recognition-v1";
/// How far a sermon chunk's bounds may move outside what it heard before
/// it is recognised again.
pub const REUSE_THRESHOLD: Millis = Millis::from_millis(1_000);
/// The shortest sermon chunk; a shorter piece joins its neighbour.
pub const MIN_SERMON_CHUNK: Millis = Millis::from_millis(60_000);

/// Why a stage stopped. Messages are for volunteers.
#[derive(Debug, thiserror::Error)]
pub enum PipelineError {
    #[error("Stopped.")]
    Cancelled,
    #[error(
        "This section has edited text for other boundaries. Save a new section for the new boundaries; the edited text is kept."
    )]
    EditedTextOtherBounds,
    #[error("A file the step made is not inside the project folder.")]
    OutsideProject,
    #[error("The service has not been recognised yet.")]
    ServiceNotRecognised,
    #[error("The sermon boundaries are not inside the recording.")]
    BoundsOutside,
    #[error(transparent)]
    Media(#[from] MediaError),
    #[error(transparent)]
    Speech(SpeechError),
    #[error(transparent)]
    Json(#[from] JsonError),
    #[error("A file could not be saved ({0}).")]
    Write(#[from] ss_core::atomic::WriteError),
    #[error("The library could not be read or saved: {0}")]
    Store(String),
}

impl PipelineError {
    /// A store error, by its message.
    pub fn store(error: impl std::fmt::Display) -> Self {
        Self::Store(error.to_string())
    }
}

impl From<SpeechError> for PipelineError {
    fn from(error: SpeechError) -> Self {
        match error {
            SpeechError::Cancelled => Self::Cancelled,
            other => Self::Speech(other),
        }
    }
}

// ---------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------

/// How far a recognition stage has got.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgressReport {
    /// Of the whole stage, 0 to 1, counting reused chunks as done.
    pub fraction: f64,
    /// Chunks finished, of [`ProgressReport::chunks`].
    pub chunk: usize,
    pub chunks: usize,
    /// About how long the rest will take, once there is enough to judge.
    pub eta: Option<Duration>,
}

/// Where progress goes. Called on the recognition thread: it must be quick.
pub type Progress = Arc<dyn Fn(&ProgressReport) + Send + Sync>;

/// A [`Progress`] that ignores every report.
#[must_use]
pub fn no_progress() -> Progress {
    Arc::new(|_| {})
}

/// Audio recognised before an estimate is given: 10 s.
const ESTIMATE_AFTER_MS: i64 = 10_000;

/// Time left, from the speed so far: `done_ms` of `todo_ms` of audio were
/// recognised in `elapsed`. `None` until [`ESTIMATE_AFTER_MS`] are done.
#[must_use]
pub fn estimate_remaining(elapsed: Duration, done_ms: i64, todo_ms: i64) -> Option<Duration> {
    if done_ms < ESTIMATE_AFTER_MS.min(todo_ms.max(1)) || done_ms <= 0 {
        return None;
    }
    let left = (todo_ms - done_ms).max(0);
    #[allow(clippy::cast_precision_loss)]
    let ratio = left as f64 / done_ms as f64;
    Some(elapsed.mul_f64(ratio))
}

// ---------------------------------------------------------------------------
// Audio
// ---------------------------------------------------------------------------

/// The working audio (16 kHz mono), read one chunk at a time so a long
/// service is never held in memory at once.
pub trait AudioSource {
    /// The samples from `start` to `end`.
    ///
    /// # Errors
    ///
    /// The audio could not be read.
    fn samples(&mut self, start: Millis, end: Millis) -> Result<Vec<f32>, PipelineError>;
}

fn sample_at(t: Millis) -> u64 {
    u64::try_from(t.as_millis()).unwrap_or(0) * u64::from(SAMPLE_RATE / 1000)
}

/// Audio already in memory.
#[derive(Debug, Clone, Default)]
pub struct MemoryAudio(pub Vec<f32>);

impl AudioSource for MemoryAudio {
    fn samples(&mut self, start: Millis, end: Millis) -> Result<Vec<f32>, PipelineError> {
        let to = |t: Millis| {
            usize::try_from(sample_at(t))
                .unwrap_or(usize::MAX)
                .min(self.0.len())
        };
        let (a, b) = (to(start), to(end));
        Ok(self.0.get(a..b.max(a)).unwrap_or(&[]).to_vec())
    }
}

/// `full_service.mp3`, decoded by the bundled FFmpeg one chunk at a time.
#[derive(Debug)]
pub struct WorkingAudioFile<'a> {
    pub ffmpeg: &'a Ffmpeg,
    pub path: PathBuf,
    pub cancel: Cancel,
}

impl AudioSource for WorkingAudioFile<'_> {
    fn samples(&mut self, start: Millis, end: Millis) -> Result<Vec<f32>, PipelineError> {
        Ok(self.ffmpeg.decode_samples(
            &self.path,
            sample_at(start)..sample_at(end),
            &self.cancel,
        )?)
    }
}

// ---------------------------------------------------------------------------
// Inputs
// ---------------------------------------------------------------------------

/// A project folder and its original recording, which is never written.
#[derive(Debug, Clone)]
pub struct ProjectFiles {
    pub folder: PathBuf,
    pub source: PathBuf,
}

/// The working audio, as `ss_media` made it.
#[derive(Debug, Clone)]
pub struct ServiceAudio {
    /// SHA-256 of `full_service.mp3`.
    pub sha256: String,
    /// The one authoritative length: the working audio's sample count.
    pub duration: Millis,
    /// Peaks at 10 a second, for cutting chunks at silences.
    pub peaks: Vec<f32>,
}

impl ServiceAudio {
    /// What later stages need from the working audio: its SHA-256, its
    /// length from its sample count, and its peaks.
    #[must_use]
    pub fn from_working(working: &WorkingAudio) -> Self {
        Self {
            sha256: working.audio.sha256.clone(),
            duration: working.duration(),
            peaks: working.peaks.legacy().to_vec(),
        }
    }
}

/// The `service/audio` and `service/waveform` receipts for working audio
/// `ss_media` just made (1.1.1 `core/pipeline.py:255-312`).
/// `source_identity` is the project's 1.1.1 `source_identity`
/// (`{path, size, mtime_ns}`).
///
/// # Errors
///
/// A file is outside the project folder, or the store could not be written.
pub fn record_working_audio(
    store: &mut dyn CheckpointStore,
    files: &ProjectFiles,
    working: &WorkingAudio,
    source_identity: &Value,
) -> Result<(), PipelineError> {
    let mut audio_inputs = Object::new();
    audio_inputs.insert("algorithm", REVIEW_AUDIO_ALGORITHM);
    audio_inputs.insert("source_identity", source_identity.clone());
    audio_inputs.insert("source_sha256", working.source.sha256.as_str());
    let audio = known_artifact(files, &working.audio)?;
    let record = stage_record(&Value::Object(audio_inputs), vec![audio], None, false)?;
    store.save(keys::SERVICE_AUDIO, &record)?;

    let mut peaks_inputs = Object::new();
    peaks_inputs.insert("algorithm", PEAKS_ALGORITHM);
    peaks_inputs.insert("audio_sha256", working.audio.sha256.as_str());
    let peaks = known_artifact(files, &working.peaks_file)?;
    let record = stage_record(&Value::Object(peaks_inputs), vec![peaks], None, false)?;
    store.save(keys::SERVICE_WAVEFORM, &record)
}

/// The receipt of a file whose size and SHA-256 are already known.
fn known_artifact(files: &ProjectFiles, artifact: &Artifact) -> Result<Value, PipelineError> {
    crate::checkpoints::guard_output(&artifact.path, &files.source)?;
    let relative = crate::checkpoints::relative_inside(&files.folder, &artifact.path)
        .ok_or(PipelineError::OutsideProject)?;
    let identity = ss_media::hash::identity(&artifact.path)?;
    let mut receipt = Object::new();
    receipt.insert("path", relative);
    receipt.insert("size", artifact.size);
    receipt.insert("mtime_ns", identity.mtime_ns);
    receipt.insert("sha256", artifact.sha256.as_str());
    Ok(Value::Object(receipt))
}

/// Whether the working audio on disk is the one the receipts describe,
/// made from an original with `source_sha256`: then it is not made again.
///
/// # Errors
///
/// The store could not be read.
pub fn working_audio_valid(
    store: &dyn CheckpointStore,
    files: &ProjectFiles,
    source_sha256: &str,
) -> Result<bool, PipelineError> {
    let cancel = Cancel::new();
    let audio = store.record(keys::SERVICE_AUDIO)?;
    let made_from = audio
        .as_ref()
        .and_then(|r| r.get("inputs"))
        .and_then(|i| i.get("source_sha256"))
        .and_then(Value::as_str);
    if made_from != Some(source_sha256)
        || !stage_valid(audio.as_ref(), &files.folder, None, None, true, &cancel)?
    {
        return Ok(false);
    }
    let Some(audio_sha) = audio.as_ref().and_then(first_artifact_sha256) else {
        return Ok(false);
    };
    let waveform = store.record(keys::SERVICE_WAVEFORM)?;
    let mut inputs = Object::new();
    inputs.insert("algorithm", PEAKS_ALGORITHM);
    inputs.insert("audio_sha256", audio_sha);
    Ok(stage_valid(
        waveform.as_ref(),
        &files.folder,
        Some(&Value::Object(inputs)),
        None,
        true,
        &cancel,
    )?)
}

/// A loaded recognizer, its settings, and what identifies them in receipts.
pub struct Recognition<'a, R: Recognizer> {
    pub recognizer: &'a mut R,
    pub options: &'a TranscribeOptions,
    /// See [`recognition_inputs`].
    pub inputs: Value,
}

impl<R: Recognizer> std::fmt::Debug for Recognition<'_, R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recognition")
            .field("options", self.options)
            .finish_non_exhaustive()
    }
}

/// What identifies recognition in a receipt: the pinned model (its id and
/// SHA-256) and the settings that change the words. The device and thread
/// count are left out: they change speed, not words, and a fall-back from
/// the graphics card must not undo finished chunks.
#[must_use]
pub fn recognition_inputs(model: &PinnedModel, options: &TranscribeOptions) -> Value {
    let mut settings = Object::new();
    settings.insert("language", options.language.as_str());
    settings.insert("beam_size", u64::from(options.beam_size));
    settings.insert(
        "initial_prompt",
        options
            .initial_prompt
            .as_deref()
            .map_or(Value::Null, Value::from),
    );
    settings.insert("carry_context", options.carry_context);
    let mut model_value = Object::new();
    model_value.insert("id", model.id);
    model_value.insert("sha256", model.sha256);
    let mut out = Object::new();
    out.insert("algorithm", "recognition-whisper-v1");
    out.insert("engine", "whisper.cpp");
    out.insert("model", Value::Object(model_value));
    out.insert("settings", Value::Object(settings));
    Value::Object(out)
}

/// A line in 1.1.1's shape, `{start, end, text}` in seconds.
#[must_use]
pub fn segment_dict(segment: &Segment) -> Value {
    let mut o = Object::new();
    o.insert("start", segment.start.as_secs_f64());
    o.insert("end", segment.end.as_secs_f64());
    o.insert("text", segment.text.as_str());
    Value::Object(o)
}

fn segment_dicts(segments: &[Segment]) -> Value {
    Value::Array(segments.iter().map(segment_dict).collect())
}

// ---------------------------------------------------------------------------
// Service
// ---------------------------------------------------------------------------

/// The service's lines, with word times where this build recognised them.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceTranscript {
    pub segments: Vec<Segment>,
    /// Chunks recognised in this run.
    pub recognised: usize,
    /// Finished 1.1.1 chunks kept.
    pub legacy_chunks: usize,
    /// The whole transcript was already done.
    pub reused: bool,
}

/// The `service/chunks` run for this audio and recognizer.
fn service_run<'a>(
    audio: &'a ServiceAudio,
    recognition: &Value,
    planner: &'a dyn Fn(Millis) -> Vec<Span>,
    legacy_ok: bool,
) -> ChunkRun<'a> {
    let mut inputs = Object::new();
    inputs.insert("algorithm", ALGORITHM);
    inputs.insert("audio", audio.sha256.as_str());
    inputs.insert("duration_ms", audio.duration.as_millis());
    inputs.insert("recognition", recognition.clone());
    inputs.insert("chunk_ms", CHUNK.as_millis());
    inputs.insert("overlap_ms", OVERLAP.as_millis());
    inputs.insert("silence_search_ms", SILENCE_SEARCH.as_millis());
    #[allow(clippy::cast_precision_loss)]
    let seconds = (sample_at(audio.duration) as f64) / f64::from(SAMPLE_RATE);
    ChunkRun {
        key: keys::SERVICE_CHUNKS,
        inputs: Value::Object(inputs),
        range: Span::new(Millis::ZERO, audio.duration),
        audible: Span::new(Millis::ZERO, audio.duration),
        planner,
        legacy: legacy_ok.then_some(LegacyChunks {
            origin: Millis::ZERO,
            duration_seconds: seconds,
        }),
        reuse: Reuse::Exact,
    }
}

/// Whether finished work recorded against `full_service.mp3` was made
/// from this working audio: the `service/audio` receipt names it.
fn audio_receipt_matches(
    store: &dyn CheckpointStore,
    audio: &ServiceAudio,
) -> Result<bool, PipelineError> {
    Ok(store
        .record(keys::SERVICE_AUDIO)?
        .as_ref()
        .and_then(first_artifact_sha256)
        == Some(audio.sha256.as_str()))
}

/// Whether a finished `service/transcript` can stand: made from this
/// audio, with the lines the project holds. A 1.1.1 receipt is accepted
/// whatever its engine settings, because this build cannot make them
/// again: old projects keep their recognised text.
fn service_transcript_reusable(
    record: Option<&Value>,
    files: &ProjectFiles,
    inputs: &Value,
    audio: &ServiceAudio,
    data: &Value,
) -> Result<bool, PipelineError> {
    let Some(record) = record else {
        return Ok(false);
    };
    let cancel = Cancel::new();
    let legacy_engine = record
        .get("inputs")
        .and_then(|i| i.get("recognition"))
        .is_none_or(|r| {
            r.is_null()
                || r.get("algorithm").and_then(Value::as_str) == Some(LEGACY_RECOGNITION_ALGORITHM)
        });
    if legacy_engine {
        let same_audio = record
            .get("inputs")
            .and_then(|i| i.get("audio_sha256"))
            .and_then(Value::as_str)
            == Some(audio.sha256.as_str());
        return Ok(same_audio
            && stage_valid(Some(record), &files.folder, None, Some(data), true, &cancel)?);
    }
    Ok(stage_valid(
        Some(record),
        &files.folder,
        Some(inputs),
        Some(data),
        true,
        &cancel,
    )?)
}

/// Recognise the service once, with word times, in durable chunks.
///
/// `existing` is the service's lines as the project holds them, if its
/// analysis is complete: when its receipt still holds, nothing is done.
/// Finished 1.1.1 chunks are kept when the `service/audio` receipt names
/// this working audio.
///
/// # Errors
///
/// [`PipelineError::Cancelled`], or an audio, recognizer, file or store
/// error. Chunks finished before the error are saved.
#[allow(clippy::too_many_arguments)]
pub fn transcribe_service<R: Recognizer>(
    store: &mut dyn CheckpointStore,
    files: &ProjectFiles,
    audio: &ServiceAudio,
    source: &mut dyn AudioSource,
    recognition: Recognition<'_, R>,
    existing: Option<&[Segment]>,
    progress: &Progress,
    cancel: &CancelFlag,
) -> Result<ServiceTranscript, PipelineError> {
    let mut trans_inputs = Object::new();
    trans_inputs.insert("audio_sha256", audio.sha256.as_str());
    trans_inputs.insert("recognition", recognition.inputs.clone());
    let trans_inputs = Value::Object(trans_inputs);

    if let Some(existing) = existing {
        let record = store.record(keys::SERVICE_TRANSCRIPT)?;
        if service_transcript_reusable(
            record.as_ref(),
            files,
            &trans_inputs,
            audio,
            &segment_dicts(existing),
        )? {
            return Ok(ServiceTranscript {
                segments: existing.to_vec(),
                recognised: 0,
                legacy_chunks: 0,
                reused: true,
            });
        }
    }

    let legacy_ok = audio_receipt_matches(store, audio)?;
    let peaks = audio.peaks.clone();
    let end = audio.duration;
    let planner = move |from: Millis| chunks::plan_at_silences(from, end, &peaks);
    let run = service_run(audio, &recognition.inputs, &planner, legacy_ok);
    let outcome = chunks::transcribe_chunks(
        &run,
        store,
        source,
        recognition.recognizer,
        recognition.options,
        progress,
        cancel,
    )?;
    let segments = chunks::join(&outcome.chunks);

    let path = files.folder.join(SERVICE_TRANSCRIPT_FILE);
    crate::checkpoints::guard_output(&path, &files.source)?;
    ss_core::atomic::atomic_write_text(&path, &service_lines(&segments))?;
    let artifact = artifact_receipt(&files.folder, &path, &files.source, &Cancel::new())?;
    let record = stage_record(
        &trans_inputs,
        vec![artifact],
        Some(&segment_dicts(&segments)),
        false,
    )?;
    store.save(keys::SERVICE_TRANSCRIPT, &record)?;
    Ok(ServiceTranscript {
        segments,
        recognised: outcome.recognised,
        legacy_chunks: outcome.legacy,
        reused: false,
    })
}

/// `service_timestamps.txt`: `[HH:MM:SS] text` for each line.
#[must_use]
pub fn service_lines(segments: &[Segment]) -> String {
    segments
        .iter()
        .map(|s| format!("[{}] {}\n", s.start.timestamp(), pytext::strip(&s.text)))
        .collect()
}

/// Sermon candidates for the service's lines, measured against the working
/// audio's length, and the `service/proposals` receipt.
///
/// # Errors
///
/// A store error.
pub fn propose_boundaries(
    store: &mut dyn CheckpointStore,
    segments: &[Segment],
    duration: Millis,
) -> Result<Vec<Proposal>, PipelineError> {
    let lines: Vec<TextSegment> = segments
        .iter()
        .map(|s| TextSegment::from_millis(s.start, s.end, s.text.as_str()))
        .collect();
    let proposals = propose(&lines, duration.as_secs_f64(), MAX_CANDIDATES);
    let mut inputs = Object::new();
    inputs.insert("algorithm", PROPOSALS_ALGORITHM);
    inputs.insert("segments", json::fingerprint(&segment_dicts(segments))?);
    inputs.insert("duration", duration.as_secs_f64());
    let data = json::to_value(&proposals)?;
    let record = stage_record(&Value::Object(inputs), vec![], Some(&data), false)?;
    store.save(keys::SERVICE_PROPOSALS, &record)?;
    Ok(proposals)
}

// ---------------------------------------------------------------------------
// Sermon
// ---------------------------------------------------------------------------

/// A sermon section and what is known about its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutInput {
    /// `cut_1` and so on.
    pub id: String,
    /// The approved bounds, in the recording's time.
    pub start: Millis,
    pub end: Millis,
    /// A person has edited its text.
    pub human_edited: bool,
    /// The bounds its present text was made for (1.1.1 `audio_bounds`).
    pub text_bounds: Option<(Millis, Millis)>,
}

/// A new sermon transcript.
#[derive(Debug, Clone, PartialEq)]
pub struct SermonTranscript {
    /// Lines and words, in milliseconds from the cut start (as 1.1.1
    /// stores cue times).
    pub segments: Vec<Segment>,
    /// Sermon chunks recognised in this run; 0 when the text is the
    /// service's words.
    pub recognised: usize,
    /// The text is the service's words, with nothing recognised again.
    pub sliced: bool,
}

/// What [`sermon_transcript`] did.
#[derive(Debug, Clone, PartialEq)]
pub enum SermonOutcome {
    /// A person edited the text for these bounds: it is kept, untouched.
    Kept,
    /// The text for these bounds, to store as recognised.
    New(SermonTranscript),
}

/// The pieces of `bounds` that the service's chunks cut it into; a piece
/// shorter than [`MIN_SERMON_CHUNK`] joins its neighbour.
fn sermon_pieces(service: &[Span], bounds: Span, from: Millis) -> Vec<Span> {
    let mut edges: Vec<Millis> = service
        .iter()
        .map(|s| s.end)
        .filter(|&e| e > from && e < bounds.end)
        .collect();
    edges.insert(0, from);
    edges.push(bounds.end);
    let mut pieces: Vec<Span> = Vec::new();
    for pair in edges.windows(2) {
        let span = Span::new(pair[0], pair[1]);
        if span.is_empty() {
            continue;
        }
        match pieces.last_mut() {
            Some(last) if last.len() < MIN_SERMON_CHUNK || span.len() < MIN_SERMON_CHUNK => {
                last.end = span.end;
            }
            _ => pieces.push(span),
        }
    }
    pieces
}

/// Lines and words inside `bounds`, by each word's midpoint, moved to
/// count from `bounds.start`.
fn slice(segments: &[Segment], bounds: Span) -> Vec<Segment> {
    let inside = |s: Millis, e: Millis| {
        let mid2 = s.as_millis() + e.as_millis();
        (2 * bounds.start.as_millis()..2 * bounds.end.as_millis()).contains(&mid2)
    };
    let shift = |t: Millis| t.saturating_sub(bounds.start);
    let mut out = Vec::new();
    for segment in segments {
        if segment.words.is_empty() {
            if inside(segment.start, segment.end) {
                out.push(Segment {
                    start: shift(segment.start),
                    end: shift(segment.end),
                    text: segment.text.clone(),
                    words: Vec::new(),
                });
            }
            continue;
        }
        let kept: Vec<_> = segment
            .words
            .iter()
            .filter(|w| inside(w.start, w.end))
            .map(|w| ss_speech::Word {
                start: shift(w.start),
                end: shift(w.end),
                ..w.clone()
            })
            .collect();
        let whole = kept.len() == segment.words.len();
        if let (Some(first), Some(last)) = (kept.first(), kept.last()) {
            out.push(Segment {
                start: if whole {
                    shift(segment.start)
                } else {
                    first.start
                },
                end: if whole { shift(segment.end) } else { last.end },
                text: if whole {
                    segment.text.clone()
                } else {
                    kept.iter().map(|w| w.text.as_str()).collect()
                },
                words: kept,
            });
        }
    }
    out
}

fn bounds_of(record: &Value) -> Option<(Millis, Millis)> {
    let inputs = record.get("inputs")?;
    let at = |k: &str| Millis::from_secs_f64(inputs.get(k)?.as_f64()?).ok();
    Some((at("start")?, at("end")?))
}

/// The sermon transcript for `cut`'s approved bounds.
///
/// Text a person edited is kept when its bounds are unchanged
/// ([`SermonOutcome::Kept`]) and never replaced:
/// [`PipelineError::EditedTextOtherBounds`] if the bounds moved. Otherwise
/// the transcript is the service's words inside the bounds; where the
/// service has no word times, the sermon is recognised in chunks
/// (`<cut>/chunks`), and finished 1.1.1 sermon chunks are kept while the
/// bounds are the ones they were made for.
///
/// # Errors
///
/// As above, [`PipelineError::ServiceNotRecognised`],
/// [`PipelineError::BoundsOutside`], or an audio, recognizer or store
/// error.
#[allow(clippy::too_many_arguments)]
pub fn sermon_transcript<R: Recognizer>(
    store: &mut dyn CheckpointStore,
    cut: &CutInput,
    audio: &ServiceAudio,
    source: &mut dyn AudioSource,
    recognition: Recognition<'_, R>,
    progress: &Progress,
    cancel: &CancelFlag,
) -> Result<SermonOutcome, PipelineError> {
    let bounds = Span::new(cut.start, cut.end);
    if bounds.is_empty() || cut.end > audio.duration {
        return Err(PipelineError::BoundsOutside);
    }
    let trans_key = keys::cut(&cut.id, "transcript");
    let previous = store.record(&trans_key)?;
    if cut.human_edited {
        let same = previous.as_ref().and_then(bounds_of) == Some((cut.start, cut.end))
            || cut.text_bounds == Some((cut.start, cut.end));
        return if same {
            Ok(SermonOutcome::Kept)
        } else {
            Err(PipelineError::EditedTextOtherBounds)
        };
    }
    let legacy = cut.text_bounds == Some((cut.start, cut.end));
    let heard = words_for(
        store,
        &cut.id,
        bounds,
        legacy,
        audio,
        source,
        recognition,
        progress,
        cancel,
    )?;
    let mut inputs = heard.inputs;
    inputs.insert("start", cut.start.as_secs_f64());
    inputs.insert("end", cut.end.as_secs_f64());
    let segments = slice(&heard.joined, bounds);
    let data = segment_dicts(&segments);
    let record = stage_record(&Value::Object(inputs), vec![], Some(&data), false)?;
    store.save(&trans_key, &record)?;
    Ok(SermonOutcome::New(SermonTranscript {
        segments,
        recognised: heard.recognised,
        sliced: heard.sliced,
    }))
}

/// The service's words over a range, joined into lines, with the receipt
/// inputs that say where they came from.
struct Heard {
    /// Lines in the recording's time.
    joined: Vec<Segment>,
    inputs: Object,
    recognised: usize,
    sliced: bool,
}

/// The words heard over `range`: the service's own words where it has
/// word times; otherwise `<cut>/chunks`, recognised again only for chunks
/// whose bounds moved by more than [`REUSE_THRESHOLD`]. With `legacy`,
/// finished 1.1.1 sermon chunks for `range` are kept.
#[allow(clippy::too_many_arguments)]
fn words_for<R: Recognizer>(
    store: &mut dyn CheckpointStore,
    cut_id: &str,
    range: Span,
    legacy: bool,
    audio: &ServiceAudio,
    source: &mut dyn AudioSource,
    recognition: Recognition<'_, R>,
    progress: &Progress,
    cancel: &CancelFlag,
) -> Result<Heard, PipelineError> {
    let service_record = store
        .record(keys::SERVICE_CHUNKS)?
        .ok_or(PipelineError::ServiceNotRecognised)?;
    let full = Span::new(Millis::ZERO, audio.duration);
    let service = chunks::saved_chunks(&service_record, Millis::ZERO, full);
    if service.last().is_none_or(|c| c.span.end < audio.duration) {
        return Err(PipelineError::ServiceNotRecognised);
    }
    // This build's service words are only used for the audio they were
    // recognised from.
    let ours = service_record.get("algorithm").and_then(Value::as_str) == Some(ALGORITHM);
    let same_audio = service_record
        .get("inputs")
        .and_then(|i| i.get("audio"))
        .and_then(Value::as_str)
        == Some(audio.sha256.as_str());
    if ours && !same_audio {
        return Err(PipelineError::ServiceNotRecognised);
    }
    let has_words = service
        .iter()
        .filter(|c| c.span.end > range.start && c.span.start < range.end)
        .all(|c| c.provenance == chunks::Provenance::Verified);

    let mut inputs = Object::new();
    if has_words {
        inputs.insert("algorithm", SERMON_SLICE_ALGORITHM);
        inputs.insert(
            "service_chunks",
            service_record
                .get("identity")
                .cloned()
                .unwrap_or(Value::Null),
        );
        return Ok(Heard {
            joined: chunks::join(&service),
            inputs,
            recognised: 0,
            sliced: true,
        });
    }
    inputs.insert("algorithm", SERMON_CHUNKS_ALGORITHM);
    inputs.insert("audio_sha256", audio.sha256.as_str());
    inputs.insert("recognition", recognition.inputs.clone());
    let mut chunk_inputs = Object::new();
    chunk_inputs.insert("algorithm", ALGORITHM);
    chunk_inputs.insert("audio", audio.sha256.as_str());
    chunk_inputs.insert("recognition", recognition.inputs.clone());
    chunk_inputs.insert("overlap_ms", OVERLAP.as_millis());
    let spans: Vec<Span> = service.iter().map(|c| c.span).collect();
    let planner = move |from: Millis| sermon_pieces(&spans, range, from);
    #[allow(clippy::cast_precision_loss)]
    let seconds = sample_at(range.len()) as f64 / f64::from(SAMPLE_RATE);
    let run = ChunkRun {
        key: &keys::cut(cut_id, "chunks"),
        inputs: Value::Object(chunk_inputs),
        range,
        audible: full,
        planner: &planner,
        legacy: legacy.then_some(LegacyChunks {
            origin: range.start,
            duration_seconds: seconds,
        }),
        reuse: Reuse::Within(REUSE_THRESHOLD),
    };
    let outcome = chunks::transcribe_chunks(
        &run,
        store,
        source,
        recognition.recognizer,
        recognition.options,
        progress,
        cancel,
    )?;
    Ok(Heard {
        joined: chunks::join(&outcome.chunks),
        inputs,
        recognised: outcome.recognised,
        sliced: false,
    })
}

/// The receipt id for a sermon's text brought up to date with new bounds.
pub const SERMON_MERGE_ALGORITHM: &str = "sermon-merge-v1";

/// The stretch a section holds once its bounds are `bounds`, and the
/// pieces of it it has no lines for yet: what is in `bounds` but not in
/// `held`, and, when the two do not meet, the audio between them, so what
/// a section holds is always one stretch.
#[must_use]
pub fn merge_pieces(held: Span, bounds: Span) -> (Span, Vec<Span>) {
    let hull = Span::new(held.start.min(bounds.start), held.end.max(bounds.end));
    let mut pieces = Vec::new();
    if hull.start < held.start {
        pieces.push(Span::new(hull.start, held.start));
    }
    if held.end < hull.end {
        pieces.push(Span::new(held.end, hull.end));
    }
    (hull, pieces)
}

/// A section's text brought up to date with new bounds.
#[derive(Debug, Clone, PartialEq)]
pub struct SermonMerge {
    /// What the section now holds (`MergeText::held`).
    pub held: Span,
    /// New lines for the pieces it had no lines for, in milliseconds from
    /// the new start (before it, for audio before the start).
    pub segments: Vec<Segment>,
    /// Sermon chunks recognised in this run.
    pub recognised: usize,
}

/// New lines for a section whose text was made for other bounds, so its
/// lines can be kept ([`ss_store::Change::MergeCutText`]): only audio the
/// section has never had lines for is heard, and nothing at all when the
/// new bounds are inside what it holds. Text a person edited is never
/// touched, since no existing line changes.
///
/// `recognition` may be `None` when [`merge_pieces`] finds nothing new to
/// hear, so the speech model need not be loaded.
///
/// # Errors
///
/// [`PipelineError::BoundsOutside`], [`PipelineError::ServiceNotRecognised`]
/// (also when there is new audio and no `recognition`), or an audio,
/// recognizer or store error.
#[allow(clippy::too_many_arguments)]
pub fn sermon_merge<R: Recognizer>(
    store: &mut dyn CheckpointStore,
    cut: &CutInput,
    held: Span,
    audio: &ServiceAudio,
    source: &mut dyn AudioSource,
    recognition: Option<Recognition<'_, R>>,
    progress: &Progress,
    cancel: &CancelFlag,
) -> Result<SermonMerge, PipelineError> {
    let bounds = Span::new(cut.start, cut.end);
    if bounds.is_empty() || cut.end > audio.duration {
        return Err(PipelineError::BoundsOutside);
    }
    let (hull, pieces) = merge_pieces(held, bounds);
    let mut inputs = Object::new();
    inputs.insert("algorithm", SERMON_MERGE_ALGORITHM);
    let (segments, recognised) = if pieces.is_empty() {
        (Vec::new(), 0)
    } else {
        let heard = words_for(
            store,
            &cut.id,
            hull,
            false,
            audio,
            source,
            recognition.ok_or(PipelineError::ServiceNotRecognised)?,
            progress,
            cancel,
        )?;
        inputs.insert("heard", Value::Object(heard.inputs));
        let origin = cut.start.as_millis();
        let mut segments = Vec::new();
        for piece in &pieces {
            let shift =
                |t: Millis| Millis::from_millis(t.as_millis() + piece.start.as_millis() - origin);
            segments.extend(slice(&heard.joined, *piece).into_iter().map(|s| {
                Segment {
                    start: shift(s.start),
                    end: shift(s.end),
                    words: s
                        .words
                        .into_iter()
                        .map(|w| ss_speech::Word {
                            start: shift(w.start),
                            end: shift(w.end),
                            ..w
                        })
                        .collect(),
                    text: s.text,
                }
            }));
        }
        (segments, heard.recognised)
    };
    inputs.insert("start", cut.start.as_secs_f64());
    inputs.insert("end", cut.end.as_secs_f64());
    inputs.insert("held_start", hull.start.as_secs_f64());
    inputs.insert("held_end", hull.end.as_secs_f64());
    let record = stage_record(&Value::Object(inputs), vec![], None, false)?;
    store.save(&keys::cut(&cut.id, "transcript"), &record)?;
    Ok(SermonMerge {
        held: hull,
        segments,
        recognised,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(ms: i64) -> Millis {
        Millis::from_millis(ms)
    }

    #[test]
    fn the_estimate_follows_the_speed_so_far() {
        assert_eq!(
            estimate_remaining(Duration::from_secs(10), 5_000, 600_000),
            None
        );
        assert_eq!(
            estimate_remaining(Duration::from_secs(30), 100_000, 600_000),
            Some(Duration::from_secs(150))
        );
        assert_eq!(
            estimate_remaining(Duration::from_secs(30), 600_000, 600_000),
            Some(Duration::ZERO)
        );
        // A short job gets an estimate once it is all done.
        assert_eq!(
            estimate_remaining(Duration::from_secs(1), 4_000, 4_000),
            Some(Duration::ZERO)
        );
    }

    #[test]
    fn sermon_pieces_follow_the_service_chunks() {
        let service = [
            Span::new(t(0), t(300_000)),
            Span::new(t(300_000), t(610_000)),
            Span::new(t(610_000), t(900_000)),
        ];
        let bounds = Span::new(t(250_000), t(880_000));
        assert_eq!(
            sermon_pieces(&service, bounds, bounds.start),
            vec![
                Span::new(t(250_000), t(610_000)),
                Span::new(t(610_000), t(880_000))
            ]
        );
        let bounds = Span::new(t(100_000), t(890_000));
        assert_eq!(
            sermon_pieces(&service, bounds, bounds.start),
            vec![
                Span::new(t(100_000), t(300_000)),
                Span::new(t(300_000), t(610_000)),
                Span::new(t(610_000), t(890_000))
            ]
        );
    }

    #[test]
    fn only_audio_a_section_never_held_is_new() {
        let span = |a: i64, b: i64| Span::new(t(a), t(b));
        let held = span(100_000, 400_000);
        // Inside what it holds: nothing new, and it holds the same.
        assert_eq!(
            merge_pieces(held, span(101_000, 399_000)),
            (held, Vec::new())
        );
        // Out at both ends.
        assert_eq!(
            merge_pieces(held, span(90_000, 410_000)),
            (
                span(90_000, 410_000),
                vec![span(90_000, 100_000), span(400_000, 410_000)]
            )
        );
        // Somewhere else: what lies between is held too, so it stays one stretch.
        assert_eq!(
            merge_pieces(held, span(500_000, 600_000)),
            (span(100_000, 600_000), vec![span(400_000, 600_000)])
        );
    }

    #[test]
    fn memory_audio_is_cut_by_time() {
        let mut audio = MemoryAudio(vec![0.5; 16_000 * 3]);
        assert_eq!(audio.samples(t(1_000), t(2_000)).unwrap().len(), 16_000);
        assert_eq!(audio.samples(t(2_500), t(9_000)).unwrap().len(), 8_000);
        assert!(audio.samples(t(9_000), t(9_500)).unwrap().is_empty());
    }
}
