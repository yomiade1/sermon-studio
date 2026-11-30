//! A recording's sections (cuts) as a person changes them on the Boundaries
//! page, and a section's text when its boundaries move.
//!
//! - [`crate::Change::SetCutBounds`], [`crate::Change::SetCutApproved`],
//!   [`crate::Change::AddCut`], [`crate::Change::RenameCut`] and
//!   [`crate::Change::DeleteCut`] are a person's changes: each touches one
//!   cut's row and is logged in the change log.
//! - Moving the boundaries never touches the section's lines. Its text keeps
//!   the bounds it was made for (`audio_start_ms`, `audio_end_ms`), which its
//!   line times count from, until the job queue brings the text up to date
//!   with [`crate::Change::MergeCutText`].
//! - [`crate::Change::MergeCutText`] keeps every line. Lines inside the new
//!   bounds are shown, lines outside are hidden (`cues.outside`) and shown
//!   again when the bounds take them back in, and lines for audio the
//!   section has never had are added. The times are moved to count from the
//!   new start. A named version marks the text as it was. No line's words
//!   change, so nothing a person edited is ever replaced.
//!
//! 1.1.1 (`ui/cut_review.py:716`) cleared the whole transcript whenever a
//! boundary moved.

use rusqlite::{Connection, OptionalExtension, params};
use ss_core::Stage;
use ss_core::json::Value;

use crate::error::{Result, StoreError};
use crate::legacy::shape::Shape;
use crate::pipeline::{NewCut, RecognisedCue};
use crate::read::Reader;
use crate::writer::log;

/// The longest section name, in characters.
pub const MAX_CUT_NAME: usize = 200;

/// The shortest section, in milliseconds (as the waveform allows).
pub const MIN_CUT_MS: i64 = 1_000;

fn refused(message: &str) -> StoreError {
    StoreError::Refused(message.to_owned())
}

struct CutRow {
    key: i64,
    name: String,
    start_ms: i64,
    end_ms: i64,
    approved: bool,
    extra: Option<String>,
}

fn cut_row(conn: &Connection, project: &str, cut: &str) -> Result<CutRow> {
    conn.prepare_cached(
        "SELECT key, name, start_ms, end_ms, approved, extra FROM cuts WHERE project = ?1 AND id = ?2",
    )?
    .query_row(params![project, cut], |r| {
        Ok(CutRow {
            key: r.get(0)?,
            name: r.get(1)?,
            start_ms: r.get(2)?,
            end_ms: r.get(3)?,
            approved: r.get(4)?,
            extra: r.get(5)?,
        })
    })
    .optional()?
    .ok_or(StoreError::NotFound { what: "section" })
}

fn forget(extra: Option<&str>, keys: &[&str]) -> Result<Option<String>> {
    if extra.is_none() {
        return Ok(None);
    }
    let mut shape = Shape::from_extra(extra)?;
    for key in keys {
        shape.forget(key);
    }
    Ok(shape.to_extra())
}

fn bounds_value(id: &str, name: &str, start_ms: i64, end_ms: i64) -> Value {
    let mut o = ss_core::json::Object::new();
    o.insert("id", id);
    o.insert("name", name);
    o.insert("start_ms", start_ms);
    o.insert("end_ms", end_ms);
    Value::Object(o)
}

/// Checks `start_ms..end_ms` against the recording's length.
fn check_bounds(conn: &Connection, project: &str, start_ms: i64, end_ms: i64) -> Result<()> {
    if start_ms < 0 {
        return Err(refused(
            "The start must be at or after the start of the recording.",
        ));
    }
    if end_ms <= start_ms {
        return Err(refused("The end must come after the start."));
    }
    if end_ms - start_ms < MIN_CUT_MS {
        return Err(refused("A section must be at least 1 second long."));
    }
    let duration: Option<i64> = conn
        .prepare_cached("SELECT duration_ms FROM projects WHERE id = ?1")?
        .query_row([project], |r| r.get(0))
        .optional()?
        .ok_or(StoreError::NotFound { what: "recording" })?;
    if duration.is_some_and(|d| end_ms > d) {
        return Err(refused("The end must be before the recording ends."));
    }
    Ok(())
}

/// Puts the project back at Boundaries to check when a section is not
/// approved, as 1.1.1's `refresh_job_stage` does. Only from the stages a
/// person reaches after the service was analysed.
fn restage(conn: &Connection, project: &str, now: i64) -> Result<()> {
    let unapproved: bool = conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM cuts WHERE project = ?1 AND approved = 0)")?
        .query_row([project], |r| r.get(0))?;
    if !unapproved {
        return Ok(());
    }
    let stage: String = conn
        .prepare_cached("SELECT stage FROM projects WHERE id = ?1")?
        .query_row([project], |r| r.get(0))?;
    let stage = Stage::from_legacy(Some(&stage));
    if matches!(stage, Stage::AwaitingTextReview | Stage::Completed) {
        let extra: Option<String> = conn
            .prepare_cached("SELECT extra FROM projects WHERE id = ?1")?
            .query_row([project], |r| r.get(0))?;
        let extra = forget(extra.as_deref(), &["stage"])?;
        conn.prepare_cached(
            "UPDATE projects SET stage = ?2, extra = ?3, updated_at_ms = ?4 WHERE id = ?1",
        )?
        .execute(params![
            project,
            Stage::AwaitingCutApproval.as_str(),
            extra,
            now
        ])?;
    }
    Ok(())
}

/// [`crate::Change::SetCutBounds`].
pub(crate) fn set_bounds(
    conn: &Connection,
    project: &str,
    cut: &str,
    start_ms: i64,
    end_ms: i64,
    now: i64,
) -> Result<Option<i64>> {
    check_bounds(conn, project, start_ms, end_ms)?;
    let row = cut_row(conn, project, cut)?;
    if (row.start_ms, row.end_ms) == (start_ms, end_ms) {
        return Ok(None);
    }
    let extra = forget(
        row.extra.as_deref(),
        &["start", "end", "approved", "exported"],
    )?;
    conn.prepare_cached(
        "UPDATE cuts SET start_ms = ?2, end_ms = ?3, approved = 0, exported = 0, extra = ?4 WHERE key = ?1",
    )?
    .execute(params![row.key, start_ms, end_ms, extra])?;
    let seq = log(
        conn,
        project,
        now,
        "cut.bounds",
        cut,
        &bounds_value(cut, &row.name, row.start_ms, row.end_ms),
        &bounds_value(cut, &row.name, start_ms, end_ms),
    )?;
    restage(conn, project, now)?;
    Ok(Some(seq))
}

/// [`crate::Change::SetCutApproved`].
pub(crate) fn set_approved(
    conn: &Connection,
    project: &str,
    cut: &str,
    approved: bool,
    now: i64,
) -> Result<Option<i64>> {
    let row = cut_row(conn, project, cut)?;
    if approved {
        check_bounds(conn, project, row.start_ms, row.end_ms)?;
    }
    if row.approved == approved {
        return Ok(None);
    }
    let extra = forget(row.extra.as_deref(), &["approved"])?;
    conn.prepare_cached("UPDATE cuts SET approved = ?2, extra = ?3 WHERE key = ?1")?
        .execute(params![row.key, approved, extra])?;
    let seq = log(
        conn,
        project,
        now,
        "cut.approved",
        cut,
        &Value::from(row.approved),
        &Value::from(approved),
    )?;
    restage(conn, project, now)?;
    Ok(Some(seq))
}

fn check_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_CUT_NAME {
        return Err(refused("Use a section name between 1 and 200 characters."));
    }
    Ok(name.to_owned())
}

/// [`crate::Change::AddCut`].
pub(crate) fn add(conn: &Connection, project: &str, cut: &NewCut, now: i64) -> Result<Option<i64>> {
    let name = check_name(&cut.name)?;
    check_bounds(conn, project, cut.start_ms, cut.end_ms)?;
    let taken: bool = conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM cuts WHERE project = ?1 AND id = ?2)")?
        .query_row(params![project, cut.id], |r| r.get(0))?;
    if taken {
        return Err(refused(
            "There is already a section with that name in the library.",
        ));
    }
    conn.prepare_cached(
        "INSERT INTO cuts (project, position, id, name, start_ms, end_ms, approved)
         VALUES (?1, (SELECT COALESCE(MAX(position), -1) + 1 FROM cuts WHERE project = ?1), ?2, ?3, ?4, ?5, 0)",
    )?
    .execute(params![project, cut.id, name, cut.start_ms, cut.end_ms])?;
    let seq = log(
        conn,
        project,
        now,
        "cut.add",
        &cut.id,
        &Value::Null,
        &bounds_value(&cut.id, &name, cut.start_ms, cut.end_ms),
    )?;
    restage(conn, project, now)?;
    Ok(Some(seq))
}

/// [`crate::Change::RenameCut`].
pub(crate) fn rename(
    conn: &Connection,
    project: &str,
    cut: &str,
    name: &str,
    now: i64,
) -> Result<Option<i64>> {
    let name = check_name(name)?;
    let row = cut_row(conn, project, cut)?;
    if row.name == name {
        return Ok(None);
    }
    let extra = forget(row.extra.as_deref(), &["name"])?;
    conn.prepare_cached("UPDATE cuts SET name = ?2, extra = ?3 WHERE key = ?1")?
        .execute(params![row.key, name, extra])?;
    let seq = log(
        conn,
        project,
        now,
        "cut.name",
        cut,
        &Value::from(row.name),
        &Value::from(name),
    )?;
    Ok(Some(seq))
}

/// [`crate::Change::DeleteCut`].
pub(crate) fn delete(conn: &Connection, project: &str, cut: &str, now: i64) -> Result<Option<i64>> {
    let row = cut_row(conn, project, cut)?;
    let count: i64 = conn
        .prepare_cached("SELECT COUNT(*) FROM cuts WHERE project = ?1")?
        .query_row([project], |r| r.get(0))?;
    if count <= 1 {
        return Err(refused(
            "A recording needs at least one section. Move this one instead.",
        ));
    }
    conn.prepare_cached("DELETE FROM cuts WHERE key = ?1")?
        .execute([row.key])?;
    let seq = log(
        conn,
        project,
        now,
        "cut.delete",
        cut,
        &bounds_value(cut, &row.name, row.start_ms, row.end_ms),
        &Value::Null,
    )?;
    restage(conn, project, now)?;
    Ok(Some(seq))
}

/// What [`crate::Change::MergeCutText`] brings a section's text to.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeText {
    /// The section's bounds the text is now for.
    pub bounds: (i64, i64),
    /// The stretch the lines, shown and hidden, now come from.
    pub held: (i64, i64),
    /// New lines for audio the section never had, in milliseconds from
    /// `bounds.0`.
    pub cues: Vec<RecognisedCue>,
    /// A name for the text as it was, kept as a named version when the
    /// section has lines.
    pub version: Option<String>,
}

/// [`crate::Change::MergeCutText`].
pub(crate) fn merge_text(
    conn: &Connection,
    project: &str,
    cut: &str,
    merge: &MergeText,
    now: i64,
) -> Result<Option<i64>> {
    let (start, end) = merge.bounds;
    if end <= start || merge.held.0 > start || merge.held.1 < end {
        return Err(refused(
            "The section's text could not be brought up to date.",
        ));
    }
    type Found = (i64, Option<i64>, Option<i64>, Option<String>);
    let found: Option<Found> = conn
        .prepare_cached(
            "SELECT key, audio_start_ms, COALESCE(held_start_ms, audio_start_ms), extra
             FROM cuts WHERE project = ?1 AND id = ?2",
        )?
        .query_row(params![project, cut], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    let Some((key, origin, old_held, extra)) = found else {
        return Err(StoreError::NotFound { what: "section" });
    };
    let (Some(origin), Some(old_held)) = (origin, old_held) else {
        return Err(refused("This section has no text to bring up to date."));
    };
    let lines: i64 = conn
        .prepare_cached("SELECT COUNT(*) FROM cues WHERE cut = ?1")?
        .query_row([key], |r| r.get(0))?;
    let mut seq = None;
    if let Some(name) = merge.version.as_deref().filter(|_| lines > 0) {
        // The text as it was: a change-log position, as a person's named
        // versions are. Not marked as a person's edit: no line changed.
        let at = log(
            conn,
            project,
            now,
            "transcript.version",
            &key.to_string(),
            &Value::Null,
            &Value::from(name),
        )?;
        conn.prepare_cached(
            "INSERT INTO versions (project, cut, name, change_seq, created_at_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![project, key, name, at, now])?;
        seq = Some(at);
    }
    let shift = origin - start;
    if shift != 0 {
        conn.prepare_cached(
            "UPDATE words SET start_ms = start_ms + ?2, end_ms = end_ms + ?2
             WHERE cue IN (SELECT id FROM cues WHERE cut = ?1)",
        )?
        .execute(params![key, shift])?;
        conn.prepare_cached(
            "UPDATE cues SET start_ms = start_ms + ?2, end_ms = end_ms + ?2 WHERE cut = ?1",
        )?
        .execute(params![key, shift])?;
    }
    // New lines go before or after the lines there are, in time order.
    let (first, last): (Option<i64>, Option<i64>) = conn
        .prepare_cached("SELECT MIN(ord), MAX(ord) FROM cues WHERE cut = ?1")?
        .query_row([key], |r| Ok((r.get(0)?, r.get(1)?)))?;
    // Lines for audio before what the section held go first.
    let held_from = 2 * (old_held - start);
    let (before, after): (Vec<&RecognisedCue>, Vec<&RecognisedCue>) = merge
        .cues
        .iter()
        .partition(|c| c.start_ms + c.end_ms < held_from);
    let mut insert_cue = conn.prepare_cached(
        "INSERT INTO cues (cut, ord, start_ms, end_ms, text, heard_text) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
    )?;
    let mut insert_word = conn.prepare_cached(
        "INSERT INTO words (cue, idx, start_ms, end_ms, text, probability) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    let placed = before
        .iter()
        .enumerate()
        .map(|(i, c)| (first.unwrap_or(0) - count(before.len()) + count(i), *c))
        .chain(
            after
                .iter()
                .enumerate()
                .map(|(i, c)| (last.map_or(0, |l| l + 1) + count(i), *c)),
        );
    for (ord, cue) in placed {
        insert_cue.execute(params![key, ord, cue.start_ms, cue.end_ms, cue.text])?;
        let id = conn.last_insert_rowid();
        for (idx, word) in cue.words.iter().enumerate() {
            insert_word.execute(params![
                id,
                count(idx),
                word.start_ms,
                word.end_ms,
                word.text,
                word.probability
            ])?;
        }
    }
    // A line is inside when its middle is (as the sermon's words are cut). A
    // line a person removed (`outside = 2`) stays removed.
    conn.prepare_cached(
        "UPDATE cues SET outside = CASE WHEN start_ms + end_ms >= 0 AND start_ms + end_ms < 2 * ?2
             THEN NULL ELSE 1 END
         WHERE cut = ?1 AND (outside IS NULL OR outside = 1)",
    )?
    .execute(params![key, end - start])?;
    let extra = forget(
        extra.as_deref(),
        &[
            "segments",
            "transcript_state",
            "raw_text",
            "transcription_complete",
            "audio_bounds",
        ],
    )?;
    conn.prepare_cached(
        "UPDATE cuts SET transcription_complete = 1, audio_start_ms = ?2, audio_end_ms = ?3,
            held_start_ms = ?4, held_end_ms = ?5, extra = ?6 WHERE key = ?1",
    )?
    .execute(params![key, start, end, merge.held.0, merge.held.1, extra])?;
    conn.prepare_cached("UPDATE projects SET updated_at_ms = ?2 WHERE id = ?1")?
        .execute(params![project, now])?;
    Ok(seq)
}

/// A section as the Boundaries page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutDetail {
    pub key: i64,
    /// `cut_1` and so on.
    pub id: String,
    pub name: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub approved: bool,
    /// A person edited its text, or saved a version of it.
    pub human_edited: bool,
    /// Lines shown inside its bounds.
    pub lines: i64,
    /// Lines kept but hidden, outside its bounds.
    pub hidden_lines: i64,
    /// The bounds its text was made for.
    pub text_bounds: Option<(i64, i64)>,
}

impl Reader {
    /// A project's sections, in order, as the Boundaries page shows them.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn cut_details(&self, project: &str) -> Result<Vec<CutDetail>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT key, id, name, start_ms, end_ms, approved,
                human_edited OR EXISTS (SELECT 1 FROM cues WHERE cues.cut = cuts.key AND cues.human_edited = 1),
                (SELECT COUNT(*) FROM cues WHERE cues.cut = cuts.key AND cues.outside IS NULL),
                (SELECT COUNT(*) FROM cues WHERE cues.cut = cuts.key AND cues.outside = 1),
                audio_start_ms, audio_end_ms
             FROM cuts WHERE project = ?1 ORDER BY position",
        )?;
        let rows = stmt.query_map([project], |r| {
            let a: Option<i64> = r.get(9)?;
            let b: Option<i64> = r.get(10)?;
            Ok(CutDetail {
                key: r.get(0)?,
                id: r.get(1)?,
                name: r.get(2)?,
                start_ms: r.get(3)?,
                end_ms: r.get(4)?,
                approved: r.get(5)?,
                human_edited: r.get(6)?,
                lines: r.get(7)?,
                hidden_lines: r.get(8)?,
                text_bounds: a.zip(b),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A free id for a new section: `cut_<n>`, with `n` above the number of
    /// sections and used by no section, receipt or package of the project,
    /// so a new section never takes an old one's files.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn free_cut_id(&self, project: &str) -> Result<String> {
        let count: i64 = self
            .conn
            .prepare_cached("SELECT COUNT(*) FROM cuts WHERE project = ?1")?
            .query_row([project], |r| r.get(0))?;
        let mut taken = self.conn.prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM cuts WHERE project = ?1 AND id = ?2)
                 OR EXISTS (SELECT 1 FROM packages WHERE project = ?1 AND cut = ?2)
                 OR EXISTS (SELECT 1 FROM receipts WHERE project = ?1 AND substr(key, 1, length(?2) + 1) = ?2 || '/')",
        )?;
        let mut n = count + 1;
        loop {
            let id = format!("cut_{n}");
            let used: bool = taken.query_row(params![project, id], |r| r.get(0))?;
            if !used {
                return Ok(id);
            }
            n += 1;
        }
    }

    /// The boundary proposals the pipeline saved (1.1.1 `proposals`), or
    /// an empty array.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`], SQLite errors, a damaged row.
    pub fn proposals(&self, project: &str) -> Result<Value> {
        let extra: Option<String> = self
            .conn
            .prepare_cached("SELECT extra FROM projects WHERE id = ?1")?
            .query_row([project], |r| r.get(0))
            .optional()?
            .ok_or(StoreError::NotFound { what: "recording" })?;
        let shape = Shape::from_extra(extra.as_deref())?;
        Ok(shape
            .rest
            .get("proposals")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())))
    }

    /// Lines of a cut hidden outside its bounds, in order. For tests and
    /// checks: the transcript shows only [`Reader::cues`].
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn hidden_cues(&self, cut_key: i64) -> Result<Vec<i64>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id FROM cues WHERE cut = ?1 AND outside = 1 ORDER BY ord")?;
        let rows = stmt.query_map([cut_key], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
