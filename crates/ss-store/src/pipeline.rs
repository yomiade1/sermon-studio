//! What the processing pipeline writes: its stage, the service's lines,
//! the boundary proposals, a cut's recognised transcript, a relinked
//! recording and the folder for new files; and what the job queue reads
//! back.
//!
//! Each is a row-level change: one project's row, one cut's cues, or one
//! project's service lines, never the whole project. None is logged in
//! the change log, which holds what a person changed: what the pipeline
//! did is in its receipts and is never undone. Progress is never written
//! here at all.
//!
//! A cut's transcript is refused, with nothing changed, when a person has
//! edited any of its text ([`StoreError::EditedText`]). The words as
//! first recognised go to `heard_text` as well as `text`; an edit later
//! changes only `text`.

use rusqlite::{Connection, OptionalExtension, params};
use ss_core::Stage;
use ss_core::json::Value;

use crate::error::{Result, StoreError};
use crate::legacy::shape::Shape;
use crate::read::Reader;

/// A timed line of the service, in milliseconds from its start.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// One recognised word, in milliseconds from the cut's start.
#[derive(Debug, Clone, PartialEq)]
pub struct RecognisedWord {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub probability: f64,
}

/// One recognised line of a cut, in milliseconds from the cut's start
/// (as 1.1.1 stores cue times).
#[derive(Debug, Clone, PartialEq)]
pub struct RecognisedCue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub words: Vec<RecognisedWord>,
}

/// A cut the pipeline makes from its best proposal (1.1.1
/// `process_service_analysis`: `cut_1`, not yet approved).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewCut {
    pub id: String,
    pub name: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

/// What the job queue needs to know about a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRecord {
    pub id: String,
    /// The project folder as recorded (for a 1.1.1 project, its folder in
    /// the old output, which is only read).
    pub folder: String,
    /// Where this build writes the project's new files, when that is not
    /// `folder` (a continued 1.1.1 project).
    pub work_folder: Option<String>,
    pub source_path: String,
    pub source_size: Option<i64>,
    pub source_mtime_ns: Option<i64>,
    pub source_sha256: Option<String>,
    pub stage: Stage,
    pub resume_stage: Option<Stage>,
    pub duration_ms: Option<i64>,
    pub service_analysis_complete: bool,
    /// `new`, or where an import found it (`legacy`, `legacy-folder`).
    pub origin: String,
    /// How a person asked for it to be recognised, if they did.
    pub choice: Option<JobChoice>,
    /// Someone asked for it to be processed and it has not finished,
    /// failed or been paused or stopped since.
    pub requested: bool,
}

/// How to recognise a recording, as chosen when it was added or started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobChoice {
    /// An ISO 639-1 code, or `auto`.
    pub language: String,
    /// `faster`, `balanced` or `mostAccurate`.
    pub speed: String,
}

impl ProjectRecord {
    /// Whether 1.1.1 made this project, so its folder must not be written.
    #[must_use]
    pub fn is_legacy(&self) -> bool {
        self.origin.starts_with("legacy")
    }
}

/// A cut as the pipeline sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutState {
    pub key: i64,
    pub id: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub approved: bool,
    /// A person edited the cut's text (or any of its cues).
    pub human_edited: bool,
    pub transcription_complete: bool,
    /// The bounds the present text was made for (1.1.1 `audio_bounds`).
    pub text_bounds: Option<(i64, i64)>,
    /// The stretch of the service its lines, shown and hidden, come from;
    /// `text_bounds` until its bounds first move.
    pub held: Option<(i64, i64)>,
}

/// A recognised word as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredWord {
    pub index: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub probability: Option<f64>,
}

/// A remembered checksum's file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashedFile {
    pub path: String,
    pub size: i64,
    pub mtime_ns: i64,
}

fn shape_of(conn: &Connection, sql: &str, key: &dyn rusqlite::ToSql) -> Result<Option<Shape>> {
    let extra: Option<Option<String>> = conn
        .prepare_cached(sql)?
        .query_row([key], |r| r.get(0))
        .optional()?;
    match extra {
        None => Ok(None),
        Some(extra) => Ok(Some(Shape::from_extra(extra.as_deref())?)),
    }
}

fn project_shape(conn: &Connection, project: &str) -> Result<Shape> {
    shape_of(conn, "SELECT extra FROM projects WHERE id = ?1", &project)?
        .ok_or(StoreError::NotFound { what: "recording" })
}

fn save_project_shape(conn: &Connection, project: &str, shape: &Shape, now: i64) -> Result<()> {
    conn.prepare_cached("UPDATE projects SET extra = ?2, updated_at_ms = ?3 WHERE id = ?1")?
        .execute(params![project, shape.to_extra(), now])?;
    Ok(())
}

/// `SetJobStage`.
pub(crate) fn set_job_stage(
    conn: &Connection,
    project: &str,
    stage: Stage,
    resume_stage: Option<Stage>,
    error_message: Option<&str>,
    now: i64,
) -> Result<()> {
    let mut shape = project_shape(conn, project)?;
    for key in ["stage", "resume_stage", "error_message"] {
        shape.forget(key);
    }
    conn.prepare_cached(
        "UPDATE projects SET stage = ?2, resume_stage = ?3, error_message = ?4, extra = ?5, updated_at_ms = ?6
         WHERE id = ?1",
    )?
    .execute(params![
        project,
        stage.as_str(),
        resume_stage.map(Stage::as_str),
        error_message,
        shape.to_extra(),
        now
    ])?;
    Ok(())
}

/// `SetServiceLines`.
pub(crate) fn set_service_lines(
    conn: &Connection,
    project: &str,
    lines: &[Line],
    duration_ms: Option<i64>,
    now: i64,
) -> Result<()> {
    let mut shape = project_shape(conn, project)?;
    for key in ["service_segments", "service_analysis_complete", "duration"] {
        shape.forget(key);
    }
    conn.prepare_cached("DELETE FROM service_segments WHERE project = ?1")?
        .execute([project])?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO service_segments (project, ord, start_ms, end_ms, text) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (ord, line) in lines.iter().enumerate() {
        insert.execute(params![
            project,
            i64::try_from(ord).unwrap_or(i64::MAX),
            line.start_ms,
            line.end_ms,
            line.text
        ])?;
    }
    conn.prepare_cached(
        "UPDATE projects SET service_analysis_complete = 1, duration_ms = COALESCE(?2, duration_ms) WHERE id = ?1",
    )?
    .execute(params![project, duration_ms])?;
    save_project_shape(conn, project, &shape, now)
}

/// `SetProposals`.
pub(crate) fn set_proposals(
    conn: &Connection,
    project: &str,
    proposals: &Value,
    first_cut: Option<&NewCut>,
    now: i64,
) -> Result<()> {
    let mut shape = project_shape(conn, project)?;
    shape.forget("proposals");
    shape.rest.insert("proposals", proposals.clone());
    save_project_shape(conn, project, &shape, now)?;
    if let Some(cut) = first_cut {
        if cut.end_ms <= cut.start_ms || cut.start_ms < 0 {
            return Err(StoreError::Refused(
                "The end time must come after the start time.".into(),
            ));
        }
        // Only when the project has no cut yet: a cut a person made or
        // moved is never replaced.
        conn.prepare_cached(
            "INSERT INTO cuts (project, position, id, name, start_ms, end_ms, approved)
             SELECT ?1, 0, ?2, ?3, ?4, ?5, 0 WHERE NOT EXISTS (SELECT 1 FROM cuts WHERE project = ?1)",
        )?
        .execute(params![
            project,
            cut.id,
            cut.name,
            cut.start_ms,
            cut.end_ms
        ])?;
    }
    Ok(())
}

/// `SetCutTranscript`.
pub(crate) fn set_cut_transcript(
    conn: &Connection,
    project: &str,
    cut: &str,
    text_bounds: (i64, i64),
    cues: &[RecognisedCue],
    now: i64,
) -> Result<()> {
    let found: Option<(i64, bool, Option<String>)> = conn
        .prepare_cached("SELECT key, human_edited, extra FROM cuts WHERE project = ?1 AND id = ?2")?
        .query_row(params![project, cut], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;
    let Some((key, cut_edited, extra)) = found else {
        return Err(StoreError::NotFound { what: "sermon" });
    };
    let cue_edited: bool = conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM cues WHERE cut = ?1 AND human_edited = 1)")?
        .query_row([key], |r| r.get(0))?;
    if cut_edited || cue_edited {
        return Err(StoreError::EditedText);
    }
    let mut shape = Shape::from_extra(extra.as_deref())?;
    // These described the text being replaced.
    for k in [
        "segments",
        "transcript_state",
        "raw_text",
        "transcription_complete",
        "audio_bounds",
    ] {
        shape.forget(k);
    }
    conn.prepare_cached("DELETE FROM cues WHERE cut = ?1")?
        .execute([key])?;
    let mut insert_cue = conn.prepare_cached(
        "INSERT INTO cues (cut, ord, start_ms, end_ms, text, heard_text) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
    )?;
    let mut insert_word = conn.prepare_cached(
        "INSERT INTO words (cue, idx, start_ms, end_ms, text, probability) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (ord, cue) in cues.iter().enumerate() {
        insert_cue.execute(params![
            key,
            i64::try_from(ord).unwrap_or(i64::MAX),
            cue.start_ms,
            cue.end_ms,
            cue.text
        ])?;
        let id = conn.last_insert_rowid();
        for (idx, word) in cue.words.iter().enumerate() {
            insert_word.execute(params![
                id,
                i64::try_from(idx).unwrap_or(i64::MAX),
                word.start_ms,
                word.end_ms,
                word.text,
                word.probability
            ])?;
        }
    }
    conn.prepare_cached(
        "UPDATE cuts SET transcription_complete = 1, audio_start_ms = ?2, audio_end_ms = ?3,
            held_start_ms = NULL, held_end_ms = NULL, extra = ?4 WHERE key = ?1",
    )?
    .execute(params![key, text_bounds.0, text_bounds.1, shape.to_extra()])?;
    conn.prepare_cached("UPDATE projects SET updated_at_ms = ?2 WHERE id = ?1")?
        .execute(params![project, now])?;
    Ok(())
}

/// `SetSource`: the recording was found somewhere else, with the same
/// contents.
pub(crate) fn set_source(
    conn: &Connection,
    project: &str,
    path: &str,
    size: i64,
    mtime_ns: i64,
    now: i64,
) -> Result<()> {
    let mut shape = project_shape(conn, project)?;
    shape.forget("source_path");
    let mut nested = shape.take_nested("source_identity");
    for key in ["path", "size", "mtime_ns"] {
        nested.forget(key);
    }
    shape.nested.push(("source_identity".to_owned(), nested));
    conn.prepare_cached(
        "UPDATE projects SET source_path = ?2, source_size = ?3, source_mtime_ns = ?4, extra = ?5, updated_at_ms = ?6
         WHERE id = ?1",
    )?
    .execute(params![
        project,
        path,
        size,
        mtime_ns,
        shape.to_extra(),
        now
    ])?;
    Ok(())
}

/// `SetWorkFolder`.
pub(crate) fn set_work_folder(conn: &Connection, project: &str, folder: &str) -> Result<()> {
    let n = conn
        .prepare_cached("UPDATE projects SET work_folder = ?2 WHERE id = ?1")?
        .execute(params![project, folder])?;
    if n == 0 {
        return Err(StoreError::NotFound { what: "recording" });
    }
    Ok(())
}

/// `SetDuration`.
pub(crate) fn set_duration(conn: &Connection, project: &str, duration_ms: i64) -> Result<()> {
    let mut shape = project_shape(conn, project)?;
    shape.forget("duration");
    let n = conn
        .prepare_cached("UPDATE projects SET duration_ms = ?2, extra = ?3 WHERE id = ?1")?
        .execute(params![project, duration_ms, shape.to_extra()])?;
    if n == 0 {
        return Err(StoreError::NotFound { what: "recording" });
    }
    Ok(())
}

/// `SetMetadataEvidence`.
pub(crate) fn set_metadata_evidence(
    conn: &Connection,
    project: &str,
    field: &str,
    evidence: &Value,
) -> Result<()> {
    let mut shape = project_shape(conn, project)?;
    let mut kept = shape
        .rest
        .remove(EVIDENCE)
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    kept.insert(field, evidence.clone());
    shape.rest.insert(EVIDENCE, Value::Object(kept));
    shape.absent.retain(|k| k != EVIDENCE);
    conn.prepare_cached("UPDATE projects SET extra = ?2 WHERE id = ?1")?
        .execute(params![project, shape.to_extra()])?;
    Ok(())
}

/// Where 1.1.1 keeps where each detail came from.
const EVIDENCE: &str = "metadata_evidence";

/// `SetJobChoice`.
pub(crate) fn set_job_choice(conn: &Connection, project: &str, choice: &JobChoice) -> Result<()> {
    let n = conn
        .prepare_cached("UPDATE projects SET job_language = ?2, job_speed = ?3 WHERE id = ?1")?
        .execute(params![project, choice.language, choice.speed])?;
    if n == 0 {
        return Err(StoreError::NotFound { what: "recording" });
    }
    Ok(())
}

/// `RequestJob`: a place at the back of the line, kept if it has one.
pub(crate) fn request_job(conn: &Connection, project: &str, requested: bool) -> Result<()> {
    let n = if requested {
        conn.prepare_cached(
            "UPDATE projects SET job_requested = COALESCE(job_requested,
                (SELECT COALESCE(MAX(job_requested), 0) + 1 FROM projects))
             WHERE id = ?1",
        )?
        .execute([project])?
    } else {
        conn.prepare_cached("UPDATE projects SET job_requested = NULL WHERE id = ?1")?
            .execute([project])?
    };
    if n == 0 {
        return Err(StoreError::NotFound { what: "recording" });
    }
    Ok(())
}

impl Reader {
    /// The recordings someone asked to be processed that have not
    /// finished, failed or been paused or stopped, in the order asked.
    /// Removed ones are left out.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn requested_jobs(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id FROM projects WHERE job_requested IS NOT NULL AND hidden = 0
             ORDER BY job_requested, id",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What the job queue needs to know about `project`.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn project_record(&self, project: &str) -> Result<Option<ProjectRecord>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT id, folder, work_folder, source_path, source_size, source_mtime_ns, source_sha256,
                    stage, resume_stage, duration_ms, service_analysis_complete, origin,
                    job_language, job_speed, job_requested IS NOT NULL
                 FROM projects WHERE id = ?1",
            )?
            .query_row([project], |r| {
                Ok(ProjectRecord {
                    id: r.get(0)?,
                    folder: r.get(1)?,
                    work_folder: r.get(2)?,
                    source_path: r.get(3)?,
                    source_size: r.get(4)?,
                    source_mtime_ns: r.get(5)?,
                    source_sha256: r.get(6)?,
                    stage: Stage::from_legacy(r.get::<_, Option<String>>(7)?.as_deref()),
                    resume_stage: r
                        .get::<_, Option<String>>(8)?
                        .and_then(|s| Stage::parse(&s).ok()),
                    duration_ms: r.get(9)?,
                    service_analysis_complete: r.get(10)?,
                    origin: r.get(11)?,
                    choice: match (r.get(12)?, r.get(13)?) {
                        (Some(language), Some(speed)) => Some(JobChoice { language, speed }),
                        _ => None,
                    },
                    requested: r.get(14)?,
                })
            })
            .optional()?)
    }

    /// Why processing last failed, in words for a volunteer, if it did.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn error_message(&self, project: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT error_message FROM projects WHERE id = ?1")?
            .query_row([project], |r| r.get::<_, Option<String>>(0))
            .optional()?
            .flatten()
            .filter(|m| !m.trim().is_empty()))
    }

    /// Where each detail came from (1.1.1 `metadata_evidence`), by field: an
    /// empty object when nothing is kept.
    ///
    /// # Errors
    ///
    /// SQLite errors, or [`StoreError::NotFound`] for an unknown project.
    pub fn metadata_evidence(&self, project: &str) -> Result<Value> {
        let shape = project_shape(&self.conn, project)?;
        Ok(shape
            .rest
            .get(EVIDENCE)
            .filter(|v| v.as_object().is_some())
            .cloned()
            .unwrap_or_else(|| Value::Object(ss_core::json::Object::new())))
    }

    /// The service's lines, in order.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn service_lines(&self, project: &str) -> Result<Vec<Line>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT start_ms, end_ms, text FROM service_segments WHERE project = ?1 ORDER BY ord",
        )?;
        let rows = stmt.query_map([project], |r| {
            Ok(Line {
                start_ms: r.get(0)?,
                end_ms: r.get(1)?,
                text: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A project's cuts as the pipeline sees them, in order.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn cut_states(&self, project: &str) -> Result<Vec<CutState>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT key, id, start_ms, end_ms, approved,
                human_edited OR EXISTS (SELECT 1 FROM cues WHERE cues.cut = cuts.key AND cues.human_edited = 1),
                transcription_complete, audio_start_ms, audio_end_ms,
                COALESCE(held_start_ms, audio_start_ms), COALESCE(held_end_ms, audio_end_ms)
             FROM cuts WHERE project = ?1 ORDER BY position",
        )?;
        let rows = stmt.query_map([project], |r| {
            let a: Option<i64> = r.get(7)?;
            let b: Option<i64> = r.get(8)?;
            Ok(CutState {
                key: r.get(0)?,
                id: r.get(1)?,
                start_ms: r.get(2)?,
                end_ms: r.get(3)?,
                approved: r.get(4)?,
                human_edited: r.get(5)?,
                transcription_complete: r.get(6)?,
                text_bounds: a.zip(b),
                held: r
                    .get::<_, Option<i64>>(9)?
                    .zip(r.get::<_, Option<i64>>(10)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A cue's recognised words, in order.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn words(&self, cue: i64) -> Result<Vec<StoredWord>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT idx, start_ms, end_ms, text, probability FROM words WHERE cue = ?1 ORDER BY idx",
        )?;
        let rows = stmt.query_map([cue], |r| {
            Ok(StoredWord {
                index: r.get(0)?,
                start_ms: r.get(1)?,
                end_ms: r.get(2)?,
                text: r.get(3)?,
                probability: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Files whose remembered checksum is `sha256`.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn files_with_hash(&self, sha256: &str) -> Result<Vec<HashedFile>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT path, size, mtime_ns FROM hash_cache WHERE sha256 = ?1 ORDER BY path",
        )?;
        let rows = stmt.query_map([sha256], |r| {
            Ok(HashedFile {
                path: r.get(0)?,
                size: r.get(1)?,
                mtime_ns: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The projects at any of `stages`, oldest change first.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn projects_at(&self, stages: &[Stage]) -> Result<Vec<String>> {
        let wanted: Vec<&str> = stages.iter().map(|s| s.as_str()).collect();
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id, stage FROM projects ORDER BY updated_at_ms, id")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, stage) = row?;
            if wanted.contains(&stage.as_str()) {
                out.push(id);
            }
        }
        Ok(out)
    }
}
