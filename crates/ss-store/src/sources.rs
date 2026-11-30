//! New recordings: whether one is already in the library, the details last
//! given, and the row a new project starts as.
//!
//! A recording is already in the library when a project has the same
//! content (its SHA-256), or the same file at the same path, size and
//! modified time (1.1.1 checked the path and identity in the import sheet,
//! `application/controller.py` `import_with_details`, and the content hash
//! in watched folders, `core/ingestion.py` `ImportCatalog.scan`).

use rusqlite::{Connection, OptionalExtension, params};
use ss_core::{SermonMetadata, Stage};

use crate::error::{Result, StoreError};
use crate::read::{Reader, file_name};

/// A recording's file as found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    /// The path as the person chose it.
    pub path: String,
    pub size: i64,
    pub mtime_ns: i64,
    /// The content's SHA-256 in lower-case hex, when it has been read.
    pub sha256: Option<String>,
}

/// A project that already has a recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceMatch {
    pub id: String,
    /// The sermon title, or the recording's file name when there is none.
    pub title: String,
    /// Removed from the Library, and kept so it can be put back.
    pub hidden: bool,
}

/// The preacher and church a person gave most recently, each from the
/// newest project that has one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecentDetails {
    pub preacher: String,
    pub church: String,
}

/// A project for a recording that was just added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProject {
    /// `job_` and 32 hex digits ([`ss_core::ProjectId::generate`]).
    pub id: String,
    /// The project folder. No other project may have it.
    pub folder: String,
    pub source: SourceFile,
    /// The recording's length, when the probe found it.
    pub duration_ms: Option<i64>,
    /// Checked with [`SermonMetadata::validate`] before it is saved.
    pub metadata: SermonMetadata,
}

impl Reader {
    /// Projects that already have `source`: the same content, or the same
    /// file unchanged. Removed projects are included; newest first.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn same_source(&self, source: &SourceFile) -> Result<Vec<SourceMatch>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title, source_path, hidden FROM projects
             WHERE (?4 IS NOT NULL AND source_sha256 = ?4)
                OR (source_path = ?1 AND source_size = ?2 AND source_mtime_ns = ?3)
             ORDER BY created_at_ms DESC, id",
        )?;
        let rows = stmt.query_map(
            params![source.path, source.size, source.mtime_ns, source.sha256],
            |r| {
                let title: String = r.get(1)?;
                let path: String = r.get(2)?;
                Ok(SourceMatch {
                    id: r.get(0)?,
                    title: if title.is_empty() {
                        file_name(&path).to_owned()
                    } else {
                        title
                    },
                    hidden: r.get(3)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The preacher and church last given, to suggest for the next
    /// recording (1.1.1 suggested the church of the newest project that had
    /// one, `ui/main_window.py` `_open_import_sheet`).
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn recent_details(&self) -> Result<RecentDetails> {
        let newest = |column: &str| -> Result<String> {
            Ok(self
                .conn
                .prepare_cached(&format!(
                    "SELECT {column} FROM projects WHERE {column} != ''
                     ORDER BY created_at_ms DESC, rowid DESC LIMIT 1"
                ))?
                .query_row([], |r| r.get(0))
                .optional()?
                .unwrap_or_default())
        };
        Ok(RecentDetails {
            preacher: newest("preacher")?,
            church: newest("church")?,
        })
    }

    /// Whether a project already uses `folder`, so a new one is kept apart.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn folder_taken(&self, folder: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached("SELECT 1 FROM projects WHERE folder = ?1 LIMIT 1")?
            .query_row([folder], |_| Ok(()))
            .optional()?
            .is_some())
    }
}

/// Inserts `project` as a new, queued project. Called by the writer.
pub(crate) fn add_project(conn: &Connection, project: &NewProject, now: i64) -> Result<()> {
    project
        .metadata
        .validate()
        .map_err(|e| StoreError::Refused(e.to_string()))?;
    if project.id.is_empty() || project.folder.is_empty() || project.source.path.is_empty() {
        return Err(StoreError::Refused(
            "A new recording needs an id, a folder and a file.".into(),
        ));
    }
    let clash: Option<String> = conn
        .prepare_cached("SELECT id FROM projects WHERE id = ?1 OR folder = ?2 LIMIT 1")?
        .query_row(params![project.id, project.folder], |r| r.get(0))
        .optional()?;
    if clash.is_some() {
        return Err(StoreError::Refused(
            "That recording is already in the library.".into(),
        ));
    }
    let m = &project.metadata;
    let s = &project.source;
    conn.prepare_cached(
        "INSERT INTO projects (id, folder, source_path, source_size, source_mtime_ns, source_sha256,
            stage, title, church, preacher, service_date, passage, series, topics, duration_ms,
            created_at_ms, updated_at_ms, revision, origin)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?16, 0, 'new')",
    )?
    .execute(params![
        project.id,
        project.folder,
        s.path,
        s.size,
        s.mtime_ns,
        s.sha256,
        Stage::Queued.as_str(),
        m.title,
        m.church,
        m.preacher,
        m.service_date,
        m.passage,
        m.series,
        m.topics,
        project.duration_ms,
        now,
    ])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{Change, Durability, Store};

    use super::*;

    fn source(path: &str, sha: Option<&str>) -> SourceFile {
        SourceFile {
            path: path.into(),
            size: 1_000,
            mtime_ns: 42,
            sha256: sha.map(str::to_owned),
        }
    }

    fn new(id: &str, folder: &str, source: SourceFile, preacher: &str) -> NewProject {
        NewProject {
            id: id.into(),
            folder: folder.into(),
            source,
            duration_ms: Some(60_000),
            metadata: SermonMetadata {
                title: format!("Title {id}"),
                preacher: preacher.into(),
                church: if preacher.is_empty() {
                    String::new()
                } else {
                    "Example Church".into()
                },
                service_date: "2026-11-29".into(),
                ..SermonMetadata::default()
            },
        }
    }

    fn add(store: &Store, project: NewProject) -> Result<()> {
        store
            .apply(vec![Change::AddProject { project }], Durability::Full)
            .map(|_| ())
    }

    #[test]
    fn a_new_project_is_queued_and_listed() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("s.sqlite3")).unwrap();
        add(
            &store,
            new("job_1", "/out/a_mp4", source("/in/a.mp4", Some("aa")), "P"),
        )
        .unwrap();
        let reader = store.reader().unwrap();
        let p = reader.project("job_1").unwrap().unwrap();
        assert_eq!(p.stage(), Stage::Queued);
        assert_eq!(p.title, "Title job_1");
        assert_eq!(p.service_date, "2026-11-29");
        assert_eq!(p.source_name, "a.mp4");
        assert_eq!(p.duration_ms, Some(60_000));
        assert!(p.created_at_ms > 0 && p.created_at_ms == p.updated_at_ms);
        assert!(!p.hidden);
        assert_eq!(reader.project_count(false).unwrap(), 1);
        assert!(reader.folder_taken("/out/a_mp4").unwrap());
        assert!(!reader.folder_taken("/out/b_mp4").unwrap());
    }

    #[test]
    fn the_same_id_or_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("s.sqlite3")).unwrap();
        add(
            &store,
            new("job_1", "/out/a", source("/in/a.mp4", None), ""),
        )
        .unwrap();
        for clash in [
            new("job_1", "/out/b", source("/in/b.mp4", None), ""),
            new("job_2", "/out/a", source("/in/b.mp4", None), ""),
        ] {
            assert!(matches!(add(&store, clash), Err(StoreError::Refused(_))));
        }
        let mut bad = new("job_3", "/out/c", source("/in/c.mp4", None), "");
        bad.metadata.service_date = "29/11/2026".into();
        assert!(matches!(add(&store, bad), Err(StoreError::Refused(_))));
        assert_eq!(store.reader().unwrap().project_count(true).unwrap(), 1);
    }

    #[test]
    fn a_recording_already_there_is_found_by_content_or_identity() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("s.sqlite3")).unwrap();
        add(
            &store,
            new("job_1", "/out/a", source("/in/a.mp4", Some("aa")), ""),
        )
        .unwrap();
        add(
            &store,
            new("job_2", "/out/b", source("/in/b.mp4", None), ""),
        )
        .unwrap();
        store
            .apply(
                vec![Change::SetHidden {
                    project: "job_2".into(),
                    hidden: true,
                }],
                Durability::Normal,
            )
            .unwrap();
        let reader = store.reader().unwrap();
        let ids = |s: SourceFile| -> Vec<String> {
            reader
                .same_source(&s)
                .unwrap()
                .into_iter()
                .map(|m| m.id)
                .collect()
        };
        // The same content under another name.
        assert_eq!(ids(source("/elsewhere/copy.mp4", Some("aa"))), ["job_1"]);
        // The same file, unchanged, even before it is hashed.
        let found = reader
            .same_source(&source("/in/b.mp4", Some("bb")))
            .unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].hidden);
        assert_eq!(found[0].title, "Title job_2");
        // The same path, but the file changed since.
        let mut changed = source("/in/b.mp4", Some("cc"));
        changed.size = 2_000;
        assert!(ids(changed).is_empty());
        assert!(ids(source("/in/new.mp4", Some("dd"))).is_empty());
        assert!(ids(source("/in/new.mp4", None)).is_empty());
    }

    #[test]
    fn the_last_preacher_and_church_are_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("s.sqlite3")).unwrap();
        assert_eq!(
            store.reader().unwrap().recent_details().unwrap(),
            RecentDetails::default()
        );
        add(
            &store,
            new("job_1", "/out/1", source("/in/1.mp4", None), "First"),
        )
        .unwrap();
        add(
            &store,
            new("job_2", "/out/2", source("/in/2.mp4", None), "Second"),
        )
        .unwrap();
        // The newest has no preacher or church, so the one before is used.
        add(
            &store,
            new("job_3", "/out/3", source("/in/3.mp4", None), ""),
        )
        .unwrap();
        let recent = store.reader().unwrap().recent_details().unwrap();
        assert_eq!(recent.preacher, "Second");
        assert_eq!(recent.church, "Example Church");
    }

    #[test]
    fn where_details_came_from_is_kept_and_written_back() {
        use ss_core::json::{Object, Value};
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("s.sqlite3")).unwrap();
        add(
            &store,
            new("job_1", "/out/1", source("/in/1.mp4", None), "P"),
        )
        .unwrap();
        let reader = store.reader().unwrap();
        assert_eq!(
            reader.metadata_evidence("job_1").unwrap(),
            Value::Object(Object::new())
        );
        let record = |status: &str, value: &str| {
            let mut o = Object::new();
            o.insert("status", status);
            o.insert("value", value);
            Value::Object(o)
        };
        let set = |field: &str, evidence: Value| {
            store
                .apply(
                    vec![Change::SetMetadataEvidence {
                        project: "job_1".into(),
                        field: field.into(),
                        evidence,
                    }],
                    Durability::Normal,
                )
                .unwrap();
        };
        set("passage", record("approved inference", "Romans 8:28"));
        set("title", record("manual", "Grace"));
        set("passage", record("manual", "Romans 8"));
        let kept = reader.metadata_evidence("job_1").unwrap();
        let kept = kept.as_object().unwrap();
        assert_eq!(kept.keys().collect::<Vec<_>>(), ["passage", "title"]);
        assert_eq!(
            kept.get("passage").unwrap().get("value").unwrap().as_str(),
            Some("Romans 8")
        );
        // It goes back into the 1.1.1 manifest.
        let manifest = reader.legacy_manifest("job_1").unwrap();
        assert_eq!(
            manifest
                .get("metadata_evidence")
                .and_then(|e| e.get("title"))
                .and_then(|t| t.get("status"))
                .and_then(Value::as_str),
            Some("manual")
        );
        assert!(reader.metadata_evidence("nobody").is_err());
        assert_eq!(reader.error_message("job_1").unwrap(), None);
    }
}
