//! Model packs: speech model files carried to a computer that cannot (or
//! should not) download them, and installed without going online.
//!
//! The rules are 1.1.1's (`core/model_pack.py:58-133`), for whisper.cpp
//! files instead of CTranslate2 ones, plus a signature:
//!
//! - A pack is a ZIP file with an exact list of allowed entry names:
//!   `pack.json`, `pack.sig`, and the file names of pinned models
//!   ([`crate::models::PINNED`]). Nothing else, no folders, no duplicates.
//! - Links, encrypted entries and compressed entries are refused. (1.1.1
//!   writes its packs stored, and model files do not compress.)
//! - `pack.json` is at most 64 KiB and lists every other entry with its size
//!   and SHA-256; the list must match the archive exactly, and each size must
//!   match the entry. The whole pack is at most 8 GiB.
//! - **New:** `pack.sig` is a detached Ed25519 signature over
//!   [`SIGNED_PREFIX`] followed by the exact bytes of `pack.json`. It is
//!   checked, through a [`PackVerifier`], before `pack.json` is read.
//! - **New:** each file must also match its compiled-in pin; a signed pack
//!   cannot bring a model the app does not already trust.
//! - Install unpacks into a staging folder inside the models folder, checks
//!   every byte against its size and hash as it is written, then renames each
//!   model's folder into place. A model that is already installed and checks
//!   out is left alone; a different file already in place is never
//!   replaced. The pack file itself is only read.
//!
//! A 1.1.1 pack (`sermon-model-pack-v1`) holds CTranslate2 files that the
//! new engine cannot use; it is refused with its own message.
//!
//! `pack.json`:
//!
//! ```json
//! {"format":"sermon-model-pack-v2","model":"ggml-small-q8_0",
//!  "files":{"ggml-small-q8_0.bin":{"sha256":"49c8…","size":264464607},
//!           "ggml-silero-v6.2.0.bin":{"sha256":"2aa2…","size":885098}}}
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use zip::{CompressionMethod, ZipArchive};

use crate::models::{self, ModelKind, PinnedModel};

/// The format this version writes and reads.
pub const PACK_FORMAT: &str = "sermon-model-pack-v2";
/// 1.1.1's format, recognised only to explain why it is refused.
const LEGACY_FORMAT: &str = "sermon-model-pack-v1";
pub const MANIFEST_NAME: &str = "pack.json";
pub const SIGNATURE_NAME: &str = "pack.sig";
/// What the signature covers before the manifest bytes, so a signature made
/// for anything else with the same key (an update manifest) is never a valid
/// pack signature.
pub const SIGNED_PREFIX: &[u8] = b"Sermon Studio model pack v2\n";
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const SIGNATURE_BYTES: u64 = 64;
/// The most a pack may unpack to, as 1.1.1.
pub const MAX_PACK_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// Free space to leave after unpacking, as 1.1.1.
const SPARE_BYTES: u64 = 16 * 1024 * 1024;
/// Names that only a 1.1.1 pack has.
const LEGACY_NAMES: &[&str] = &[
    "model.bin",
    "config.json",
    "tokenizer.json",
    "vocabulary.json",
    "vocabulary.txt",
    "preprocessor_config.json",
];

/// The Ed25519 public keys whose model packs this build accepts: a trust
/// anchor compiled into the binary (PLAN section 5, item 2).
///
/// Empty until the owner makes the publisher key; until then every pack is
/// refused as unsigned, which fails safe. The private key never enters the
/// repository.
pub const PUBLISHER_KEYS: &[[u8; 32]] = &[];

/// Why a model pack was refused. The messages are shown to volunteers.
#[derive(Debug, thiserror::Error)]
pub enum PackError {
    #[error("This file is not a Sermon Studio model pack.")]
    NotAPack(String),
    #[error("The model pack is damaged. Copy or download it again.")]
    Damaged(String),
    #[error(
        "This model pack is for Sermon Studio 1.1.1 and cannot be used here. Download the speech model instead."
    )]
    LegacyPack,
    #[error("The model pack has files in it that Sermon Studio does not expect.")]
    UnexpectedEntries(String),
    #[error(
        "The model pack has links, folders, or locked or compressed files in it. Sermon Studio does not accept these."
    )]
    UnsupportedEntry(String),
    #[error("The model pack is not signed by Sermon Studio, so it cannot be trusted.")]
    NotSigned,
    #[error("The model pack's list of files is not valid.")]
    ManifestInvalid(String),
    #[error("The model pack has a speech model in it that Sermon Studio does not know.")]
    UnknownModel(String),
    #[error("A file in the model pack has been changed. Copy or download the pack again.")]
    FileChanged(String),
    #[error("The model pack is too large.")]
    TooLarge,
    #[error("There is not enough disk space for this model pack.")]
    NotEnoughSpace { needed: u64, available: u64 },
    #[error(
        "A different speech model is already installed. The model files already there were kept."
    )]
    DifferentModelInstalled(String),
    #[error("The model pack could not be read or unpacked. Check the disk, then try again.")]
    Io(#[from] std::io::Error),
}

/// Checks a detached signature. ss-speech may not depend on ss-trust
/// (PLAN section 3.2), so the check is a trait: [`Ed25519Verifier`] here,
/// or ss-trust's own verifier passed in by the app.
pub trait PackVerifier {
    /// Whether `signature` is a valid signature of `message`.
    fn verify(&self, message: &[u8], signature: &[u8]) -> bool;
}

/// Ed25519 verification (`ed25519-dalek`, strict: no malleable or
/// small-order signatures) against a list of public keys.
#[derive(Debug, Clone)]
pub struct Ed25519Verifier {
    keys: Vec<VerifyingKey>,
}

impl Ed25519Verifier {
    /// The verifier for packs from the publisher: [`PUBLISHER_KEYS`].
    pub fn publisher() -> Self {
        let keys = PUBLISHER_KEYS
            .iter()
            .filter_map(|key| match VerifyingKey::from_bytes(key) {
                Ok(key) => Some(key),
                Err(error) => {
                    tracing::error!(%error, "a compiled-in model pack key is not a valid key");
                    None
                }
            })
            .collect();
        Self { keys }
    }

    /// A verifier for these public keys. Returns `None` if one is not a valid
    /// Ed25519 key.
    pub fn new(keys: &[[u8; 32]]) -> Option<Self> {
        let keys = keys
            .iter()
            .map(|key| VerifyingKey::from_bytes(key).ok())
            .collect::<Option<Vec<_>>>()?;
        Some(Self { keys })
    }
}

impl PackVerifier for Ed25519Verifier {
    fn verify(&self, message: &[u8], signature: &[u8]) -> bool {
        let Ok(signature) = Signature::from_slice(signature) else {
            return false;
        };
        self.keys
            .iter()
            .any(|key| key.verify_strict(message, &signature).is_ok())
    }
}

/// One file a pack holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackFile {
    pub pin: &'static PinnedModel,
    pub size: u64,
}

/// What a pack holds, after every check but the file contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackContents {
    /// The speech model.
    pub model: &'static PinnedModel,
    /// Every file, the speech model first.
    pub files: Vec<PackFile>,
}

/// What an install did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub model: &'static PinnedModel,
    /// Where each file of the pack now is.
    pub files: Vec<(&'static PinnedModel, PathBuf)>,
    /// How many files were unpacked; 0 when all were already installed.
    pub unpacked: usize,
}

/// Where an installed model file lives: `<models folder>/<id>/<file name>`.
pub fn installed_path(models_dir: &Path, pin: &PinnedModel) -> PathBuf {
    models_dir.join(pin.id).join(pin.file_name)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    format: String,
    model: String,
    files: BTreeMap<String, RawFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    sha256: String,
    size: u64,
}

/// An open pack whose manifest and signature have been checked.
struct OpenPack {
    archive: ZipArchive<File>,
    contents: PackContents,
    /// Archive index of each file in `contents.files`.
    indices: Vec<usize>,
}

/// Check a pack without unpacking it: names, entry kinds, signature,
/// manifest and pins. Reads only the central directory, `pack.json` and
/// `pack.sig`.
pub fn inspect(pack: &Path, verifier: &dyn PackVerifier) -> Result<PackContents, PackError> {
    open(pack, verifier, models::PINNED).map(|open| open.contents)
}

/// Install a pack into the models folder (see the module notes).
pub fn install(
    pack: &Path,
    models_dir: &Path,
    verifier: &dyn PackVerifier,
) -> Result<Installed, PackError> {
    install_with(pack, models_dir, verifier, models::PINNED, &|path| {
        fs4::available_space(path)
    })
}

fn read_entry(
    archive: &mut ZipArchive<File>,
    index: usize,
    limit: u64,
) -> Result<Vec<u8>, PackError> {
    let mut entry = archive
        .by_index(index)
        .map_err(|e| PackError::Damaged(e.to_string()))?;
    let mut bytes = Vec::new();
    entry
        .by_ref()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| PackError::Damaged(e.to_string()))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(PackError::Damaged(format!(
            "entry {index} is longer than it says"
        )));
    }
    Ok(bytes)
}

fn is_lower_hex_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn open(
    pack: &Path,
    verifier: &dyn PackVerifier,
    pins: &[&'static PinnedModel],
) -> Result<OpenPack, PackError> {
    let file = File::open(pack)?;
    let mut archive = ZipArchive::new(file).map_err(|e| PackError::NotAPack(e.to_string()))?;
    if archive.has_duplicate_names() {
        return Err(PackError::UnexpectedEntries("duplicate names".to_owned()));
    }
    archive
        .validate_header_consistency()
        .map_err(|e| PackError::Damaged(e.to_string()))?;

    // Names and kinds, from the central directory.
    let mut names: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for index in 0..archive.len() {
        let entry = archive
            .by_index_data(index)
            .map_err(|e| PackError::Damaged(e.to_string()))?;
        let name = std::str::from_utf8(entry.name_raw())
            .map_err(|_| PackError::UnexpectedEntries("a name is not valid text".to_owned()))?
            .to_owned();
        // A Unix file type, when there is one, must be a plain file. (Some
        // writers, Python's `writestr` among them, leave the type out.)
        let not_a_file = entry
            .unix_mode()
            .is_some_and(|mode| !matches!(mode & 0o170_000, 0 | 0o100_000));
        if not_a_file || entry.is_symlink() || entry.is_dir() || entry.encrypted() {
            return Err(PackError::UnsupportedEntry(name));
        }
        if entry.compression() != CompressionMethod::Stored {
            return Err(PackError::UnsupportedEntry(format!("{name} is compressed")));
        }
        if names.insert(name.clone(), (index, entry.size())).is_some() {
            return Err(PackError::UnexpectedEntries(format!("{name} twice")));
        }
    }
    if !names.contains_key(SIGNATURE_NAME) && LEGACY_NAMES.iter().any(|n| names.contains_key(*n)) {
        return Err(PackError::LegacyPack);
    }
    let allowed = |name: &str| {
        name == MANIFEST_NAME || name == SIGNATURE_NAME || pins.iter().any(|p| p.file_name == name)
    };
    if let Some(name) = names.keys().find(|name| !allowed(name)) {
        return Err(PackError::UnexpectedEntries(name.clone()));
    }
    // The manifest, the signature, a speech model, and at most one
    // voice-activity model (checked below).
    if !(3..=4).contains(&names.len()) {
        return Err(PackError::UnexpectedEntries(format!(
            "{} entries",
            names.len()
        )));
    }
    let (Some(&(manifest_index, manifest_size)), Some(&(signature_index, signature_size))) =
        (names.get(MANIFEST_NAME), names.get(SIGNATURE_NAME))
    else {
        return Err(PackError::NotSigned);
    };
    if manifest_size > MAX_MANIFEST_BYTES {
        return Err(PackError::ManifestInvalid("too large".to_owned()));
    }
    if signature_size != SIGNATURE_BYTES {
        return Err(PackError::NotSigned);
    }

    // The signature, before anything in the manifest is believed.
    let manifest = read_entry(&mut archive, manifest_index, MAX_MANIFEST_BYTES)?;
    let signature = read_entry(&mut archive, signature_index, SIGNATURE_BYTES)?;
    let mut signed = Vec::with_capacity(SIGNED_PREFIX.len() + manifest.len());
    signed.extend_from_slice(SIGNED_PREFIX);
    signed.extend_from_slice(&manifest);
    if !verifier.verify(&signed, &signature) {
        tracing::warn!(pack = %pack.display(), "model pack signature does not verify");
        return Err(PackError::NotSigned);
    }

    let raw: RawManifest =
        serde_json::from_slice(&manifest).map_err(|e| PackError::ManifestInvalid(e.to_string()))?;
    if raw.format == LEGACY_FORMAT {
        return Err(PackError::LegacyPack);
    }
    if raw.format != PACK_FORMAT {
        return Err(PackError::ManifestInvalid(format!("format {}", raw.format)));
    }
    let model = pins
        .iter()
        .copied()
        .find(|p| p.id == raw.model && p.kind == ModelKind::WhisperGgml)
        .ok_or_else(|| PackError::UnknownModel(raw.model.clone()))?;

    let listed: BTreeSet<&str> = raw.files.keys().map(String::as_str).collect();
    let present: BTreeSet<&str> = names
        .keys()
        .map(String::as_str)
        .filter(|n| *n != MANIFEST_NAME && *n != SIGNATURE_NAME)
        .collect();
    if listed != present {
        return Err(PackError::ManifestInvalid(
            "the file list does not match the archive".to_owned(),
        ));
    }
    if !listed.contains(model.file_name) {
        return Err(PackError::ManifestInvalid(format!(
            "{} is missing",
            model.file_name
        )));
    }

    let mut files = Vec::new();
    let mut indices = Vec::new();
    let mut total: u64 = 0;
    let mut vad_count = 0;
    for (name, record) in &raw.files {
        let pin = pins
            .iter()
            .copied()
            .find(|p| p.file_name == name)
            .ok_or_else(|| PackError::UnexpectedEntries(name.clone()))?;
        match pin.kind {
            ModelKind::WhisperGgml if pin != model => {
                return Err(PackError::UnexpectedEntries(format!(
                    "{name} is a second speech model"
                )));
            }
            ModelKind::VadGgml => vad_count += 1,
            ModelKind::WhisperGgml => {}
        }
        let &(index, entry_size) = names
            .get(name)
            .ok_or_else(|| PackError::ManifestInvalid(name.clone()))?;
        if record.size == 0 || record.size != entry_size {
            return Err(PackError::ManifestInvalid(format!("{name}: size")));
        }
        if !is_lower_hex_sha256(&record.sha256) {
            return Err(PackError::ManifestInvalid(format!("{name}: checksum")));
        }
        if record.size != pin.bytes || record.sha256 != pin.sha256 {
            return Err(PackError::FileChanged(format!(
                "{name} does not match its pin"
            )));
        }
        total = total.saturating_add(record.size);
        let file = PackFile {
            pin,
            size: record.size,
        };
        // The speech model first.
        if pin == model {
            files.insert(0, file);
            indices.insert(0, index);
        } else {
            files.push(file);
            indices.push(index);
        }
    }
    if vad_count > 1 {
        return Err(PackError::UnexpectedEntries(
            "more than one voice-activity model".to_owned(),
        ));
    }
    if total > MAX_PACK_BYTES {
        return Err(PackError::TooLarge);
    }
    Ok(OpenPack {
        archive,
        contents: PackContents { model, files },
        indices,
    })
}

/// A staging folder that is removed when dropped, whatever happened.
struct Staging(PathBuf);

impl Staging {
    fn new(models_dir: &Path) -> Result<Self, PackError> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let name = format!(
            ".model-import-{}-{nanos}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = models_dir.join(name);
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "could not remove a model-pack staging folder");
        }
    }
}

/// Unpack one entry to `target`, checking its size and hash as it is
/// written.
fn unpack(
    archive: &mut ZipArchive<File>,
    index: usize,
    pin: &PinnedModel,
    target: &Path,
) -> Result<(), PackError> {
    let mut entry = archive
        .by_index(index)
        .map_err(|e| PackError::Damaged(e.to_string()))?;
    let mut out = File::options().write(true).create_new(true).open(target)?;
    let mut digest = Sha256::new();
    let mut written: u64 = 0;
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = entry
            .read(&mut buffer)
            .map_err(|e| PackError::Damaged(e.to_string()))?;
        if read == 0 {
            break;
        }
        written = written.saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
        if written > pin.bytes {
            return Err(PackError::FileChanged(format!(
                "{} is longer than it says",
                pin.file_name
            )));
        }
        let piece = buffer.get(..read).unwrap_or_default();
        digest.update(piece);
        out.write_all(piece)?;
    }
    out.sync_all()?;
    let actual = models::hex(&digest.finalize());
    if written != pin.bytes || actual != pin.sha256 {
        tracing::warn!(file = pin.file_name, %actual, "model pack file does not match its pin");
        return Err(PackError::FileChanged(pin.file_name.to_owned()));
    }
    Ok(())
}

type SpaceCheck = dyn Fn(&Path) -> std::io::Result<u64>;

fn install_with(
    pack: &Path,
    models_dir: &Path,
    verifier: &dyn PackVerifier,
    pins: &[&'static PinnedModel],
    available_space: &SpaceCheck,
) -> Result<Installed, PackError> {
    let mut open = open(pack, verifier, pins)?;
    std::fs::create_dir_all(models_dir)?;

    // Files already in place must be the same files; they are left alone.
    let mut to_unpack = Vec::new();
    for (file, &index) in open.contents.files.iter().zip(&open.indices) {
        let folder = models_dir.join(file.pin.id);
        if folder.exists() {
            match models::verify_file(&installed_path(models_dir, file.pin), file.pin) {
                Ok(()) => continue,
                Err(error) => {
                    tracing::warn!(model = file.pin.id, %error, "a different model is installed; keeping it");
                    return Err(PackError::DifferentModelInstalled(file.pin.id.to_owned()));
                }
            }
        }
        to_unpack.push((file.pin, index));
    }

    if !to_unpack.is_empty() {
        let needed: u64 = to_unpack.iter().map(|(pin, _)| pin.bytes).sum::<u64>() + SPARE_BYTES;
        let available = available_space(models_dir)?;
        if available < needed {
            return Err(PackError::NotEnoughSpace { needed, available });
        }
        let staging = Staging::new(models_dir)?;
        for &(pin, index) in &to_unpack {
            let folder = staging.0.join(pin.id);
            std::fs::create_dir(&folder)?;
            unpack(&mut open.archive, index, pin, &folder.join(pin.file_name))?;
        }
        for &(pin, _) in &to_unpack {
            let target = models_dir.join(pin.id);
            if target.exists() {
                return Err(PackError::DifferentModelInstalled(format!(
                    "{} appeared during the import",
                    pin.id
                )));
            }
            std::fs::rename(staging.0.join(pin.id), &target)?;
            tracing::info!(model = pin.id, "model installed from a pack");
        }
    }

    Ok(Installed {
        model: open.contents.model,
        files: open
            .contents
            .files
            .iter()
            .map(|f| (f.pin, installed_path(models_dir, f.pin)))
            .collect(),
        unpacked: to_unpack.len(),
    })
}

#[cfg(test)]
#[path = "pack_tests.rs"]
mod tests;
