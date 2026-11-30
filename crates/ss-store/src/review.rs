//! Marks made while checking passages (`review_items`): a passage kept as
//! heard or corrected, a line flagged as hard to hear, and wording
//! suggestions with their approval.
//!
//! The rules live in `ss-transcript` (`review`); this module only stores
//! what it is given. A mark is written with [`crate::Change::Review`],
//! together with any line edits it goes with, as one undo step: each mark
//! is logged (`review.item`) with the row before and after, so Undo and
//! Redo write it back like a line's words.
//!
//! A 1.1.1 project keeps its own marks in the cut's kept
//! `transcript_state` ([`Reader::cut_legacy_state`]). Those are never
//! rewritten: a row here, when there is one, stands in front of them.

use rusqlite::{Connection, OptionalExtension, params};
use ss_core::json::{self, Object, Value};

use crate::error::{Result, StoreError};
use crate::legacy::shape::{Shape, seconds_to_ms};
use crate::read::Reader;
use crate::writer::log;

/// The change-log kind of a review mark.
pub(crate) const REVIEW_ITEM: &str = "review.item";

/// A mark to save for one item of a cut.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewMark {
    /// The item's identity within the cut (1.1.1's passage fingerprint, or
    /// a wording suggestion's id).
    pub key: String,
    /// `passage`, `wording`, or `layout` (the Readable paragraphs: Tidy
    /// paragraphs).
    pub kind: String,
    /// The line it belongs to (`cues.id`), if any.
    pub cue: Option<i64>,
    /// A wording suggestion's new words.
    pub suggestion: Option<String>,
    /// The item's saved state; `None` removes the row.
    pub state: Option<Value>,
}

/// One saved row of `review_items`.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewRow {
    pub key: String,
    pub kind: String,
    pub cue: Option<i64>,
    pub suggestion: Option<String>,
    pub state: Value,
}

/// The log target of a mark: the cut and the item's key.
pub(crate) fn target(cut: i64, key: &str) -> String {
    format!("{cut}:{key}")
}

/// The cut and key of a mark's log target.
pub(crate) fn parse_target(target: &str) -> Option<(i64, String)> {
    let (cut, key) = target.split_once(':')?;
    Some((cut.parse().ok()?, key.to_owned()))
}

/// A row as logged. Keys in canonical (sorted) order, as the log reads
/// them back.
fn row_object(kind: &str, cue: Option<i64>, suggestion: Option<&str>, state: Value) -> Value {
    let mut out = Object::new();
    out.insert("cue", cue.map_or(Value::Null, Value::from));
    out.insert("kind", kind);
    out.insert("state", state);
    out.insert("suggestion", suggestion.map_or(Value::Null, Value::from));
    Value::Object(out)
}

/// `value` as it reads back from its canonical text.
fn canonical(value: &Value) -> Result<Value> {
    Ok(json::parse(&json::canonical_json(value)?)?)
}

/// The row for `key` in `cut` as logged: an object, or `null` when there
/// is none.
pub(crate) fn current(conn: &Connection, cut: i64, key: &str) -> Result<Value> {
    let row: Option<(String, Option<i64>, Option<String>, String)> = conn
        .prepare_cached(
            "SELECT kind, cue, suggestion, state FROM review_items WHERE cut = ?1 AND key = ?2 ORDER BY id LIMIT 1",
        )?
        .query_row(params![cut, key], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    Ok(match row {
        None => Value::Null,
        Some((kind, cue, suggestion, state)) => {
            row_object(&kind, cue, suggestion.as_deref(), json::parse(&state)?)
        }
    })
}

/// Writes the row for `key` in `cut` as `value` (as [`current`] gives it).
pub(crate) fn write(conn: &Connection, cut: i64, key: &str, value: &Value) -> Result<()> {
    let damaged = || StoreError::Refused("A saved change could not be read.".into());
    match value {
        Value::Null => {
            conn.prepare_cached("DELETE FROM review_items WHERE cut = ?1 AND key = ?2")?
                .execute(params![cut, key])?;
        }
        Value::Object(row) => {
            let kind = row
                .get("kind")
                .and_then(Value::as_str)
                .ok_or_else(damaged)?;
            let cue = row.get("cue").and_then(Value::as_i64);
            let suggestion = row.get("suggestion").and_then(Value::as_str);
            let state = json::canonical_json(row.get("state").ok_or_else(damaged)?)?;
            let updated = conn
                .prepare_cached(
                    "UPDATE review_items SET kind = ?3, cue = ?4, suggestion = ?5, state = ?6 WHERE cut = ?1 AND key = ?2",
                )?
                .execute(params![cut, key, kind, cue, suggestion, state])?;
            if updated == 0 {
                conn.prepare_cached(
                    "INSERT INTO review_items (cut, cue, kind, key, suggestion, state) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )?
                .execute(params![cut, cue, kind, key, suggestion, state])?;
            }
        }
        _ => return Err(damaged()),
    }
    // Checking a passage changes what would be published.
    conn.prepare_cached("UPDATE cuts SET exported = 0 WHERE key = ?1 AND exported = 1")?
        .execute([cut])?;
    Ok(())
}

/// Saves one mark and logs it. `None` when the row is already so.
pub(crate) fn save_mark(
    conn: &Connection,
    project: &str,
    cut: i64,
    mark: &ReviewMark,
    now: i64,
) -> Result<Option<i64>> {
    if mark.key.is_empty() || !matches!(mark.kind.as_str(), "passage" | "wording" | "layout") {
        return Err(StoreError::Refused(
            "This passage could not be saved. Open the sermon again and try again.".into(),
        ));
    }
    if let Some(cue) = mark.cue {
        let found: Option<i64> = conn
            .prepare_cached("SELECT 1 FROM cues WHERE id = ?1 AND cut = ?2")?
            .query_row(params![cue, cut], |r| r.get(0))
            .optional()?;
        if found.is_none() {
            return Err(StoreError::NotFound { what: "line" });
        }
    }
    let before = current(conn, cut, &mark.key)?;
    let after = match &mark.state {
        None => Value::Null,
        Some(state) => row_object(
            &mark.kind,
            mark.cue,
            mark.suggestion.as_deref(),
            canonical(state)?,
        ),
    };
    if before == after {
        return Ok(None);
    }
    write(conn, cut, &mark.key, &after)?;
    // A used wording suggestion shapes what is published, so the sermon
    // is now a person's edit, as 1.1.1 `polishing.approve` marks it.
    if mark.kind == "wording"
        && mark
            .state
            .as_ref()
            .and_then(|s| s.get("status"))
            .and_then(Value::as_str)
            == Some("approved")
    {
        conn.prepare_cached(
            "UPDATE cuts SET human_edited = 1 WHERE key = ?1 AND human_edited = 0",
        )?
        .execute([cut])?;
    }
    let seq = log(
        conn,
        project,
        now,
        REVIEW_ITEM,
        &target(cut, &mark.key),
        &before,
        &after,
    )?;
    Ok(Some(seq))
}

impl Reader {
    /// A cut's saved review rows, oldest first.
    ///
    /// # Errors
    ///
    /// SQLite errors, or a damaged row.
    pub fn review_items(&self, cut: i64) -> Result<Vec<ReviewRow>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT key, kind, cue, suggestion, state FROM review_items WHERE cut = ?1 ORDER BY id",
        )?;
        let rows = stmt
            .query_map([cut], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(key, kind, cue, suggestion, state)| {
                Ok(ReviewRow {
                    key,
                    kind,
                    cue,
                    suggestion,
                    state: json::parse(&state)?,
                })
            })
            .collect()
    }

    /// Each line of a cut whose time 1.1.1 stored as a number that is not
    /// a whole millisecond (`371.40999999999997`), with those numbers as
    /// stored, while the line still has that time. 1.1.1's passage
    /// identities hash the numbers exactly.
    ///
    /// # Errors
    ///
    /// SQLite errors, or a damaged `extra` column.
    pub fn cue_seconds(&self, cut: i64) -> Result<Vec<(i64, f64, f64)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, start_ms, end_ms, extra FROM cues WHERE cut = ?1 AND extra IS NOT NULL ORDER BY ord",
        )?;
        let rows = stmt
            .query_map([cut], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out = Vec::new();
        for (id, start_ms, end_ms, extra) in rows {
            let shape = Shape::from_extra(Some(&extra))?;
            let exact = |key: &str, ms: i64| -> f64 {
                match shape.exact.get(key) {
                    Some(v) if seconds_to_ms(v) == Some(ms) => {
                        v.as_f64().unwrap_or_else(|| ms_seconds(ms))
                    }
                    _ => ms_seconds(ms),
                }
            };
            let (start, end) = (exact("start", start_ms), exact("end", end_ms));
            if start != ms_seconds(start_ms) || end != ms_seconds(end_ms) {
                out.push((id, start, end));
            }
        }
        Ok(out)
    }

    /// The `transcript_state` a 1.1.1 cut was imported with, as kept
    /// (never rewritten), if it had one.
    ///
    /// # Errors
    ///
    /// SQLite errors, [`StoreError::NotFound`], or a damaged `extra` column.
    pub fn cut_legacy_state(&self, cut: i64) -> Result<Option<Value>> {
        let extra: Option<String> = self
            .conn
            .prepare_cached("SELECT extra FROM cuts WHERE key = ?1")?
            .query_row([cut], |r| r.get(0))
            .optional()?
            .ok_or(StoreError::NotFound { what: "sermon" })?;
        if extra.is_none() {
            return Ok(None);
        }
        let shape = Shape::from_extra(extra.as_deref())?;
        Ok(shape.rest.get("transcript_state").cloned())
    }
}

/// Whole milliseconds as seconds.
fn ms_seconds(ms: i64) -> f64 {
    ss_core::Millis::from_millis(ms).as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_round_trip() {
        assert_eq!(parse_target(&target(12, "ab:c")), Some((12, "ab:c".into())));
        assert_eq!(parse_target("x:y"), None);
    }
}
