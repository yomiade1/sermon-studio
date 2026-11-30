//! One sermon, as its page and its sheets show it, until the workspace
//! comes (Phase 3): its title and status, why processing failed and what
//! to do about it, and its recording details.
//!
//! - [`project_view`]: the sermon page's heading and state. A failed
//!   sermon says why, and whether its recording is missing.
//! - [`project_find_recording`]: the person finds a recording that moved.
//!   The file chosen must have the same contents (SHA-256) as the one
//!   added, so a different recording is never taken for it; then
//!   processing carries on.
//! - [`project_save_report`]: a report for support, saved where the person
//!   chooses. It names no file, folder, title or transcript words: only
//!   versions, this computer's kind, where processing got to, and the
//!   message already on screen with anything like a path taken out.
//! - [`details_get`] and [`details_set`]: the recording details, with the
//!   details heard in the recording ([`ss_pipeline::heard`]). A heard detail
//!   is only used when the person chooses it and saves; where each detail
//!   came from is kept as 1.1.1 keeps it (`metadata_evidence`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ss_core::json::{Object, Value};
use ss_core::{Millis, SermonMetadata, Stage};
use ss_media::Cancel;
use ss_pipeline::heard::{HeardDetail, HeardField, candidates};
use ss_store::{Change, Durability, Reader};
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_specta::Event;

use crate::bridge::{EventSequence, LibraryChanged};
use crate::dialogs::{Ask, Chooser};
use crate::jobs::Jobs;
use crate::library::{self, Library, LibraryError, StatusTone};
use crate::setup::{Look, Setup, SetupProbe};

/// Why processing stopped, and what can be done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    /// What went wrong, in words for a volunteer.
    pub message: String,
    /// The recording is not where it was: Find the recording.
    pub recording_missing: bool,
    /// The recording's file name (not its folder).
    pub recording_name: String,
}

/// A sermon, for its page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SermonView {
    pub id: String,
    pub title: String,
    /// "29 November 2026 · Preacher One", as in the Library.
    pub details: String,
    /// "Boundaries to check", as in the Library.
    pub status: String,
    pub tone: StatusTone,
    /// Its processing stopped at a working step and has not finished.
    pub unfinished: bool,
    /// Set when processing failed.
    pub failure: Option<Failure>,
}

/// One of the recording details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DetailField {
    Title,
    Church,
    Preacher,
    ServiceDate,
    Passage,
    Series,
    Topics,
}

impl DetailField {
    /// The 1.1.1 field name.
    fn key(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Church => "church",
            Self::Preacher => "preacher",
            Self::ServiceDate => "service_date",
            Self::Passage => "passage",
            Self::Series => "series",
            Self::Topics => "topics",
        }
    }

    const ALL: [Self; 7] = [
        Self::Title,
        Self::Church,
        Self::Preacher,
        Self::ServiceDate,
        Self::Passage,
        Self::Series,
        Self::Topics,
    ];

    fn of(self, m: &SermonMetadata) -> &str {
        match self {
            Self::Title => &m.title,
            Self::Church => &m.church,
            Self::Preacher => &m.preacher,
            Self::ServiceDate => &m.service_date,
            Self::Passage => &m.passage,
            Self::Series => &m.series,
            Self::Topics => &m.topics,
        }
    }
}

impl From<HeardField> for DetailField {
    fn from(field: HeardField) -> Self {
        match field {
            HeardField::Title => Self::Title,
            HeardField::Preacher => Self::Preacher,
            HeardField::Series => Self::Series,
            HeardField::Topics => Self::Topics,
            HeardField::ServiceDate => Self::ServiceDate,
            HeardField::Passage => Self::Passage,
        }
    }
}

/// The recording details, as the sheet edits them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub title: String,
    pub church: String,
    pub preacher: String,
    /// `YYYY-MM-DD`.
    pub service_date: String,
    pub passage: String,
    pub series: String,
    pub topics: String,
}

impl From<&SermonMetadata> for Details {
    fn from(m: &SermonMetadata) -> Self {
        Self {
            title: m.title.clone(),
            church: m.church.clone(),
            preacher: m.preacher.clone(),
            service_date: m.service_date.clone(),
            passage: m.passage.clone(),
            series: m.series.clone(),
            topics: m.topics.clone(),
        }
    }
}

impl Details {
    fn metadata(&self) -> SermonMetadata {
        SermonMetadata {
            title: self.title.trim().to_owned(),
            church: self.church.trim().to_owned(),
            preacher: self.preacher.trim().to_owned(),
            service_date: self.service_date.trim().to_owned(),
            passage: self.passage.trim().to_owned(),
            series: self.series.trim().to_owned(),
            topics: self.topics.trim().to_owned(),
        }
    }
}

/// A detail heard in the recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Heard {
    /// Its number in this list, to say which was used.
    pub id: u32,
    pub field: DetailField,
    pub value: String,
    /// When it was said, as on a clock: "12:34".
    pub time: String,
    /// The same in words for screen readers.
    pub spoken_time: String,
    /// The words of the line it was said in.
    pub said: String,
}

/// The details sheet's contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SermonDetails {
    pub details: Details,
    /// Details heard in the recording, in the order they were said.
    pub heard: Vec<Heard>,
}

/// What Find the recording did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FindOutcome {
    pub found: bool,
    /// In words for a volunteer.
    pub message: String,
}

/// A report was saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReportSaved {
    /// The report's file name (not its folder).
    pub file_name: String,
}

fn unavailable(message: &str) -> LibraryError {
    LibraryError::Unavailable {
        message: message.to_owned(),
    }
}

fn not_found() -> LibraryError {
    unavailable("This sermon is not in the library.")
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// The page's view of `id`.
pub(crate) fn view(reader: &Reader, id: &str) -> Result<SermonView, LibraryError> {
    let summary = reader.project(id)?.ok_or_else(not_found)?;
    let record = reader.project_record(id)?.ok_or_else(not_found)?;
    let item = library::describe(&summary);
    let stage = summary.stage();
    let failure = if stage == Stage::Failed {
        Some(Failure {
            message: reader.error_message(id)?.unwrap_or_else(|| {
                "Something stopped the processing. Try again, or save a report for support."
                    .to_owned()
            }),
            recording_missing: !Path::new(&record.source_path).is_file(),
            recording_name: file_name(&record.source_path),
        })
    } else {
        None
    };
    Ok(SermonView {
        id: summary.id.clone(),
        title: item.title,
        details: item.details,
        status: item.status,
        tone: item.tone,
        unfinished: library::working_label(stage).is_some()
            || matches!(stage, Stage::Paused | Stage::Cancelled),
        failure,
    })
}

/// The lines details are heard in: the service's, or else the first
/// sermon section's.
fn heard_in(reader: &Reader, id: &str) -> Result<Vec<HeardDetail>, LibraryError> {
    let lines = reader.service_lines(id)?;
    if !lines.is_empty() {
        return Ok(candidates(
            lines
                .iter()
                .map(|l| (l.start_ms, l.end_ms, l.text.as_str())),
        ));
    }
    for cut in reader.cuts(id)? {
        let cues = reader.cues(cut.key)?;
        if !cues.is_empty() {
            return Ok(candidates(
                cues.iter().map(|c| (c.start_ms, c.end_ms, c.text.as_str())),
            ));
        }
    }
    Ok(Vec::new())
}

fn heard_list(found: &[HeardDetail]) -> Vec<Heard> {
    found
        .iter()
        .enumerate()
        .map(|(n, d)| Heard {
            id: u32::try_from(n).unwrap_or(u32::MAX),
            field: d.field.into(),
            value: d.value.clone(),
            time: Millis::from_millis(d.start_ms).clock(),
            spoken_time: library::spoken_time(d.start_ms),
            said: d.evidence.clone(),
        })
        .collect()
}

fn now_seconds() -> f64 {
    // Milliseconds since 1970 fit a double exactly.
    #[allow(clippy::cast_precision_loss)]
    let ms = library::now_ms() as f64;
    ms / 1000.0
}

/// 1.1.1's record of a heard detail (`candidates()` row).
fn candidate_record(d: &HeardDetail) -> Value {
    let seconds = |ms: i64| ss_core::json::Value::from(Millis::from_millis(ms).as_secs_f64());
    let mut o = Object::new();
    o.insert("field", d.field.as_str());
    o.insert("value", d.value.as_str());
    o.insert("start", seconds(d.start_ms));
    o.insert("end", seconds(d.end_ms));
    o.insert("evidence", d.evidence.as_str());
    o.insert("status", "inferred; unconfirmed");
    o.insert("method", "spoken-cue heuristic");
    Value::Object(o)
}

/// The changes that save `details`, with where each changed detail came
/// from: a heard detail the person chose (`used`) whose value is still the
/// one saved is an "approved inference"; any other change is "manual".
fn detail_changes(
    reader: &Reader,
    id: &str,
    details: &Details,
    used: &[u32],
) -> Result<Vec<Change>, LibraryError> {
    let before = reader.project(id)?.ok_or_else(not_found)?;
    let before = SermonMetadata {
        title: before.title,
        church: before.church,
        preacher: before.preacher,
        service_date: before.service_date,
        passage: before.passage,
        series: before.series,
        topics: before.topics,
    };
    let after = details.metadata();
    if after.service_date.is_empty() {
        return Err(unavailable("Enter the date of the service."));
    }
    after
        .validate()
        .map_err(|error| unavailable(&error.to_string()))?;
    let heard = if used.is_empty() {
        Vec::new()
    } else {
        heard_in(reader, id)?
    };
    let chosen: Vec<&HeardDetail> = used
        .iter()
        .filter_map(|n| heard.get(usize::try_from(*n).ok()?))
        .collect();
    let at = now_seconds();
    let mut changes = Vec::new();
    for field in DetailField::ALL {
        let value = field.of(&after);
        let candidate = chosen
            .iter()
            .rev()
            .find(|d| DetailField::from(d.field) == field && d.value == value);
        let mut record = Object::new();
        if let Some(candidate) = candidate {
            record.insert("status", "approved inference");
            record.insert("value", value);
            record.insert("candidate", candidate_record(candidate));
        } else if value != field.of(&before) {
            record.insert("status", "manual");
            record.insert("value", value);
        } else {
            continue;
        }
        record.insert("at", at);
        changes.push(Change::SetMetadataEvidence {
            project: id.to_owned(),
            field: field.key().to_owned(),
            evidence: Value::Object(record),
        });
    }
    if after != before {
        changes.insert(
            0,
            Change::SetMetadata {
                project: id.to_owned(),
                metadata: after,
            },
        );
    }
    Ok(changes)
}

fn library_changed<R: Runtime>(app: &AppHandle<R>) {
    let sequence = app.state::<EventSequence>().next();
    if let Err(error) = (LibraryChanged { sequence }).emit(app) {
        tracing::warn!(%error, "the library change could not be sent");
    }
}

/// A sermon's page: its title, status and, when processing failed, why.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or has no such sermon.
#[tauri::command]
#[specta::specta]
pub async fn project_view(
    library: State<'_, Library>,
    id: String,
) -> Result<SermonView, LibraryError> {
    library.read(move |reader| view(reader, &id)).await
}

/// The recording details, and the details heard in the recording.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or has no such sermon.
#[tauri::command]
#[specta::specta]
pub async fn details_get(
    library: State<'_, Library>,
    id: String,
) -> Result<SermonDetails, LibraryError> {
    library
        .read(move |reader| {
            let summary = reader.project(&id)?.ok_or_else(not_found)?;
            let metadata = SermonMetadata {
                title: summary.title,
                church: summary.church,
                preacher: summary.preacher,
                service_date: summary.service_date,
                passage: summary.passage,
                series: summary.series,
                topics: summary.topics,
            };
            Ok(SermonDetails {
                details: Details::from(&metadata),
                heard: heard_list(&heard_in(reader, &id)?),
            })
        })
        .await
}

/// Saves the recording details. `used` names the heard details the person
/// chose (by their `id` from [`details_get`]). Nothing changes if nothing
/// was changed.
///
/// # Errors
///
/// [`LibraryError`] for a missing date, a detail that is too long, or a
/// library that cannot be saved.
#[tauri::command]
#[specta::specta]
pub async fn details_set<R: Runtime>(
    app: AppHandle<R>,
    library: State<'_, Library>,
    id: String,
    details: Details,
    used: Vec<u32>,
) -> Result<Details, LibraryError> {
    let saved = library
        .write(move |store| {
            let reader = store.reader()?;
            let changes = detail_changes(&reader, &id, &details, &used)?;
            let changed = !changes.is_empty();
            if changed {
                store.apply(changes, Durability::Normal)?;
            }
            Ok((changed, Details::from(&details.metadata())))
        })
        .await?;
    if saved.0 {
        tracing::info!("recording details saved");
        library_changed(&app);
    }
    Ok(saved.1)
}

/// The SHA-256 the recording must have, if one was kept.
fn expected_sha256(
    reader: &Reader,
    id: &str,
) -> Result<(Option<String>, Option<i64>), LibraryError> {
    let record = reader.project_record(id)?.ok_or_else(not_found)?;
    Ok((
        record.source_sha256.filter(|s| !s.is_empty()),
        record.source_size,
    ))
}

/// Asks for the recording, checks it is the same one, points the sermon at
/// it and carries on processing.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or saved.
#[tauri::command]
#[specta::specta]
pub async fn project_find_recording<R: Runtime>(
    app: AppHandle<R>,
    library: State<'_, Library>,
    chooser: State<'_, Chooser>,
    jobs: State<'_, Jobs>,
    id: String,
) -> Result<Option<FindOutcome>, LibraryError> {
    let asked = id.clone();
    let (want, size) = library
        .read(move |reader| expected_sha256(reader, &asked))
        .await?;
    let Some(path) = chooser.ask(Ask::Recording).await else {
        return Ok(None);
    };
    let hashed = tauri::async_runtime::spawn_blocking(move || {
        ss_media::hash::sha256_file(&path, &Cancel::new()).map(|h| (path, h))
    })
    .await
    .map_err(|_| unavailable("Sermon Studio could not read that file. Try again."))?;
    let (path, (identity, sha)) = match hashed {
        Ok(found) => found,
        Err(error) => {
            tracing::info!(%error, "a chosen recording could not be read");
            return Ok(Some(FindOutcome {
                found: false,
                message: "Sermon Studio could not open that file. Check that it is on this computer and not open in another program.".into(),
            }));
        }
    };
    let same = match &want {
        Some(want) => *want == sha,
        // Nothing to compare with: the same size at least.
        None => size.is_none_or(|s| s == identity.size),
    };
    if !same {
        return Ok(Some(FindOutcome {
            found: false,
            message:
                "That is a different recording. Choose the recording this sermon was made from."
                    .into(),
        }));
    }
    let project = id.clone();
    let path_text = path.to_string_lossy().into_owned();
    library
        .write(move |store| {
            store
                .apply(
                    vec![
                        Change::SetSource {
                            project,
                            path: path_text.clone(),
                            size: identity.size,
                            mtime_ns: identity.mtime_ns,
                        },
                        Change::RememberHash {
                            path: path_text,
                            size: identity.size,
                            mtime_ns: identity.mtime_ns,
                            sha256: sha,
                        },
                    ],
                    Durability::Full,
                )
                .map_err(LibraryError::from)
        })
        .await?;
    tracing::info!("a missing recording was found by the person");
    library_changed(&app);
    let handle = jobs.handle();
    let started = tauri::async_runtime::spawn_blocking(move || handle.start_now(&id)).await;
    if !matches!(started, Ok(Ok(()))) {
        return Ok(Some(FindOutcome {
            found: true,
            message: "Found the recording. Select Try again to carry on.".into(),
        }));
    }
    Ok(Some(FindOutcome {
        found: true,
        message: "Found the recording. Processing carries on from where it stopped.".into(),
    }))
}

/// The report's contents: allow-listed, no names, paths or words said.
fn report(
    reader: &Reader,
    probe: &dyn SetupProbe,
    id: &str,
) -> Result<serde_json::Value, LibraryError> {
    let record = reader.project_record(id)?.ok_or_else(not_found)?;
    let settings = crate::settings::read(reader)?;
    // A glance only: the report never waits for hashing.
    let status = serde_json::json!({
        "ffmpeg": probe.ffmpeg(Look::Glance).readiness,
        "speech_model": probe.model(Look::Glance).readiness,
    });
    let message = reader
        .error_message(id)?
        .map(|m| crate::logging::redact(&m, 400));
    let duration = record
        .duration_ms
        .map(|ms| Millis::from_millis(ms).as_secs_f64().round());
    Ok(serde_json::json!({
        "format": "sermon-studio-report-v1",
        "includes_recordings": false,
        "app": { "version": env!("CARGO_PKG_VERSION") },
        "computer": {
            "os": std::env::consts::OS,
            "architecture": std::env::consts::ARCH,
            "processor_threads": std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get),
            "speech_engine_supported": crate::setup::processor_supported(),
        },
        "setup": status,
        "settings": {
            "speed": settings.recognition.speed,
            "device": settings.recognition.device,
            "threads": settings.recognition.threads,
        },
        "recording": {
            "stage": record.stage.as_str(),
            "resume_stage": record.resume_stage.map(Stage::as_str),
            "origin": record.origin,
            "length_seconds": duration,
            "language": record.choice.as_ref().map(|c| c.language.clone()),
            "speed": record.choice.as_ref().map(|c| c.speed.clone()),
            "recording_found": Path::new(&record.source_path).is_file(),
            "message": message,
        },
    }))
}

/// Whether `target` is somewhere a report must not go: over a file, or in
/// the sermon's or the library's folder.
fn refused_target(target: &Path, folders: &[PathBuf]) -> bool {
    target.exists() || folders.iter().any(|f| target.starts_with(f))
}

/// Saves a report for support about this sermon's processing, where the
/// person chooses. `None` when the person cancelled.
///
/// # Errors
///
/// [`LibraryError`] if the report could not be made or saved.
#[tauri::command]
#[specta::specta]
pub async fn project_save_report(
    library: State<'_, Library>,
    setup: State<'_, Setup>,
    chooser: State<'_, Chooser>,
    id: String,
) -> Result<Option<ReportSaved>, LibraryError> {
    let Some(target) = chooser
        .ask(Ask::SaveReport {
            file_name: "sermon-studio-report.json".into(),
        })
        .await
    else {
        return Ok(None);
    };
    let library_folder = library.path().parent().map(Path::to_owned);
    let probe = setup.probe();
    let saved = library
        .read(move |reader| {
            let record = reader.project_record(&id)?.ok_or_else(not_found)?;
            let mut folders = vec![PathBuf::from(&record.folder)];
            folders.extend(record.work_folder.map(PathBuf::from));
            folders.extend(library_folder);
            if refused_target(&target, &folders) {
                return Err(unavailable(
                    "Save the report as a new file, somewhere other than the sermon's or the library's folder.",
                ));
            }
            let body = report(reader, probe.as_ref(), &id)?;
            let text = serde_json::to_string_pretty(&body)
                .map_err(|_| unavailable("The report could not be made."))?;
            ss_core::atomic::atomic_write_text(&target, &text).map_err(|error| {
                tracing::warn!(%error, "a report could not be saved");
                unavailable("The report could not be saved there. Choose another folder.")
            })?;
            Ok(ReportSaved {
                file_name: target
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            })
        })
        .await?;
    tracing::info!("a report for support was saved");
    Ok(Some(saved))
}

#[cfg(test)]
mod tests;
