//! 1.1.1 `settings.json` (`core/settings.py` `AppSettings`) as `settings`
//! and `watched_folders` rows, and back.
//!
//! Every member is kept, including ones 1.1.1 does not know. Folder rules
//! (`folder_rules`, `core/ingestion.py` `rule`) become watched folders;
//! their place in the settings is kept by a row with no value.

use rusqlite::{Connection, params};
use ss_core::json::{self, Object, Value};

use super::project::idx;
use super::shape::{Joiner, Shape, Splitter};
use crate::error::Result;

const RULES: &str = "folder_rules";
const RULE_KEYS: [&str; 6] = [
    "folder",
    "recursive",
    "stable_seconds",
    "batch_limit",
    "require_marker",
    "enabled",
];

/// One watched folder.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchedRow {
    pub folder: String,
    pub recursive: bool,
    pub stable_seconds: i64,
    pub batch_limit: i64,
    pub require_marker: bool,
    pub enabled: bool,
    pub shape: Shape,
}

/// Settings ready to insert: each member in order (`None` marks where the
/// folder rules go), and the watched folders.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettingsRows {
    pub members: Vec<(String, Option<Value>)>,
    pub watched: Vec<WatchedRow>,
}

fn split_rule(mut s: Splitter) -> WatchedRow {
    WatchedRow {
        folder: s.string("folder").unwrap_or_default(),
        recursive: s.bool("recursive").unwrap_or(false),
        stable_seconds: s.int("stable_seconds").unwrap_or(30),
        batch_limit: s.int("batch_limit").unwrap_or(20),
        require_marker: s.bool("require_marker").unwrap_or(true),
        enabled: s.bool("enabled").unwrap_or(false),
        shape: s.finish(),
    }
}

impl SettingsRows {
    /// Spreads a settings object over rows.
    #[must_use]
    pub fn from_legacy(settings: &Object) -> Self {
        let mut rows = Self::default();
        for (key, value) in settings.iter() {
            if key == RULES
                && let Some(items) = value.as_array()
                && items.iter().all(|i| i.as_object().is_some())
            {
                rows.watched = items
                    .iter()
                    .filter_map(Value::as_object)
                    .map(|o| split_rule(Splitter::new(o.clone())))
                    .collect();
                rows.members.push((key.to_owned(), None));
            } else {
                rows.members.push((key.to_owned(), Some(value.clone())));
            }
        }
        rows
    }

    /// Writes the rows, leaving any setting already in the store as it is.
    /// Watched folders are added only if the store has none. Returns how
    /// many settings were already there.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn insert(&self, conn: &Connection) -> Result<usize> {
        let mut kept = 0;
        let mut stmt = conn.prepare_cached(
            "INSERT INTO settings (key, position, value)
             VALUES (?1, (SELECT COALESCE(MAX(position), -1) + 1 FROM settings), ?2)
             ON CONFLICT(key) DO NOTHING",
        )?;
        for (key, value) in &self.members {
            let text = value.as_ref().map(|v| json::python_indented_json(v, 0));
            if stmt.execute(params![key, text])? == 0 {
                kept += 1;
            }
        }
        let existing: i64 =
            conn.query_row("SELECT COUNT(*) FROM watched_folders", [], |r| r.get(0))?;
        if existing == 0 {
            let mut stmt = conn.prepare_cached(
                "INSERT INTO watched_folders (position, folder, recursive, stable_seconds, batch_limit, require_marker, enabled, extra)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for (i, w) in self.watched.iter().enumerate() {
                stmt.execute(params![
                    idx(i),
                    w.folder,
                    w.recursive,
                    w.stable_seconds,
                    w.batch_limit,
                    w.require_marker,
                    w.enabled,
                    w.shape.to_extra()
                ])?;
            }
        }
        Ok(kept)
    }
}

/// Rebuilds `settings.json`, or `None` if the store has no settings.
///
/// # Errors
///
/// SQLite errors, or a damaged stored value.
pub fn compose(conn: &Connection) -> Result<Option<Value>> {
    let mut members = Vec::new();
    {
        let mut stmt = conn.prepare_cached("SELECT key, value FROM settings ORDER BY position")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })?;
        for row in rows {
            members.push(row?);
        }
    }
    if members.is_empty() {
        return Ok(None);
    }
    let mut out = Object::new();
    for (key, value) in members {
        match value {
            Some(text) => {
                out.insert(key, json::parse(&text)?);
            }
            None => {
                out.insert(key, Value::Array(watched(conn)?));
            }
        }
    }
    Ok(Some(Value::Object(out)))
}

fn watched(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare_cached(
        "SELECT folder, recursive, stable_seconds, batch_limit, require_marker, enabled, extra
         FROM watched_folders ORDER BY position",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, bool>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, bool>(4)?,
            r.get::<_, bool>(5)?,
            r.get::<_, Option<String>>(6)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (folder, recursive, stable, batch, marker, enabled, extra) = row?;
        let mut j = Joiner::new(Shape::from_extra(extra.as_deref())?);
        for key in RULE_KEYS {
            match key {
                "folder" => j.put(key, || Value::from(folder.clone())),
                "recursive" => j.put(key, || Value::Bool(recursive)),
                "stable_seconds" => j.put(key, || Value::from(stable)),
                "batch_limit" => j.put(key, || Value::from(batch)),
                "require_marker" => j.put(key, || Value::Bool(marker)),
                _ => j.put(key, || Value::Bool(enabled)),
            }
        }
        out.push(Value::Object(j.finish()));
    }
    Ok(out)
}
