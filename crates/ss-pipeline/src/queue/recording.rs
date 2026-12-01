//! The job that processes one recording, as far as it can go without a
//! person: the working audio, the service recognised once, the boundary
//! proposals, then the transcript of every sermon whose boundaries are
//! approved.
//!
//! Every step reuses its receipts, so a job that was paused, stopped,
//! closed or killed carries on from the last finished chunk. Results are
//! saved row by row ([`Change::SetServiceLines`], [`Change::SetProposals`],
//! [`Change::SetCutTranscript`]); text a person edited is never replaced.
//! The stage is saved at each step ([`Change::SetJobStage`]); progress
//! only goes to the queue's events.
//!
//! **Where new files go.** A project this build made writes into its own
//! folder. A 1.1.1 project's folder is only read: its new files go to a
//! folder of the same name in this build's output folder
//! ([`Layout::output`], `_2` and so on if taken; beside the 1.1.1 folder
//! when both use the usual output folder), recorded as the project's work
//! folder. 1.1.1's working audio and peaks are copied there, never moved,
//! so its receipts still hold and its finished chunks are not recognised
//! again; when they are missing, the working audio is made again there
//! from the original, which is only read.
//!
//! **What is kept between runs.** A started recording keeps its place in
//! line in the store ([`Change::RequestJob`]) until it finishes, fails or
//! is paused or stopped, so [`to_resume`] finds it at the next start; how
//! to recognise it ([`Change::SetJobChoice`]) is kept for every run.
//!
//! The media and speech parts are traits ([`Media`], [`Speech`]) so the
//! queue can be tested with a scripted recognizer and no FFmpeg.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ss_core::json::{self, Object, Value};
use ss_core::{Millis, Stage};
use ss_media::hash::{CacheError, HashCache, HashKey};
use ss_media::{Ffmpeg, MediaError, Watchdog};
use ss_speech::models::PinnedModel;
use ss_speech::{
    CancelFlag, Device, LoadOptions, ModelCache, Progress as SpeechProgress, Recognizer,
    SampleRange, Segment, SpeechError, TranscribeOptions, Transcript,
};
use ss_store::{
    Change, CutState, Durability, JobChoice, Line, MergeText, NewCut, ProjectRecord, Reader,
    RecognisedCue, RecognisedWord, Store, StoreError,
};

use crate::checkpoints::{CheckpointStore, StoreCheckpoints, first_artifact_sha256};
use crate::chunks::Span;
use crate::detector::Proposal;
use crate::queue::relink::{self, Located};
use crate::queue::{JobCancel, JobContext, JobError, JobProgress, RunError, Runner, StopReason};
use crate::stages::{
    self, AudioSource, CutInput, PipelineError, ProjectFiles, Recognition, SermonOutcome,
    ServiceAudio, WorkingAudioFile, keys,
};

/// The settings key of the usual language, as 1.1.1 keeps it.
pub const LANGUAGE_SETTING: &str = "language";

/// The settings key of the output folder, as 1.1.1 keeps it.
pub const OUTPUT_SETTING: &str = "output_dir";

/// The settings key of the usual speed, kept as 1.1.1's beam width
/// (`beam_size`): 1, 5 or 8.
pub const SPEED_SETTING: &str = "beam_size";

/// How fast or how carefully to recognise, as chosen on import or in the
/// settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Speed {
    Faster,
    #[default]
    Balanced,
    MostAccurate,
}

impl Speed {
    /// The name kept in the store.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Faster => "faster",
            Self::Balanced => "balanced",
            Self::MostAccurate => "mostAccurate",
        }
    }

    /// The speed a stored name means; anything else is [`Speed::Balanced`].
    #[must_use]
    pub fn parse(name: &str) -> Self {
        match name {
            "faster" => Self::Faster,
            "mostAccurate" => Self::MostAccurate,
            _ => Self::Balanced,
        }
    }

    /// Beam search width: one beam (greedy) is fastest; 1.1.1 used 5.
    #[must_use]
    pub fn beam_size(self) -> u8 {
        match self {
            Self::Faster => 1,
            Self::Balanced => 5,
            Self::MostAccurate => 8,
        }
    }

    /// The speed a saved beam width means (the settings' `beam_size`): one
    /// beam is faster, eight or more most accurate, and anything else,
    /// 1.1.1's 5 among them, balanced.
    #[must_use]
    pub fn from_beam_size(beams: Option<i64>) -> Self {
        match beams {
            Some(n) if n <= 1 => Self::Faster,
            Some(n) if n >= 8 => Self::MostAccurate,
            _ => Self::Balanced,
        }
    }
}

/// How to recognise `record`: as chosen for it, or else the usual
/// language at the usual speed from the settings; with its Names and words
/// as the speech-model hint when that is switched on.
///
/// # Errors
///
/// The settings could not be read.
pub fn options_for(reader: &Reader, record: &ProjectRecord) -> Result<TranscribeOptions, JobError> {
    let choice = match &record.choice {
        Some(choice) => choice.clone(),
        None => JobChoice {
            language: reader
                .setting(LANGUAGE_SETTING)
                .map_err(store_error)?
                .as_ref()
                .and_then(Value::as_str)
                .filter(|l| !l.trim().is_empty())
                .unwrap_or("en")
                .to_owned(),
            speed: Speed::from_beam_size(
                reader
                    .setting(SPEED_SETTING)
                    .map_err(store_error)?
                    .as_ref()
                    .and_then(Value::as_i64),
            )
            .as_str()
            .to_owned(),
        },
    };
    // Names and words: with the speech-model hint on, the terms of the
    // sermon's four lists (1.1.1 `core/vocabulary.py`
    // `recognition_options`).
    let vocabulary = reader.vocabulary(&record.id).map_err(store_error)?;
    let initial_prompt = if vocabulary.hints_enabled {
        ss_speech::hints::initial_prompt(vocabulary.terms())
    } else {
        None
    };
    Ok(TranscribeOptions {
        language: choice.language,
        beam_size: Speed::parse(&choice.speed).beam_size(),
        initial_prompt,
        ..TranscribeOptions::default()
    })
}

/// An open library. The app keeps its store with other things it opens,
/// so this is a trait rather than the [`Store`] itself.
pub trait StoreRef: Send + Sync {
    fn store(&self) -> &Store;
}

impl StoreRef for Store {
    fn store(&self) -> &Store {
        self
    }
}

/// Where the library is. The app's library opens in the background and
/// closes before the app ends, so it is asked for on each run.
pub trait StoreSource: Send + Sync + 'static {
    /// The open store.
    ///
    /// # Errors
    ///
    /// The library is not open.
    fn open(&self) -> Result<Arc<dyn StoreRef>, JobError>;
}

impl StoreSource for Arc<Store> {
    fn open(&self) -> Result<Arc<dyn StoreRef>, JobError> {
        Ok(Arc::clone(self) as Arc<dyn StoreRef>)
    }
}

/// Making and reading the working audio.
pub trait Media: Send + Sync + 'static {
    /// The working audio for `files`: found from its receipts when they
    /// still hold (`duration` is the length saved with them), otherwise
    /// made from the original, which is only read, and its receipts saved.
    ///
    /// # Errors
    ///
    /// The audio could not be made.
    #[allow(clippy::too_many_arguments)]
    fn working_audio(
        &self,
        store: &Store,
        checkpoints: &mut dyn CheckpointStore,
        files: &ProjectFiles,
        source: &Located,
        source_identity: &Value,
        duration: Option<Millis>,
        cancel: &JobCancel,
        progress: &dyn Fn(f64),
    ) -> Result<ServiceAudio, PipelineError>;

    /// The working audio's samples, one chunk at a time.
    fn samples<'a>(&'a self, files: &ProjectFiles, cancel: &JobCancel)
    -> Box<dyn AudioSource + 'a>;
}

/// The loaded speech engine.
pub trait Speech: Send + Sync + 'static {
    /// Runs `work` with the engine, loading it first if it is not loaded.
    /// Only one recognition runs at a time.
    ///
    /// # Errors
    ///
    /// The engine could not be loaded, or `work`'s error.
    fn with_recognizer(
        &self,
        work: &mut dyn FnMut(&mut dyn Recognizer) -> Result<(), PipelineError>,
    ) -> Result<(), PipelineError>;
}

/// A recognizer behind a reference, for the stage functions, which take
/// one by type.
struct DynRecognizer<'a>(&'a mut dyn Recognizer);

impl Recognizer for DynRecognizer<'_> {
    fn load(_: &LoadOptions) -> Result<Self, SpeechError> {
        Err(SpeechError::LoadFailed(
            "a borrowed recognizer is not loaded".into(),
        ))
    }

    fn transcribe(
        &mut self,
        audio: &[f32],
        range: SampleRange,
        options: &TranscribeOptions,
        cancel: &CancelFlag,
        progress: &SpeechProgress,
    ) -> Result<Transcript, SpeechError> {
        self.0.transcribe(audio, range, options, cancel, progress)
    }

    fn device(&self) -> &Device {
        self.0.device()
    }

    fn model(&self) -> &'static PinnedModel {
        self.0.model()
    }
}

/// Folders the job uses.
#[derive(Debug, Clone, Default)]
pub struct Layout {
    /// Where a 1.1.1 project's new files go when the settings name no
    /// output folder ([`OUTPUT_SETTING`]).
    pub output: PathBuf,
    /// Further folders to look in for a moved recording.
    pub search: Vec<PathBuf>,
}

/// The [`Runner`] that processes recordings.
pub struct RecordingRunner<M: Media, S: Speech> {
    library: Arc<dyn StoreSource>,
    media: M,
    speech: S,
    layout: Layout,
}

impl<M: Media, S: Speech> std::fmt::Debug for RecordingRunner<M, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordingRunner")
            .field("layout", &self.layout)
            .finish_non_exhaustive()
    }
}

fn store_error(error: impl std::fmt::Display) -> JobError {
    JobError::lasting(format!("The library could not be read or saved: {error}"))
}

fn apply(store: &Store, change: Change) -> Result<(), JobError> {
    store
        .apply(vec![change], Durability::Normal)
        .map(|_| ())
        .map_err(store_error)
}

/// Lines from the store, as the recognizer's segments (with no words).
fn segments_of(lines: &[Line]) -> Vec<Segment> {
    lines
        .iter()
        .map(|l| Segment {
            start: Millis::from_millis(l.start_ms),
            end: Millis::from_millis(l.end_ms),
            text: l.text.clone(),
            words: Vec::new(),
        })
        .collect()
}

fn lines_of(segments: &[Segment]) -> Vec<Line> {
    segments
        .iter()
        .map(|s| Line {
            start_ms: s.start.as_millis(),
            end_ms: s.end.as_millis(),
            text: s.text.clone(),
        })
        .collect()
}

fn cues_of(segments: &[Segment]) -> Vec<RecognisedCue> {
    segments
        .iter()
        .map(|s| RecognisedCue {
            start_ms: s.start.as_millis(),
            end_ms: s.end.as_millis(),
            text: s.text.clone(),
            words: s
                .words
                .iter()
                .map(|w| RecognisedWord {
                    start_ms: w.start.as_millis(),
                    end_ms: w.end.as_millis(),
                    text: w.text.clone(),
                    probability: f64::from(w.probability),
                })
                .collect(),
        })
        .collect()
}

/// The first cut, from the best proposal or the whole recording (1.1.1
/// `process_service_analysis`).
fn first_cut(proposals: &[Proposal], duration: Millis) -> Option<NewCut> {
    let at = |s: f64| Millis::from_secs_f64(s).map(Millis::as_millis).ok();
    let cut = match proposals.first() {
        Some(top) => NewCut {
            id: "cut_1".into(),
            name: "Main Sermon".into(),
            start_ms: at(top.start)?,
            end_ms: at(top.end)?,
        },
        None => NewCut {
            id: "cut_1".into(),
            name: "Sermon".into(),
            start_ms: 0,
            end_ms: duration.as_millis(),
        },
    };
    (cut.end_ms > cut.start_ms).then_some(cut)
}

/// Copies a 1.1.1 project's working audio and peaks (the files its
/// `service/audio` and `service/waveform` receipts name) from its folder,
/// which is only read, into `work`. Whatever cannot be copied is made
/// again later.
fn adopt_legacy_audio(store: &Store, record: &ProjectRecord, work: &Path) {
    let legacy = Path::new(&record.folder);
    let Ok(reader) = store.reader() else {
        return;
    };
    for key in [keys::SERVICE_AUDIO, keys::SERVICE_WAVEFORM] {
        let Ok(Some(receipt)) = reader.receipt(&record.id, key) else {
            continue;
        };
        let artifacts = receipt
            .get("artifacts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for artifact in artifacts {
            let Some(relative) = artifact.get("path").and_then(Value::as_str) else {
                continue;
            };
            let from = legacy.join(relative);
            let to = work.join(relative);
            // Only plain names inside the folder: never a path that leaves it.
            let plain = Path::new(relative)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
            let inside = plain && crate::checkpoints::relative_inside(legacy, &from).is_some();
            if !inside || !from.is_file() || to.exists() {
                continue;
            }
            let copied = to
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::copy(&from, &to));
            if let Err(error) = copied {
                tracing::info!(%error, "a 1.1.1 working file was not copied; it is made again");
            }
        }
    }
}

/// The name of the version kept when a sermon's text made for `start` to
/// `end` (milliseconds) is brought up to date with new bounds.
fn version_name(start: i64, end: i64) -> String {
    format!(
        "Before the boundaries changed ({} to {})",
        Millis::from_millis(start).timestamp(),
        Millis::from_millis(end).timestamp()
    )
}

/// Whether there is nothing left for a job to do: the service is done and
/// every approved sermon has text for its boundaries.
fn nothing_to_do(record: &ProjectRecord, cuts: &[CutState]) -> bool {
    matches!(
        record.stage,
        Stage::Completed | Stage::AwaitingTextReview | Stage::Exporting
    ) && record.service_analysis_complete
        && !cuts.iter().any(needs_transcript)
}

/// Whether an approved cut's text is missing or was made for other bounds.
fn needs_transcript(cut: &CutState) -> bool {
    cut.approved
        && (!cut.transcription_complete || cut.text_bounds != Some((cut.start_ms, cut.end_ms)))
}

impl<M: Media, S: Speech> RecordingRunner<M, S> {
    pub fn new(library: Arc<dyn StoreSource>, media: M, speech: S, layout: Layout) -> Self {
        Self {
            library,
            media,
            speech,
            layout,
        }
    }

    fn set_stage(&self, store: &Store, project: &str, stage: Stage) -> Result<(), JobError> {
        apply(
            store,
            Change::SetJobStage {
                project: project.to_owned(),
                stage,
                resume_stage: None,
                error_message: None,
            },
        )
    }

    /// The folder new files go in, made if it is not there.
    fn work_folder(&self, store: &Store, record: &ProjectRecord) -> Result<PathBuf, JobError> {
        let unavailable = |error: std::io::Error| {
            JobError::lasting(format!(
                "Sermon Studio could not make the folder for this recording's files ({error})."
            ))
        };
        if let Some(folder) = &record.work_folder {
            let folder = PathBuf::from(folder);
            std::fs::create_dir_all(&folder).map_err(unavailable)?;
            return Ok(folder);
        }
        if !record.is_legacy() {
            let folder = PathBuf::from(&record.folder);
            std::fs::create_dir_all(&folder).map_err(unavailable)?;
            return Ok(folder);
        }
        // A 1.1.1 project: its folder is only read.
        let name = Path::new(&record.folder)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| ss_core::names::job_folder_name(Path::new(&record.source_path)));
        let output = store
            .reader()
            .and_then(|reader| reader.setting(OUTPUT_SETTING))
            .map_err(store_error)?
            .as_ref()
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| self.layout.output.clone(), PathBuf::from);
        std::fs::create_dir_all(&output).map_err(unavailable)?;
        let folder = ss_core::names::create_unique_folder(&output, &name).map_err(unavailable)?;
        adopt_legacy_audio(store, record, &folder);
        apply(
            store,
            Change::SetWorkFolder {
                project: record.id.clone(),
                folder: folder.to_string_lossy().into_owned(),
            },
        )?;
        tracing::info!("a 1.1.1 project's new files go to its own folder");
        Ok(folder)
    }

    fn process(&self, job: &JobContext<'_>) -> Result<Stage, RunError> {
        let id = job.project;
        let library = self.library.open()?;
        let store = library.store();
        let reader = store.reader().map_err(store_error)?;
        let record = reader
            .project_record(id)
            .map_err(store_error)?
            .ok_or_else(|| JobError::lasting("This recording is no longer in the library."))?;
        if nothing_to_do(&record, &reader.cut_states(id).map_err(store_error)?) {
            // Started again after it was done: leave it as it is.
            return Ok(record.stage);
        }
        let options = options_for(&reader, &record)?;
        let reporter = job.reporter();
        let progress = move |stage: Stage, fraction: Option<f64>, eta| {
            reporter(JobProgress {
                stage,
                fraction,
                eta,
            });
        };

        // The original, wherever it is now, and the folder for new files.
        self.set_stage(store, id, Stage::PreparingAudio)?;
        progress(Stage::PreparingAudio, None, None);
        let located = relink::locate(
            store,
            &reader,
            &record,
            &self.layout.search,
            &job.cancel.media(),
        )?;
        if job.cancel.is_stopped() {
            return Err(RunError::Stopped);
        }
        let folder = self.work_folder(store, &record)?;
        let files = ProjectFiles {
            folder,
            source: located.path.clone(),
        };
        let source_identity = reader
            .legacy_manifest(id)
            .ok()
            .and_then(|m| m.get("source_identity").cloned())
            .filter(|v| !located.moved && v.as_object().is_some())
            .unwrap_or_else(|| {
                let mut o = Object::new();
                o.insert("path", located.path.to_string_lossy().into_owned());
                o.insert("size", located.size);
                o.insert("mtime_ns", located.mtime_ns);
                Value::Object(o)
            });
        let mut checkpoints = StoreCheckpoints::new(store, id)?;
        let audio = self.media.working_audio(
            store,
            &mut checkpoints,
            &files,
            &located,
            &source_identity,
            record.duration_ms.map(Millis::from_millis),
            job.cancel,
            &|f| progress(Stage::PreparingAudio, Some(f), None),
        )?;
        if record.duration_ms != Some(audio.duration.as_millis()) {
            apply(
                store,
                Change::SetDuration {
                    project: id.to_owned(),
                    duration_ms: audio.duration.as_millis(),
                },
            )?;
        }

        // The service, recognised once.
        self.set_stage(store, id, Stage::AnalyzingService)?;
        progress(Stage::AnalyzingService, Some(0.0), None);
        let existing = if record.service_analysis_complete {
            Some(segments_of(&reader.service_lines(id).map_err(store_error)?))
        } else {
            None
        };
        let mut source = self.media.samples(&files, job.cancel);
        let mut service = None;
        let report: stages::Progress = {
            let progress = progress.clone();
            Arc::new(move |p: &stages::ProgressReport| {
                progress(Stage::AnalyzingService, Some(p.fraction), p.eta);
            })
        };
        self.speech.with_recognizer(&mut |recognizer| {
            let mut recognizer = DynRecognizer(recognizer);
            let inputs = stages::recognition_inputs(recognizer.model(), &options);
            service = Some(stages::transcribe_service(
                &mut checkpoints,
                &files,
                &audio,
                source.as_mut(),
                Recognition {
                    recognizer: &mut recognizer,
                    options: &options,
                    inputs,
                },
                existing.as_deref(),
                &report,
                job.cancel.speech(),
            )?);
            Ok(())
        })?;
        let service = service.ok_or(PipelineError::ServiceNotRecognised)?;
        // Saved again after a run that stopped between its receipt and
        // its lines.
        if !service.reused || !record.service_analysis_complete {
            apply(
                store,
                Change::SetServiceLines {
                    project: id.to_owned(),
                    lines: lines_of(&service.segments),
                    duration_ms: Some(audio.duration.as_millis()),
                },
            )?;
        }

        // Where the sermon is.
        self.set_stage(store, id, Stage::ProposingCuts)?;
        progress(Stage::ProposingCuts, None, None);
        let proposals =
            stages::propose_boundaries(&mut checkpoints, &service.segments, audio.duration)?;
        apply(
            store,
            Change::SetProposals {
                project: id.to_owned(),
                proposals: json::to_value(&proposals).map_err(PipelineError::from)?,
                first_cut: first_cut(&proposals, audio.duration),
            },
        )?;

        // Every approved sermon whose text is missing or out of date.
        let cuts = reader.cut_states(id).map_err(store_error)?;
        for cut in cuts.iter().filter(|c| needs_transcript(c)) {
            if job.cancel.is_stopped() {
                return Err(RunError::Stopped);
            }
            self.set_stage(store, id, Stage::TranscribingSermon)?;
            progress(Stage::TranscribingSermon, Some(0.0), None);
            let input = CutInput {
                id: cut.id.clone(),
                start: Millis::from_millis(cut.start_ms),
                end: Millis::from_millis(cut.end_ms),
                human_edited: cut.human_edited,
                text_bounds: cut
                    .text_bounds
                    .map(|(a, b)| (Millis::from_millis(a), Millis::from_millis(b))),
            };
            let report: stages::Progress = {
                let progress = progress.clone();
                Arc::new(move |p: &stages::ProgressReport| {
                    progress(Stage::TranscribingSermon, Some(p.fraction), p.eta);
                })
            };
            // Text made for other bounds: every line is kept, and only audio
            // it never had is heard (1.1.1 cleared it; `cut_review.py:716`).
            if let Some((a, b)) = cut.text_bounds {
                let (h0, h1) = cut.held.unwrap_or((a, b));
                let held = Span::new(Millis::from_millis(h0), Millis::from_millis(h1));
                let bounds = Span::new(input.start, input.end);
                let mut merged = None;
                if stages::merge_pieces(held, bounds).1.is_empty() {
                    // Nothing new to hear: the speech model is not loaded.
                    merged = Some(stages::sermon_merge::<DynRecognizer<'_>>(
                        &mut checkpoints,
                        &input,
                        held,
                        &audio,
                        source.as_mut(),
                        None,
                        &report,
                        job.cancel.speech(),
                    )?);
                } else {
                    self.speech.with_recognizer(&mut |recognizer| {
                        let mut recognizer = DynRecognizer(recognizer);
                        let inputs = stages::recognition_inputs(recognizer.model(), &options);
                        merged = Some(stages::sermon_merge(
                            &mut checkpoints,
                            &input,
                            held,
                            &audio,
                            source.as_mut(),
                            Some(Recognition {
                                recognizer: &mut recognizer,
                                options: &options,
                                inputs,
                            }),
                            &report,
                            job.cancel.speech(),
                        )?);
                        Ok(())
                    })?;
                }
                let merged = merged.ok_or(PipelineError::ServiceNotRecognised)?;
                apply(
                    store,
                    Change::MergeCutText {
                        project: id.to_owned(),
                        cut: cut.id.clone(),
                        merge: MergeText {
                            bounds: (cut.start_ms, cut.end_ms),
                            held: (merged.held.start.as_millis(), merged.held.end.as_millis()),
                            cues: cues_of(&merged.segments),
                            version: Some(version_name(a, b)),
                        },
                    },
                )?;
                continue;
            }
            let mut outcome = None;
            let ran = self.speech.with_recognizer(&mut |recognizer| {
                let mut recognizer = DynRecognizer(recognizer);
                let inputs = stages::recognition_inputs(recognizer.model(), &options);
                outcome = Some(stages::sermon_transcript(
                    &mut checkpoints,
                    &input,
                    &audio,
                    source.as_mut(),
                    Recognition {
                        recognizer: &mut recognizer,
                        options: &options,
                        inputs,
                    },
                    &report,
                    job.cancel.speech(),
                )?);
                Ok(())
            });
            match ran {
                Ok(()) => {}
                // A person edited this sermon's text and then moved its
                // boundaries: the edit stays, and the other sermons go on.
                Err(PipelineError::EditedTextOtherBounds) => {
                    tracing::info!("an edited sermon's boundaries moved; its text is kept");
                    continue;
                }
                Err(other) => return Err(other.into()),
            }
            if let Some(SermonOutcome::New(transcript)) = outcome {
                match store.apply(
                    vec![Change::SetCutTranscript {
                        project: id.to_owned(),
                        cut: cut.id.clone(),
                        text_bounds: (cut.start_ms, cut.end_ms),
                        cues: cues_of(&transcript.segments),
                    }],
                    Durability::Normal,
                ) {
                    Ok(_) => {}
                    // Edited while it was recognised: the edit stays.
                    Err(StoreError::EditedText) => {
                        tracing::info!("a sermon was edited while it was recognised; kept");
                    }
                    Err(other) => return Err(store_error(other).into()),
                }
            }
        }

        let reached = if reader
            .cut_states(id)
            .map_err(store_error)?
            .iter()
            .any(|c| c.approved)
        {
            Stage::AwaitingTextReview
        } else {
            Stage::AwaitingCutApproval
        };
        self.set_stage(store, id, reached)?;
        Ok(reached)
    }

    /// Saves `stage` with the stage to carry on from, and takes the
    /// recording out of the line.
    fn record_stop(&self, project: &str, stage: Stage, error: Option<&JobError>) {
        let saved = (|| {
            let library = self.library.open()?;
            let store = library.store();
            let reader = store.reader().map_err(store_error)?;
            let Some(record) = reader.project_record(project).map_err(store_error)? else {
                return Ok(());
            };
            let resume = match record.stage {
                Stage::Paused | Stage::Cancelled | Stage::Failed => record.resume_stage,
                other => Some(other),
            };
            store
                .apply(
                    vec![
                        Change::SetJobStage {
                            project: project.to_owned(),
                            stage,
                            resume_stage: resume,
                            error_message: error.map(|e| e.message.clone()),
                        },
                        Change::RequestJob {
                            project: project.to_owned(),
                            requested: false,
                        },
                    ],
                    Durability::Normal,
                )
                .map(|_| ())
                .map_err(store_error)
        })();
        if let Err(error) = saved {
            tracing::warn!(%error, "where processing stopped could not be saved");
        }
    }

    /// Keeps the request, and takes a stopped recording back to the stage
    /// it stopped at, so its row no longer says it is paused or failed.
    fn record_queued(&self, project: &str) -> Result<(), JobError> {
        let library = self.library.open()?;
        let store = library.store();
        let reader = store.reader().map_err(store_error)?;
        let Some(record) = reader.project_record(project).map_err(store_error)? else {
            return Ok(());
        };
        let mut changes = vec![Change::RequestJob {
            project: project.to_owned(),
            requested: true,
        }];
        if matches!(
            record.stage,
            Stage::Paused | Stage::Cancelled | Stage::Failed
        ) {
            changes.push(Change::SetJobStage {
                project: project.to_owned(),
                stage: record.resume_stage.unwrap_or(Stage::Queued),
                resume_stage: record.resume_stage,
                error_message: None,
            });
        }
        store
            .apply(changes, Durability::Normal)
            .map(|_| ())
            .map_err(store_error)
    }
}

impl<M: Media, S: Speech> Runner for RecordingRunner<M, S> {
    fn run(&self, job: &JobContext<'_>) -> Result<Stage, RunError> {
        let result = self.process(job);
        if job.cancel.is_stopped() && result.is_err() {
            return Err(RunError::Stopped);
        }
        result
    }

    fn queued(&self, project: &str) {
        if let Err(error) = self.record_queued(project) {
            tracing::warn!(%error, "a started recording could not be saved as started");
        }
    }

    fn stopped(&self, project: &str, reason: StopReason) {
        match reason {
            StopReason::Pause => self.record_stop(project, Stage::Paused, None),
            StopReason::Cancel => self.record_stop(project, Stage::Cancelled, None),
            // The stage stays as it was, so the next start carries on.
            StopReason::Shutdown => {}
        }
    }

    fn failed(&self, project: &str, error: &JobError) {
        self.record_stop(project, Stage::Failed, Some(error));
    }

    fn finished(&self, project: &str, _stage: Stage) {
        let saved = self.library.open().and_then(|library| {
            apply(
                library.store(),
                Change::RequestJob {
                    project: project.to_owned(),
                    requested: false,
                },
            )
        });
        if let Err(error) = saved {
            tracing::warn!(%error, "a finished recording could not be taken out of the line");
        }
    }
}

/// The recordings to carry on with at start-up, in the order they were
/// asked for: those that were running or waiting when the app closed.
/// Paused, stopped, failed and finished ones stay as they are, and nothing
/// no one asked for is started (1.1.1 started every unfinished recording).
///
/// # Errors
///
/// The library could not be read.
pub fn to_resume(reader: &Reader) -> Result<Vec<String>, JobError> {
    reader.requested_jobs().map_err(store_error)
}

// ---------------------------------------------------------------------------
// The real media and speech parts
// ---------------------------------------------------------------------------

/// The library's hash cache, for FFmpeg's one-pass decode.
pub struct LibraryHashCache<'a>(pub &'a Store);

impl std::fmt::Debug for LibraryHashCache<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryHashCache").finish_non_exhaustive()
    }
}

impl HashCache for LibraryHashCache<'_> {
    fn lookup(&self, key: &HashKey) -> Result<Option<String>, CacheError> {
        let reader = self.0.reader()?;
        Ok(reader.cached_hash(&key.path, key.identity.size, key.identity.mtime_ns)?)
    }

    fn remember(&self, key: &HashKey, sha256: &str) -> Result<(), CacheError> {
        self.0.apply(
            vec![Change::RememberHash {
                path: key.path.clone(),
                size: key.identity.size,
                mtime_ns: key.identity.mtime_ns,
                sha256: sha256.to_owned(),
            }],
            Durability::Normal,
        )?;
        Ok(())
    }
}

/// Finds the bundled FFmpeg.
pub type FindFfmpeg = dyn Fn() -> Result<Ffmpeg, MediaError> + Send + Sync;

/// The bundled FFmpeg, found again for each job, so one installed or
/// repaired while the app runs is used. Every file is still checked
/// against its pins before each run.
pub struct FfmpegMedia {
    find: Box<FindFfmpeg>,
}

impl std::fmt::Debug for FfmpegMedia {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FfmpegMedia").finish_non_exhaustive()
    }
}

impl FfmpegMedia {
    /// The FFmpeg `find` gives, such as [`Ffmpeg::beside_app`].
    #[must_use]
    pub fn new(find: Box<FindFfmpeg>) -> Self {
        Self { find }
    }
}

/// The working audio, decoded by an FFmpeg found when first read.
struct LazyWorkingAudio<'a> {
    find: &'a FindFfmpeg,
    ffmpeg: Option<Ffmpeg>,
    path: PathBuf,
    cancel: ss_media::Cancel,
}

impl AudioSource for LazyWorkingAudio<'_> {
    fn samples(&mut self, start: Millis, end: Millis) -> Result<Vec<f32>, PipelineError> {
        let ffmpeg = match self.ffmpeg.take() {
            Some(ffmpeg) => ffmpeg,
            None => (self.find)()?,
        };
        let result = WorkingAudioFile {
            ffmpeg: &ffmpeg,
            path: self.path.clone(),
            cancel: self.cancel.clone(),
        }
        .samples(start, end);
        self.ffmpeg = Some(ffmpeg);
        result
    }
}

impl Media for FfmpegMedia {
    fn working_audio(
        &self,
        store: &Store,
        checkpoints: &mut dyn CheckpointStore,
        files: &ProjectFiles,
        source: &Located,
        source_identity: &Value,
        duration: Option<Millis>,
        cancel: &JobCancel,
        progress: &dyn Fn(f64),
    ) -> Result<ServiceAudio, PipelineError> {
        let paths = ss_media::WorkingAudioPaths::in_folder(&files.folder);
        if let Some(duration) = duration
            && stages::working_audio_valid(checkpoints, files, &source.sha256)?
            && let Some(sha256) = checkpoints
                .record(keys::SERVICE_AUDIO)?
                .as_ref()
                .and_then(first_artifact_sha256)
                .map(str::to_owned)
            && let Ok(peaks) = ss_media::peaks::read_npy(&paths.peaks)
        {
            return Ok(ServiceAudio {
                sha256,
                duration,
                peaks,
            });
        }
        let ffmpeg = (self.find)()?;
        let media_cancel = cancel.media();
        let info = ffmpeg.probe(&files.source, &media_cancel)?;
        let hashes = LibraryHashCache(store);
        let working = ffmpeg.prepare_working_audio(
            &files.source,
            &info,
            &paths,
            &hashes,
            None,
            &mut |f| progress(f),
            Watchdog::default(),
            &media_cancel,
        )?;
        stages::record_working_audio(checkpoints, files, &working, source_identity)?;
        Ok(ServiceAudio::from_working(&working))
    }

    fn samples<'a>(
        &'a self,
        files: &ProjectFiles,
        cancel: &JobCancel,
    ) -> Box<dyn AudioSource + 'a> {
        Box::new(LazyWorkingAudio {
            find: self.find.as_ref(),
            ffmpeg: None,
            path: files.folder.join(ss_media::decode::SERVICE_AUDIO_FILE),
            cancel: cancel.media(),
        })
    }
}

/// The speech engine kept in a [`ModelCache`], with the settings to load
/// it with.
pub struct ModelSpeech<R: Recognizer> {
    pub cache: Arc<ModelCache<R>>,
    pub load: LoadOptions,
}

impl<R: Recognizer> std::fmt::Debug for ModelSpeech<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelSpeech")
            .field("model", &self.load.model.id)
            .finish_non_exhaustive()
    }
}

impl<R: Recognizer + 'static> Speech for ModelSpeech<R> {
    fn with_recognizer(
        &self,
        work: &mut dyn FnMut(&mut dyn Recognizer) -> Result<(), PipelineError>,
    ) -> Result<(), PipelineError> {
        self.cache.with(&self.load, |recognizer| work(recognizer))?
    }
}

#[cfg(test)]
mod speed_tests {
    use super::*;

    #[test]
    fn saved_beam_widths_read_back_as_speeds() {
        for speed in [Speed::Faster, Speed::Balanced, Speed::MostAccurate] {
            assert_eq!(
                Speed::from_beam_size(Some(i64::from(speed.beam_size()))),
                speed
            );
            assert_eq!(Speed::parse(speed.as_str()), speed);
        }
        // 1.1.1's own widths, and nothing saved.
        assert_eq!(Speed::from_beam_size(Some(5)), Speed::Balanced);
        assert_eq!(Speed::from_beam_size(Some(3)), Speed::Balanced);
        assert_eq!(Speed::from_beam_size(Some(10)), Speed::MostAccurate);
        assert_eq!(Speed::from_beam_size(Some(0)), Speed::Faster);
        assert_eq!(Speed::from_beam_size(None), Speed::Balanced);
    }
}
