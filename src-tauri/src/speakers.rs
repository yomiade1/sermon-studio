//! Speakers, beside the transcript (1.1.1 "Check who is speaking"): the
//! people speaking in the recording, the timed parts, who the preacher is,
//! and a local guess (`ss_transcript::speakers`).
//!
//! - [`speakers_get`]: the speakers, every part in time order, the
//!   preacher, and what Undo would undo.
//! - [`speakers_change`]: add or rename a speaker, add, change or remove a
//!   part, choose the preacher. Each is saved at once, row by row, as one
//!   undo step on the sermon's history.
//! - [`speakers_guess`]: guess who is speaking from the service's audio
//!   and recognised lines, with the number of speakers the person chose.
//!   It reads the audio through the bundled FFmpeg on a blocking thread
//!   and replaces every speaker and part as one undo step.
//!   [`speakers_guess_stop`] stops it; nothing changes then.
//! - [`speakers_undo`]: Undo the sermon's latest step.
//!
//! The interface names the sermon by its project id and cut id, never by a
//! path. Recognition and guessing never go online.

use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use ss_media::{Cancel, Ffmpeg, MediaError, SampleSink};
use ss_store::{Change, Durability, Reader, Store, StoreError};
use ss_transcript::speakers::{Diarizer, Guess, MAX_GROUPS, Speakers, SpeakersError, TurnEdit};
use ss_transcript::{EditKind, UndoState};
use tauri::State;

use crate::library::{Library, LibraryError};
use crate::protocol_media::{self, MediaKind, MediaRequest};

/// Why speakers could not be read, or a change was not made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SpeakerError {
    /// Another copy of Sermon Studio has this library open.
    #[error("This library is open in another Sermon Studio window. Close that one first.")]
    InUse,
    /// The library or the audio could not be read, or the change not saved.
    #[error("{message}")]
    Unavailable { message: String },
    /// The change was refused, and nothing changed. The message says why.
    #[error("{message}")]
    Refused { message: String },
    /// The guess was stopped; nothing changed.
    #[error("The guess was stopped. Nothing was changed.")]
    Stopped,
}

impl From<LibraryError> for SpeakerError {
    fn from(error: LibraryError) -> Self {
        match error {
            LibraryError::InUse => Self::InUse,
            LibraryError::Unavailable { message } => Self::Unavailable { message },
        }
    }
}

impl From<StoreError> for SpeakerError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Refused(message) => Self::Refused { message },
            other => Self::Unavailable {
                message: other.to_string(),
            },
        }
    }
}

impl From<SpeakersError> for SpeakerError {
    fn from(error: SpeakersError) -> Self {
        match error {
            SpeakersError::Store(store) => store.into(),
            SpeakersError::Stopped => Self::Stopped,
            SpeakersError::AudioChanged => Self::Unavailable {
                message: error.to_string(),
            },
            other => Self::Refused {
                message: other.to_string(),
            },
        }
    }
}

impl From<ss_transcript::TranscriptError> for SpeakerError {
    fn from(error: ss_transcript::TranscriptError) -> Self {
        match error {
            ss_transcript::TranscriptError::Store(store) => store.into(),
            other => Self::Refused {
                message: other.to_string(),
            },
        }
    }
}

/// One person speaking in the recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerView {
    /// `speaker_1`: what parts name.
    pub key: String,
    pub name: String,
    /// How many parts are theirs.
    pub parts: u32,
}

/// One timed part, in milliseconds from the start of the service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PartView {
    /// The part's identity; it never changes.
    pub id: u32,
    pub start_ms: u32,
    pub end_ms: u32,
    /// The speaker's key, or empty for "Not known".
    pub speaker: String,
    /// Talking over another part.
    pub overlap: bool,
    /// Checked by a person.
    pub checked: bool,
}

/// The speakers of one recording, as the panel beside a sermon shows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SpeakersView {
    pub speakers: Vec<SpeakerView>,
    /// In time order.
    pub parts: Vec<PartView>,
    /// The preacher's key, or empty when not chosen.
    pub preacher: String,
    /// The recording's length, when known.
    pub duration_ms: Option<u32>,
    /// Where this sermon starts and ends in the service.
    pub sermon_start_ms: u32,
    pub sermon_end_ms: u32,
    /// Whether the parts came from a guess.
    pub guessed: bool,
    /// "24 parts, 3 checked", or "No parts yet".
    pub summary: String,
    /// What Undo would undo ("Undo speaker change"), if anything.
    pub undo: Option<String>,
}

/// What a person changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "change", rename_all = "camelCase")]
pub enum SpeakerChange {
    /// Add a speaker called `name`.
    AddSpeaker { name: String },
    /// Rename speaker `key`.
    RenameSpeaker { key: String, name: String },
    /// Add a 2-second part starting at `start_ms`.
    #[serde(rename_all = "camelCase")]
    AddPart { start_ms: u32 },
    /// Change part `id`.
    #[serde(rename_all = "camelCase")]
    SetPart {
        id: u32,
        start_ms: u32,
        end_ms: u32,
        speaker: String,
        overlap: bool,
        checked: bool,
    },
    /// Remove part `id`.
    RemovePart { id: u32 },
    /// Choose the preacher (empty: not chosen).
    ChoosePreacher { key: String },
}

/// The speakers after a change, and what happened, in words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SpeakersOutcome {
    pub view: SpeakersView,
    /// "Speaker added.", for the live region.
    pub message: String,
    /// The part or speaker the change made or touched, to move focus to:
    /// a part's id as text, or a speaker's key.
    pub focus: Option<String>,
}

fn small(n: i64) -> u32 {
    u32::try_from(n.max(0)).unwrap_or(u32::MAX)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// The words for what Undo would undo.
pub fn undo_words(kind: EditKind) -> &'static str {
    match kind {
        EditKind::Typing => "Undo typing",
        EditKind::Edit => "Undo edit",
        EditKind::ReplaceAll => "Undo replace all",
        EditKind::GoBack => "Undo going back",
        EditKind::Review => "Undo checking",
        EditKind::Speakers => "Undo speaker change",
        EditKind::Corrections => "Undo corrections",
        EditKind::Lines => "Undo line change",
        EditKind::Tidy => "Undo Tidy paragraphs",
    }
}

fn undo_state(reader: &Reader, cut: i64) -> Result<UndoState, SpeakerError> {
    let state = reader.history_state(cut)?;
    let kind = |k: &str| EditKind::parse(k).unwrap_or(EditKind::Edit);
    Ok(UndoState {
        undo: state.undo.map(|s| kind(&s.kind)),
        redo: state.redo.map(|s| kind(&s.kind)),
    })
}

/// The cut's key and where it is in the service.
fn sermon(reader: &Reader, id: &str, cut: &str) -> Result<(i64, i64, i64), SpeakerError> {
    let missing = || SpeakerError::Unavailable {
        message: "This sermon is not in the library.".into(),
    };
    let found = reader
        .cuts(id)?
        .into_iter()
        .find(|c| c.id == cut)
        .ok_or_else(missing)?;
    Ok((found.key, found.start_ms, found.end_ms))
}

fn view(reader: &Reader, id: &str, cut: &str) -> Result<(Speakers, SpeakersView), SpeakerError> {
    let (key, start, end) = sermon(reader, id, cut)?;
    let speakers = Speakers::open(reader, key)?;
    let rows = &speakers.rows;
    let parts: Vec<PartView> = rows
        .turns
        .iter()
        .map(|t| PartView {
            id: small(t.ord),
            start_ms: small(t.start_ms),
            end_ms: small(t.end_ms),
            speaker: t.speaker.clone(),
            overlap: t.overlap,
            checked: t.verified,
        })
        .collect();
    let checked = parts.iter().filter(|p| p.checked).count();
    let summary = if parts.is_empty() {
        "No parts yet".to_owned()
    } else {
        format!(
            "{}, {checked} checked",
            plural(parts.len(), "part", "parts")
        )
    };
    let view = SpeakersView {
        speakers: rows
            .labels
            .iter()
            .map(|l| SpeakerView {
                key: l.key.clone(),
                name: l.name.clone(),
                parts: u32::try_from(rows.turns.iter().filter(|t| t.speaker == l.key).count())
                    .unwrap_or(u32::MAX),
            })
            .collect(),
        parts,
        preacher: rows.preacher.clone(),
        duration_ms: speakers.duration_ms.map(small),
        sermon_start_ms: small(start),
        sermon_end_ms: small(end),
        guessed: rows.method.is_some(),
        summary,
        undo: undo_state(reader, key)?
            .undo
            .map(|k| undo_words(k).to_owned()),
    };
    Ok((speakers, view))
}

/// The speakers of sermon `cut` of recording `id`, as the store has them.
///
/// # Errors
///
/// [`SpeakerError`] if the library cannot be read or has no such sermon.
pub fn get(store: &Store, id: &str, cut: &str) -> Result<SpeakersView, SpeakerError> {
    Ok(view(&store.reader()?, id, cut)?.1)
}

fn name_of(speakers: &Speakers, key: &str) -> String {
    speakers
        .label(key)
        .map_or_else(|| "Not known".to_owned(), |l| l.name.clone())
}

/// Makes `change` and returns the speakers after it.
///
/// # Errors
///
/// [`SpeakerError::Refused`] when the change cannot be made; nothing
/// changes then.
pub fn change(
    store: &Store,
    id: &str,
    cut: &str,
    change: &SpeakerChange,
) -> Result<SpeakersOutcome, SpeakerError> {
    let (mut speakers, _) = view(&store.reader()?, id, cut)?;
    let (writes, message, focus) = match change {
        SpeakerChange::AddSpeaker { name } => {
            let (key, writes) = speakers.add_speaker(name)?;
            (writes, "Speaker added.".to_owned(), Some(key))
        }
        SpeakerChange::RenameSpeaker { key, name } => (
            speakers.rename_speaker(key, name)?,
            "Speaker renamed.".to_owned(),
            Some(key.clone()),
        ),
        SpeakerChange::AddPart { start_ms } => {
            let before: Vec<i64> = speakers.rows.turns.iter().map(|t| t.ord).collect();
            let writes = speakers.add_turn(i64::from(*start_ms))?;
            speakers.save(store, writes)?;
            let added = speakers
                .rows
                .turns
                .iter()
                .find(|t| !before.contains(&t.ord))
                .map(|t| t.ord.to_string());
            let view = view(&store.reader()?, id, cut)?.1;
            return Ok(SpeakersOutcome {
                view,
                message: "Part added. Set its times and speaker.".into(),
                focus: added,
            });
        }
        SpeakerChange::SetPart {
            id: part,
            start_ms,
            end_ms,
            speaker,
            overlap,
            checked,
        } => {
            let writes = speakers.set_turn(
                i64::from(*part),
                &TurnEdit {
                    start_ms: i64::from(*start_ms),
                    end_ms: i64::from(*end_ms),
                    speaker: speaker.clone(),
                    overlap: *overlap,
                    verified: *checked,
                },
            )?;
            let message = format!("Part saved: {}.", name_of(&speakers, speaker));
            (writes, message, Some(part.to_string()))
        }
        SpeakerChange::RemovePart { id: part } => (
            speakers.remove_turn(i64::from(*part))?,
            "Part removed.".to_owned(),
            None,
        ),
        SpeakerChange::ChoosePreacher { key } => {
            let message = if key.is_empty() {
                "No preacher chosen.".to_owned()
            } else {
                format!("{} is the preacher.", name_of(&speakers, key))
            };
            (speakers.choose_preacher(key)?, message, None)
        }
    };
    speakers.save(store, writes)?;
    Ok(SpeakersOutcome {
        view: view(&store.reader()?, id, cut)?.1,
        message,
        focus,
    })
}

/// Undoes the sermon's latest step and returns the speakers after it.
///
/// # Errors
///
/// [`SpeakerError::Refused`] when something it would undo changed since.
pub fn undo(store: &Store, id: &str, cut: &str) -> Result<SpeakersOutcome, SpeakerError> {
    let reader = store.reader()?;
    let (key, ..) = sermon(&reader, id, cut)?;
    let had = undo_state(&reader, key)?.undo;
    if had.is_some() {
        store.apply(vec![Change::UndoEdit { cut: key }], Durability::Normal)?;
    }
    let view = view(&store.reader()?, id, cut)?.1;
    let message = match had {
        Some(kind) => format!("Undone: {}.", undo_words(kind).trim_start_matches("Undo ")),
        None => "There is nothing to undo.".to_owned(),
    };
    Ok(SpeakersOutcome {
        view,
        message,
        focus: None,
    })
}

// ---------------------------------------------------------------------------
// Guessing
// ---------------------------------------------------------------------------

/// The guess running now, if any: one at a time.
#[derive(Default)]
pub struct Guesses(Mutex<Option<Cancel>>);

impl Guesses {
    fn start(&self) -> Result<Cancel, SpeakerError> {
        let mut running = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if running.is_some() {
            return Err(SpeakerError::Refused {
                message: "A guess is already running. Wait for it, or stop it.".into(),
            });
        }
        let cancel = Cancel::new();
        *running = Some(cancel.clone());
        Ok(cancel)
    }

    fn finish(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Stops the running guess. Returns whether one was running.
    pub fn stop(&self) -> bool {
        match &*self.0.lock().unwrap_or_else(PoisonError::into_inner) {
            Some(cancel) => {
                cancel.cancel();
                true
            }
            None => false,
        }
    }
}

/// Where a guess's samples come from: the service's working audio.
pub trait Audio {
    /// Streams the whole service's samples (16 kHz mono) to `sink`.
    ///
    /// # Errors
    ///
    /// A media error, or one from `sink`.
    fn stream(&self, sink: &mut dyn SampleSink, cancel: &Cancel) -> Result<(), MediaError>;
}

/// The service's `full_service.mp3`, through the bundled FFmpeg.
struct ServiceAudio {
    file: std::path::PathBuf,
}

impl Audio for ServiceAudio {
    fn stream(&self, sink: &mut dyn SampleSink, cancel: &Cancel) -> Result<(), MediaError> {
        Ffmpeg::beside_app()?.stream_samples(&self.file, None, sink, cancel)?;
        Ok(())
    }
}

/// Feeds decoded samples to the guess, keeping its first error.
struct Feed<'a> {
    diarizer: Diarizer,
    cancel: &'a Cancel,
    error: Option<SpeakersError>,
}

impl SampleSink for Feed<'_> {
    fn samples(&mut self, block: &[f32]) -> Result<(), MediaError> {
        let cancel = self.cancel;
        match self.diarizer.feed(block, &|| cancel.is_cancelled()) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.error = Some(error);
                Err(MediaError::Cancelled)
            }
        }
    }
}

/// What a guess needs from the library.
struct GuessInput {
    key: i64,
    segments: Vec<(f64, f64)>,
    duration_ms: i64,
}

fn guess_input(reader: &Reader, id: &str, cut: &str) -> Result<GuessInput, SpeakerError> {
    let (key, ..) = sermon(reader, id, cut)?;
    let project = reader
        .project(id)?
        .ok_or_else(|| SpeakerError::Unavailable {
            message: "This sermon is not in the library.".into(),
        })?;
    let duration_ms = project.duration_ms.ok_or_else(|| SpeakerError::Refused {
        message: "The recording has not been read yet. Wait for processing to finish.".into(),
    })?;
    let segments: Vec<(f64, f64)> = reader
        .service_lines(id)?
        .iter()
        .map(|l| (l.start_ms as f64 / 1000.0, l.end_ms as f64 / 1000.0))
        .collect();
    if segments.is_empty() {
        return Err(SpeakerError::Refused {
            message:
                "There are no recognised lines to guess from yet. Wait for processing to finish."
                    .into(),
        });
    }
    Ok(GuessInput {
        key,
        segments,
        duration_ms,
    })
}

/// The guess itself, on a blocking thread: reads the audio once and
/// returns what it found.
///
/// # Errors
///
/// [`SpeakerError::Stopped`] when stopped; [`SpeakerError::Unavailable`]
/// when the audio could not be read.
pub fn run_guess(
    audio: &dyn Audio,
    segments: &[(f64, f64)],
    duration_ms: i64,
    count: u32,
    cancel: &Cancel,
) -> Result<Guess, SpeakerError> {
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    // The length is known to the millisecond; give a little room either
    // side for a recording 1.1.1 measured another way.
    let samples = usize::try_from(duration_ms.max(0)).unwrap_or(0) * 16;
    let room = 2 * 16_000;
    let diarizer = Diarizer::new(
        16_000,
        segments,
        count,
        samples.saturating_sub(room),
        samples + room,
    )?;
    let mut feed = Feed {
        diarizer,
        cancel,
        error: None,
    };
    let streamed = audio.stream(&mut feed, cancel);
    if let Some(error) = feed.error {
        return Err(error.into());
    }
    match streamed {
        Ok(()) => {}
        Err(MediaError::Cancelled) => return Err(SpeakerError::Stopped),
        Err(error) => {
            tracing::warn!(%error, "the audio for a speakers guess could not be read");
            return Err(SpeakerError::Unavailable {
                message: format!("The recording could not be read. {error}"),
            });
        }
    }
    Ok(feed.diarizer.finish(&|| cancel.is_cancelled())?)
}

/// Saves a guess as one undo step and says what it found.
fn save_guess(
    store: &Store,
    id: &str,
    cut: &str,
    key: i64,
    guess: &Guess,
) -> Result<SpeakersOutcome, SpeakerError> {
    let mut speakers = Speakers::open(&store.reader()?, key)?;
    speakers.save(store, Speakers::from_guess(guess))?;
    let view = view(&store.reader()?, id, cut)?.1;
    let message = if guess.found_anyone() {
        format!(
            "Guesses are ready: {}. Listen to each part and correct any that are wrong.",
            plural(guess.groups.len(), "speaker", "speakers")
        )
    } else {
        "There was too little clear speech to tell speakers apart. The parts are listed as not known.".to_owned()
    };
    Ok(SpeakersOutcome {
        view,
        message,
        focus: None,
    })
}

/// Guesses who is speaking and saves the guess, replacing every speaker
/// and part, as one undo step.
///
/// # Errors
///
/// As [`run_guess`]; [`SpeakerError::Refused`] for a count outside 1 to 12
/// or when another guess is running.
pub fn guess(
    store: &Store,
    audio: Option<&dyn Audio>,
    guesses: &Guesses,
    id: &str,
    cut: &str,
    count: u32,
) -> Result<SpeakersOutcome, SpeakerError> {
    if count == 0 || count as usize > MAX_GROUPS {
        return Err(SpeakerError::Refused {
            message: "Choose 1 to 12 speakers.".into(),
        });
    }
    let reader = store.reader()?;
    let input = guess_input(&reader, id, cut)?;
    let service = match audio {
        Some(_) => None,
        None => {
            let located = protocol_media::locate(
                &reader,
                &MediaRequest {
                    project: id.to_owned(),
                    kind: MediaKind::Service,
                },
            )
            .map_err(|refusal| SpeakerError::Unavailable {
                message: refusal.to_string(),
            })?;
            Some(ServiceAudio { file: located.file })
        }
    };
    drop(reader);
    let audio: &dyn Audio = match (audio, &service) {
        (Some(audio), _) => audio,
        (None, Some(service)) => service,
        (None, None) => {
            return Err(SpeakerError::Unavailable {
                message: "The recording could not be read.".into(),
            });
        }
    };
    let cancel = guesses.start()?;
    let found = run_guess(audio, &input.segments, input.duration_ms, count, &cancel);
    guesses.finish();
    save_guess(store, id, cut, input.key, &found?)
}

/// Who is speaking in sermon `cut` of recording `id`.
///
/// # Errors
///
/// [`SpeakerError`] if the library cannot be read or has no such sermon.
#[tauri::command]
#[specta::specta]
pub async fn speakers_get(
    library: State<'_, Library>,
    id: String,
    cut: String,
) -> Result<SpeakersView, SpeakerError> {
    library
        .write(move |store| Ok(get(store, &id, &cut)))
        .await?
}

/// Add or rename a speaker; add, change or remove a part; choose the
/// preacher. Saved at once as one undo step.
///
/// # Errors
///
/// [`SpeakerError::Refused`] when the change cannot be made; nothing
/// changes then.
#[tauri::command]
#[specta::specta]
pub async fn speakers_change(
    library: State<'_, Library>,
    id: String,
    cut: String,
    change: SpeakerChange,
) -> Result<SpeakersOutcome, SpeakerError> {
    library
        .write(move |store| Ok(self::change(store, &id, &cut, &change)))
        .await?
}

/// Undo the sermon's latest step.
///
/// # Errors
///
/// [`SpeakerError::Refused`] when something it would undo changed since.
#[tauri::command]
#[specta::specta]
pub async fn speakers_undo(
    library: State<'_, Library>,
    id: String,
    cut: String,
) -> Result<SpeakersOutcome, SpeakerError> {
    library
        .write(move |store| Ok(undo(store, &id, &cut)))
        .await?
}

/// Guess who is speaking, with `count` speakers (1 to 12). Replaces every
/// speaker and part as one undo step. Runs on a blocking thread; it can
/// take a while for a long service.
///
/// # Errors
///
/// [`SpeakerError::Stopped`] when stopped; [`SpeakerError::Refused`] or
/// [`SpeakerError::Unavailable`] when it cannot run.
#[tauri::command]
#[specta::specta]
pub async fn speakers_guess(
    library: State<'_, Library>,
    guesses: State<'_, std::sync::Arc<Guesses>>,
    id: String,
    cut: String,
    count: u32,
) -> Result<SpeakersOutcome, SpeakerError> {
    let guesses = std::sync::Arc::clone(guesses.inner());
    library
        .write(move |store| Ok(guess(store, None, &guesses, &id, &cut, count)))
        .await?
}

/// Stops the running guess, if any. Nothing changes.
#[tauri::command]
#[specta::specta]
pub fn speakers_guess_stop(guesses: State<'_, std::sync::Arc<Guesses>>) -> bool {
    guesses.stop()
}

#[cfg(test)]
mod tests;
