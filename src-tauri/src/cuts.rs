//! The Boundaries page: where each sermon section starts and ends.
//!
//! - [`boundaries_open`]: everything the page shows, read once: the
//!   suggestion with how sure it is, its reasons, the words heard and other
//!   times; the parts of the service (best guesses) for the waveform, the
//!   What we heard table and Parts of the service; the service's lines to
//!   choose the sermon from, each with its words at the times recognition
//!   heard them (none for a service 1.1.1 recognised); and the sections
//!   (1.1.1 `ui/cut_review.py`).
//! - [`cut_set_bounds`]: moves a section's start and end. Its text is
//!   never discarded (1.1.1 cleared it, `ui/cut_review.py:716`): the lines
//!   stay as they are until the section is approved again, and then the job
//!   queue hides the lines now outside, keeps the rest, and hears only audio
//!   the section never had ([`ss_pipeline::stages::sermon_merge`]). A section
//!   a person corrected is moved only when the person confirms.
//! - [`cut_approve`]: approves a section and starts the job that writes its
//!   transcript, or says why it cannot.
//! - [`cut_add`], [`cut_rename`] and [`cut_delete`]: several sections, as
//!   1.1.1's Add another section, with names. Deleting one with text asks
//!   first, since it cannot be undone.
//!
//! Every change is one row and is logged by the store. The interface sees
//! times in milliseconds and never a path.

use serde::{Deserialize, Serialize};
use ss_core::Millis;
use ss_core::json::{self, Value};
use ss_pipeline::checkpoints::first_artifact_sha256;
use ss_pipeline::chunks;
use ss_pipeline::detector::{Evidence, Level, Proposal, TextSegment};
use ss_pipeline::stages::keys;
use ss_pipeline::structure::{self, Region, SectionLabel};
use ss_store::{Change, CutDetail, Durability, NewCut, Reader, StoreError};
use tauri::{AppHandle, Runtime, State};
use tauri_specta::Event;

use crate::bridge::{EventSequence, LibraryChanged};
use crate::jobs::Jobs;
use crate::library::{Library, LibraryError};

fn unavailable(message: impl Into<String>) -> LibraryError {
    LibraryError::Unavailable {
        message: message.into(),
    }
}

fn not_found() -> LibraryError {
    unavailable("This sermon is not in the library.")
}

fn ms(value: i64) -> u32 {
    u32::try_from(value.max(0)).unwrap_or(u32::MAX)
}

fn secs_ms(seconds: f64) -> u32 {
    Millis::from_secs_f64(seconds).map_or(0, |m| ms(m.as_millis()))
}

// ---------------------------------------------------------------------------
// What the page shows
// ---------------------------------------------------------------------------

/// How sure the suggestion is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Sureness {
    High,
    Medium,
    Low,
}

/// A line heard in the service that led to the suggestion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HeardCue {
    /// When the line starts, from the start of the recording.
    pub time_ms: u32,
    /// What it suggests: "Sermon start", "Closing prayer".
    pub label: String,
    /// The words, without the white space around them.
    pub text: String,
}

/// Where the sermon seems to start and end (1.1.1 `proposals[0]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub start_ms: u32,
    pub end_ms: u32,
    pub sure: Sureness,
    /// "High", "Medium" or "Low", as 1.1.1 says it.
    pub sure_words: String,
    /// Why these times, in plain sentences.
    pub reasons: Vec<String>,
    /// Up to five lines heard that point to these times.
    pub heard: Vec<HeardCue>,
    /// Other places the sermon might start or end, two of each.
    pub other_starts: Vec<HeardCue>,
    pub other_ends: Vec<HeardCue>,
}

/// The kind of a part of the service, for its colour and name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PartKind {
    Music,
    Scripture,
    Prayer,
    Preaching,
    Other,
}

/// A run of the same kind of activity (1.1.1 `waveform.merge_sections`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub start_ms: u32,
    pub end_ms: u32,
    pub kind: PartKind,
}

/// Thirty seconds of the service and what was heard in it (Parts of the
/// service, best guess).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PartGuess {
    pub start_ms: u32,
    pub end_ms: u32,
    /// "music, Scripture", as 1.1.1 lists them.
    pub labels: String,
    /// Why, in plain sentences.
    pub evidence: Vec<String>,
    /// What it could also be, or empty.
    pub could_be: String,
}

/// A word heard in the service, with its times as recognition heard it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HeardWord {
    pub start_ms: u32,
    pub end_ms: u32,
    /// The word, without the white space around it.
    pub text: String,
}

/// One line of the whole-service transcript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ServiceLine {
    pub start_ms: u32,
    pub end_ms: u32,
    pub text: String,
    /// Its words with their true times, in order. Empty when the line has
    /// none: version 1.1.1 kept no word times.
    pub words: Vec<HeardWord>,
}

/// A sermon section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    /// `cut_1` and so on.
    pub id: String,
    pub name: String,
    pub start_ms: u32,
    pub end_ms: u32,
    pub approved: bool,
    /// A person corrected its text: moving it asks first.
    pub edited: bool,
    /// Lines of its transcript inside its bounds.
    pub lines: u32,
    /// Lines kept but hidden, outside its bounds.
    pub hidden_lines: u32,
    /// It has a transcript made for other bounds, brought up to date when
    /// it is approved.
    pub text_to_update: bool,
}

impl From<CutDetail> for Section {
    fn from(c: CutDetail) -> Self {
        let has_text = c.lines + c.hidden_lines > 0 || c.text_bounds.is_some();
        Self {
            text_to_update: has_text && c.text_bounds != Some((c.start_ms, c.end_ms)),
            id: c.id,
            name: c.name,
            start_ms: ms(c.start_ms),
            end_ms: ms(c.end_ms),
            approved: c.approved,
            edited: c.human_edited,
            lines: ms(c.lines),
            hidden_lines: ms(c.hidden_lines),
        }
    }
}

/// Everything the Boundaries page shows for one sermon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Boundaries {
    /// The recording's length.
    pub duration_ms: u32,
    /// The best suggestion, or none when nothing could be suggested.
    pub suggestion: Option<Suggestion>,
    /// Runs of the same kind of activity, for the waveform and What we heard.
    pub parts: Vec<Part>,
    /// Parts of the service, thirty seconds at a time.
    pub guesses: Vec<PartGuess>,
    /// The whole-service transcript.
    pub lines: Vec<ServiceLine>,
    pub sections: Vec<Section>,
    /// The section to show first: the first not approved, or the first.
    pub open: String,
}

fn sureness(level: Level) -> (Sureness, &'static str) {
    match level {
        Level::High => (Sureness::High, "High"),
        Level::Medium => (Sureness::Medium, "Medium"),
        Level::Low => (Sureness::Low, "Low"),
    }
}

fn heard(evidence: &Evidence) -> HeardCue {
    HeardCue {
        time_ms: secs_ms(evidence.time),
        label: evidence.label.clone(),
        text: evidence.text.clone(),
    }
}

/// 1.1.1's best proposal, as the page shows it.
fn suggestion(proposals: &Value) -> Option<Suggestion> {
    let proposals: Vec<Proposal> = json::from_value(proposals)
        .map_err(|error| tracing::warn!(%error, "the saved proposals could not be read"))
        .ok()?;
    let top = proposals.first()?;
    let (sure, words) = sureness(top.level);
    Some(Suggestion {
        start_ms: secs_ms(top.start),
        end_ms: secs_ms(top.end),
        sure,
        sure_words: words.to_owned(),
        reasons: top.reasons.clone(),
        heard: top.evidence.iter().take(5).map(heard).collect(),
        other_starts: top.start_alternatives.iter().take(2).map(heard).collect(),
        other_ends: top.end_alternatives.iter().take(2).map(heard).collect(),
    })
}

/// The colour group for a region's labels (1.1.1 `waveform.section_kind`):
/// the first of Scripture, prayer, music, preaching that it has, else other.
fn kind_of(labels: &[SectionLabel]) -> PartKind {
    const ORDER: [(SectionLabel, PartKind); 4] = [
        (SectionLabel::Scripture, PartKind::Scripture),
        (SectionLabel::Prayer, PartKind::Prayer),
        (SectionLabel::Music, PartKind::Music),
        (SectionLabel::Preaching, PartKind::Preaching),
    ];
    ORDER
        .iter()
        .find(|(label, _)| labels.contains(label))
        .map_or(PartKind::Other, |(_, kind)| *kind)
}

/// Runs of regions of the same kind, joined (1.1.1 `merge_sections`).
fn parts(regions: &[Region]) -> Vec<Part> {
    let mut runs: Vec<Part> = Vec::new();
    for region in regions {
        let kind = kind_of(&region.labels);
        let (start, end) = (secs_ms(region.start), secs_ms(region.end));
        match runs.last_mut() {
            Some(last) if last.kind == kind && last.end_ms == start => last.end_ms = end,
            _ => runs.push(Part {
                start_ms: start,
                end_ms: end,
                kind,
            }),
        }
    }
    runs
}

fn label_names(labels: &[SectionLabel]) -> String {
    labels
        .iter()
        .filter_map(|l| match json::to_value(l) {
            Ok(Value::String(name)) => Some(name),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn guess(region: &Region) -> PartGuess {
    PartGuess {
        start_ms: secs_ms(region.start),
        end_ms: secs_ms(region.end),
        labels: label_names(&region.labels),
        evidence: region.evidence.clone(),
        could_be: label_names(&region.alternatives),
    }
}

/// The section to open: the first not approved, or the first.
fn first_open(sections: &[Section]) -> String {
    sections
        .iter()
        .find(|s| !s.approved)
        .or_else(|| sections.first())
        .map(|s| s.id.clone())
        .unwrap_or_default()
}

pub(crate) fn read_boundaries(reader: &Reader, id: &str) -> Result<Boundaries, LibraryError> {
    let record = reader.project_record(id)?.ok_or_else(not_found)?;
    let duration = record.duration_ms.unwrap_or(0);
    let lines = reader.service_lines(id)?;
    let segments: Vec<TextSegment> = lines
        .iter()
        .map(|l| {
            TextSegment::from_millis(
                Millis::from_millis(l.start_ms),
                Millis::from_millis(l.end_ms),
                l.text.as_str(),
            )
        })
        .collect();
    #[allow(clippy::cast_precision_loss)]
    let regions = structure::analyze(&segments, duration as f64 / 1000.0);
    let sections: Vec<Section> = reader
        .cut_details(id)?
        .into_iter()
        .map(Section::from)
        .collect();
    let mut lines: Vec<ServiceLine> = lines
        .into_iter()
        .filter(|l| 0 <= l.start_ms && l.start_ms < l.end_ms && l.end_ms <= duration)
        .map(|l| ServiceLine {
            start_ms: ms(l.start_ms),
            end_ms: ms(l.end_ms),
            text: l.text.trim().to_owned(),
            words: Vec::new(),
        })
        .collect();
    give_words(&mut lines, timed_words(reader, id, duration)?);
    Ok(Boundaries {
        duration_ms: ms(duration),
        suggestion: suggestion(&reader.proposals(id)?),
        parts: parts(&regions),
        guesses: regions.iter().map(guess).collect(),
        lines,
        open: first_open(&sections),
        sections,
    })
}

/// The service's words with their true times, from the `service/chunks`
/// receipt recognition wrote. None for a service version 1.1.1 recognised
/// (it kept no word times), or for words heard from other working audio
/// than the recording's now.
fn timed_words(reader: &Reader, id: &str, duration: i64) -> Result<Vec<HeardWord>, LibraryError> {
    let Some(record) = reader.receipt(id, keys::SERVICE_CHUNKS)? else {
        return Ok(Vec::new());
    };
    let heard_from = record
        .get("inputs")
        .and_then(|i| i.get("audio"))
        .and_then(Value::as_str);
    if let Some(heard_from) = heard_from {
        let audio = reader.receipt(id, keys::SERVICE_AUDIO)?;
        if audio.as_ref().and_then(first_artifact_sha256) != Some(heard_from) {
            return Ok(Vec::new());
        }
    }
    Ok(
        chunks::service_words(&record, Millis::from_millis(duration))
            .into_iter()
            .filter_map(|w| {
                let text = w.text.trim();
                (!text.is_empty() && w.start <= w.end).then(|| HeardWord {
                    start_ms: ms(w.start.as_millis()),
                    end_ms: ms(w.end.as_millis()),
                    text: text.to_owned(),
                })
            })
            .collect(),
    )
}

/// Gives each line the words whose middle is within it. Lines and words
/// are both in time order.
fn give_words(lines: &mut [ServiceLine], words: Vec<HeardWord>) {
    let mut at = 0;
    for word in words {
        let mid2 = u64::from(word.start_ms) + u64::from(word.end_ms);
        while lines
            .get(at)
            .is_some_and(|l| 2 * u64::from(l.end_ms) < mid2)
        {
            at += 1;
        }
        let Some(line) = lines.get_mut(at) else {
            break;
        };
        if 2 * u64::from(line.start_ms) <= mid2 {
            line.words.push(word);
        }
    }
}

/// What the Boundaries page shows for sermon `id`.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or has no such sermon.
#[tauri::command]
#[specta::specta]
pub async fn boundaries_open(
    library: State<'_, Library>,
    id: String,
) -> Result<Boundaries, LibraryError> {
    library
        .read(move |reader| read_boundaries(reader, &id))
        .await
}

// ---------------------------------------------------------------------------
// Changes
// ---------------------------------------------------------------------------

/// What happened to a change a person asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SectionChange {
    /// It was saved.
    pub done: bool,
    /// Why it was not, in words for a volunteer; or, with `ask`, the
    /// question to ask first.
    pub message: Option<String>,
    /// The section has text a person corrected or cannot get back: ask,
    /// and send the change again with `confirmed`.
    pub ask: bool,
    /// The sections as they are now.
    pub sections: Vec<Section>,
}

/// The question asked before moving a section a person corrected.
pub const ASK_MOVE: &str = "You corrected the transcript of this section. If you move its start or end, every correction is kept. Lines outside the new times are hidden, not deleted, and come back if you move the times back. A copy of the transcript as it is now is kept as a version.";

/// The question asked before deleting a section with a transcript.
pub const ASK_DELETE: &str = "This section has a transcript. Deleting the section deletes its transcript too, and this cannot be undone.";

fn sections_of(reader: &Reader, id: &str) -> Result<Vec<Section>, LibraryError> {
    if reader.project_record(id)?.is_none() {
        return Err(not_found());
    }
    Ok(reader
        .cut_details(id)?
        .into_iter()
        .map(Section::from)
        .collect())
}

fn detail(reader: &Reader, id: &str, cut: &str) -> Result<CutDetail, LibraryError> {
    reader
        .cut_details(id)?
        .into_iter()
        .find(|c| c.id == cut)
        .ok_or_else(|| unavailable("That section is not in this sermon any more."))
}

/// Applies `changes`; a refusal becomes the answer's message.
fn save(
    store: &ss_store::Store,
    id: &str,
    changes: Vec<Change>,
) -> Result<SectionChange, LibraryError> {
    let (done, message) = match store.apply(changes, Durability::Normal) {
        Ok(_) => (true, None),
        Err(StoreError::Refused(why)) => (false, Some(why)),
        Err(StoreError::NotFound { what: "section" }) => (
            false,
            Some("That section is not in this sermon any more.".to_owned()),
        ),
        Err(other) => return Err(other.into()),
    };
    let reader = store.reader()?;
    Ok(SectionChange {
        done,
        message,
        ask: false,
        sections: sections_of(&reader, id)?,
    })
}

fn changed<R: Runtime>(app: &AppHandle<R>, sequence: &EventSequence) {
    let at = sequence.next();
    if let Err(error) = (LibraryChanged { sequence: at }).emit(app) {
        tracing::warn!(%error, "the library change could not be sent");
    }
}

/// Moves section `cut` of sermon `id` to `start_ms`..`end_ms`. It is no
/// longer approved, and its lines stay as they are until it is approved
/// again. A section a person corrected is only moved when `confirmed`;
/// otherwise the answer asks.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or saved. Times that
/// cannot be used are an answer with a message, not an error.
#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn cut_set_bounds<R: Runtime>(
    app: AppHandle<R>,
    library: State<'_, Library>,
    sequence: State<'_, EventSequence>,
    id: String,
    cut: String,
    start_ms: u32,
    end_ms: u32,
    confirmed: bool,
) -> Result<SectionChange, LibraryError> {
    let (answer, was_approved) = library
        .write(move |store| {
            let reader = store.reader()?;
            let before = detail(&reader, &id, &cut)?;
            let same = (before.start_ms, before.end_ms) == (i64::from(start_ms), i64::from(end_ms));
            if before.human_edited && !confirmed && !same {
                return Ok((
                    SectionChange {
                        done: false,
                        message: Some(ASK_MOVE.to_owned()),
                        ask: true,
                        sections: sections_of(&reader, &id)?,
                    },
                    false,
                ));
            }
            let answer = save(
                store,
                &id,
                vec![Change::SetCutBounds {
                    project: id.clone(),
                    cut,
                    start_ms: i64::from(start_ms),
                    end_ms: i64::from(end_ms),
                }],
            )?;
            Ok((answer, before.approved && !same))
        })
        .await?;
    if was_approved && answer.done {
        changed(&app, &sequence);
    }
    Ok(answer)
}

/// Approves section `cut` of sermon `id` and starts the job that writes
/// its transcript (only where it is missing or its bounds moved). When it
/// cannot, the answer says why.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or saved.
#[tauri::command]
#[specta::specta]
pub async fn cut_approve<R: Runtime>(
    app: AppHandle<R>,
    library: State<'_, Library>,
    sequence: State<'_, EventSequence>,
    jobs: State<'_, Jobs>,
    id: String,
    cut: String,
) -> Result<SectionChange, LibraryError> {
    let jobs = jobs.handle();
    let answer = library
        .write(move |store| {
            let reader = store.reader()?;
            let record = reader.project_record(&id)?.ok_or_else(not_found)?;
            let refuse = |message: &str| -> Result<SectionChange, LibraryError> {
                Ok(SectionChange {
                    done: false,
                    message: Some(message.to_owned()),
                    ask: false,
                    sections: sections_of(&reader, &id)?,
                })
            };
            if !record.service_analysis_complete {
                return refuse(
                    "Sermon Studio has not finished listening to the service. Process the recording first.",
                );
            }
            if jobs.is_queued(&id) {
                return refuse(
                    "This recording is being processed. Approve the boundaries when it has finished.",
                );
            }
            detail(&reader, &id, &cut)?;
            let answer = save(
                store,
                &id,
                vec![Change::SetCutApproved {
                    project: id.clone(),
                    cut,
                    approved: true,
                }],
            )?;
            if answer.done {
                jobs.start_now(&id)?;
            }
            Ok(answer)
        })
        .await?;
    if answer.done {
        changed(&app, &sequence);
    }
    Ok(answer)
}

/// Adds a section to sermon `id` (1.1.1 Add another section): named
/// `name`, or "Section 2" and so on, over `start_ms`..`end_ms`, or the
/// whole recording.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or saved.
#[tauri::command]
#[specta::specta]
pub async fn cut_add<R: Runtime>(
    app: AppHandle<R>,
    library: State<'_, Library>,
    sequence: State<'_, EventSequence>,
    id: String,
    name: Option<String>,
    start_ms: Option<u32>,
    end_ms: Option<u32>,
) -> Result<SectionChange, LibraryError> {
    let answer = library
        .write(move |store| {
            let reader = store.reader()?;
            let record = reader.project_record(&id)?.ok_or_else(not_found)?;
            let cut = reader.free_cut_id(&id)?;
            let count = reader.cut_details(&id)?.len();
            let name = name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| format!("Section {}", count + 1));
            let duration = record.duration_ms.unwrap_or(0);
            save(
                store,
                &id,
                vec![Change::AddCut {
                    project: id.clone(),
                    cut: NewCut {
                        id: cut,
                        name,
                        start_ms: start_ms.map_or(0, i64::from),
                        end_ms: end_ms.map_or(duration, i64::from),
                    },
                }],
            )
        })
        .await?;
    if answer.done {
        changed(&app, &sequence);
    }
    Ok(answer)
}

/// Renames section `cut` of sermon `id`.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or saved.
#[tauri::command]
#[specta::specta]
pub async fn cut_rename(
    library: State<'_, Library>,
    id: String,
    cut: String,
    name: String,
) -> Result<SectionChange, LibraryError> {
    library
        .write(move |store| {
            save(
                store,
                &id,
                vec![Change::RenameCut {
                    project: id.clone(),
                    cut,
                    name,
                }],
            )
        })
        .await
}

/// Deletes section `cut` of sermon `id`. One with a transcript is only
/// deleted when `confirmed`; otherwise the answer asks.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read or saved.
#[tauri::command]
#[specta::specta]
pub async fn cut_delete<R: Runtime>(
    app: AppHandle<R>,
    library: State<'_, Library>,
    sequence: State<'_, EventSequence>,
    id: String,
    cut: String,
    confirmed: bool,
) -> Result<SectionChange, LibraryError> {
    let answer = library
        .write(move |store| {
            let reader = store.reader()?;
            let before = detail(&reader, &id, &cut)?;
            let has_text = before.lines + before.hidden_lines > 0;
            if has_text && !confirmed {
                return Ok(SectionChange {
                    done: false,
                    message: Some(ASK_DELETE.to_owned()),
                    ask: true,
                    sections: sections_of(&reader, &id)?,
                });
            }
            save(
                store,
                &id,
                vec![Change::DeleteCut {
                    project: id.clone(),
                    cut,
                }],
            )
        })
        .await?;
    if answer.done {
        changed(&app, &sequence);
    }
    Ok(answer)
}

#[cfg(test)]
mod tests;
