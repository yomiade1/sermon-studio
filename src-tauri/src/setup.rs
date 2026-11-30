//! What Settings shows about this computer: the audio and video tool
//! (FFmpeg), the speech model and the processor, and the two things a
//! person can do about them there: check the files now, and import a model
//! pack.
//!
//! **Opening Settings does no hashing.** [`setup_status`] only looks: is
//! each file there, with the size its pin gives? Hashing FFmpeg (about
//! 140 MB) and the speech model (264 MB) takes seconds, so it happens only
//! when the person asks ([`setup_check`]) or before each use, as it always
//! does (ss-media and ss-speech hash before every run and load). A check
//! that passed is remembered for the session while the files keep their
//! size and time, so Settings then says "checked".
//!
//! 1.1.1 checked the model's files each time its setup dialog opened, and
//! searched for FFmpeg and offered to install it. Here FFmpeg is the copy
//! installed with the app, and nothing else (PLAN section 5, item 3).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use ss_media::Ffmpeg;
use ss_speech::models::{SMALL_Q8_0, read_verified};
use ss_speech::pack::{Ed25519Verifier, install, installed_path};
use tauri::State;

use crate::dialogs::{Ask, Chooser};
use crate::library::LibraryError;

/// How ready one part is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Readiness {
    /// There, and its files were checked this session and are unchanged.
    Checked,
    /// There, with the right sizes. It is checked before each use.
    Found,
    /// Not there.
    Missing,
    /// There, but not the files Sermon Studio trusts.
    Changed,
    /// This computer cannot use it.
    NotSupported,
}

/// One part, and what to say about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PartStatus {
    pub readiness: Readiness,
    /// In words for a volunteer.
    pub words: String,
}

impl PartStatus {
    fn new(readiness: Readiness, words: &str) -> Self {
        Self {
            readiness,
            words: words.to_owned(),
        }
    }
}

/// What Settings shows about this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SetupStatus {
    /// The audio and video tool (FFmpeg).
    pub ffmpeg: PartStatus,
    /// The speech recognition model.
    pub model: PartStatus,
    /// Whether the processor can run the speech engine (it needs AVX2).
    pub processor: PartStatus,
    /// The most threads recognition uses here: one fewer than the computer
    /// has.
    pub most_threads: u32,
    /// Where new recordings' folders go when the settings name no folder.
    pub usual_output_folder: String,
}

/// What importing a model pack did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PackOutcome {
    pub installed: bool,
    /// In words for a volunteer.
    pub message: String,
}

/// How hard to look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Is it there, with the right sizes? Reads no file.
    Glance,
    /// Hash every file against its pin.
    Check,
}

/// Looks at FFmpeg and the speech model. The app uses [`Bundled`]; it
/// counts its hashing, so a test can show that opening Settings does none.
pub trait SetupProbe: Send + Sync {
    fn ffmpeg(&self, look: Look) -> PartStatus;
    fn model(&self, look: Look) -> PartStatus;
}

const FFMPEG_CHECKED: &str = "The audio and video tool is installed, and its files are unchanged.";
const FFMPEG_FOUND: &str =
    "The audio and video tool is installed. It is checked each time it is used.";
const FFMPEG_MISSING: &str =
    "The audio and video tool is missing. Install Sermon Studio again to put it back.";
const FFMPEG_CHANGED: &str = "The audio and video tool has been changed, so Sermon Studio will not use it. Install Sermon Studio again.";
const FFMPEG_NONE: &str = "Sermon Studio has no audio and video tool for this kind of computer.";
const MODEL_CHECKED: &str = "The speech model is installed, and its files are unchanged.";
const MODEL_FOUND: &str = "The speech model is installed. It is checked each time it is used.";
const MODEL_MISSING: &str = "The speech model is not installed yet. Import a model pack to add it.";
const MODEL_CHANGED: &str =
    "The speech model's files have changed, so it will not be used. Import the model pack again.";
const PROCESSOR_OK: &str = "This computer's processor can run the speech engine.";
const PROCESSOR_OLD: &str = "This computer's processor is too old for the speech engine. You can still open, check and publish sermons, but not recognise new ones.";

/// A file's size and time, to tell whether it changed since it was checked.
type Identity = (u64, Option<SystemTime>);

fn identity(path: &Path) -> Option<Identity> {
    let meta = std::fs::metadata(path).ok()?;
    meta.is_file().then(|| (meta.len(), meta.modified().ok()))
}

/// FFmpeg beside the app and the speech model in the models folder.
#[derive(Debug)]
pub struct Bundled {
    models: PathBuf,
    /// The FFmpeg folder; `None` for the one beside the app.
    ffmpeg: Option<PathBuf>,
    /// The files as they were when a check passed.
    ffmpeg_checked: Mutex<Option<Vec<Option<Identity>>>>,
    model_checked: Mutex<Option<Identity>>,
    hashes: AtomicUsize,
}

impl Bundled {
    #[must_use]
    pub fn new(models: PathBuf, ffmpeg: Option<PathBuf>) -> Self {
        Self {
            models,
            ffmpeg,
            ffmpeg_checked: Mutex::new(None),
            model_checked: Mutex::new(None),
            hashes: AtomicUsize::new(0),
        }
    }

    /// How many times a check has hashed files.
    pub fn hashes(&self) -> usize {
        self.hashes.load(Ordering::SeqCst)
    }

    fn bundle(&self) -> Result<Ffmpeg, ss_media::MediaError> {
        match &self.ffmpeg {
            Some(folder) => Ffmpeg::in_folder(folder.clone()),
            None => Ffmpeg::beside_app(),
        }
    }

    fn model_path(&self) -> PathBuf {
        installed_path(&self.models, &SMALL_Q8_0)
    }

    /// The speech model passed its check just now (a pack was installed).
    pub fn model_now_checked(&self) {
        *self
            .model_checked
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = identity(&self.model_path());
    }
}

impl SetupProbe for Bundled {
    fn ffmpeg(&self, look: Look) -> PartStatus {
        use ss_media::MediaError;
        let bundle = match self.bundle() {
            Ok(bundle) => bundle,
            Err(MediaError::NoBundleForPlatform) => {
                return PartStatus::new(Readiness::NotSupported, FFMPEG_NONE);
            }
            Err(_) => return PartStatus::new(Readiness::Missing, FFMPEG_MISSING),
        };
        let files: Vec<_> = bundle.pins().files().collect();
        let now: Vec<Option<Identity>> = files
            .iter()
            .map(|f| identity(&bundle.folder().join(f.name)))
            .collect();
        let wrong_size = files.iter().zip(&now).any(
            |(pin, id)| matches!((pin.bytes, id), (Some(want), Some((len, _))) if want != *len),
        );
        if wrong_size {
            return PartStatus::new(Readiness::Changed, FFMPEG_CHANGED);
        }
        let mut checked = self
            .ffmpeg_checked
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match look {
            Look::Glance if checked.as_ref() == Some(&now) => {
                PartStatus::new(Readiness::Checked, FFMPEG_CHECKED)
            }
            Look::Glance => PartStatus::new(Readiness::Found, FFMPEG_FOUND),
            Look::Check => {
                self.hashes.fetch_add(1, Ordering::SeqCst);
                match bundle.check() {
                    Ok(()) => {
                        *checked = Some(now);
                        PartStatus::new(Readiness::Checked, FFMPEG_CHECKED)
                    }
                    Err(MediaError::FfmpegMissing { .. }) => {
                        *checked = None;
                        PartStatus::new(Readiness::Missing, FFMPEG_MISSING)
                    }
                    Err(error) => {
                        tracing::warn!(%error, "the audio and video tool did not pass its check");
                        *checked = None;
                        PartStatus::new(Readiness::Changed, FFMPEG_CHANGED)
                    }
                }
            }
        }
    }

    fn model(&self, look: Look) -> PartStatus {
        let path = self.model_path();
        let Some(now) = identity(&path) else {
            return PartStatus::new(Readiness::Missing, MODEL_MISSING);
        };
        if now.0 != SMALL_Q8_0.bytes {
            return PartStatus::new(Readiness::Changed, MODEL_CHANGED);
        }
        let mut checked = self
            .model_checked
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match look {
            Look::Glance if *checked == Some(now) => {
                PartStatus::new(Readiness::Checked, MODEL_CHECKED)
            }
            Look::Glance => PartStatus::new(Readiness::Found, MODEL_FOUND),
            Look::Check => {
                self.hashes.fetch_add(1, Ordering::SeqCst);
                match read_verified(&path, &SMALL_Q8_0) {
                    Ok(_) => {
                        *checked = Some(now);
                        PartStatus::new(Readiness::Checked, MODEL_CHECKED)
                    }
                    Err(ss_speech::SpeechError::ModelMissing) => {
                        *checked = None;
                        PartStatus::new(Readiness::Missing, MODEL_MISSING)
                    }
                    Err(error) => {
                        tracing::warn!(%error, "the speech model did not pass its check");
                        *checked = None;
                        PartStatus::new(Readiness::Changed, MODEL_CHANGED)
                    }
                }
            }
        }
    }
}

/// Whether this processor has what the portable speech engine is built
/// for: x86-64 with AVX2 and the rest of ggml's baseline (owner,
/// 2026-11-29).
#[must_use]
pub fn processor_supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("sse4.2")
            && std::arch::is_x86_feature_detected!("avx")
            && std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("fma")
            && std::arch::is_x86_feature_detected!("f16c")
            && std::arch::is_x86_feature_detected!("bmi2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// The setup checks the app uses, and where packs are installed.
pub struct Setup {
    probe: RwLock<Arc<dyn SetupProbe>>,
    bundled: Arc<Bundled>,
    models: PathBuf,
    usual_output: PathBuf,
}

impl std::fmt::Debug for Setup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Setup").finish_non_exhaustive()
    }
}

impl Setup {
    /// FFmpeg beside the app (or in `ffmpeg`), the speech model in
    /// `models`, and new folders in `usual_output` unless the settings say.
    #[must_use]
    pub fn new(models: PathBuf, ffmpeg: Option<PathBuf>, usual_output: PathBuf) -> Self {
        let bundled = Arc::new(Bundled::new(models.clone(), ffmpeg));
        Self {
            probe: RwLock::new(bundled.clone()),
            bundled,
            models,
            usual_output,
        }
    }

    /// The real checks, for their hashing count.
    #[must_use]
    pub fn bundled(&self) -> Arc<Bundled> {
        self.bundled.clone()
    }

    /// Look with `probe` from now on (tests).
    pub fn set_probe(&self, probe: Arc<dyn SetupProbe>) {
        *self.probe.write().unwrap_or_else(PoisonError::into_inner) = probe;
    }

    pub(crate) fn probe(&self) -> Arc<dyn SetupProbe> {
        self.probe
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The usual output folder.
    #[must_use]
    pub fn usual_output(&self) -> &Path {
        &self.usual_output
    }

    async fn status(&self, look: Look) -> Result<SetupStatus, LibraryError> {
        let probe = self.probe();
        let usual = self.usual_output.to_string_lossy().into_owned();
        tauri::async_runtime::spawn_blocking(move || status(probe.as_ref(), look, usual))
            .await
            .map_err(|error| {
                tracing::error!(%error, "the setup check stopped");
                LibraryError::Unavailable {
                    message: "Sermon Studio could not check its files. Try again.".into(),
                }
            })
    }
}

fn status(probe: &dyn SetupProbe, look: Look, usual_output_folder: String) -> SetupStatus {
    let processor = if processor_supported() {
        PartStatus::new(Readiness::Checked, PROCESSOR_OK)
    } else {
        PartStatus::new(Readiness::NotSupported, PROCESSOR_OLD)
    };
    SetupStatus {
        ffmpeg: probe.ffmpeg(look),
        model: probe.model(look),
        processor,
        most_threads: u32::try_from(ss_speech::threads::max_threads()).unwrap_or(u32::MAX),
        usual_output_folder,
    }
}

/// What Settings shows about FFmpeg, the speech model and the processor.
/// Only looks; hashes nothing.
///
/// # Errors
///
/// [`LibraryError`] if the look stopped.
#[tauri::command]
#[specta::specta]
pub async fn setup_status(setup: State<'_, Setup>) -> Result<SetupStatus, LibraryError> {
    setup.status(Look::Glance).await
}

/// Checks FFmpeg's and the speech model's files against their pins now
/// (Check the files). Takes a few seconds.
///
/// # Errors
///
/// [`LibraryError`] if the check stopped.
#[tauri::command]
#[specta::specta]
pub async fn setup_check(setup: State<'_, Setup>) -> Result<SetupStatus, LibraryError> {
    setup.status(Look::Check).await
}

/// Asks for a model pack and installs it: a pack must be signed by the
/// Sermon Studio publisher and hold only pinned model files. Until the
/// publisher key exists (Phase 4) every pack is refused as unsigned.
/// `None` when the person cancelled.
///
/// # Errors
///
/// [`LibraryError`] if the install stopped.
#[tauri::command]
#[specta::specta]
pub async fn model_import_pack(
    setup: State<'_, Setup>,
    chooser: State<'_, Chooser>,
) -> Result<Option<PackOutcome>, LibraryError> {
    let Some(pack) = chooser.ask(Ask::ModelPack).await else {
        return Ok(None);
    };
    let models = setup.models.clone();
    let bundled = setup.bundled();
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        match install(&pack, &models, &Ed25519Verifier::publisher()) {
            Ok(installed) => {
                tracing::info!(model = installed.model.id, "a model pack was imported");
                bundled.model_now_checked();
                PackOutcome {
                    installed: true,
                    message: "The speech model is installed and checked.".into(),
                }
            }
            Err(error) => {
                tracing::info!(?error, "a model pack was refused");
                PackOutcome {
                    installed: false,
                    message: error.to_string(),
                }
            }
        }
    })
    .await
    .map_err(|error| {
        tracing::error!(%error, "the model pack import stopped");
        LibraryError::Unavailable {
            message: "The model pack could not be imported. Try again.".into(),
        }
    })?;
    Ok(Some(outcome))
}

/// Asks for a folder to put new recordings' folders in. Gives the folder to
/// show in Settings, which saves it with the rest; `None` when the person
/// cancelled.
#[tauri::command]
#[specta::specta]
pub async fn settings_choose_output(
    chooser: State<'_, Chooser>,
) -> Result<Option<String>, LibraryError> {
    Ok(chooser
        .ask(Ask::OutputFolder)
        .await
        .map(|folder| folder.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sparse(path: &Path, len: u64) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(path).unwrap().set_len(len).unwrap();
    }

    #[test]
    fn a_glance_reads_no_file_and_a_check_hashes() {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path().join("models");
        let probe = Bundled::new(models.clone(), Some(dir.path().join("no-ffmpeg")));
        assert_eq!(probe.model(Look::Glance).readiness, Readiness::Missing);
        assert_eq!(probe.ffmpeg(Look::Glance).readiness, Readiness::Missing);

        // The right size, but not the model: a glance cannot tell.
        let model = installed_path(&models, &SMALL_Q8_0);
        sparse(&model, SMALL_Q8_0.bytes);
        assert_eq!(probe.model(Look::Glance).readiness, Readiness::Found);
        assert_eq!(probe.hashes(), 0);
        assert_eq!(probe.model(Look::Check).readiness, Readiness::Changed);
        assert_eq!(probe.hashes(), 1);
        // Still not trusted on the next glance.
        assert_eq!(probe.model(Look::Glance).readiness, Readiness::Found);

        // The wrong size is caught without reading it.
        sparse(&model, 10);
        assert_eq!(probe.model(Look::Glance).readiness, Readiness::Changed);
        assert_eq!(probe.hashes(), 1);
    }
}
