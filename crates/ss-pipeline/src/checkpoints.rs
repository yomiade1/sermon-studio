//! Stage receipts in 1.1.1's shape (`core/checkpoints.py:67-121`), and
//! where they are kept.
//!
//! A receipt is one member of a manifest's `processing_records`:
//!
//! ```json
//! {"status": "completed", "provenance": "verified",
//!  "input_fingerprint": "…", "inputs": {…},
//!  "artifacts": [{"path": "full_service.mp3", "size": 1, "mtime_ns": 2, "sha256": "…"}],
//!  "data_fingerprint": null}
//! ```
//!
//! Fingerprints are `ss_core::json::fingerprint`, which matches 1.1.1 byte
//! for byte, so a receipt written here is checked by 1.1.1 the same way and
//! the other way round. Receipts are kept as [`Value`]s so members this
//! build does not know are kept.
//!
//! [`CheckpointStore`] is where receipts live: [`StoreCheckpoints`] is a
//! project in the library (one `receipts` row per key, written by the
//! store's writer thread with a full sync), [`MemoryCheckpoints`] is for
//! tests and previews. Progress is never written here.

use std::path::{Component, Path};

use ss_core::json::{self, JsonError, Object, Value};
use ss_media::Cancel;
use ss_store::{Change, Durability, Reader, Store};

use crate::stages::PipelineError;

/// A receipt for work this build did and checked.
pub const COMPLETED: &str = "completed";
/// A receipt for work found on disk with no receipt (1.1.1 `legacy=True`).
pub const LEGACY: &str = "legacy";
/// A receipt whose inputs or files no longer match (1.1.1 `reconcile_processing`).
pub const INVALIDATED: &str = "invalidated";

/// Where a project's receipts are kept.
pub trait CheckpointStore {
    /// The receipt saved under `key` (such as `service/chunks`), if any.
    ///
    /// # Errors
    ///
    /// The store could not be read.
    fn record(&self, key: &str) -> Result<Option<Value>, PipelineError>;

    /// Saves `record` under `key`, replacing any receipt there. Returns
    /// once the save is safe from a crash.
    ///
    /// # Errors
    ///
    /// The store could not be written.
    fn save(&mut self, key: &str, record: &Value) -> Result<(), PipelineError>;
}

/// Receipts in memory, in the order they were first saved.
#[derive(Debug, Clone, Default)]
pub struct MemoryCheckpoints {
    records: Object,
    saves: usize,
}

impl MemoryCheckpoints {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts from a manifest's `processing_records`.
    #[must_use]
    pub fn from_records(records: Object) -> Self {
        Self { records, saves: 0 }
    }

    /// Every receipt, as `processing_records`.
    #[must_use]
    pub fn records(&self) -> &Object {
        &self.records
    }

    /// How many saves have been made.
    #[must_use]
    pub fn saves(&self) -> usize {
        self.saves
    }
}

impl CheckpointStore for MemoryCheckpoints {
    fn record(&self, key: &str) -> Result<Option<Value>, PipelineError> {
        Ok(self.records.get(key).cloned())
    }

    fn save(&mut self, key: &str, record: &Value) -> Result<(), PipelineError> {
        self.records.insert(key, record.clone());
        self.saves += 1;
        Ok(())
    }
}

/// The receipts of one project in the library.
pub struct StoreCheckpoints<'a> {
    store: &'a Store,
    reader: Reader,
    project: String,
}

impl std::fmt::Debug for StoreCheckpoints<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoreCheckpoints")
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}

impl<'a> StoreCheckpoints<'a> {
    /// The receipts of `project` in `store`.
    ///
    /// # Errors
    ///
    /// The store could not be opened for reading.
    pub fn new(store: &'a Store, project: impl Into<String>) -> Result<Self, PipelineError> {
        Ok(Self {
            store,
            reader: store.reader().map_err(PipelineError::store)?,
            project: project.into(),
        })
    }
}

impl CheckpointStore for StoreCheckpoints<'_> {
    fn record(&self, key: &str) -> Result<Option<Value>, PipelineError> {
        self.reader
            .receipt(&self.project, key)
            .map_err(PipelineError::store)
    }

    fn save(&mut self, key: &str, record: &Value) -> Result<(), PipelineError> {
        // A checkpoint is a stage boundary: safe from a power cut too.
        self.store
            .apply(
                vec![Change::SetReceipt {
                    project: self.project.clone(),
                    key: key.to_owned(),
                    record: record.clone(),
                }],
                Durability::Full,
            )
            .map(|_| ())
            .map_err(PipelineError::store)
    }
}

/// The receipt of one file a stage wrote (1.1.1 `artifact_receipt`):
/// its path inside `folder` with `/` between parts, size, modified time
/// and SHA-256.
///
/// # Errors
///
/// [`PipelineError::OutsideProject`] if `path` is not inside `folder`,
/// [`PipelineError::Media`] if it is the original recording or cannot be
/// read, or changed while it was hashed.
pub fn artifact_receipt(
    folder: &Path,
    path: &Path,
    source: &Path,
    cancel: &Cancel,
) -> Result<Value, PipelineError> {
    guard_output(path, source)?;
    let relative = relative_inside(folder, path).ok_or(PipelineError::OutsideProject)?;
    let (identity, sha256) = ss_media::hash::sha256_file(path, cancel)?;
    let mut receipt = Object::new();
    receipt.insert("path", relative);
    receipt.insert("size", identity.size);
    receipt.insert("mtime_ns", identity.mtime_ns);
    receipt.insert("sha256", sha256);
    Ok(Value::Object(receipt))
}

/// Refuse to write `dest` if it is, or would replace, the original
/// recording. A recording that is not there (moved, or on a drive that is
/// not connected) is compared by path.
///
/// # Errors
///
/// [`MediaError::WouldOverwriteSource`](ss_media::MediaError::WouldOverwriteSource),
/// or the destination's folder cannot be read.
pub fn guard_output(dest: &Path, source: &Path) -> Result<(), PipelineError> {
    if source.exists() {
        ss_media::decode::guard_not_source(dest, source)?;
    } else if dest == source {
        return Err(ss_media::MediaError::WouldOverwriteSource {
            path: dest.to_owned(),
        }
        .into());
    }
    Ok(())
}

/// `path` relative to `folder`, with `/` between parts, if it is inside.
pub(crate) fn relative_inside(folder: &Path, path: &Path) -> Option<String> {
    let folder = folder.canonicalize().ok()?;
    let path = path.canonicalize().ok()?;
    let relative = path.strip_prefix(&folder).ok()?;
    let mut parts = Vec::new();
    for part in relative.components() {
        match part {
            Component::Normal(name) => parts.push(name.to_str()?.to_owned()),
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Whether the file a receipt names is still the one it describes
/// (1.1.1 `artifact_valid`): same size, and the same SHA-256 or, without
/// `checksum`, the same modified time. A path that leaves the folder is
/// never valid.
#[must_use]
pub fn artifact_valid(folder: &Path, receipt: &Value, checksum: bool, cancel: &Cancel) -> bool {
    let (Some(path), Some(size)) = (
        receipt.get("path").and_then(Value::as_str),
        receipt.get("size").and_then(Value::as_u64),
    ) else {
        return false;
    };
    let full = folder.join(path);
    if relative_inside(folder, &full).is_none() {
        return false;
    }
    let Ok(meta) = std::fs::metadata(&full) else {
        return false;
    };
    if meta.len() != size {
        return false;
    }
    if checksum {
        let expected = receipt.get("sha256").and_then(Value::as_str);
        matches!(ss_media::hash::sha256_file(&full, cancel), Ok((_, sha)) if Some(sha.as_str()) == expected)
    } else {
        let expected = receipt.get("mtime_ns").and_then(Value::as_i64);
        ss_media::hash::identity(&full).is_ok_and(|id| Some(id.mtime_ns) == expected)
    }
}

/// A new receipt (1.1.1 `record_stage`), with the members in 1.1.1's order.
///
/// # Errors
///
/// [`JsonError::NotFinite`] if `inputs` or `data` holds NaN or infinity.
pub fn stage_record(
    inputs: &Value,
    artifacts: Vec<Value>,
    data: Option<&Value>,
    legacy: bool,
) -> Result<Value, JsonError> {
    let mut record = Object::new();
    record.insert("status", if legacy { LEGACY } else { COMPLETED });
    record.insert("provenance", if legacy { "unknown" } else { "verified" });
    record.insert("input_fingerprint", json::fingerprint(inputs)?);
    record.insert("inputs", inputs.clone());
    record.insert("artifacts", Value::Array(artifacts));
    record.insert(
        "data_fingerprint",
        match data {
            Some(data) => Value::from(json::fingerprint(data)?),
            None => Value::Null,
        },
    );
    Ok(Value::Object(record))
}

/// Whether a receipt can be reused (1.1.1 `stage_valid`): it is completed
/// or legacy, its inputs and data have the fingerprints given, and every
/// file it lists is still the one it describes.
///
/// # Errors
///
/// [`JsonError::NotFinite`] if `inputs` or `data` holds NaN or infinity.
pub fn stage_valid(
    record: Option<&Value>,
    folder: &Path,
    inputs: Option<&Value>,
    data: Option<&Value>,
    checksum: bool,
    cancel: &Cancel,
) -> Result<bool, JsonError> {
    let Some(record) = record else {
        return Ok(false);
    };
    if !matches!(
        record.get("status").and_then(Value::as_str),
        Some(COMPLETED | LEGACY)
    ) {
        return Ok(false);
    }
    if let Some(inputs) = inputs
        && record.get("input_fingerprint").and_then(Value::as_str)
            != Some(json::fingerprint(inputs)?.as_str())
    {
        return Ok(false);
    }
    if let Some(data) = data
        && record.get("data_fingerprint").and_then(Value::as_str)
            != Some(json::fingerprint(data)?.as_str())
    {
        return Ok(false);
    }
    let artifacts = record
        .get("artifacts")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    Ok(artifacts
        .iter()
        .all(|a| artifact_valid(folder, a, checksum, cancel)))
}

/// The SHA-256 of a receipt's first file, such as `full_service.mp3` in
/// `service/audio`.
#[must_use]
pub fn first_artifact_sha256(record: &Value) -> Option<&str> {
    record
        .get("artifacts")?
        .as_array()?
        .first()?
        .get("sha256")?
        .as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_receipt_has_1_1_1_members_in_order() {
        let inputs = json::parse(r#"{"algorithm": "x", "n": 2.0}"#).unwrap();
        let record = stage_record(&inputs, vec![], None, false).unwrap();
        let keys: Vec<&str> = record.as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "status",
                "provenance",
                "input_fingerprint",
                "inputs",
                "artifacts",
                "data_fingerprint"
            ]
        );
        // 2.0 is written as 2, as 1.1.1 does.
        assert_eq!(
            record.get("input_fingerprint").unwrap().as_str().unwrap(),
            json::fingerprint(&json::parse(r#"{"n":2,"algorithm":"x"}"#).unwrap()).unwrap()
        );
        let legacy = stage_record(&inputs, vec![], Some(&Value::Array(vec![])), true).unwrap();
        assert_eq!(legacy.get("status").unwrap().as_str(), Some(LEGACY));
        assert_eq!(legacy.get("provenance").unwrap().as_str(), Some("unknown"));
    }

    #[test]
    fn artifacts_are_checked_by_size_and_hash_and_stay_inside() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("project");
        std::fs::create_dir_all(folder.join("cut_2")).unwrap();
        let file = folder.join("cut_2").join("sermon.mp3");
        std::fs::write(&file, b"abc").unwrap();
        let source = dir.path().join("original.wav");
        let cancel = Cancel::new();
        let receipt = artifact_receipt(&folder, &file, &source, &cancel).unwrap();
        assert_eq!(
            receipt.get("path").unwrap().as_str(),
            Some("cut_2/sermon.mp3")
        );
        assert_eq!(receipt.get("size").unwrap().as_u64(), Some(3));
        assert!(artifact_valid(&folder, &receipt, true, &cancel));
        assert!(artifact_valid(&folder, &receipt, false, &cancel));
        std::fs::write(&file, b"abd").unwrap();
        assert!(!artifact_valid(&folder, &receipt, true, &cancel));
        std::fs::write(&file, b"abcd").unwrap();
        assert!(!artifact_valid(&folder, &receipt, false, &cancel));

        // A receipt may not point outside the project folder.
        std::fs::write(dir.path().join("elsewhere"), b"abc").unwrap();
        let mut outside = receipt.as_object().unwrap().clone();
        outside.insert("path", "../elsewhere");
        assert!(!artifact_valid(
            &folder,
            &Value::Object(outside),
            false,
            &cancel
        ));
        assert!(matches!(
            artifact_receipt(&folder, &dir.path().join("elsewhere"), &source, &cancel),
            Err(PipelineError::OutsideProject)
        ));
        // The original recording is never given a receipt as output.
        assert!(artifact_receipt(&folder, &file, &file, &cancel).is_err());
    }

    #[test]
    fn validity_needs_status_inputs_and_data() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = Cancel::new();
        let inputs = json::parse(r#"{"a": 1}"#).unwrap();
        let data = json::parse("[1, 2]").unwrap();
        let record = stage_record(&inputs, vec![], Some(&data), false).unwrap();
        let valid = |r: Option<&Value>, i: Option<&Value>, d: Option<&Value>| {
            stage_valid(r, dir.path(), i, d, true, &cancel).unwrap()
        };
        assert!(valid(Some(&record), Some(&inputs), Some(&data)));
        assert!(valid(Some(&record), None, None));
        assert!(!valid(None, None, None));
        assert!(!valid(Some(&record), Some(&data), None));
        assert!(!valid(Some(&record), None, Some(&inputs)));
        let mut invalidated = record.as_object().unwrap().clone();
        invalidated.insert("status", INVALIDATED);
        assert!(!valid(Some(&Value::Object(invalidated)), None, None));
    }
}
