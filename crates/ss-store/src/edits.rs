//! A person's edits of a sermon's lines: change sets, undo steps and named
//! versions, all kept in the change log (`docs/PLAN.md` section 3.4).
//!
//! - [`crate::Change::EditCues`] writes the lines an edit touches, logs
//!   each, and records the run of log entries as one undo step
//!   (`edit_steps`).
//! - [`crate::Change::UndoEdit`] and [`crate::Change::RedoEdit`] write a
//!   step's lines back from the log's `before` and `after` values. They are
//!   logged too, so the log always says how every line got its words, and
//!   the steps survive closing the app or a crash with the rows they
//!   describe.
//! - [`crate::Change::EditLines`] changes the lines themselves (Edit lines
//!   and timings): new words and times, a new line, and lines removed or
//!   brought back. A removed line is hidden (`cues.outside = 2`), never
//!   deleted, so its words as first heard stay; whether it is removed is
//!   logged (`cue.removed`) and written back by Undo like its words.
//! - A named version ([`crate::Change::SaveVersion`]) is a log position: the
//!   transcript as it was is the lines now with every later line change
//!   written back. [`Reader::cue_changes`] gives those changes.
//!
//! The rules for which words go to which line live in `ss-transcript`; this
//! module only stores what it is given.

use rusqlite::{Connection, OptionalExtension, params};
use ss_core::json::{self, Value};

use crate::error::{Result, StoreError};
use crate::read::Reader;
use crate::review::{self, REVIEW_ITEM, ReviewMark};
use crate::speakers;
use crate::writer::{cue_at, log, set_cue_text, set_cue_times};

/// The longest version name, in characters (1.1.1 `save_version`).
pub const MAX_VERSION_NAME: usize = 200;

/// The Names and words lists (1.1.1 `vocabulary`), in 1.1.1's order:
/// Church names, Preachers, Bible names, Church words.
pub const VOCABULARY_LISTS: [&str; 4] = [
    "church_terms",
    "preacher_terms",
    "biblical_terms",
    "theological_terms",
];

/// The longest Names and words term, in characters, and the most terms a
/// list holds (1.1.1 `validate_profile`).
pub const MAX_TERM_CHARS: usize = 200;
pub const MAX_LIST_TERMS: i64 = 1_000;

/// The change-log kind that holds a line's words (`cue.times` holds its
/// times).
const CUE_TEXT: &str = "cue.text";

/// The change-log kind that holds whether a person removed a line.
const CUE_REMOVED: &str = "cue.removed";

/// `cues.outside` for a line outside its section's bounds.
pub(crate) const OUTSIDE_BOUNDS: i64 = 1;

/// `cues.outside` for a line a person removed (Edit lines and timings):
/// hidden until Undo, Redo or going back to a version brings it back.
pub(crate) const REMOVED: i64 = 2;

/// What one edit does to one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueEdit {
    /// The line (`cues.id`).
    pub cue: i64,
    /// The words the edit was made from. When given, the edit is refused if
    /// the line no longer has them.
    pub before: Option<String>,
    /// New words, if they change.
    pub text: Option<String>,
    /// New start and end in milliseconds, if they change.
    pub times: Option<(i64, i64)>,
}

/// One undo step, as offered to a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoStep {
    pub id: i64,
    /// What kind of edit it was, as the caller named it.
    pub kind: String,
    /// When it was last changed.
    pub at_ms: i64,
}

/// What Undo and Redo would do for one cut now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HistoryState {
    pub undo: Option<UndoStep>,
    pub redo: Option<UndoStep>,
}

/// A named version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRow {
    pub id: i64,
    pub cut: i64,
    pub name: String,
    /// The transcript is as it was after this change-log entry.
    pub change_seq: i64,
    pub created_at_ms: i64,
}

/// A line's words or times, or whether it is removed, as logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CueValue {
    Text(String),
    Times(i64, i64),
    /// Removed by a person (hidden), or not.
    Removed(bool),
}

/// A line a person adds ([`crate::Change::EditLines`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLine {
    /// The line it goes after (`cues.id`); `None` puts it first.
    pub after: Option<i64>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// One logged change of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueChange {
    pub seq: i64,
    pub cue: i64,
    pub before: CueValue,
    pub after: CueValue,
}

fn refused(message: &str) -> StoreError {
    StoreError::Refused(message.to_owned())
}

fn cut_project(conn: &Connection, cut: i64) -> Result<String> {
    conn.prepare_cached("SELECT project FROM cuts WHERE key = ?1")?
        .query_row([cut], |r| r.get(0))
        .optional()?
        .ok_or(StoreError::NotFound { what: "sermon" })
}

fn parse_value(kind: &str, text: Option<&str>) -> Result<CueValue> {
    let damaged = || refused("A saved change could not be read.");
    let value = json::parse(text.ok_or_else(damaged)?)?;
    match kind {
        CUE_TEXT => Ok(CueValue::Text(
            value.as_str().ok_or_else(damaged)?.to_owned(),
        )),
        CUE_REMOVED => Ok(CueValue::Removed(value.as_bool().ok_or_else(damaged)?)),
        _ => {
            let pair = value.as_array().ok_or_else(damaged)?;
            match (
                pair.first().and_then(Value::as_i64),
                pair.get(1).and_then(Value::as_i64),
            ) {
                (Some(a), Some(b)) if pair.len() == 2 => Ok(CueValue::Times(a, b)),
                _ => Err(damaged()),
            }
        }
    }
}

fn write_value(conn: &Connection, cue: i64, value: &CueValue, now: i64) -> Result<Option<i64>> {
    match value {
        CueValue::Text(text) => set_cue_text(conn, cue, text, now),
        CueValue::Times(start, end) => set_cue_times(conn, cue, *start, *end, now),
        CueValue::Removed(removed) => set_cue_removed(conn, cue, *removed, now),
    }
}

fn current_value(conn: &Connection, cue: i64, like: &CueValue) -> Result<CueValue> {
    if let CueValue::Removed(_) = like {
        return Ok(CueValue::Removed(outside_of(conn, cue)? == Some(REMOVED)));
    }
    let at = cue_at(conn, cue)?;
    Ok(match like {
        CueValue::Text(_) => CueValue::Text(at.text),
        CueValue::Times(..) | CueValue::Removed(_) => CueValue::Times(at.start_ms, at.end_ms),
    })
}

/// A line's `outside`.
fn outside_of(conn: &Connection, cue: i64) -> Result<Option<i64>> {
    conn.prepare_cached("SELECT outside FROM cues WHERE id = ?1")?
        .query_row([cue], |r| r.get::<_, Option<i64>>(0))
        .optional()?
        .ok_or(StoreError::NotFound { what: "line" })
}

/// Removes a line (hides it) or brings it back, marking it and its cut as
/// edited by a person, and logs the change. `None` when it is already so.
/// A line outside its section's bounds is refused: it stays hidden.
fn set_cue_removed(conn: &Connection, cue: i64, removed: bool, now: i64) -> Result<Option<i64>> {
    let outside = outside_of(conn, cue)?;
    if (outside == Some(REMOVED)) == removed {
        return Ok(None);
    }
    if outside == Some(OUTSIDE_BOUNDS) {
        return Err(refused(
            "This line is outside the section's boundaries, so it cannot be changed here.",
        ));
    }
    let at = cue_at(conn, cue)?;
    conn.prepare_cached("UPDATE cues SET outside = ?2, human_edited = 1 WHERE id = ?1")?
        .execute(params![cue, removed.then_some(REMOVED)])?;
    conn.prepare_cached("UPDATE cuts SET human_edited = 1 WHERE key = ?1 AND human_edited = 0")?
        .execute([at.cut])?;
    let seq = log(
        conn,
        &at.project,
        now,
        CUE_REMOVED,
        &cue.to_string(),
        &Value::from(!removed),
        &Value::from(removed),
    )?;
    Ok(Some(seq))
}

/// [`crate::Change::EditCues`], and with `marks` [`crate::Change::Review`].
pub(crate) fn edit_cues(
    conn: &Connection,
    cut: i64,
    kind: &str,
    merge_ms: i64,
    edits: &[CueEdit],
    marks: &[ReviewMark],
    now: i64,
) -> Result<Option<i64>> {
    let project = cut_project(conn, cut)?;
    // Check every line first, so a refused edit writes nothing even
    // outside the writer's savepoint.
    check_edits(conn, cut, edits)?;
    let mut seqs = Vec::new();
    let mut targets = Vec::new();
    write_edits(conn, edits, now, &mut seqs, &mut targets)?;
    for mark in marks {
        if let Some(seq) = review::save_mark(conn, &project, cut, mark, now)? {
            seqs.push(seq);
            targets.push(review::target(cut, &mark.key));
        }
    }
    record_step(conn, &project, cut, kind, merge_ms, &seqs, &targets, now)
}

/// Refuses edits of lines not in `cut`, of lines whose words are no longer
/// the `before` the edit was made from, and of times out of order.
fn check_edits(conn: &Connection, cut: i64, edits: &[CueEdit]) -> Result<()> {
    for edit in edits {
        let at = cue_at(conn, edit.cue)?;
        if at.cut != cut {
            return Err(StoreError::NotFound { what: "line" });
        }
        if edit.before.as_ref().is_some_and(|b| *b != at.text) {
            return Err(refused(
                "This line changed while you were editing it, so your change was not saved. Check the line and try again.",
            ));
        }
        if let Some((start, end)) = edit.times
            && (start < 0 || end <= start)
        {
            return Err(refused("The end time must come after the start time."));
        }
    }
    Ok(())
}

/// Writes and logs each edit's words and times.
fn write_edits(
    conn: &Connection,
    edits: &[CueEdit],
    now: i64,
    seqs: &mut Vec<i64>,
    targets: &mut Vec<String>,
) -> Result<()> {
    for edit in edits {
        let mut changed = false;
        if let Some(text) = &edit.text
            && let Some(seq) = set_cue_text(conn, edit.cue, text, now)?
        {
            seqs.push(seq);
            changed = true;
        }
        if let Some((start, end)) = edit.times
            && let Some(seq) = set_cue_times(conn, edit.cue, start, end, now)?
        {
            seqs.push(seq);
            changed = true;
        }
        if changed {
            targets.push(edit.cue.to_string());
        }
    }
    Ok(())
}

/// [`crate::Change::EditLines`].
pub(crate) fn edit_lines(
    conn: &Connection,
    cut: i64,
    kind: &str,
    change: LinesChange<'_>,
    now: i64,
) -> Result<Option<i64>> {
    let project = cut_project(conn, cut)?;
    check_edits(conn, cut, change.edits)?;
    for &(cue, _) in change.shown {
        if cue_at(conn, cue)?.cut != cut {
            return Err(StoreError::NotFound { what: "line" });
        }
    }
    if let Some(line) = change.added {
        if line.start_ms < 0 || line.end_ms <= line.start_ms {
            return Err(refused("The end time must come after the start time."));
        }
        if line.text.trim().is_empty() {
            return Err(refused("Type the words for the new line."));
        }
        if let Some(after) = line.after
            && cue_at(conn, after)?.cut != cut
        {
            return Err(StoreError::NotFound { what: "line" });
        }
    }
    let mut seqs = Vec::new();
    let mut targets = Vec::new();
    if let Some(line) = change.added {
        let id = insert_line(conn, cut, line)?;
        // Added hidden, then shown: Undo hides it again.
        if let Some(seq) = set_cue_removed(conn, id, false, now)? {
            seqs.push(seq);
            targets.push(id.to_string());
        }
    }
    write_edits(conn, change.edits, now, &mut seqs, &mut targets)?;
    for &(cue, show) in change.shown {
        if let Some(seq) = set_cue_removed(conn, cue, !show, now)? {
            seqs.push(seq);
            targets.push(cue.to_string());
        }
    }
    record_step(conn, &project, cut, kind, 0, &seqs, &targets, now)
}

/// What [`crate::Change::EditLines`] does, borrowed.
pub(crate) struct LinesChange<'a> {
    pub(crate) edits: &'a [CueEdit],
    pub(crate) added: Option<&'a NewLine>,
    pub(crate) shown: &'a [(i64, bool)],
}

/// Inserts a line a person added, hidden as removed, after `line.after`
/// (moving the lines after it along). Returns its id.
fn insert_line(conn: &Connection, cut: i64, line: &NewLine) -> Result<i64> {
    let ord: i64 = match line.after {
        Some(after) => {
            let ord: i64 = conn
                .prepare_cached("SELECT ord FROM cues WHERE id = ?1")?
                .query_row([after], |r| r.get(0))?;
            conn.prepare_cached("UPDATE cues SET ord = ord + 1 WHERE cut = ?1 AND ord > ?2")?
                .execute(params![cut, ord])?;
            ord + 1
        }
        None => conn
            .prepare_cached("SELECT COALESCE(MIN(ord), 1) - 1 FROM cues WHERE cut = ?1")?
            .query_row([cut], |r| r.get(0))?,
    };
    conn.prepare_cached(
        "INSERT INTO cues (cut, ord, start_ms, end_ms, text, heard_text, human_edited, outside)
         VALUES (?1, ?2, ?3, ?4, ?5, NULL, 1, ?6)",
    )?
    .execute(params![
        cut,
        ord,
        line.start_ms,
        line.end_ms,
        line.text,
        REMOVED
    ])?;
    Ok(conn.last_insert_rowid())
}

/// Records the log entries `seqs` as one undo step of `kind`, or joins the
/// latest step ([`merges`]). `None` when nothing was logged.
#[allow(clippy::too_many_arguments)]
fn record_step(
    conn: &Connection,
    project: &str,
    cut: i64,
    kind: &str,
    merge_ms: i64,
    seqs: &[i64],
    targets: &[String],
    now: i64,
) -> Result<Option<i64>> {
    let (Some(&first), Some(&last)) = (seqs.iter().min(), seqs.iter().max()) else {
        return Ok(None);
    };
    // A new edit ends what could be redone.
    let dropped = conn
        .prepare_cached("DELETE FROM edit_steps WHERE cut = ?1 AND undone = 1")?
        .execute([cut])?;
    if dropped == 0 && merge_ms > 0 && merges(conn, project, cut, kind, merge_ms, targets, now)? {
        conn.prepare_cached(
            "UPDATE edit_steps SET last_seq = ?2, at_ms = ?3
             WHERE id = (SELECT MAX(id) FROM edit_steps WHERE cut = ?1)",
        )?
        .execute(params![cut, last, now])?;
    } else {
        conn.prepare_cached(
            "INSERT INTO edit_steps (project, cut, kind, first_seq, last_seq, undone, at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
        )?
        .execute(params![project, cut, kind, first, last, now])?;
    }
    Ok(Some(last))
}

/// Whether an edit of `targets` joins the cut's latest step: the same kind,
/// the same lines, and soon enough after it.
fn merges(
    conn: &Connection,
    project: &str,
    cut: i64,
    kind: &str,
    merge_ms: i64,
    targets: &[String],
    now: i64,
) -> Result<bool> {
    let latest: Option<(String, i64, i64, i64)> = conn
        .prepare_cached(
            "SELECT kind, first_seq, last_seq, at_ms FROM edit_steps WHERE cut = ?1 ORDER BY id DESC LIMIT 1",
        )?
        .query_row([cut], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .optional()?;
    let Some((latest_kind, first, last, at)) = latest else {
        return Ok(false);
    };
    if latest_kind != kind || now.saturating_sub(at) > merge_ms {
        return Ok(false);
    }
    let mut before: Vec<String> = conn
        .prepare_cached(
            "SELECT DISTINCT target FROM changes WHERE project = ?1 AND seq BETWEEN ?2 AND ?3",
        )?
        .query_map(params![project, first, last], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut now_targets = targets.to_vec();
    before.sort();
    now_targets.sort();
    now_targets.dedup();
    Ok(before == now_targets)
}

/// What one logged change of a step wrote: a line's words or times, or a
/// review mark (the row as logged, `null` for none).
#[derive(Debug, Clone, PartialEq)]
enum Logged {
    Cue(i64, CueValue),
    Review(i64, String, Value),
    /// A speaker change: its kind, target and row (`crate::speakers`).
    Speaker(String, String, Value),
}

impl Logged {
    /// Whether two values are of the same thing (line and kind, or mark).
    fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Cue(a, x), Self::Cue(b, y)) => {
                a == b && std::mem::discriminant(x) == std::mem::discriminant(y)
            }
            (Self::Review(c, k, _), Self::Review(d, l, _)) => c == d && k == l,
            (Self::Speaker(k, t, _), Self::Speaker(l, u, _)) => k == l && t == u,
            _ => false,
        }
    }
}

/// A step's changes: for each line and kind (or mark), the value before
/// the step and after it, in the order first changed.
type StepValues = Vec<(Logged, Logged)>;

fn step_values(
    conn: &Connection,
    project: &str,
    first: i64,
    last: i64,
) -> Result<Option<StepValues>> {
    let exists: Option<i64> = conn
        .prepare_cached("SELECT 1 FROM changes WHERE seq = ?1 AND project = ?2")?
        .query_row(params![first, project], |r| r.get(0))
        .optional()?;
    if exists.is_none() {
        // Compacted away: the step can no longer be undone.
        return Ok(None);
    }
    let mut stmt = conn.prepare_cached(
        "SELECT kind, target, before, after FROM changes
         WHERE project = ?1 AND seq BETWEEN ?2 AND ?3 AND kind IN ('cue.text', 'cue.times', 'cue.removed', 'review.item', 'speaker.label', 'speaker.turn', 'speaker.info') ORDER BY seq",
    )?;
    let rows = stmt
        .query_map(params![project, first, last], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let damaged = || refused("A saved change could not be read.");
    let mut out: StepValues = Vec::new();
    for (kind, target, before, after) in rows {
        let (before, after) = if speakers::is_speaker_kind(&kind) {
            let value = |text: Option<&str>| -> Result<Value> {
                Ok(json::parse(text.ok_or_else(damaged)?)?)
            };
            (
                Logged::Speaker(kind.clone(), target.clone(), value(before.as_deref())?),
                Logged::Speaker(kind, target, value(after.as_deref())?),
            )
        } else if kind == REVIEW_ITEM {
            let (cut, key) = review::parse_target(&target).ok_or_else(damaged)?;
            let value = |text: Option<&str>| -> Result<Value> {
                Ok(json::parse(text.ok_or_else(damaged)?)?)
            };
            (
                Logged::Review(cut, key.clone(), value(before.as_deref())?),
                Logged::Review(cut, key, value(after.as_deref())?),
            )
        } else {
            let cue: i64 = target.parse().map_err(|_| damaged())?;
            (
                Logged::Cue(cue, parse_value(&kind, before.as_deref())?),
                Logged::Cue(cue, parse_value(&kind, after.as_deref())?),
            )
        };
        match out.iter_mut().find(|(b, _)| b.same_target(&before)) {
            Some(entry) => entry.1 = after,
            None => out.push((before, after)),
        }
    }
    Ok(Some(out))
}

/// What the thing a logged value is about holds now.
fn current_logged(conn: &Connection, project: &str, like: &Logged) -> Result<Logged> {
    Ok(match like {
        Logged::Cue(cue, value) => Logged::Cue(*cue, current_value(conn, *cue, value)?),
        Logged::Review(cut, key, _) => {
            Logged::Review(*cut, key.clone(), review::current(conn, *cut, key)?)
        }
        Logged::Speaker(kind, target, _) => Logged::Speaker(
            kind.clone(),
            target.clone(),
            speakers::current(conn, project, kind, target)?,
        ),
    })
}

/// Writes a logged value back, logging it. `None` when nothing changed.
fn write_logged(
    conn: &Connection,
    project: &str,
    from: &Logged,
    to: &Logged,
    now: i64,
) -> Result<Option<i64>> {
    match (from, to) {
        (_, Logged::Cue(cue, value)) => write_value(conn, *cue, value, now),
        (Logged::Review(_, _, before), Logged::Review(cut, key, after)) => {
            if before == after {
                return Ok(None);
            }
            review::write(conn, *cut, key, after)?;
            let project = cut_project(conn, *cut)?;
            log(
                conn,
                &project,
                now,
                REVIEW_ITEM,
                &review::target(*cut, key),
                before,
                after,
            )
            .map(Some)
        }
        (_, Logged::Speaker(kind, target, value)) => {
            speakers::write_back(conn, project, kind, target, value, now)
        }
        _ => Err(refused("A saved change could not be read.")),
    }
}

/// Writes a step back (`undo`) or again. Refused, with nothing written,
/// when a line (or mark) no longer has the value the step left (or found).
fn replay(
    conn: &Connection,
    project: &str,
    values: &StepValues,
    undo: bool,
    now: i64,
) -> Result<Option<i64>> {
    for (before, after) in values {
        let expected = if undo { after } else { before };
        if current_logged(conn, project, expected)? != *expected {
            return Err(refused(if undo {
                "A line this would undo has changed since, so nothing was undone."
            } else {
                "A line this would redo has changed since, so nothing was redone."
            }));
        }
    }
    let mut last = None;
    let ordered: Box<dyn Iterator<Item = &(Logged, Logged)>> = if undo {
        Box::new(values.iter().rev())
    } else {
        Box::new(values.iter())
    };
    for (before, after) in ordered {
        let (from, to) = if undo {
            (after, before)
        } else {
            (before, after)
        };
        if let Some(seq) = write_logged(conn, project, from, to, now)? {
            last = Some(seq);
        }
    }
    Ok(last)
}

/// [`crate::Change::UndoEdit`].
pub(crate) fn undo(conn: &Connection, cut: i64, now: i64) -> Result<Option<i64>> {
    let project = cut_project(conn, cut)?;
    let step: Option<(i64, i64, i64)> = conn
        .prepare_cached(
            "SELECT id, first_seq, last_seq FROM edit_steps WHERE cut = ?1 AND undone = 0 ORDER BY id DESC LIMIT 1",
        )?
        .query_row([cut], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let Some((id, first, last)) = step else {
        return Ok(None);
    };
    let Some(values) = step_values(conn, &project, first, last)? else {
        forget_steps_before(conn, cut, id)?;
        return Ok(None);
    };
    let seq = replay(conn, &project, &values, true, now)?;
    conn.prepare_cached("UPDATE edit_steps SET undone = 1 WHERE id = ?1")?
        .execute([id])?;
    Ok(seq)
}

/// [`crate::Change::RedoEdit`].
pub(crate) fn redo(conn: &Connection, cut: i64, now: i64) -> Result<Option<i64>> {
    let project = cut_project(conn, cut)?;
    let step: Option<(i64, i64, i64)> = conn
        .prepare_cached(
            "SELECT id, first_seq, last_seq FROM edit_steps WHERE cut = ?1 AND undone = 1 ORDER BY id LIMIT 1",
        )?
        .query_row([cut], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let Some((id, first, last)) = step else {
        return Ok(None);
    };
    let Some(values) = step_values(conn, &project, first, last)? else {
        conn.prepare_cached("DELETE FROM edit_steps WHERE cut = ?1 AND undone = 1")?
            .execute([cut])?;
        return Ok(None);
    };
    let seq = replay(conn, &project, &values, false, now)?;
    conn.prepare_cached("UPDATE edit_steps SET undone = 0 WHERE id = ?1")?
        .execute([id])?;
    Ok(seq)
}

/// Drops a step whose log entries are gone, and every older one.
fn forget_steps_before(conn: &Connection, cut: i64, id: i64) -> Result<()> {
    conn.prepare_cached("DELETE FROM edit_steps WHERE cut = ?1 AND id <= ?2")?
        .execute(params![cut, id])?;
    Ok(())
}

/// [`crate::Change::SaveVersion`].
pub(crate) fn save_version(
    conn: &Connection,
    cut: i64,
    name: &str,
    now: i64,
) -> Result<Option<i64>> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_VERSION_NAME {
        return Err(refused("Use a version name between 1 and 200 characters."));
    }
    let project = cut_project(conn, cut)?;
    let seq = log(
        conn,
        &project,
        now,
        "transcript.version",
        &cut.to_string(),
        &Value::Null,
        &Value::from(name),
    )?;
    conn.prepare_cached(
        "INSERT INTO versions (project, cut, name, change_seq, created_at_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![project, cut, name, seq, now])?;
    // A named version must not disappear under new recognition.
    conn.prepare_cached("UPDATE cuts SET human_edited = 1 WHERE key = ?1 AND human_edited = 0")?
        .execute([cut])?;
    Ok(Some(seq))
}

/// [`crate::Change::DeleteVersion`]: the row stays, marked, so Undo can
/// bring it back.
pub(crate) fn delete_version(conn: &Connection, version: i64, now: i64) -> Result<()> {
    let n = conn
        .prepare_cached(
            "UPDATE versions SET deleted_at_ms = ?2 WHERE id = ?1 AND deleted_at_ms IS NULL",
        )?
        .execute(params![version, now])?;
    if n == 0 {
        return Err(StoreError::NotFound { what: "version" });
    }
    Ok(())
}

/// [`crate::Change::RestoreVersion`].
pub(crate) fn restore_version(conn: &Connection, version: i64) -> Result<()> {
    let n = conn
        .prepare_cached(
            "UPDATE versions SET deleted_at_ms = NULL
             WHERE id = ?1 AND deleted_at_ms IS NOT NULL
               AND EXISTS (SELECT 1 FROM changes WHERE changes.seq = versions.change_seq)",
        )?
        .execute([version])?;
    if n > 0 {
        return Ok(());
    }
    let deleted: Option<bool> = conn
        .prepare_cached("SELECT deleted_at_ms IS NOT NULL FROM versions WHERE id = ?1")?
        .query_row([version], |r| r.get(0))
        .optional()?;
    match deleted {
        Some(true) => Err(refused(
            "This version can no longer be brought back. Its history was cleared.",
        )),
        _ => Err(StoreError::NotFound { what: "version" }),
    }
}

/// [`crate::Change::SetOldVersionHidden`].
pub(crate) fn set_old_version_hidden(
    conn: &Connection,
    cut: i64,
    version: &str,
    hidden: bool,
) -> Result<()> {
    cut_project(conn, cut)?;
    let valid = version == "readable" || version.parse::<u32>().is_ok();
    if !valid {
        return Err(StoreError::NotFound { what: "version" });
    }
    if hidden {
        conn.prepare_cached(
            "INSERT OR IGNORE INTO old_versions_hidden (cut, version) VALUES (?1, ?2)",
        )?
        .execute(params![cut, version])?;
    } else {
        conn.prepare_cached("DELETE FROM old_versions_hidden WHERE cut = ?1 AND version = ?2")?
            .execute(params![cut, version])?;
    }
    Ok(())
}

/// [`crate::Change::CompactChanges`]. Deleted versions keep no history;
/// once the entry a deleted version needs is gone, its row goes too.
pub(crate) fn compact(conn: &Connection, project: &str, keep: i64) -> Result<()> {
    conn.prepare_cached(
        "DELETE FROM changes WHERE project = ?1
           AND seq <= (SELECT MAX(seq) FROM changes WHERE project = ?1) - ?2
           AND seq < COALESCE((SELECT MIN(change_seq) FROM versions
                               WHERE project = ?1 AND deleted_at_ms IS NULL), seq + 1)
           AND seq NOT IN (SELECT change_seq FROM versions
                           WHERE project = ?1 AND deleted_at_ms IS NULL)",
    )?
    .execute(params![project, keep.max(0)])?;
    conn.prepare_cached(
        "DELETE FROM versions WHERE project = ?1 AND deleted_at_ms IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM changes WHERE changes.seq = versions.change_seq)",
    )?
    .execute([project])?;
    conn.prepare_cached(
        "DELETE FROM edit_steps WHERE project = ?1
           AND NOT EXISTS (SELECT 1 FROM changes WHERE changes.seq = edit_steps.first_seq)",
    )?
    .execute([project])?;
    Ok(())
}

impl Reader {
    /// Where the change log must be kept from so each of a project's cuts
    /// keeps its newest `steps` undo steps: the first log entry of the
    /// oldest step to keep. `None` when no cut has more than `steps` steps
    /// (there is nothing to drop). Use it with
    /// [`crate::Change::CompactChanges`]: `keep` is the latest position
    /// minus this, plus one.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn undo_floor(&self, project: &str, steps: i64) -> Result<Option<i64>> {
        let steps = steps.max(1);
        let mut stmt = self.conn.prepare_cached(
            "SELECT cut, COUNT(*), MIN(first_seq) FROM edit_steps WHERE project = ?1 GROUP BY cut",
        )?;
        let cuts: Vec<(i64, i64, i64)> = stmt
            .query_map([project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        if !cuts.iter().any(|&(_, n, _)| n > steps) {
            return Ok(None);
        }
        let mut floor = i64::MAX;
        for (cut, count, oldest) in cuts {
            let first = if count > steps {
                self.conn
                    .prepare_cached(
                        "SELECT first_seq FROM edit_steps WHERE cut = ?1 ORDER BY id DESC LIMIT 1 OFFSET ?2",
                    )?
                    .query_row(params![cut, steps - 1], |r| r.get(0))?
            } else {
                oldest
            };
            floor = floor.min(first);
        }
        Ok(Some(floor))
    }

    /// Every term in every project's Names and words lists, without
    /// repeats: the words the spelling check knows besides its dictionary.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn vocabulary_terms(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT DISTINCT term FROM vocabulary ORDER BY term")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// One project's Names and words list, in order.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn vocabulary_list(&self, project: &str, list: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT term FROM vocabulary WHERE project = ?1 AND list = ?2 ORDER BY ord",
        )?;
        let rows = stmt.query_map(params![project, list], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What Undo and Redo would do for a cut now.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn history_state(&self, cut: i64) -> Result<HistoryState> {
        let step = |sql: &str| -> Result<Option<UndoStep>> {
            Ok(self
                .conn
                .prepare_cached(sql)?
                .query_row([cut], |r| {
                    Ok(UndoStep {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        at_ms: r.get(2)?,
                    })
                })
                .optional()?)
        };
        Ok(HistoryState {
            undo: step(
                "SELECT id, kind, at_ms FROM edit_steps WHERE cut = ?1 AND undone = 0 ORDER BY id DESC LIMIT 1",
            )?,
            redo: step(
                "SELECT id, kind, at_ms FROM edit_steps WHERE cut = ?1 AND undone = 1 ORDER BY id LIMIT 1",
            )?,
        })
    }

    /// A cut's versions 1.1.1 kept that a person deleted here (hidden), by
    /// `readable` or position.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn hidden_old_versions(&self, cut: i64) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT version FROM old_versions_hidden WHERE cut = ?1")?;
        let rows = stmt.query_map([cut], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The project and cut of a named version, deleted or not.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn version_cut(&self, version: i64) -> Result<Option<(String, Option<i64>)>> {
        Ok(self
            .conn
            .prepare_cached("SELECT project, cut FROM versions WHERE id = ?1")?
            .query_row([version], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?)
    }

    /// A cut's named versions, oldest first, without the deleted ones.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn versions(&self, cut: i64) -> Result<Vec<VersionRow>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, cut, name, change_seq, created_at_ms FROM versions
             WHERE cut = ?1 AND deleted_at_ms IS NULL ORDER BY id",
        )?;
        let rows = stmt.query_map([cut], |r| {
            Ok(VersionRow {
                id: r.get(0)?,
                cut: r.get(1)?,
                name: r.get(2)?,
                change_seq: r.get(3)?,
                created_at_ms: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The project a cut belongs to.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`], SQLite errors.
    pub fn cut_project(&self, cut: i64) -> Result<String> {
        cut_project(&self.conn, cut)
    }

    /// The newest change-log position of a project (0 when it has none).
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn latest_change(&self, project: &str) -> Result<i64> {
        Ok(self
            .conn
            .prepare_cached("SELECT COALESCE(MAX(seq), 0) FROM changes WHERE project = ?1")?
            .query_row([project], |r| r.get(0))?)
    }

    /// The logged changes of a cut's lines' words and times, and of lines
    /// removed or brought back, after `after_seq`, oldest first.
    ///
    /// # Errors
    ///
    /// SQLite errors, or a damaged log entry.
    pub fn cue_changes(&self, cut: i64, after_seq: i64) -> Result<Vec<CueChange>> {
        let project = cut_project(&self.conn, cut)?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, kind, target, before, after FROM changes
             WHERE project = ?1 AND seq > ?2 AND kind IN ('cue.text', 'cue.times', 'cue.removed')
               AND CAST(target AS INTEGER) IN (SELECT id FROM cues WHERE cut = ?3)
             ORDER BY seq",
        )?;
        let rows = stmt
            .query_map(params![project, after_seq, cut], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(seq, kind, target, before, after)| {
                Ok(CueChange {
                    seq,
                    cue: target
                        .parse()
                        .map_err(|_| refused("A saved change could not be read."))?,
                    before: parse_value(&kind, before.as_deref())?,
                    after: parse_value(&kind, after.as_deref())?,
                })
            })
            .collect()
    }

    /// A cut's lines inside its bounds, in order, those a person removed
    /// too, each with whether it is removed.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn cues_with_removed(&self, cut: i64) -> Result<Vec<(crate::Cue, bool)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, start_ms, end_ms, text, heard_text, human_edited, checked, outside FROM cues
             WHERE cut = ?1 AND (outside IS NULL OR outside = 2) ORDER BY ord",
        )?;
        let rows = stmt.query_map([cut], |r| {
            Ok((
                crate::Cue {
                    id: r.get(0)?,
                    start_ms: r.get(1)?,
                    end_ms: r.get(2)?,
                    text: r.get(3)?,
                    heard_text: r.get(4)?,
                    human_edited: r.get(5)?,
                    checked: r.get(6)?,
                },
                r.get::<_, Option<i64>>(7)? == Some(REMOVED),
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every recognised word of a cut's lines inside its bounds (removed
    /// lines' too), with its line (`cues.id`), in line and word order.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn cut_words(&self, cut: i64) -> Result<Vec<(i64, crate::StoredWord)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT w.cue, w.idx, w.start_ms, w.end_ms, w.text, w.probability
             FROM words w JOIN cues c ON c.id = w.cue WHERE c.cut = ?1 AND (c.outside IS NULL OR c.outside = 2) ORDER BY c.ord, w.idx",
        )?;
        let rows = stmt.query_map([cut], |r| {
            Ok((
                r.get(0)?,
                crate::StoredWord {
                    index: r.get(1)?,
                    start_ms: r.get(2)?,
                    end_ms: r.get(3)?,
                    text: r.get(4)?,
                    probability: r.get(5)?,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
