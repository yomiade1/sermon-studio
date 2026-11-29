//! Importing a Sermon Studio 1.1.1 library.
//!
//! The import never writes to 1.1.1 files. It first copies the app folder's
//! files (`settings.json`, `library.sqlite3` with its `-wal` and `-journal`,
//! the import catalogue, the search index and the recovery folder) into a
//! dated backup folder beside the store. SQLite files are read from a
//! second, working copy: a library left with saves in its WAL file has to
//! be opened read-write for SQLite to read them, and opening the original
//! read-only with `immutable=1` would silently miss them. Project folders
//! are only read.
//!
//! What 1.1.1 does at start-up (`core/repository.py` `restore` and
//! `_recover_pending`) is done the same way, on the copy: a damaged
//! snapshot falls back to the newest good revision and then to the
//! project folder's `job_manifest.json`; a recovery draft is replayed only
//! when it follows its saved revision exactly; folders with a manifest the
//! library does not know are added. Anything that cannot be used as it is
//! (a damaged row, a truncated or differing manifest, a temporary file, a
//! draft that does not fit) is kept byte for byte in `recovery_items` and
//! named in the report. Nothing is dropped silently.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use ss_core::json::{self, Object, Value};

use super::project::{ProjectRows, compose};
use super::settings::SettingsRows;
use crate::error::{Result, StoreError};
use crate::read::file_name;
use crate::schema::{self, now_ms};
use crate::store::Store;

/// How many 1.1.1 saves of each project the store keeps after an import.
/// The import backup keeps all of them.
pub const KEPT_LEGACY_REVISIONS: i64 = 3;

/// Where a 1.1.1 library is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacySource {
    /// The folder with `settings.json` (`%APPDATA%\SermonStudio`).
    pub app_dir: PathBuf,
    /// The library file, if not the one `settings.json` names or
    /// `library.sqlite3` in `app_dir`.
    pub library: Option<PathBuf>,
    /// The output folder to look in for projects the library lost, if
    /// not the one `settings.json` names.
    pub output_dir: Option<PathBuf>,
    /// Folders that moved since 1.1.1 wrote their paths (a portable copy
    /// on another drive, or a test fixture): recorded prefix, and where it
    /// is now. Only used to find files; stored paths are not changed.
    pub moved: Vec<(String, PathBuf)>,
}

impl LegacySource {
    #[must_use]
    pub fn new(app_dir: impl Into<PathBuf>) -> Self {
        Self {
            app_dir: app_dir.into(),
            library: None,
            output_dir: None,
            moved: Vec::new(),
        }
    }

    /// Records that paths starting with `from` are now under `to`.
    #[must_use]
    pub fn moved(mut self, from: impl Into<String>, to: impl Into<PathBuf>) -> Self {
        self.moved.push((from.into(), to.into()));
        self
    }

    /// Where a path recorded by 1.1.1 is now.
    #[must_use]
    pub fn locate(&self, recorded: &str) -> PathBuf {
        for (from, to) in &self.moved {
            let from = from.trim_end_matches(['/', '\\']);
            if let Some(rest) = recorded.strip_prefix(from)
                && (rest.is_empty() || rest.starts_with(['/', '\\']))
            {
                let mut path = to.clone();
                for part in rest.split(['/', '\\']).filter(|p| !p.is_empty()) {
                    path.push(part);
                }
                return path;
            }
        }
        PathBuf::from(recorded)
    }
}

/// How much a line of the report matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub enum Level {
    /// Done, nothing to do.
    Done,
    /// Worth knowing; nothing was lost.
    Note,
    /// Something could not be used as it was and was kept for review.
    Kept,
    /// Something needs a person.
    Problem,
}

/// One line of the import report, written for a volunteer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Notice {
    pub level: Level,
    /// The recording it is about (its title, or its file name).
    pub project: Option<String>,
    pub text: String,
}

impl Notice {
    fn new(level: Level, project: Option<&str>, text: impl Into<String>) -> Self {
        Self {
            level,
            project: project.map(str::to_owned),
            text: text.into(),
        }
    }
}

/// Something kept because it could not be used as it was.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Kept {
    pub kind: String,
    pub project: Option<String>,
    /// The file name, or what the bytes were.
    pub name: String,
    pub reason: String,
    #[serde(skip)]
    pub content: Vec<u8>,
}

/// What an import did.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ImportReport {
    /// Where the copy of the 1.1.1 files was made.
    pub backup_folder: PathBuf,
    /// The copy of the store made before importing into it, if it already
    /// held projects.
    pub store_backup: Option<PathBuf>,
    /// Projects added.
    pub imported: usize,
    /// Projects that were already in the store, unchanged.
    pub already_imported: usize,
    pub notices: Vec<Notice>,
    /// Everything kept for review (also in the store's `recovery_items`).
    pub kept: Vec<Kept>,
}

impl ImportReport {
    /// The report as plain lines for a person to read.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for notice in &self.notices {
            out.push_str("- ");
            if let Some(project) = &notice.project {
                out.push_str(project);
                out.push_str(": ");
            }
            out.push_str(&notice.text);
            out.push('\n');
        }
        if !self.kept.is_empty() {
            out.push_str("\nKept for you to review:\n");
            for item in &self.kept {
                out.push_str(&format!("- {} ({})\n", item.name, item.reason));
            }
        }
        out
    }

    /// Whether anything needs a person.
    #[must_use]
    pub fn needs_review(&self) -> bool {
        !self.kept.is_empty() || self.notices.iter().any(|n| n.level >= Level::Kept)
    }
}

/// A 1.1.1 revision, kept as it was.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Revision {
    pub project: String,
    pub revision: i64,
    pub created_at: f64,
    pub snapshot_json: String,
    pub sha256: String,
}

/// A project ready to insert.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Found {
    pub rows: ProjectRows,
    pub data: Value,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CatalogueRow {
    pub path: String,
    pub size: Option<i64>,
    pub mtime_ns: Option<i64>,
    pub since: Option<f64>,
    pub sha256: Option<String>,
    pub failures: i64,
    pub retry: f64,
}

/// Everything read from a 1.1.1 library, before it is written.
#[derive(Debug, Default)]
pub(crate) struct Gathered {
    pub backup_folder: PathBuf,
    pub projects: Vec<Found>,
    pub revisions: Vec<Revision>,
    pub settings: Option<SettingsRows>,
    pub catalogue: Vec<CatalogueRow>,
    pub receipts: Vec<(String, String)>,
    pub notices: Vec<Notice>,
    pub kept: Vec<Kept>,
}

impl Gathered {
    fn note(&mut self, level: Level, project: Option<&str>, text: impl Into<String>) {
        self.notices.push(Notice::new(level, project, text));
    }

    fn keep(
        &mut self,
        kind: &str,
        project: Option<&str>,
        name: impl Into<String>,
        reason: &str,
        content: Vec<u8>,
    ) {
        self.kept.push(Kept {
            kind: kind.to_owned(),
            project: project.map(str::to_owned),
            name: name.into(),
            reason: reason.to_owned(),
            content,
        });
    }
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> StoreError + '_ {
    move |e| StoreError::io(path, e)
}

/// The recording's title, or its file name, or its id.
fn label(data: &Value) -> String {
    let title = data
        .get("metadata")
        .and_then(|m| m.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !title.is_empty() {
        return title.to_owned();
    }
    data.get("source_path")
        .and_then(Value::as_str)
        .map(file_name)
        .filter(|n| !n.is_empty())
        .or_else(|| data.get("id").and_then(Value::as_str))
        .unwrap_or("A recording")
        .to_owned()
}

fn read_json_file(path: &Path) -> std::result::Result<(Vec<u8>, Option<Value>), std::io::Error> {
    let bytes = std::fs::read(path)?;
    let value = json::parse_slice(&bytes).ok();
    Ok((bytes, value))
}

/// Copies `name` from `from` into `to` if it exists. Reads only.
fn copy_if_present(from: &Path, to: &Path, name: &str) -> Result<bool> {
    let source = from.join(name);
    match std::fs::symlink_metadata(&source) {
        Ok(meta) if meta.is_file() => {
            std::fs::copy(&source, to.join(name)).map_err(io(&source))?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Copies a SQLite file and its journals into `to`. Returns whether the
/// main file was there and whether a WAL file with saves came with it.
fn copy_database(from: &Path, to: &Path, name: &str) -> Result<(bool, bool)> {
    let main = copy_if_present(from, to, name)?;
    let wal_name = format!("{name}-wal");
    // An empty WAL file is what a clean close leaves; only a non-empty one
    // holds saves.
    let wal = main
        && copy_if_present(from, to, &wal_name)?
        && std::fs::metadata(to.join(&wal_name)).is_ok_and(|m| m.len() > 0);
    if main {
        copy_if_present(from, to, &format!("{name}-journal"))?;
    }
    Ok((main, wal))
}

/// Opens a working copy so SQLite can read its WAL. Never the original.
fn open_copy(path: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    Ok(conn)
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn columns(conn: &Connection, table: &str) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let rows = stmt.query_map([table], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

struct LibraryRow {
    id: String,
    folder: String,
    raw: Object,
    snapshot_json: String,
    revision: Option<i64>,
    sha256: Option<String>,
}

/// The snapshot if it passes the checks 1.1.1 `get` makes.
fn verified(
    snapshot: &str,
    sha: Option<&str>,
    revision: Option<i64>,
) -> std::result::Result<Value, &'static str> {
    let data = json::parse(snapshot).map_err(|_| "it is not readable")?;
    if data.as_object().is_none() {
        return Err("it is not a project");
    }
    if let Some(sha) = sha
        && json::fingerprint(&data).map_err(|_| "it cannot be checked")? != sha
    {
        return Err("it does not match its check");
    }
    if let Some(revision) = revision
        && data.get("revision").and_then(Value::as_i64) != Some(revision)
    {
        return Err("its save number does not match");
    }
    Ok(data)
}

fn sql_value(r: &rusqlite::Row<'_>, i: usize) -> rusqlite::Result<Value> {
    use rusqlite::types::ValueRef;
    Ok(match r.get_ref(i)? {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => Value::from(n),
        ValueRef::Real(f) => Value::Float(f),
        ValueRef::Text(t) | ValueRef::Blob(t) => {
            Value::from(String::from_utf8_lossy(t).into_owned())
        }
    })
}

fn library_rows(conn: &Connection) -> Result<Vec<LibraryRow>> {
    let cols = columns(conn, "projects")?;
    let mut stmt = conn.prepare("SELECT * FROM projects ORDER BY rowid")?;
    let names: Vec<String> = stmt.column_names().map(str::to_owned).collect();
    let rows = stmt.query_map([], |r| {
        let mut raw = Object::new();
        for (i, name) in names.iter().enumerate() {
            raw.insert(name.clone(), sql_value(r, i)?);
        }
        Ok(raw)
    })?;
    let mut out = Vec::new();
    for raw in rows {
        let raw = raw?;
        let text = |k: &str| raw.get(k).and_then(Value::as_str).map(str::to_owned);
        out.push(LibraryRow {
            id: text("id").unwrap_or_default(),
            folder: text("folder").unwrap_or_default(),
            snapshot_json: text("snapshot_json").unwrap_or_default(),
            revision: cols
                .contains("revision")
                .then(|| raw.get("revision").and_then(Value::as_i64))
                .flatten(),
            sha256: cols
                .contains("snapshot_sha256")
                .then(|| text("snapshot_sha256"))
                .flatten()
                .filter(|s| !s.is_empty()),
            raw,
        });
    }
    Ok(out)
}

fn library_revisions(conn: &Connection) -> Result<Vec<Revision>> {
    if !table_exists(conn, "project_revisions")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT job_id, revision, created_at, snapshot_json, snapshot_sha256 FROM project_revisions ORDER BY job_id, revision",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Revision {
            project: r.get(0)?,
            revision: r.get(1)?,
            created_at: r.get(2)?,
            snapshot_json: r.get(3)?,
            sha256: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `(name, revision, status, input_fingerprint, record_json)` per project.
type StageRecord = (String, i64, String, String, String);

fn stage_records(conn: &Connection) -> Result<HashMap<String, Vec<StageRecord>>> {
    let mut out: HashMap<String, Vec<StageRecord>> = HashMap::new();
    if !table_exists(conn, "stage_records")? {
        return Ok(out);
    }
    let mut stmt = conn.prepare(
        "SELECT job_id, name, revision, status, input_fingerprint, record_json FROM stage_records",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?),
        ))
    })?;
    for row in rows {
        let (job, record) = row?;
        out.entry(job).or_default().push(record);
    }
    Ok(out)
}

/// Whether the stage-record projection agrees with the snapshot, as 1.1.1
/// `get` checks it.
fn records_agree(data: &Value, revision: Option<i64>, records: &[StageRecord]) -> bool {
    let Some(processing) = data.get("processing_records").and_then(Value::as_object) else {
        return records.is_empty();
    };
    if processing.len() != records.len() {
        return false;
    }
    records.iter().all(|(name, rev, status, input, record)| {
        let Some(expected) = processing.get(name) else {
            return false;
        };
        let same = json::parse(record)
            .ok()
            .and_then(|r| json::fingerprint(&r).ok())
            .zip(json::fingerprint(expected).ok())
            .is_some_and(|(a, b)| a == b);
        same && revision.is_none_or(|r| r == *rev)
            && expected.get("status").and_then(Value::as_str) == Some(status.as_str())
            && expected.get("input_fingerprint").and_then(Value::as_str) == Some(input.as_str())
    })
}

/// A project chosen from the library, before drafts and mirrors.
struct Chosen {
    data: Value,
    row_revision: Option<i64>,
    folder: String,
    hidden: bool,
    origin: &'static str,
}

/// Reads everything; writes only into `work` and `backup`.
#[allow(clippy::too_many_lines)]
pub(crate) fn gather(source: &LegacySource, store_dir: &Path) -> Result<Gathered> {
    let stamp = schema::stamp();
    let backup = store_dir.join(format!("legacy-1.1.1-backup-{stamp}"));
    let work = store_dir.join(format!(".legacy-import-{stamp}"));
    std::fs::create_dir_all(&backup).map_err(io(&backup))?;
    std::fs::create_dir_all(&work).map_err(io(&work))?;
    let result = gather_into(source, &backup, &work);
    let _ = std::fs::remove_dir_all(&work);
    result
}

#[allow(clippy::too_many_lines)]
fn gather_into(source: &LegacySource, backup: &Path, work: &Path) -> Result<Gathered> {
    let mut g = Gathered {
        backup_folder: backup.to_owned(),
        ..Gathered::default()
    };

    // Settings first: they may name the library and the output folder.
    let app = &source.app_dir;
    let mut settings_object: Option<Object> = None;
    if copy_if_present(app, backup, "settings.json")? {
        let path = backup.join("settings.json");
        let (bytes, value) = read_json_file(&path).map_err(io(&path))?;
        match value.as_ref().and_then(Value::as_object) {
            Some(object) => settings_object = Some(object.clone()),
            None => {
                g.note(Level::Kept, None, "The old settings could not be read, so the usual settings are used. The settings file was kept.");
                g.keep(
                    "settings",
                    None,
                    "settings.json",
                    "could not be read",
                    bytes,
                );
            }
        }
    }
    let setting_path = |key: &str| {
        settings_object
            .as_ref()
            .and_then(|s| s.get(key))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| source.locate(s))
    };
    let library = source
        .library
        .clone()
        .or_else(|| setting_path("library_path"))
        .unwrap_or_else(|| app.join("library.sqlite3"));
    let output_dir = source
        .output_dir
        .clone()
        .or_else(|| setting_path("output_dir"));
    let library_dir = library
        .parent()
        .map_or_else(|| app.clone(), Path::to_path_buf);
    let library_name = library
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("library.sqlite3")
        .to_owned();
    let stem = library
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("library")
        .to_owned();

    // The library, its catalogue and index, and the recovery folder.
    let (has_library, has_wal) = copy_database(&library_dir, backup, &library_name)?;
    let catalogue_name = format!("{stem}.imports.sqlite3");
    let (has_catalogue, _) = copy_database(&library_dir, backup, &catalogue_name)?;
    let archive_name = format!("{stem}.archive.sqlite3");
    let (has_archive, _) = copy_database(&library_dir, backup, &archive_name)?;
    let recovery_name = format!("{stem}-recovery");
    let recovery_from = library_dir.join(&recovery_name);
    let recovery = backup.join(&recovery_name);
    let mut drafts = Vec::new();
    if std::fs::symlink_metadata(&recovery_from).is_ok_and(|m| m.is_dir()) {
        std::fs::create_dir_all(&recovery).map_err(io(&recovery))?;
        let mut names: Vec<String> = std::fs::read_dir(&recovery_from)
            .map_err(io(&recovery_from))?
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            .collect();
        names.sort();
        for name in names {
            copy_if_present(&recovery_from, &recovery, &name)?;
            drafts.push(name);
        }
    }
    if !has_library {
        g.note(
            Level::Problem,
            None,
            "No old library file was found, so only project folders were looked at.",
        );
    }

    // Projects from the library, checked as 1.1.1 checks them.
    let mut chosen: Vec<Chosen> = Vec::new();
    let mut hidden: HashSet<String> = HashSet::new();
    if has_library {
        let copy = work.join(&library_name);
        for suffix in ["", "-wal", "-journal"] {
            let name = format!("{library_name}{suffix}");
            copy_if_present(backup, work, &name)?;
        }
        let conn = open_copy(&copy)?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > 2 {
            return Err(StoreError::NewerLegacySchema { found: version });
        }
        if !(1..=2).contains(&version) || !schema::looks_legacy(&conn)? {
            return Err(StoreError::UnknownDatabase);
        }
        let check: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if check != "ok" {
            g.note(
                Level::Problem,
                None,
                "The old library file is damaged. Everything that could be read was imported.",
            );
        }
        if has_wal {
            g.note(Level::Note, None, "The old library had saves that were not yet written into its main file. They were included.");
        }
        if version == 1 {
            g.note(Level::Note, None, "This library is from an early version of Sermon Studio, so its saves have no checks.");
        }
        if table_exists(&conn, "library_hidden")? {
            let mut stmt = conn.prepare("SELECT job_id FROM library_hidden")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            hidden = rows.collect::<rusqlite::Result<_>>()?;
        }
        g.revisions = library_revisions(&conn)?;
        let records = stage_records(&conn)?;
        let rows = library_rows(&conn)?;
        drop(conn);
        for row in rows {
            let id = row.id.clone();
            let is_hidden = hidden.contains(&id);
            match verified(&row.snapshot_json, row.sha256.as_deref(), row.revision) {
                Ok(data) => {
                    if !records_agree(
                        &data,
                        row.revision,
                        records.get(&id).map_or(&[][..], Vec::as_slice),
                    ) {
                        g.note(Level::Note, Some(&label(&data)), "The old library's list of finished steps did not match this recording. The recording's own list was used.");
                    }
                    chosen.push(Chosen {
                        data,
                        row_revision: row.revision,
                        folder: row.folder,
                        hidden: is_hidden,
                        origin: "legacy-library",
                    });
                }
                Err(why) => {
                    let raw =
                        json::python_indented_json(&Value::Object(row.raw.clone()), 2).into_bytes();
                    let name = format!("library row {id}");
                    // The newest revision that passes its check, then the mirror.
                    let from_revision = g
                        .revisions
                        .iter()
                        .rev()
                        .filter(|r| r.project == id)
                        .find_map(|r| {
                            verified(&r.snapshot_json, Some(&r.sha256), None)
                                .ok()
                                .map(|d| (r.revision, d))
                        });
                    let mirror = || {
                        let path = source.locate(&row.folder).join("job_manifest.json");
                        read_json_file(&path)
                            .ok()
                            .and_then(|(_, v)| v)
                            .filter(|v| v.get("id").and_then(Value::as_str) == Some(id.as_str()))
                    };
                    let recovered = match from_revision {
                        Some((revision, data)) => Some((
                            format!("It was restored from its last good save (save {revision})."),
                            data,
                        )),
                        None => mirror().map(|data| {
                            (
                                "It was restored from the copy in its project folder.".to_owned(),
                                data,
                            )
                        }),
                    };
                    match recovered {
                        Some((how, data)) => {
                            let who = label(&data);
                            g.note(
                                Level::Kept,
                                Some(&who),
                                format!("The saved copy in the old library was damaged ({why}). {how} The damaged copy was kept."),
                            );
                            g.keep("library-row", Some(&id), name, "damaged saved copy", raw);
                            chosen.push(Chosen {
                                data,
                                row_revision: row.revision,
                                folder: row.folder,
                                hidden: is_hidden,
                                origin: "legacy-library",
                            });
                        }
                        None => {
                            g.note(Level::Problem, Some(file_name(&row.folder)), "This recording could not be read, and no good copy was found. Nothing was imported for it, but its data was kept so it can be recovered.");
                            g.keep("library-row", Some(&id), name, "could not be read", raw);
                        }
                    }
                }
            }
        }
        let known: HashSet<&str> = chosen
            .iter()
            .filter_map(|c| c.data.get("id").and_then(Value::as_str))
            .collect();
        let mut orphans: Vec<&String> = hidden
            .iter()
            .filter(|h| !known.contains(h.as_str()))
            .collect();
        orphans.sort();
        for id in orphans {
            g.note(Level::Kept, None, "The old library hid a recording that is no longer there. Nothing else was lost; the entry was kept.");
            g.keep(
                "hidden-entry",
                Some(id),
                format!("hidden entry {id}"),
                "hidden recording that is not in the library",
                id.clone().into_bytes(),
            );
        }
    }

    // Recovery drafts, replayed as 1.1.1 `_recover_pending` does.
    let mut groups: HashMap<(String, i64), usize> = HashMap::new();
    let mut parsed: Vec<(String, Vec<u8>, Option<Value>)> = Vec::new();
    for name in &drafts {
        let path = recovery.join(name);
        let (bytes, value) = read_json_file(&path).map_err(io(&path))?;
        if name.starts_with("pending-") && name.ends_with(".json") {
            if let Some(v) = &value
                && let (Some(job), Some(base)) = (
                    v.get("job_id").and_then(Value::as_str),
                    v.get("base_revision").and_then(Value::as_i64),
                )
            {
                *groups.entry((job.to_owned(), base)).or_default() += 1;
            }
            parsed.push((name.clone(), bytes, value));
        } else {
            g.note(
                Level::Kept,
                None,
                format!(
                    "A recovery file from the old version ({name}) was kept for you to review."
                ),
            );
            g.keep(
                "recovery-file",
                None,
                name.clone(),
                "recovery file from the old version",
                bytes,
            );
        }
    }
    for (name, bytes, value) in parsed {
        let draft = value.as_ref().and_then(|v| {
            let job = v.get("job")?;
            let id = v.get("job_id")?.as_str()?;
            let base = v.get("base_revision")?.as_i64()?;
            let sha = v.get("snapshot_sha256")?.as_str()?;
            (json::fingerprint(job).ok()? == sha && job.get("id")?.as_str()? == id)
                .then(|| (id.to_owned(), base, sha.to_owned(), job.clone()))
        });
        let Some((id, base, sha, job)) = draft else {
            g.note(
                Level::Kept,
                None,
                format!(
                    "A recovery draft ({name}) could not be read. It was kept for you to review."
                ),
            );
            g.keep("recovery-draft", None, name, "could not be read", bytes);
            continue;
        };
        let revision = job.get("revision").and_then(Value::as_i64);
        let who = label(&job);
        if g.revisions
            .iter()
            .any(|r| r.project == id && Some(r.revision) == revision && r.sha256 == sha)
        {
            g.note(
                Level::Note,
                Some(&who),
                "A leftover recovery draft was already saved. Nothing more was needed.",
            );
            continue;
        }
        let target = chosen
            .iter_mut()
            .find(|c| c.data.get("id").and_then(Value::as_str) == Some(id.as_str()));
        let fits = groups.get(&(id.clone(), base)).copied().unwrap_or(0) == 1
            && target.as_ref().is_some_and(|c| {
                c.row_revision == Some(base)
                    && revision == Some(base + 1)
                    && job.get("folder").and_then(Value::as_str) == Some(c.folder.as_str())
            });
        match target {
            Some(c) if fits => {
                g.note(Level::Note, Some(&who), "A save was interrupted in the old version. It was finished now, so the last edit is kept.");
                g.revisions.push(Revision {
                    project: id.clone(),
                    revision: base + 1,
                    created_at: job.get("updated_at").and_then(Value::as_f64).unwrap_or(0.0),
                    snapshot_json: json::canonical_json(&job)?,
                    sha256: sha,
                });
                c.data = job;
                c.row_revision = Some(base + 1);
            }
            _ => {
                g.note(Level::Kept, Some(&who), format!("A recovery draft ({name}) does not follow the last save, so it was not used. It was kept for you to review."));
                g.keep(
                    "recovery-draft",
                    Some(&id),
                    name,
                    "does not follow the last save",
                    bytes,
                );
            }
        }
    }

    // Project folders: the mirror, temporary files, a missing folder.
    let mut known_folders: HashSet<PathBuf> = HashSet::new();
    for c in &chosen {
        let id = c
            .data
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let who = label(&c.data);
        let folder = source.locate(
            c.data
                .get("folder")
                .and_then(Value::as_str)
                .unwrap_or(&c.folder),
        );
        known_folders.insert(folder.clone());
        check_folder(&mut g, &id, &who, &folder, &c.data)?;
    }

    // Folders with a manifest the library did not know (1.1.1 adds them).
    if let Some(output) = &output_dir
        && let Ok(entries) = std::fs::read_dir(output)
    {
        let known_ids: HashSet<String> = chosen
            .iter()
            .filter_map(|c| c.data.get("id").and_then(Value::as_str).map(str::to_owned))
            .collect();
        let mut folders: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .collect();
        folders.sort();
        for folder in folders {
            if known_folders.contains(&folder) {
                continue;
            }
            let path = folder.join("job_manifest.json");
            if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
                continue;
            }
            let (bytes, value) = read_json_file(&path).map_err(io(&path))?;
            let folder_name = folder
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let usable = value.filter(|v| ProjectRows::from_legacy(v, "legacy-folder").is_ok());
            match usable {
                Some(data) => {
                    let id = data
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    if known_ids.contains(&id) || hidden.contains(&id) {
                        continue;
                    }
                    let who = label(&data);
                    g.note(Level::Note, Some(&who), format!("This recording was in the output folder ({folder_name}) but missing from the old library. It was added from its project folder."));
                    known_folders.insert(folder.clone());
                    check_temp_files(&mut g, &id, &who, &folder)?;
                    check_source(&mut g, &who, source, &data);
                    chosen.push(Chosen {
                        data,
                        row_revision: None,
                        folder: folder.to_string_lossy().into_owned(),
                        hidden: false,
                        origin: "legacy-folder",
                    });
                }
                None => {
                    g.note(Level::Kept, None, format!("A project folder ({folder_name}) has a project file that could not be read. It was kept for you to review."));
                    g.keep(
                        "project-file",
                        None,
                        format!("{folder_name}/job_manifest.json"),
                        "could not be read",
                        bytes,
                    );
                }
            }
        }
    }

    for c in &chosen {
        if c.origin == "legacy-library" {
            check_source(&mut g, &label(&c.data), source, &c.data);
        }
    }

    // Spread each project over rows.
    let hidden_count = chosen.iter().filter(|c| c.hidden).count();
    for c in chosen {
        let who = label(&c.data);
        match ProjectRows::from_legacy(&c.data, c.origin) {
            Ok(mut rows) => {
                rows.project.hidden = c.hidden;
                g.projects.push(Found {
                    rows,
                    data: c.data,
                    label: who,
                });
            }
            Err(error) => {
                let id = c.data.get("id").and_then(Value::as_str).map(str::to_owned);
                g.note(Level::Problem, Some(&who), format!("This recording could not be imported ({error}). Its data was kept so it can be recovered."));
                g.keep(
                    "project",
                    id.as_deref(),
                    format!("project {who}"),
                    "could not be imported",
                    json::python_indented_json(&c.data, 2).into_bytes(),
                );
            }
        }
    }
    if hidden_count > 0 {
        g.note(
            Level::Note,
            None,
            if hidden_count == 1 {
                "1 recording was hidden from the Library in the old version. It was imported and stays hidden.".to_owned()
            } else {
                format!("{hidden_count} recordings were hidden from the Library in the old version. They were imported and stay hidden.")
            },
        );
    }

    if let Some(object) = &settings_object {
        let rows = SettingsRows::from_legacy(object);
        if !rows.watched.is_empty() {
            let n = rows.watched.len();
            g.note(
                Level::Done,
                None,
                format!(
                    "Settings were imported, with {n} watched folder{}.",
                    if n == 1 { "" } else { "s" }
                ),
            );
        } else {
            g.note(Level::Done, None, "Settings were imported.");
        }
        g.settings = Some(rows);
    }

    if has_catalogue {
        let copy = work.join(&catalogue_name);
        for suffix in ["", "-wal", "-journal"] {
            copy_if_present(backup, work, &format!("{catalogue_name}{suffix}"))?;
        }
        match read_catalogue(&copy) {
            Ok((rows, receipts)) => {
                g.catalogue = rows;
                g.receipts = receipts;
                g.note(Level::Done, None, "The list of recordings already brought in from watched folders was carried over.");
            }
            Err(_) => {
                let bytes = std::fs::read(backup.join(&catalogue_name)).map_err(io(backup))?;
                g.note(Level::Kept, None, "The list of recordings brought in from watched folders could not be read. Watched folders will check their recordings again. The file was kept.");
                g.keep(
                    "catalogue",
                    None,
                    catalogue_name.clone(),
                    "could not be read",
                    bytes,
                );
            }
        }
    }
    if has_archive {
        g.note(
            Level::Note,
            None,
            "The old search index was not imported. Search is built again from your recordings.",
        );
    }
    Ok(g)
}

fn check_source(g: &mut Gathered, who: &str, source: &LegacySource, data: &Value) {
    if let Some(path) = data.get("source_path").and_then(Value::as_str)
        && !source.locate(path).is_file()
    {
        g.note(Level::Note, Some(who), "The original recording was not found. Reconnect its drive to play or process it. Your saved work is kept.");
    }
}

fn check_temp_files(g: &mut Gathered, id: &str, who: &str, folder: &Path) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Ok(());
    };
    let mut temps: Vec<(String, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            (name.starts_with(".job_manifest.json.") && name.ends_with(".tmp"))
                .then(|| (name, e.path()))
        })
        .collect();
    temps.sort();
    for (name, path) in temps {
        let bytes = std::fs::read(&path).map_err(io(&path))?;
        g.note(Level::Kept, Some(who), format!("A save was cut short and left a temporary file ({name}). The saved copy was used, and the file was kept."));
        let folder_name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        g.keep(
            "temporary-file",
            Some(id),
            format!("{folder_name}/{name}"),
            "left by a save that was cut short",
            bytes,
        );
    }
    Ok(())
}

/// Compares a project's folder with the project chosen from the library.
fn check_folder(g: &mut Gathered, id: &str, who: &str, folder: &Path, data: &Value) -> Result<()> {
    if !std::fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir()) {
        g.note(Level::Note, Some(who), "Its project folder is missing. The recording was imported, but its audio and files cannot be used until the folder is back.");
        return Ok(());
    }
    check_temp_files(g, id, who, folder)?;
    let path = folder.join("job_manifest.json");
    if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        g.note(
            Level::Note,
            Some(who),
            "Its project folder has no project file. One will be written at the next step.",
        );
        return Ok(());
    }
    let (bytes, value) = read_json_file(&path).map_err(io(&path))?;
    let folder_name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = format!("{folder_name}/job_manifest.json");
    let Some(mirror) = value else {
        g.note(Level::Kept, Some(who), "The copy in its project folder is damaged. The library's copy was used, and the damaged file was kept.");
        g.keep(
            "mirror",
            Some(id),
            name,
            "damaged copy in the project folder",
            bytes,
        );
        return Ok(());
    };
    let theirs = json::fingerprint(&mirror).ok();
    if theirs.is_some() && theirs == json::fingerprint(data).ok() {
        return Ok(());
    }
    if let Some(theirs) = theirs
        && g.revisions
            .iter()
            .any(|r| r.project == id && r.sha256 == theirs)
    {
        g.note(Level::Note, Some(who), "The copy in its project folder was an older save. The newest save was used; the older one is kept with the other saves.");
        return Ok(());
    }
    g.note(Level::Kept, Some(who), "The copy in its project folder was different from the library's copy. The library's copy was used, and the other copy was kept.");
    g.keep(
        "mirror",
        Some(id),
        name,
        "different copy in the project folder",
        bytes,
    );
    Ok(())
}

type Catalogue = (Vec<CatalogueRow>, Vec<(String, String)>);

fn read_catalogue(path: &Path) -> Result<Catalogue> {
    let conn = open_copy(path)?;
    let mut rows = Vec::new();
    if table_exists(&conn, "observations")? {
        let mut stmt = conn.prepare(
            "SELECT path, size, mtime, since, sha, failures, retry FROM observations ORDER BY path",
        )?;
        let found = stmt.query_map([], |r| {
            Ok(CatalogueRow {
                path: r.get(0)?,
                size: r.get(1)?,
                mtime_ns: r.get(2)?,
                since: r.get(3)?,
                sha256: r.get(4)?,
                failures: r.get::<_, Option<i64>>(5)?.unwrap_or(0),
                retry: r.get::<_, Option<f64>>(6)?.unwrap_or(0.0),
            })
        })?;
        rows = found.collect::<rusqlite::Result<_>>()?;
    }
    let mut receipts = Vec::new();
    if table_exists(&conn, "imported")? {
        let mut stmt = conn.prepare("SELECT sha, job_id FROM imported ORDER BY sha")?;
        let found = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        receipts = found.collect::<rusqlite::Result<_>>()?;
    }
    Ok((rows, receipts))
}

#[allow(clippy::too_many_lines)]
fn write(conn: &mut Connection, store_path: &Path, g: Gathered) -> Result<ImportReport> {
    let existing: i64 = conn.query_row("SELECT COUNT(*) FROM projects", [], |r| r.get(0))?;
    let store_backup = if existing > 0 {
        Some(schema::backup_to(conn, store_path, "before-import")?)
    } else {
        None
    };
    let now = now_ms();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT INTO imports (at_ms, backup, report) VALUES (?1, ?2, '')",
        params![now, g.backup_folder.to_string_lossy()],
    )?;
    let import_id = tx.last_insert_rowid();
    let mut notices = Vec::new();
    let mut kept = g.kept;
    let backup_folder = g.backup_folder;
    let (mut imported, mut already) = (0, 0);
    for found in g.projects {
        let id = found.rows.project.id.clone();
        let exists: bool = tx
            .query_row("SELECT 1 FROM projects WHERE id = ?1", [&id], |_| Ok(()))
            .optional()?
            .is_some();
        let incoming = json::fingerprint(&found.data)?;
        if exists {
            let current = json::fingerprint(&compose(&tx, &id)?)?;
            if current == incoming {
                already += 1;
            } else {
                notices.push(Notice::new(Level::Kept, Some(&found.label), "This recording is already in your library and was changed there, so it was not replaced. The old version's copy was kept."));
                kept.push(Kept {
                    kind: "project".into(),
                    project: Some(id.clone()),
                    name: format!("project {}", found.label),
                    reason: "already in the library with other changes".into(),
                    content: json::python_indented_json(&found.data, 2).into_bytes(),
                });
            }
            continue;
        }
        found.rows.insert(&tx)?;
        tx.prepare_cached(
            "INSERT INTO changes (project, at_ms, kind, target, before, after) VALUES (?1, ?2, 'import.legacy', ?1, NULL, ?3)",
        )?
        .execute(params![id, now, json::canonical_json(&Value::from(incoming))?])?;
        imported += 1;
    }
    {
        let mut stmt = tx.prepare_cached(
            "INSERT OR IGNORE INTO legacy_revisions (project, revision, created_at, snapshot_json, snapshot_sha256)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for r in &g.revisions {
            stmt.execute(params![
                r.project,
                r.revision,
                r.created_at,
                r.snapshot_json,
                r.sha256
            ])?;
        }
    }
    // Only the newest saves stay in the store (owner, 2026-11-29); every save
    // is still in the dated backup made before the import.
    tx.prepare_cached(
        "DELETE FROM legacy_revisions AS r
         WHERE (SELECT COUNT(*) FROM legacy_revisions AS n
                WHERE n.project = r.project AND n.revision > r.revision) >= ?1",
    )?
    .execute(params![KEPT_LEGACY_REVISIONS])?;
    if let Some(settings) = &g.settings {
        let kept_settings = settings.insert(&tx)?;
        if kept_settings > 0 {
            notices.push(Notice::new(
                Level::Note,
                None,
                "Settings already chosen in this version were kept; the others were imported.",
            ));
        }
    }
    {
        let mut stmt = tx.prepare_cached(
            "INSERT OR IGNORE INTO import_catalogue (path, size, mtime_ns, since, sha256, failures, retry)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for c in &g.catalogue {
            stmt.execute(params![
                c.path, c.size, c.mtime_ns, c.since, c.sha256, c.failures, c.retry
            ])?;
        }
        let mut stmt = tx.prepare_cached(
            "INSERT OR IGNORE INTO import_receipts (sha256, project) VALUES (?1, ?2)",
        )?;
        for (sha, project) in &g.receipts {
            stmt.execute(params![sha, project])?;
        }
    }
    {
        let mut seen = tx.prepare_cached(
            "SELECT 1 FROM recovery_items WHERE kind = ?1 AND name = ?2 AND content = ?3",
        )?;
        let mut insert = tx.prepare_cached(
            "INSERT INTO recovery_items (import, project, kind, name, reason, content) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for item in &kept {
            let duplicate = seen
                .query_row(params![item.kind, item.name, item.content], |_| Ok(()))
                .optional()?
                .is_some();
            if !duplicate {
                insert.execute(params![
                    import_id,
                    item.project,
                    item.kind,
                    item.name,
                    item.reason,
                    item.content
                ])?;
            }
        }
    }
    let mut all = vec![Notice::new(
        Level::Done,
        None,
        match imported {
            1 => "Imported 1 recording.".to_owned(),
            n => format!("Imported {n} recordings."),
        },
    )];
    if already > 0 {
        all.push(Notice::new(
            Level::Done,
            None,
            format!("{already} were already in your library and did not change."),
        ));
    }
    all.extend(g.notices);
    all.extend(notices);
    let report = ImportReport {
        backup_folder,
        store_backup,
        imported,
        already_imported: already,
        notices: all,
        kept,
    };
    tx.execute(
        "UPDATE imports SET report = ?2 WHERE id = ?1",
        params![
            import_id,
            json::python_indented_json(&report_value(&report), 2)
        ],
    )?;
    tx.commit()?;
    Ok(report)
}

fn report_value(report: &ImportReport) -> Value {
    let notices = report
        .notices
        .iter()
        .map(|n| {
            let mut o = Object::new();
            o.insert("level", format!("{:?}", n.level));
            o.insert(
                "project",
                n.project.clone().map_or(Value::Null, Value::from),
            );
            o.insert("text", n.text.as_str());
            Value::Object(o)
        })
        .collect();
    let kept = report
        .kept
        .iter()
        .map(|k| {
            let mut o = Object::new();
            o.insert("kind", k.kind.as_str());
            o.insert("name", k.name.as_str());
            o.insert("reason", k.reason.as_str());
            Value::Object(o)
        })
        .collect();
    let mut o = Object::new();
    o.insert(
        "imported",
        Value::from(i64::try_from(report.imported).unwrap_or(i64::MAX)),
    );
    o.insert(
        "already_imported",
        Value::from(i64::try_from(report.already_imported).unwrap_or(i64::MAX)),
    );
    o.insert("notices", Value::Array(notices));
    o.insert("kept", Value::Array(kept));
    Value::Object(o)
}

impl Store {
    /// Imports a 1.1.1 library into this store. See the module notes.
    ///
    /// Reading happens on the calling thread (never the interface thread);
    /// writing happens on the writer thread in one transaction, after a
    /// backup of the store if it already held projects. Importing the same
    /// library again adds nothing new.
    ///
    /// # Errors
    ///
    /// [`StoreError::NewerLegacySchema`] or [`StoreError::UnknownDatabase`]
    /// for a library this version cannot read (nothing is imported), file
    /// and SQLite errors.
    pub fn import_legacy(&self, source: &LegacySource) -> Result<ImportReport> {
        let store_dir = self
            .path()
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let gathered = gather(source, &store_dir)?;
        let store_path = self.path().to_owned();
        let report: ImportReport = self.run_task(Box::new(move |conn: &mut Connection| {
            let report = write(conn, &store_path, gathered)?;
            Ok(Box::new(report) as Box<dyn std::any::Any + Send>)
        }))?;
        tracing::info!(
            imported = report.imported,
            already = report.already_imported,
            kept = report.kept.len(),
            "legacy library imported"
        );
        Ok(report)
    }
}
