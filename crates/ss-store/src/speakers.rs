//! Who is speaking in a recording (1.1.1 `job.speakers`): the speakers'
//! names (`speakers`), the timed parts (`speaker_turns`), and the preacher
//! and how the parts were guessed, which 1.1.1 kept beside them.
//!
//! The rules (keys for new speakers, checking a part, marking parts that
//! overlap, guessing) live in `ss-transcript` (`speakers`); this module
//! only stores what it is given. Every write goes through
//! [`crate::Change::Speakers`], row by row, and is logged with the row
//! before and after, as one undo step on the history of the sermon it was
//! made from:
//!
//! - `speaker.label`, target the speaker's key: `{"name", "position"}`.
//! - `speaker.turn`, target the part's `ord`: `{"end_ms", "extra",
//!   "speaker", "start_ms"}`, the row as stored. 1.1.1's `overlap` and
//!   `verified` stay in the part's kept members (`extra`), so a 1.1.1
//!   project writes back to its manifest exactly.
//! - `speaker.info`, target the project: what the manifest's `speakers`
//!   object holds beside its names and parts (`preacher`, `method`,
//!   `experimental`, anything else 1.1.1 kept), and whether it had them.
//!
//! A part's `ord` is its identity and never changes; parts are shown and
//! written back to the manifest in time order.

use rusqlite::{Connection, OptionalExtension, params};
use ss_core::json::{self, Object, Value};

use crate::error::{Result, StoreError};
use crate::legacy::shape::Shape;
use crate::read::Reader;
use crate::writer::log;

pub(crate) const SPEAKER_LABEL: &str = "speaker.label";
pub(crate) const SPEAKER_TURN: &str = "speaker.turn";
pub(crate) const SPEAKER_INFO: &str = "speaker.info";

/// The longest speaker name, in characters (1.1.1 `change_label`).
pub const MAX_SPEAKER_NAME: usize = 200;

/// The key of the manifest object holding the speakers.
const SPEAKERS: &str = "speakers";

/// One speaker of a recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeakerLabel {
    /// `speaker_1`: what parts name.
    pub key: String,
    pub name: String,
}

/// One timed part.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeakerTurn {
    /// The part's identity within the recording.
    pub ord: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    /// The speaker's key, or empty when not known.
    pub speaker: String,
    /// Talking over another part.
    pub overlap: bool,
    /// Checked by a person.
    pub verified: bool,
}

/// What a part should hold.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnValues {
    pub start_ms: i64,
    pub end_ms: i64,
    pub speaker: String,
    pub overlap: bool,
    pub verified: bool,
    /// The times in seconds as a guess worked them out, written to the
    /// manifest exactly while the milliseconds still match them.
    pub exact: Option<(f64, f64)>,
}

/// A recording's speakers and parts.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpeakerRows {
    /// In the order they were added.
    pub labels: Vec<SpeakerLabel>,
    /// In time order (then the order they were added).
    pub turns: Vec<SpeakerTurn>,
    /// The preacher's key, or empty when not chosen.
    pub preacher: String,
    /// How the parts were guessed (`cepstral-clusters-v1`), if they were.
    pub method: Option<String>,
}

/// One row-level change to a recording's speakers.
#[derive(Debug, Clone, PartialEq)]
pub enum SpeakerWrite {
    /// Adds a speaker, or renames one.
    Label { key: String, name: String },
    /// Changes part `ord`, or adds a part (`None`, at the end).
    Turn {
        ord: Option<i64>,
        values: TurnValues,
    },
    /// Removes part `ord`.
    RemoveTurn { ord: i64 },
    /// Chooses the preacher (empty: not chosen).
    Preacher { key: String },
    /// A guess: every speaker and part is replaced by these, the preacher
    /// is cleared and `method` is recorded, as 1.1.1 `diarize` returns it.
    Replace {
        labels: Vec<SpeakerLabel>,
        turns: Vec<TurnValues>,
        method: String,
    },
}

fn refused(message: &str) -> StoreError {
    StoreError::Refused(message.to_owned())
}

fn damaged() -> StoreError {
    refused("A saved change could not be read.")
}

/// `value` as it reads back from its canonical text.
fn canonical(value: &Value) -> Result<Value> {
    Ok(json::parse(&json::canonical_json(value)?)?)
}

// ---------------------------------------------------------------------------
// Rows as logged
// ---------------------------------------------------------------------------

fn label_value(conn: &Connection, project: &str, key: &str) -> Result<Value> {
    let row: Option<(String, i64)> = conn
        .prepare_cached("SELECT name, position FROM speakers WHERE project = ?1 AND key = ?2")?
        .query_row(params![project, key], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    Ok(match row {
        None => Value::Null,
        Some((name, position)) => {
            let mut out = Object::new();
            out.insert("name", name);
            out.insert("position", position);
            Value::Object(out)
        }
    })
}

fn turn_value(conn: &Connection, project: &str, ord: i64) -> Result<Value> {
    let row: Option<(i64, i64, String, Option<String>)> = conn
        .prepare_cached(
            "SELECT start_ms, end_ms, speaker, extra FROM speaker_turns WHERE project = ?1 AND ord = ?2",
        )?
        .query_row(params![project, ord], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    Ok(match row {
        None => Value::Null,
        Some((start, end, speaker, extra)) => turn_object(start, end, &speaker, extra),
    })
}

fn turn_object(start: i64, end: i64, speaker: &str, extra: Option<String>) -> Value {
    let mut out = Object::new();
    out.insert("end_ms", end);
    out.insert("extra", extra.map_or(Value::Null, Value::from));
    out.insert("speaker", speaker);
    out.insert("start_ms", start);
    Value::Object(out)
}

/// What the project keeps of its manifest's `speakers` object beyond the
/// names and parts.
struct Info {
    shape: Shape,
}

impl Info {
    fn read(conn: &Connection, project: &str) -> Result<Self> {
        let extra: Option<String> = conn
            .prepare_cached("SELECT extra FROM projects WHERE id = ?1")?
            .query_row([project], |r| r.get(0))
            .optional()?
            .ok_or(StoreError::NotFound { what: "recording" })?;
        Ok(Self {
            shape: Shape::from_extra(extra.as_deref())?,
        })
    }

    fn nested(&self) -> Option<&Shape> {
        self.shape
            .nested
            .iter()
            .find(|(k, _)| k == SPEAKERS)
            .map(|(_, s)| s)
    }

    fn nested_mut(&mut self) -> &mut Shape {
        if let Some(at) = self.shape.nested.iter().position(|(k, _)| k == SPEAKERS) {
            return &mut self.shape.nested[at].1;
        }
        self.shape
            .nested
            .push((SPEAKERS.to_owned(), Shape::default()));
        let last = self.shape.nested.len() - 1;
        &mut self.shape.nested[last].1
    }

    /// The value logged for it: the nested shape, and what the project's
    /// own shape says about `speakers` (absent, or kept as it was).
    fn value(&self) -> Result<Value> {
        let mut out = Object::new();
        out.insert("absent", self.shape.absent.iter().any(|k| k == SPEAKERS));
        out.insert(
            "kept",
            self.shape
                .rest
                .get(SPEAKERS)
                .cloned()
                .unwrap_or(Value::Null),
        );
        out.insert("nested", self.nested().map_or(Value::Null, Shape::to_value));
        canonical(&Value::Object(out))
    }

    /// Sets it back from a logged value.
    fn set(&mut self, value: &Value) -> Result<()> {
        let object = value.as_object().ok_or_else(damaged)?;
        let absent = object
            .get("absent")
            .and_then(Value::as_bool)
            .ok_or_else(damaged)?;
        self.shape.absent.retain(|k| k != SPEAKERS);
        if absent {
            self.shape.absent.push(SPEAKERS.to_owned());
        }
        match object.get("kept") {
            Some(Value::Null) | None => {
                self.shape.rest.remove(SPEAKERS);
            }
            Some(kept) => {
                self.shape.rest.insert(SPEAKERS, kept.clone());
            }
        }
        self.shape.nested.retain(|(k, _)| k != SPEAKERS);
        match object.get("nested") {
            Some(Value::Null) | None => {}
            Some(nested) => self
                .shape
                .nested
                .push((SPEAKERS.to_owned(), Shape::from_value(nested))),
        }
        Ok(())
    }

    /// Makes the manifest carry the names and parts: a 1.1.1 `speakers`
    /// that was missing, not an object, or `{}` gets them.
    fn carry_rows(&mut self) {
        self.shape.absent.retain(|k| k != SPEAKERS);
        self.shape.rest.remove(SPEAKERS);
        let nested = self.nested_mut();
        nested.absent.retain(|k| k != "labels" && k != "turns");
        nested.rest.remove("labels");
        nested.rest.remove("turns");
    }

    fn preacher(&self) -> String {
        self.nested()
            .and_then(|n| n.rest.get("preacher"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    fn method(&self) -> Option<String> {
        self.nested()
            .and_then(|n| n.rest.get("method"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    }

    fn save(&self, conn: &Connection, project: &str) -> Result<()> {
        conn.prepare_cached("UPDATE projects SET extra = ?2 WHERE id = ?1")?
            .execute(params![project, self.shape.to_extra()])?;
        Ok(())
    }
}

/// Changes the project's kept `speakers` members with `change`, logging
/// the change. `None` when nothing changed.
fn change_info(
    conn: &Connection,
    project: &str,
    now: i64,
    change: impl FnOnce(&mut Info),
) -> Result<Option<i64>> {
    let mut info = Info::read(conn, project)?;
    let before = info.value()?;
    change(&mut info);
    let after = info.value()?;
    if before == after {
        return Ok(None);
    }
    info.save(conn, project)?;
    log(conn, project, now, SPEAKER_INFO, project, &before, &after).map(Some)
}

// ---------------------------------------------------------------------------
// Writing rows
// ---------------------------------------------------------------------------

/// Writes a label row as logged (`null` removes it).
fn write_label(conn: &Connection, project: &str, key: &str, value: &Value) -> Result<()> {
    match value {
        Value::Null => {
            conn.prepare_cached("DELETE FROM speakers WHERE project = ?1 AND key = ?2")?
                .execute(params![project, key])?;
        }
        Value::Object(row) => {
            let name = row
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(damaged)?;
            let position = row
                .get("position")
                .and_then(Value::as_i64)
                .ok_or_else(damaged)?;
            conn.prepare_cached(
                "INSERT INTO speakers (project, key, position, name) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(project, key) DO UPDATE SET position = excluded.position, name = excluded.name",
            )?
            .execute(params![project, key, position, name])?;
        }
        _ => return Err(damaged()),
    }
    Ok(())
}

/// Writes a part row as logged (`null` removes it).
fn write_turn(conn: &Connection, project: &str, ord: i64, value: &Value) -> Result<()> {
    match value {
        Value::Null => {
            conn.prepare_cached("DELETE FROM speaker_turns WHERE project = ?1 AND ord = ?2")?
                .execute(params![project, ord])?;
        }
        Value::Object(row) => {
            let int = |k: &str| row.get(k).and_then(Value::as_i64).ok_or_else(damaged);
            let speaker = row
                .get("speaker")
                .and_then(Value::as_str)
                .ok_or_else(damaged)?;
            let extra = row.get("extra").and_then(Value::as_str);
            conn.prepare_cached(
                "INSERT INTO speaker_turns (project, ord, start_ms, end_ms, speaker, extra) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(project, ord) DO UPDATE SET start_ms = excluded.start_ms, end_ms = excluded.end_ms,
                     speaker = excluded.speaker, extra = excluded.extra",
            )?
            .execute(params![
                project,
                ord,
                int("start_ms")?,
                int("end_ms")?,
                speaker,
                extra
            ])?;
        }
        _ => return Err(damaged()),
    }
    Ok(())
}

/// Whether a change-log kind is a speaker change.
pub(crate) fn is_speaker_kind(kind: &str) -> bool {
    matches!(kind, SPEAKER_LABEL | SPEAKER_TURN | SPEAKER_INFO)
}

/// What a logged speaker change holds now, as logged.
pub(crate) fn current(conn: &Connection, project: &str, kind: &str, target: &str) -> Result<Value> {
    match kind {
        SPEAKER_LABEL => label_value(conn, project, target),
        SPEAKER_TURN => turn_value(conn, project, target.parse().map_err(|_| damaged())?),
        SPEAKER_INFO => Info::read(conn, project)?.value(),
        _ => Err(damaged()),
    }
}

/// Writes a logged speaker change back, logging it. `None` when nothing
/// changed.
pub(crate) fn write_back(
    conn: &Connection,
    project: &str,
    kind: &str,
    target: &str,
    value: &Value,
    now: i64,
) -> Result<Option<i64>> {
    let before = current(conn, project, kind, target)?;
    if before == *value {
        return Ok(None);
    }
    match kind {
        SPEAKER_LABEL => write_label(conn, project, target, value)?,
        SPEAKER_TURN => write_turn(conn, project, target.parse().map_err(|_| damaged())?, value)?,
        SPEAKER_INFO => {
            let mut info = Info::read(conn, project)?;
            info.set(value)?;
            info.save(conn, project)?;
        }
        _ => return Err(damaged()),
    }
    log(conn, project, now, kind, target, &before, value).map(Some)
}

/// Sets a label row to `after`, logging it.
fn put_label(
    conn: &Connection,
    project: &str,
    key: &str,
    after: &Value,
    now: i64,
) -> Result<Option<i64>> {
    write_back(conn, project, SPEAKER_LABEL, key, after, now)
}

/// The kept members of part `ord`, with new values.
fn turn_extra(
    conn: &Connection,
    project: &str,
    ord: Option<i64>,
    values: &TurnValues,
) -> Result<Option<String>> {
    let old: Option<(i64, i64, String, Option<String>)> = match ord {
        None => None,
        Some(ord) => conn
            .prepare_cached(
                "SELECT start_ms, end_ms, speaker, extra FROM speaker_turns WHERE project = ?1 AND ord = ?2",
            )?
            .query_row(params![project, ord], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()?,
    };
    let mut shape = match &old {
        Some((.., extra)) => Shape::from_extra(extra.as_deref())?,
        None => Shape::default(),
    };
    if let Some((start, end, speaker, _)) = &old {
        if *start != values.start_ms {
            shape.forget("start");
        }
        if *end != values.end_ms {
            shape.forget("end");
        }
        if *speaker != values.speaker {
            shape.forget("speaker");
        }
    }
    if let Some((start, end)) = values.exact {
        shape.exact.insert("start", start);
        shape.exact.insert("end", end);
    }
    shape.rest.insert("overlap", values.overlap);
    shape.rest.insert("verified", values.verified);
    shape.absent.retain(|k| k != "overlap" && k != "verified");
    Ok(shape.to_extra())
}

fn check_turn(values: &TurnValues) -> Result<()> {
    if values.start_ms < 0 || values.end_ms <= values.start_ms {
        return Err(refused(
            "A part must start before it ends, inside the recording.",
        ));
    }
    Ok(())
}

fn check_speaker(conn: &Connection, project: &str, key: &str) -> Result<()> {
    if key.is_empty() || !label_value(conn, project, key)?.is_null() {
        return Ok(());
    }
    Err(refused("That speaker is not in this recording."))
}

fn next_position(conn: &Connection, project: &str) -> Result<i64> {
    Ok(conn
        .prepare_cached("SELECT COALESCE(MAX(position), -1) + 1 FROM speakers WHERE project = ?1")?
        .query_row([project], |r| r.get(0))?)
}

fn next_ord(conn: &Connection, project: &str) -> Result<i64> {
    Ok(conn
        .prepare_cached("SELECT COALESCE(MAX(ord), -1) + 1 FROM speaker_turns WHERE project = ?1")?
        .query_row([project], |r| r.get(0))?)
}

fn label_object(name: &str, position: i64) -> Value {
    let mut out = Object::new();
    out.insert("name", name);
    out.insert("position", position);
    Value::Object(out)
}

fn put_turn(
    conn: &Connection,
    project: &str,
    ord: Option<i64>,
    values: &TurnValues,
    now: i64,
) -> Result<Option<i64>> {
    check_turn(values)?;
    check_speaker(conn, project, &values.speaker)?;
    if let Some(ord) = ord
        && turn_value(conn, project, ord)?.is_null()
    {
        return Err(StoreError::NotFound { what: "part" });
    }
    let extra = turn_extra(conn, project, ord, values)?;
    let ord = match ord {
        Some(ord) => ord,
        None => next_ord(conn, project)?,
    };
    let after = turn_object(values.start_ms, values.end_ms, &values.speaker, extra);
    write_back(conn, project, SPEAKER_TURN, &ord.to_string(), &after, now)
}

/// Applies one write, returning the log positions it made.
fn apply_write(
    conn: &Connection,
    project: &str,
    write: &SpeakerWrite,
    now: i64,
) -> Result<Vec<i64>> {
    let mut seqs = Vec::new();
    let mut keep = |seq: Option<i64>| {
        if let Some(seq) = seq {
            seqs.push(seq);
        }
    };
    match write {
        SpeakerWrite::Label { key, name } => {
            let name = name.trim();
            if key.is_empty() || name.is_empty() || name.chars().count() > MAX_SPEAKER_NAME {
                return Err(refused("A speaker's name has 1 to 200 characters."));
            }
            let before = label_value(conn, project, key)?;
            let position = match before.get("position").and_then(Value::as_i64) {
                Some(p) => p,
                None => next_position(conn, project)?,
            };
            keep(change_info(conn, project, now, Info::carry_rows)?);
            keep(put_label(
                conn,
                project,
                key,
                &label_object(name, position),
                now,
            )?);
        }
        SpeakerWrite::Turn { ord, values } => {
            keep(change_info(conn, project, now, Info::carry_rows)?);
            keep(put_turn(conn, project, *ord, values, now)?);
        }
        SpeakerWrite::RemoveTurn { ord } => {
            if turn_value(conn, project, *ord)?.is_null() {
                return Err(StoreError::NotFound { what: "part" });
            }
            keep(write_back(
                conn,
                project,
                SPEAKER_TURN,
                &ord.to_string(),
                &Value::Null,
                now,
            )?);
        }
        SpeakerWrite::Preacher { key } => {
            check_speaker(conn, project, key)?;
            keep(change_info(conn, project, now, |info| {
                info.carry_rows();
                info.nested_mut().rest.insert("preacher", key.as_str());
            })?);
        }
        SpeakerWrite::Replace {
            labels,
            turns,
            method,
        } => {
            let old_labels: Vec<String> = conn
                .prepare_cached("SELECT key FROM speakers WHERE project = ?1")?
                .query_map([project], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let old_turns: Vec<i64> = conn
                .prepare_cached("SELECT ord FROM speaker_turns WHERE project = ?1")?
                .query_map([project], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for key in &old_labels {
                if !labels.iter().any(|l| &l.key == key) {
                    keep(put_label(conn, project, key, &Value::Null, now)?);
                }
            }
            for (i, label) in labels.iter().enumerate() {
                let name = label.name.trim();
                if label.key.is_empty()
                    || name.is_empty()
                    || name.chars().count() > MAX_SPEAKER_NAME
                {
                    return Err(refused("A speaker's name has 1 to 200 characters."));
                }
                let position = i64::try_from(i).unwrap_or(i64::MAX);
                keep(put_label(
                    conn,
                    project,
                    &label.key,
                    &label_object(name, position),
                    now,
                )?);
            }
            let count = i64::try_from(turns.len()).unwrap_or(i64::MAX);
            for ord in old_turns.into_iter().filter(|&o| o >= count || o < 0) {
                keep(write_back(
                    conn,
                    project,
                    SPEAKER_TURN,
                    &ord.to_string(),
                    &Value::Null,
                    now,
                )?);
            }
            for (i, values) in turns.iter().enumerate() {
                check_turn(values)?;
                check_speaker(conn, project, &values.speaker)?;
                let ord = i64::try_from(i).unwrap_or(i64::MAX);
                // A guess replaces the part whole: nothing of the old one is kept.
                let mut fresh = Shape::default();
                if let Some((start, end)) = values.exact {
                    fresh.exact.insert("start", start);
                    fresh.exact.insert("end", end);
                }
                fresh.rest.insert("overlap", values.overlap);
                fresh.rest.insert("verified", values.verified);
                let after = turn_object(
                    values.start_ms,
                    values.end_ms,
                    &values.speaker,
                    fresh.to_extra(),
                );
                keep(write_back(
                    conn,
                    project,
                    SPEAKER_TURN,
                    &ord.to_string(),
                    &after,
                    now,
                )?);
            }
            keep(change_info(conn, project, now, |info| {
                info.carry_rows();
                let nested = info.nested_mut();
                nested.rest.insert("preacher", "");
                nested.rest.insert("method", method.as_str());
                nested.rest.insert("experimental", true);
            })?);
        }
    }
    Ok(seqs)
}

/// [`crate::Change::Speakers`]: the writes, in order, as one undo step of
/// `kind` on cut `cut`'s history (dropping anything that could be redone).
pub(crate) fn apply(
    conn: &Connection,
    cut: i64,
    kind: &str,
    writes: &[SpeakerWrite],
    now: i64,
) -> Result<Option<i64>> {
    let project: String = conn
        .prepare_cached("SELECT project FROM cuts WHERE key = ?1")?
        .query_row([cut], |r| r.get(0))
        .optional()?
        .ok_or(StoreError::NotFound { what: "sermon" })?;
    let mut seqs = Vec::new();
    for write in writes {
        seqs.extend(apply_write(conn, &project, write, now)?);
    }
    let (Some(&first), Some(&last)) = (seqs.iter().min(), seqs.iter().max()) else {
        return Ok(None);
    };
    conn.prepare_cached("DELETE FROM edit_steps WHERE cut = ?1 AND undone = 1")?
        .execute([cut])?;
    conn.prepare_cached(
        "INSERT INTO edit_steps (project, cut, kind, first_seq, last_seq, undone, at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
    )?
    .execute(params![project, cut, kind, first, last, now])?;
    Ok(Some(last))
}

impl Reader {
    /// A recording's speakers, parts and preacher.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] for no such recording; SQLite errors, or a
    /// damaged `extra` column.
    pub fn speakers(&self, project: &str) -> Result<SpeakerRows> {
        let info = Info::read(&self.conn, project)?;
        let labels = self
            .conn
            .prepare_cached(
                "SELECT key, name FROM speakers WHERE project = ?1 ORDER BY position, key",
            )?
            .query_map([project], |r| {
                Ok(SpeakerLabel {
                    key: r.get(0)?,
                    name: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let rows = self
            .conn
            .prepare_cached(
                "SELECT ord, start_ms, end_ms, speaker, extra FROM speaker_turns
                 WHERE project = ?1 ORDER BY start_ms, ord",
            )?
            .query_map([project], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut turns = Vec::with_capacity(rows.len());
        for (ord, start_ms, end_ms, speaker, extra) in rows {
            let flag = |shape: &Shape, key: &str| shape.rest.get(key).is_some_and(Value::is_truthy);
            let (overlap, verified) = match extra {
                None => (false, false),
                Some(text) => {
                    let shape = Shape::from_extra(Some(&text))?;
                    (flag(&shape, "overlap"), flag(&shape, "verified"))
                }
            };
            turns.push(SpeakerTurn {
                ord,
                start_ms,
                end_ms,
                speaker,
                overlap,
                verified,
            });
        }
        Ok(SpeakerRows {
            labels,
            turns,
            preacher: info.preacher(),
            method: info.method(),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn info_values_round_trip() {
        let mut info = Info {
            shape: Shape::default(),
        };
        let empty = info.value().unwrap();
        info.carry_rows();
        info.nested_mut().rest.insert("preacher", "speaker_1");
        let set = info.value().unwrap();
        assert_ne!(empty, set);
        let mut again = Info {
            shape: Shape::default(),
        };
        again.set(&set).unwrap();
        assert_eq!(again.value().unwrap(), set);
        assert_eq!(again.preacher(), "speaker_1");
        again.set(&empty).unwrap();
        assert_eq!(again.value().unwrap(), empty);
    }
}
