//! [`Reader`]: read-only queries, each on its own connection.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use ss_core::Stage;
use ss_core::json::{self, Value};

use crate::error::{Result, StoreError};
use crate::legacy::{project, settings};
use crate::schema;

/// Most projects one page may hold.
pub const MAX_PAGE: u32 = 500;

/// Where a page of the Library list starts: just after this project, in
/// the order most recently changed first.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PageCursor {
    pub updated_at_ms: i64,
    pub id: String,
}

/// Which page of the Library list to read.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct PageQuery {
    /// Include projects hidden from the Library.
    pub include_hidden: bool,
    /// Words to look for in titles, details and the recording's file name.
    /// Each word matches the start of a word.
    pub search: Option<String>,
    /// `None` for the first page.
    pub after: Option<PageCursor>,
    /// How many to return (at most [`MAX_PAGE`]).
    pub limit: u32,
}

/// One line of the Library list.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ProjectSummary {
    pub id: String,
    pub title: String,
    pub church: String,
    pub preacher: String,
    pub service_date: String,
    pub passage: String,
    pub series: String,
    pub topics: String,
    /// The stage as stored; [`ProjectSummary::stage`] reads it.
    pub stage_text: String,
    /// The recording's file name (not its folder).
    pub source_name: String,
    pub duration_ms: Option<i64>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub hidden: bool,
    pub cut_count: i64,
    /// When the project was removed from the Library, in milliseconds since
    /// 1970. `None` while it is shown, and for projects 1.1.1 had hidden.
    pub removed_at_ms: Option<i64>,
}

impl ProjectSummary {
    /// The stage, read the 1.1.1 way (unknown is `queued`).
    #[must_use]
    pub fn stage(&self) -> Stage {
        Stage::from_legacy(Some(&self.stage_text))
    }
}

/// A page of the Library list.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ProjectPage {
    pub items: Vec<ProjectSummary>,
    /// Where the next page starts, or `None` on the last page.
    pub next: Option<PageCursor>,
}

/// A cut of a project.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CutSummary {
    /// The row key, used to read its cues.
    pub key: i64,
    pub id: String,
    pub name: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub approved: bool,
    pub human_edited: bool,
    pub cue_count: i64,
}

/// One cue.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Cue {
    pub id: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub heard_text: Option<String>,
    pub human_edited: bool,
    pub checked: bool,
}

/// One change-log entry.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChangeRecord {
    pub seq: i64,
    pub at_ms: i64,
    pub kind: String,
    pub target: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// Something an import kept because it could not be used as it was.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RecoveryItem {
    pub id: i64,
    pub project: Option<String>,
    pub kind: String,
    pub name: String,
    pub reason: String,
    pub size: i64,
    pub state: String,
}

/// A read-only connection to a store.
pub struct Reader {
    pub(crate) conn: Connection,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader").finish_non_exhaustive()
    }
}

/// The last part of a path written on Windows or elsewhere.
pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// An FTS5 query matching each word as a literal prefix.
pub(crate) fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| format!("\"{}\"*", w.replace('"', "\"\"")))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

pub(crate) const SUMMARY: &str =
    "SELECT p.id, p.title, p.church, p.preacher, p.service_date, p.passage, p.series, p.topics,
    p.stage, p.source_path, p.duration_ms, p.created_at_ms, p.updated_at_ms, p.hidden,
    (SELECT COUNT(*) FROM cuts c WHERE c.project = p.id), p.removed_at_ms FROM projects p";

pub(crate) fn summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<ProjectSummary> {
    let source: String = r.get(9)?;
    Ok(ProjectSummary {
        id: r.get(0)?,
        title: r.get(1)?,
        church: r.get(2)?,
        preacher: r.get(3)?,
        service_date: r.get(4)?,
        passage: r.get(5)?,
        series: r.get(6)?,
        topics: r.get(7)?,
        stage_text: r.get(8)?,
        source_name: file_name(&source).to_owned(),
        duration_ms: r.get(10)?,
        created_at_ms: r.get(11)?,
        updated_at_ms: r.get(12)?,
        hidden: r.get(13)?,
        cut_count: r.get(14)?,
        removed_at_ms: r.get(15)?,
    })
}

impl Reader {
    /// Opens a read-only connection to the store at `path`.
    ///
    /// # Errors
    ///
    /// As [`schema::open_reader`].
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self {
            conn: schema::open_reader(path)?,
        })
    }

    /// One page of the Library list, most recently changed first. Uses the
    /// `projects_library` index, so a page costs the same at any depth.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn project_page(&self, query: &PageQuery) -> Result<ProjectPage> {
        let limit = i64::from(query.limit.clamp(1, MAX_PAGE));
        let fts = query.search.as_deref().and_then(fts_query);
        let (after_ms, after_id) = query.after.as_ref().map_or((None, None), |c| {
            (Some(c.updated_at_ms), Some(c.id.as_str()))
        });
        let sql = format!(
            "{SUMMARY} WHERE (?1 OR p.hidden = 0)
               AND (?2 IS NULL OR p.updated_at_ms < ?2 OR (p.updated_at_ms = ?2 AND p.id > ?3))
               AND (?4 IS NULL OR p.rowid IN (SELECT rowid FROM fts_projects WHERE fts_projects MATCH ?4))
             ORDER BY p.updated_at_ms DESC, p.id LIMIT ?5"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let items: Vec<ProjectSummary> = stmt
            .query_map(
                params![query.include_hidden, after_ms, after_id, fts, limit + 1],
                summary,
            )?
            .collect::<rusqlite::Result<_>>()?;
        let mut items = items;
        let more = i64::try_from(items.len()).unwrap_or(i64::MAX) > limit;
        if more {
            items.pop();
        }
        let next = more.then(|| items.last()).flatten().map(|p| PageCursor {
            updated_at_ms: p.updated_at_ms,
            id: p.id.clone(),
        });
        Ok(ProjectPage { items, next })
    }

    /// How many projects the Library has.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn project_count(&self, include_hidden: bool) -> Result<i64> {
        Ok(self
            .conn
            .prepare_cached("SELECT COUNT(*) FROM projects WHERE ?1 OR hidden = 0")?
            .query_row([include_hidden], |r| r.get(0))?)
    }

    /// One project's summary.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn project(&self, id: &str) -> Result<Option<ProjectSummary>> {
        Ok(self
            .conn
            .prepare_cached(&format!("{SUMMARY} WHERE p.id = ?1"))?
            .query_row([id], summary)
            .optional()?)
    }

    /// A project's cuts, in order.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn cuts(&self, project: &str) -> Result<Vec<CutSummary>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT key, id, name, start_ms, end_ms, approved, human_edited,
                (SELECT COUNT(*) FROM cues WHERE cues.cut = cuts.key AND cues.outside IS NULL)
             FROM cuts WHERE project = ?1 ORDER BY position",
        )?;
        let rows = stmt.query_map([project], |r| {
            Ok(CutSummary {
                key: r.get(0)?,
                id: r.get(1)?,
                name: r.get(2)?,
                start_ms: r.get(3)?,
                end_ms: r.get(4)?,
                approved: r.get(5)?,
                human_edited: r.get(6)?,
                cue_count: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A cut's cues inside its bounds, in order. Lines hidden outside its
    /// bounds are left out ([`Reader::hidden_cues`]).
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn cues(&self, cut_key: i64) -> Result<Vec<Cue>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, start_ms, end_ms, text, heard_text, human_edited, checked FROM cues WHERE cut = ?1 AND outside IS NULL ORDER BY ord",
        )?;
        let rows = stmt.query_map([cut_key], |r| {
            Ok(Cue {
                id: r.get(0)?,
                start_ms: r.get(1)?,
                end_ms: r.get(2)?,
                text: r.get(3)?,
                heard_text: r.get(4)?,
                human_edited: r.get(5)?,
                checked: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The project as a 1.1.1 `job_manifest.json` value. Write it with
    /// `ss_core::json::python_indented_json(&value, 2)`.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`], SQLite errors.
    pub fn legacy_manifest(&self, id: &str) -> Result<Value> {
        project::compose(&self.conn, id)
    }

    /// The settings as a 1.1.1 `settings.json` value, or `None` if there
    /// are none.
    ///
    /// # Errors
    ///
    /// SQLite errors, or a damaged stored value.
    pub fn legacy_settings(&self) -> Result<Option<Value>> {
        settings::compose(&self.conn)
    }

    /// One setting.
    ///
    /// # Errors
    ///
    /// SQLite errors, or a damaged stored value.
    pub fn setting(&self, key: &str) -> Result<Option<Value>> {
        let text: Option<Option<String>> = self
            .conn
            .prepare_cached("SELECT value FROM settings WHERE key = ?1")?
            .query_row([key], |r| r.get(0))
            .optional()?;
        match text.flatten() {
            Some(text) => Ok(Some(json::parse(&text)?)),
            None => Ok(None),
        }
    }

    /// A project's change log after `after_seq`, oldest first.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn changes(&self, project: &str, after_seq: i64, limit: u32) -> Result<Vec<ChangeRecord>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, at_ms, kind, target, before, after FROM changes
             WHERE project = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![project, after_seq, i64::from(limit)], |r| {
            Ok(ChangeRecord {
                seq: r.get(0)?,
                at_ms: r.get(1)?,
                kind: r.get(2)?,
                target: r.get(3)?,
                before: r.get(4)?,
                after: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// One processing receipt (1.1.1 `processing_records[key]`), if the
    /// project has one under `key`.
    ///
    /// # Errors
    ///
    /// SQLite errors, or a damaged stored value.
    pub fn receipt(&self, project: &str, key: &str) -> Result<Option<Value>> {
        let text: Option<String> = self
            .conn
            .prepare_cached("SELECT record FROM receipts WHERE project = ?1 AND key = ?2")?
            .query_row(params![project, key], |r| r.get(0))
            .optional()?;
        match text {
            Some(text) => Ok(Some(json::parse(&text)?)),
            None => Ok(None),
        }
    }

    /// A remembered checksum, if the size and modified time still match.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn cached_hash(&self, path: &str, size: i64, mtime_ns: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT sha256 FROM hash_cache WHERE path = ?1 AND size = ?2 AND mtime_ns = ?3",
            )?
            .query_row(params![path, size, mtime_ns], |r| r.get(0))
            .optional()?)
    }

    /// What imports kept for review, newest first.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn recovery_items(&self) -> Result<Vec<RecoveryItem>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, project, kind, name, reason, length(content), state FROM recovery_items ORDER BY id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(RecoveryItem {
                id: r.get(0)?,
                project: r.get(1)?,
                kind: r.get(2)?,
                name: r.get(3)?,
                reason: r.get(4)?,
                size: r.get(5)?,
                state: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The bytes of a kept item, exactly as they were found.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`], SQLite errors.
    pub fn recovery_content(&self, id: i64) -> Result<Vec<u8>> {
        self.conn
            .prepare_cached("SELECT content FROM recovery_items WHERE id = ?1")?
            .query_row([id], |r| r.get(0))
            .optional()?
            .ok_or(StoreError::NotFound { what: "kept file" })
    }

    /// The 1.1.1 saves kept for a project: revision and SHA-256, oldest first.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn legacy_revisions(&self, project: &str) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT revision, snapshot_sha256 FROM legacy_revisions WHERE project = ?1 ORDER BY revision",
        )?;
        let rows = stmt.query_map([project], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Rows in a table, for tests and diagnostics.
    ///
    /// # Errors
    ///
    /// SQLite errors, or [`StoreError::Refused`] for a name that is not a
    /// store table.
    pub fn row_count(&self, table: &str) -> Result<i64> {
        const TABLES: [&str; 14] = [
            "projects",
            "cuts",
            "cues",
            "service_segments",
            "receipts",
            "speakers",
            "speaker_turns",
            "vocabulary",
            "corrections",
            "changes",
            "settings",
            "watched_folders",
            "import_catalogue",
            "import_receipts",
        ];
        if !TABLES.contains(&table) {
            return Err(StoreError::Refused("Unknown table.".into()));
        }
        Ok(self
            .conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?)
    }
}
