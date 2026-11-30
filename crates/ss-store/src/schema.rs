//! Schema version 3 (`docs/PLAN.md` section 3.4), opening and migration.
//!
//! A store is marked with its own `application_id`, so a 1.1.1 library
//! (`application_id` 0, `user_version` 1 or 2) is never mistaken for an
//! older store and migrated in place: it is refused with a pointer to the
//! importer, which works on a copy.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, OptionalExtension};

use crate::error::{Result, StoreError};

/// The schema version this build writes (`PRAGMA user_version`).
pub const SCHEMA_VERSION: i64 = 3;

/// `PRAGMA application_id` of a store: "SSv3" in ASCII.
pub const APPLICATION_ID: i64 = 0x5353_7633;

/// The version 3 tables. Times are whole milliseconds. `extra` columns hold
/// what a 1.1.1 manifest had that has no column (see `legacy::shape`), so a
/// project can be written back to the legacy manifest exactly.
pub(crate) const V3: &str = r"
CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    folder TEXT NOT NULL,
    source_path TEXT NOT NULL,
    source_size INTEGER,
    source_mtime_ns INTEGER,
    source_sha256 TEXT,
    stage TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    church TEXT NOT NULL DEFAULT '',
    preacher TEXT NOT NULL DEFAULT '',
    service_date TEXT NOT NULL DEFAULT '',
    passage TEXT NOT NULL DEFAULT '',
    series TEXT NOT NULL DEFAULT '',
    topics TEXT NOT NULL DEFAULT '',
    duration_ms INTEGER,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    revision INTEGER NOT NULL DEFAULT 0,
    error_message TEXT,
    resume_stage TEXT,
    service_analysis_complete INTEGER NOT NULL DEFAULT 0,
    hidden INTEGER NOT NULL DEFAULT 0,
    -- When a person removed the project from the Library; NULL while it is
    -- shown, and for projects 1.1.1 had hidden (it kept no time).
    removed_at_ms INTEGER,
    origin TEXT NOT NULL DEFAULT 'new',
    -- Where this build writes the project's new files when `folder` may
    -- not be written (a 1.1.1 project's folder is only read). NULL: `folder`.
    work_folder TEXT,
    -- The job queue: the place in line of a recording someone asked to be
    -- processed (NULL when it is not waiting or running), and how to
    -- recognise it (an ISO 639-1 code or `auto`, and `faster`, `balanced`
    -- or `mostAccurate`). Kept here so they survive closing the app.
    job_requested INTEGER,
    job_language TEXT,
    job_speed TEXT,
    extra TEXT
);
CREATE INDEX projects_library ON projects(hidden, updated_at_ms DESC, id);

CREATE TABLE cuts (
    key INTEGER PRIMARY KEY,
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    id TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    start_ms INTEGER NOT NULL DEFAULT 0,
    end_ms INTEGER NOT NULL DEFAULT 0,
    approved INTEGER NOT NULL DEFAULT 0,
    audio_start_ms INTEGER,
    audio_end_ms INTEGER,
    human_edited INTEGER NOT NULL DEFAULT 0,
    transcription_complete INTEGER NOT NULL DEFAULT 0,
    exported INTEGER NOT NULL DEFAULT 0,
    -- The stretch of the service the cut's lines, shown and hidden, were
    -- made from. NULL: the bounds its text was made for (`audio_*`).
    held_start_ms INTEGER,
    held_end_ms INTEGER,
    extra TEXT,
    UNIQUE(project, id)
);
CREATE INDEX cuts_project ON cuts(project, position);

CREATE TABLE cues (
    id INTEGER PRIMARY KEY,
    cut INTEGER NOT NULL REFERENCES cuts(key) ON DELETE CASCADE,
    ord INTEGER NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    text TEXT NOT NULL,
    heard_text TEXT,
    human_edited INTEGER NOT NULL DEFAULT 0,
    checked INTEGER NOT NULL DEFAULT 0,
    -- 1 when the line is outside the section's boundaries: hidden, and
    -- shown again when the boundaries take it back in. NULL: shown.
    outside INTEGER,
    extra TEXT
);
CREATE INDEX cues_cut ON cues(cut, ord);

CREATE TABLE words (
    cue INTEGER NOT NULL REFERENCES cues(id) ON DELETE CASCADE,
    idx INTEGER NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    text TEXT NOT NULL,
    probability REAL,
    PRIMARY KEY(cue, idx)
) WITHOUT ROWID;

CREATE TABLE service_segments (
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    ord INTEGER NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    text TEXT NOT NULL,
    section_label TEXT,
    extra TEXT,
    PRIMARY KEY(project, ord)
) WITHOUT ROWID;

CREATE TABLE review_items (
    id INTEGER PRIMARY KEY,
    cut INTEGER NOT NULL REFERENCES cuts(key) ON DELETE CASCADE,
    cue INTEGER REFERENCES cues(id) ON DELETE SET NULL,
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    suggestion TEXT,
    state TEXT NOT NULL
);
CREATE INDEX review_items_cut ON review_items(cut);

CREATE TABLE speakers (
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY(project, key)
) WITHOUT ROWID;

CREATE TABLE speaker_turns (
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    ord INTEGER NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    speaker TEXT NOT NULL,
    extra TEXT,
    PRIMARY KEY(project, ord)
) WITHOUT ROWID;

CREATE TABLE vocabulary (
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    list TEXT NOT NULL,
    ord INTEGER NOT NULL,
    term TEXT NOT NULL,
    PRIMARY KEY(project, list, ord)
) WITHOUT ROWID;

CREATE TABLE corrections (
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    ord INTEGER NOT NULL,
    rule_id TEXT NOT NULL,
    find TEXT NOT NULL,
    replace TEXT NOT NULL,
    approved INTEGER NOT NULL DEFAULT 0,
    match_case INTEGER NOT NULL DEFAULT 0,
    whole_word INTEGER NOT NULL DEFAULT 1,
    extra TEXT,
    PRIMARY KEY(project, ord)
) WITHOUT ROWID;

-- Added words: the library's own list, shared by every sermon. Add to
-- dictionary puts a word here and the spelling check knows it.
CREATE TABLE added_words (
    id INTEGER PRIMARY KEY,
    term TEXT NOT NULL,
    added_at_ms INTEGER NOT NULL
);

CREATE TABLE versions (
    id INTEGER PRIMARY KEY,
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    cut INTEGER REFERENCES cuts(key) ON DELETE CASCADE,
    name TEXT NOT NULL,
    change_seq INTEGER NOT NULL,
    created_at_ms INTEGER NOT NULL,
    -- When a person deleted it; NULL while it is listed. A deleted version
    -- can be brought back (Undo) until the history it needs is trimmed.
    deleted_at_ms INTEGER
);

CREATE INDEX versions_cut ON versions(cut, id);

-- Versions 1.1.1 kept that a person deleted here: they are only hidden,
-- since 1.1.1's files are never changed. `version` is `readable` or the
-- position in 1.1.1's `transcript_state.versions`.
CREATE TABLE old_versions_hidden (
    cut INTEGER NOT NULL REFERENCES cuts(key) ON DELETE CASCADE,
    version TEXT NOT NULL,
    PRIMARY KEY(cut, version)
) WITHOUT ROWID;

-- One undo step: a person's edit of one cut, as the run of change-log
-- entries it wrote (`first_seq` to `last_seq`). `undone` steps can be
-- redone; a new edit drops them.
CREATE TABLE edit_steps (
    id INTEGER PRIMARY KEY,
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    cut INTEGER NOT NULL REFERENCES cuts(key) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    first_seq INTEGER NOT NULL,
    last_seq INTEGER NOT NULL,
    undone INTEGER NOT NULL DEFAULT 0,
    at_ms INTEGER NOT NULL
);
CREATE INDEX edit_steps_cut ON edit_steps(cut, id);

CREATE TABLE changes (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    project TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    kind TEXT NOT NULL,
    target TEXT NOT NULL,
    before TEXT,
    after TEXT
);
CREATE INDEX changes_project ON changes(project, seq);

CREATE TABLE receipts (
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    position INTEGER NOT NULL,
    status TEXT,
    input_fingerprint TEXT,
    record TEXT NOT NULL,
    PRIMARY KEY(project, key)
) WITHOUT ROWID;

CREATE TABLE packages (
    id INTEGER PRIMARY KEY,
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    cut TEXT NOT NULL,
    folder TEXT NOT NULL,
    reference TEXT NOT NULL,
    preset TEXT NOT NULL,
    checksums TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE hash_cache (
    path TEXT PRIMARY KEY,
    size INTEGER NOT NULL,
    mtime_ns INTEGER NOT NULL,
    sha256 TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE import_catalogue (
    path TEXT PRIMARY KEY,
    size INTEGER,
    mtime_ns INTEGER,
    since REAL,
    sha256 TEXT,
    failures INTEGER NOT NULL DEFAULT 0,
    retry REAL NOT NULL DEFAULT 0
) WITHOUT ROWID;

CREATE TABLE import_receipts (
    sha256 TEXT PRIMARY KEY,
    project TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE watched_folders (
    position INTEGER PRIMARY KEY,
    folder TEXT NOT NULL,
    recursive INTEGER NOT NULL DEFAULT 0,
    stable_seconds INTEGER NOT NULL DEFAULT 30,
    batch_limit INTEGER NOT NULL DEFAULT 20,
    require_marker INTEGER NOT NULL DEFAULT 1,
    enabled INTEGER NOT NULL DEFAULT 0,
    extra TEXT
);

CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    position INTEGER NOT NULL,
    value TEXT
) WITHOUT ROWID;

CREATE TABLE legacy_revisions (
    project TEXT NOT NULL,
    revision INTEGER NOT NULL,
    created_at REAL NOT NULL,
    snapshot_json TEXT NOT NULL,
    snapshot_sha256 TEXT NOT NULL,
    PRIMARY KEY(project, revision)
) WITHOUT ROWID;

CREATE TABLE imports (
    id INTEGER PRIMARY KEY,
    at_ms INTEGER NOT NULL,
    backup TEXT NOT NULL,
    report TEXT NOT NULL
);

CREATE TABLE recovery_items (
    id INTEGER PRIMARY KEY,
    import INTEGER REFERENCES imports(id),
    project TEXT,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    reason TEXT NOT NULL,
    content BLOB NOT NULL,
    state TEXT NOT NULL DEFAULT 'needs review'
);

CREATE VIRTUAL TABLE fts_projects USING fts5(
    title, church, preacher, passage, series, topics, source,
    content='projects', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER fts_projects_insert AFTER INSERT ON projects BEGIN
    INSERT INTO fts_projects(rowid, title, church, preacher, passage, series, topics, source)
    VALUES (new.rowid, new.title, new.church, new.preacher, new.passage, new.series, new.topics, new.source_path);
END;
CREATE TRIGGER fts_projects_delete AFTER DELETE ON projects BEGIN
    INSERT INTO fts_projects(fts_projects, rowid, title, church, preacher, passage, series, topics, source)
    VALUES ('delete', old.rowid, old.title, old.church, old.preacher, old.passage, old.series, old.topics, old.source_path);
END;
CREATE TRIGGER fts_projects_update AFTER UPDATE OF title, church, preacher, passage, series, topics, source_path ON projects BEGIN
    INSERT INTO fts_projects(fts_projects, rowid, title, church, preacher, passage, series, topics, source)
    VALUES ('delete', old.rowid, old.title, old.church, old.preacher, old.passage, old.series, old.topics, old.source_path);
    INSERT INTO fts_projects(rowid, title, church, preacher, passage, series, topics, source)
    VALUES (new.rowid, new.title, new.church, new.preacher, new.passage, new.series, new.topics, new.source_path);
END;

CREATE VIRTUAL TABLE fts_cues USING fts5(
    text, content='cues', content_rowid='id', tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER fts_cues_insert AFTER INSERT ON cues BEGIN
    INSERT INTO fts_cues(rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER fts_cues_delete AFTER DELETE ON cues BEGIN
    INSERT INTO fts_cues(fts_cues, rowid, text) VALUES ('delete', old.id, old.text);
END;
CREATE TRIGGER fts_cues_update AFTER UPDATE OF text ON cues BEGIN
    INSERT INTO fts_cues(fts_cues, rowid, text) VALUES ('delete', old.id, old.text);
    INSERT INTO fts_cues(rowid, text) VALUES (new.id, new.text);
END;
";

/// One schema step: the SQL that takes `user_version` from `target - 1`
/// (or from an empty file, for the first entry) to `target`.
struct Migration {
    target: i64,
    sql: &'static str,
}

/// Every step, in order. A new schema version adds one entry here; the
/// opener backs the file up before running any step on an existing store.
const MIGRATIONS: &[Migration] = &[Migration {
    target: SCHEMA_VERSION,
    sql: V3,
}];

/// What [`open_writer`] found and did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    /// `user_version` before opening (0 for a new file).
    pub previous_version: i64,
    /// The backup made before migrating, if one was needed.
    pub backup: Option<PathBuf>,
}

/// Opens (creating if needed) the store at `path` for writing, refusing a
/// newer or foreign schema and backing up before any migration. Sets WAL,
/// `synchronous = NORMAL` and foreign keys.
///
/// # Errors
///
/// [`StoreError::NewerSchema`], [`StoreError::LegacyLibrary`],
/// [`StoreError::UnknownDatabase`], [`StoreError::NoMigration`] or SQLite
/// errors. A refused file is not changed.
pub fn open_writer(path: &Path) -> Result<(Connection, Opened)> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| StoreError::io(parent, e))?;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let mut conn = Connection::open_with_flags(path, flags)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let app_id: i64 = conn.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let has_tables: bool = conn
        .query_row("SELECT 1 FROM sqlite_master LIMIT 1", [], |_| Ok(()))
        .optional()?
        .is_some();

    if version > SCHEMA_VERSION {
        return Err(StoreError::NewerSchema { found: version });
    }
    if app_id != APPLICATION_ID && has_tables {
        return Err(if looks_legacy(&conn)? {
            StoreError::LegacyLibrary
        } else {
            StoreError::UnknownDatabase
        });
    }

    let mut backup = None;
    if version < SCHEMA_VERSION {
        if has_tables {
            // An older store of ours: keep a copy before changing it.
            backup = Some(backup_to(
                &conn,
                path,
                &format!("before-v{SCHEMA_VERSION}"),
            )?);
        }
        let steps: Vec<&Migration> = MIGRATIONS.iter().filter(|m| m.target > version).collect();
        if has_tables && steps.first().is_none_or(|m| m.target != version + 1) {
            return Err(StoreError::NoMigration { found: version });
        }
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Exclusive)?;
        for step in steps {
            tx.execute_batch(step.sql)?;
            tx.pragma_update(None, "user_version", step.target)?;
        }
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        tx.commit()?;
        tracing::info!(from = version, to = SCHEMA_VERSION, "store schema ready");
    } else {
        add_unreleased_columns(&conn)?;
    }

    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(
        None,
        "wal_autocheckpoint",
        crate::writer::AUTOCHECKPOINT_PAGES,
    )?;
    conn.pragma_update(None, "foreign_keys", true)?;
    Ok((
        conn,
        Opened {
            previous_version: version,
            backup,
        },
    ))
}

/// Opens a second read-write connection to a store [`open_writer`] has
/// opened, for the flusher's checkpoints. It never writes rows. With
/// `synchronous = NORMAL` a checkpoint syncs the WAL before copying it and
/// the main file after.
///
/// # Errors
///
/// SQLite errors.
pub(crate) fn open_checkpointer(path: &Path) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "wal_autocheckpoint", 0)?;
    Ok(conn)
}

/// Opens a read-only connection to an existing store.
///
/// # Errors
///
/// SQLite errors, or [`StoreError::NewerSchema`] /
/// [`StoreError::UnknownDatabase`] for a file that is not a version 3 store.
pub fn open_reader(path: &Path) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let app_id: i64 = conn.pragma_query_value(None, "application_id", |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(StoreError::NewerSchema { found: version });
    }
    if app_id != APPLICATION_ID || version != SCHEMA_VERSION {
        return Err(StoreError::UnknownDatabase);
    }
    conn.pragma_update(None, "query_only", true)?;
    Ok(conn)
}

/// Columns added to version 3 before it was released, with the SQL that adds
/// each to a store made before it. Each is nullable, so adding it in place
/// changes no row.
const UNRELEASED_COLUMNS: &[(&str, &str, &str)] = &[
    (
        "projects",
        "removed_at_ms",
        "ALTER TABLE projects ADD COLUMN removed_at_ms INTEGER",
    ),
    (
        "projects",
        "work_folder",
        "ALTER TABLE projects ADD COLUMN work_folder TEXT",
    ),
    (
        "projects",
        "job_requested",
        "ALTER TABLE projects ADD COLUMN job_requested INTEGER",
    ),
    (
        "projects",
        "job_language",
        "ALTER TABLE projects ADD COLUMN job_language TEXT",
    ),
    (
        "projects",
        "job_speed",
        "ALTER TABLE projects ADD COLUMN job_speed TEXT",
    ),
    (
        "cuts",
        "held_start_ms",
        "ALTER TABLE cuts ADD COLUMN held_start_ms INTEGER",
    ),
    (
        "cuts",
        "held_end_ms",
        "ALTER TABLE cuts ADD COLUMN held_end_ms INTEGER",
    ),
    (
        "cues",
        "outside",
        "ALTER TABLE cues ADD COLUMN outside INTEGER",
    ),
    (
        "versions",
        "deleted_at_ms",
        "ALTER TABLE versions ADD COLUMN deleted_at_ms INTEGER",
    ),
];

/// Tables and indexes added to version 3 before it was released, by name,
/// with the SQL that adds each to a store made before it. Adding one in
/// place changes no row.
const UNRELEASED_OBJECTS: &[(&str, &str)] = &[
    (
        "versions_cut",
        "CREATE INDEX IF NOT EXISTS versions_cut ON versions(cut, id)",
    ),
    (
        "edit_steps",
        "CREATE TABLE IF NOT EXISTS edit_steps (
            id INTEGER PRIMARY KEY,
            project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            cut INTEGER NOT NULL REFERENCES cuts(key) ON DELETE CASCADE,
            kind TEXT NOT NULL,
            first_seq INTEGER NOT NULL,
            last_seq INTEGER NOT NULL,
            undone INTEGER NOT NULL DEFAULT 0,
            at_ms INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS edit_steps_cut ON edit_steps(cut, id);",
    ),
    (
        "old_versions_hidden",
        "CREATE TABLE IF NOT EXISTS old_versions_hidden (
            cut INTEGER NOT NULL REFERENCES cuts(key) ON DELETE CASCADE,
            version TEXT NOT NULL,
            PRIMARY KEY(cut, version)
        ) WITHOUT ROWID;",
    ),
    (
        ADDED_WORDS,
        "CREATE TABLE IF NOT EXISTS added_words (
            id INTEGER PRIMARY KEY,
            term TEXT NOT NULL,
            added_at_ms INTEGER NOT NULL
        );",
    ),
];

/// The Added words table. Made in a store from an earlier development
/// build, it takes the words Add to dictionary had put in Church names
/// ([`crate::vocabulary::move_dictionary_words`]).
const ADDED_WORDS: &str = "added_words";

/// Adds any [`UNRELEASED_COLUMNS`] and [`UNRELEASED_OBJECTS`] a version 3
/// store made by an earlier development build lacks.
fn add_unreleased_columns(conn: &Connection) -> Result<()> {
    for (name, sql) in UNRELEASED_OBJECTS {
        let found: Option<i64> = conn
            .query_row("SELECT 1 FROM sqlite_master WHERE name = ?1", [name], |r| {
                r.get(0)
            })
            .optional()?;
        if found.is_none() {
            conn.execute_batch(sql)?;
            tracing::info!(name, "store table or index added");
            if *name == ADDED_WORDS {
                crate::vocabulary::move_dictionary_words(conn, now_ms())?;
            }
        }
    }
    for (table, column, sql) in UNRELEASED_COLUMNS {
        let found: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2",
                [table, column],
                |r| r.get(0),
            )
            .optional()?;
        if found.is_none() {
            conn.execute_batch(sql)?;
            tracing::info!(table, column, "store column added");
        }
    }
    Ok(())
}

/// Whether the open database has the 1.1.1 `projects.snapshot_json` column.
pub(crate) fn looks_legacy(conn: &Connection) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM pragma_table_info('projects') WHERE name = 'snapshot_json'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

/// Copies the open database beside `path` as
/// `<stem>.<label>-<time>.sqlite3` with the SQLite backup interface, and
/// returns the copy's path.
///
/// # Errors
///
/// SQLite errors.
pub fn backup_to(conn: &Connection, path: &Path, label: &str) -> Result<PathBuf> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("library");
    let name = format!("{stem}.{label}-{}.sqlite3", stamp());
    let target = path.with_file_name(name);
    conn.backup(
        rusqlite::MAIN_DB,
        &target,
        None::<fn(rusqlite::backup::Progress)>,
    )?;
    tracing::info!(label, "store backed up");
    Ok(target)
}

/// A file-name-safe timestamp, unique within this process.
pub(crate) fn stamp() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let ms = now_ms();
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{ms}-{n}")
}

/// Milliseconds since the Unix epoch.
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_version_3_in_wal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite3");
        let (conn, opened) = open_writer(&path).unwrap();
        assert_eq!(opened.previous_version, 0);
        assert!(opened.backup.is_none());
        let v: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(v, 3);
        let mode: String = conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        let sync: i64 = conn
            .pragma_query_value(None, "synchronous", |r| r.get(0))
            .unwrap();
        assert_eq!(sync, 1, "NORMAL");
        drop(conn);
        // Reopening changes nothing and makes no backup.
        let (_conn, opened) = open_writer(&path).unwrap();
        assert_eq!(opened.previous_version, 3);
        assert!(opened.backup.is_none());
        open_reader(&path).unwrap();
    }

    #[test]
    fn a_version_3_store_without_the_removal_time_gains_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite3");
        drop(open_writer(&path).unwrap());
        {
            // As an earlier development build made it.
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "DROP INDEX projects_library;
                 ALTER TABLE projects DROP COLUMN removed_at_ms;
                 CREATE INDEX projects_library ON projects(hidden, updated_at_ms DESC, id);
                 INSERT INTO projects (id, folder, source_path, stage, created_at_ms, updated_at_ms, hidden)
                 VALUES ('p', '/out', '/in.mp4', 'completed', 0, 0, 1);",
            )
            .unwrap();
        }
        let (conn, opened) = open_writer(&path).unwrap();
        assert!(opened.backup.is_none());
        let (hidden, at): (bool, Option<i64>) = conn
            .query_row(
                "SELECT hidden, removed_at_ms FROM projects WHERE id = 'p'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(hidden);
        assert_eq!(at, None);
    }

    #[test]
    fn a_version_3_store_without_undo_steps_gains_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite3");
        drop(open_writer(&path).unwrap());
        {
            // As an earlier development build made it.
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("DROP TABLE edit_steps; DROP INDEX versions_cut;")
                .unwrap();
        }
        let (conn, opened) = open_writer(&path).unwrap();
        assert!(opened.backup.is_none());
        let names: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE name IN ('edit_steps', 'edit_steps_cut', 'versions_cut') ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(names, ["edit_steps", "edit_steps_cut", "versions_cut"]);
    }

    #[test]
    fn newer_schema_is_refused_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite3");
        drop(open_writer(&path).unwrap());
        {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "user_version", 4).unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let error = open_writer(&path).unwrap_err();
        assert!(matches!(error, StoreError::NewerSchema { found: 4 }));
        assert_eq!(
            error.to_string(),
            "This library was made by a newer version of Sermon Studio (library version 4). Update Sermon Studio to open it. The library has not been changed."
        );
        assert!(matches!(
            open_reader(&path).unwrap_err(),
            StoreError::NewerSchema { found: 4 }
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn legacy_and_foreign_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("library.sqlite3");
        {
            let conn = Connection::open(&legacy).unwrap();
            conn.execute_batch(
                "CREATE TABLE projects (id TEXT PRIMARY KEY, snapshot_json TEXT); PRAGMA user_version = 2;",
            )
            .unwrap();
        }
        assert!(matches!(
            open_writer(&legacy).unwrap_err(),
            StoreError::LegacyLibrary
        ));
        let other = dir.path().join("other.sqlite3");
        {
            let conn = Connection::open(&other).unwrap();
            conn.execute_batch("CREATE TABLE t (x)").unwrap();
        }
        assert!(matches!(
            open_writer(&other).unwrap_err(),
            StoreError::UnknownDatabase
        ));
    }

    #[test]
    fn an_older_store_is_backed_up_before_migrating() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite3");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE early (x); INSERT INTO early VALUES (1);")
                .unwrap();
            conn.pragma_update(None, "application_id", APPLICATION_ID)
                .unwrap();
            conn.pragma_update(None, "user_version", 1).unwrap();
        }
        // There is no step from version 1 (no such store was released), so
        // the open stops, but only after a backup holding the old rows.
        let error = open_writer(&path).unwrap_err();
        assert!(matches!(error, StoreError::NoMigration { found: 1 }));
        let backups: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".before-v3-"))
            .collect();
        assert_eq!(backups.len(), 1);
        let copy = Connection::open(backups[0].path()).unwrap();
        let x: i64 = copy
            .query_row("SELECT x FROM early", [], |r| r.get(0))
            .unwrap();
        assert_eq!(x, 1);
    }
}
