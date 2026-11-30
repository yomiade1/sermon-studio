//! Settings the interface reads and changes: appearance, recognition and
//! where files go.
//!
//! Each value is kept one row per key, under the key and in the form 1.1.1
//! uses in `settings.json` (`core/settings.py`) where 1.1.1 had it, so the
//! library's settings still export to a file 1.1.1 can read:
//!
//! | Setting | Key | Form |
//! | --- | --- | --- |
//! | Theme | `theme` | `system`, `light` or `dark` |
//! | Text size | `font_size_pt` | 11, 12 or 14 |
//! | Higher contrast | `high_contrast` | true or false |
//! | Reduce motion | `reduced_motion` | true or false |
//! | Speed | `beam_size` | 1, 5 or 8 (1.1.1 always used 5) |
//! | Threads | `cpu_threads` | 0 for as many as suit, as 1.1.1 |
//! | Output folder | `output_dir` | a folder, or empty for the usual one |
//! | Device | `speech_device` | `auto`, `cpu` or `gpu` (new) |
//!
//! 1.1.1's `device` and `compute_type` described its old engine; they are
//! left as they are and not read.

use std::path::Path;
use std::sync::{Arc, PoisonError, RwLock};

use serde::{Deserialize, Serialize};
use ss_core::json::Value;
use ss_pipeline::queue::recording::{OUTPUT_SETTING, SPEED_SETTING, Speed as KeptSpeed};
use ss_store::{Change, Reader};

use crate::import::Speed;

/// Light or dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    /// The same as Windows.
    #[default]
    Auto,
    Light,
    Dark,
}

/// How big the words are, on top of the Windows text size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TextSize {
    /// 100%.
    #[default]
    Standard,
    /// 115%.
    Large,
    /// 130%.
    ExtraLarge,
}

/// How the app looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Appearance {
    pub theme: Theme,
    pub text_size: TextSize,
    /// Darker secondary text and stronger borders.
    pub higher_contrast: bool,
    /// No movement on screen.
    pub reduced_motion: bool,
}

/// Where recognition runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DeviceChoice {
    /// The graphics card when one can be used, else the processor.
    #[default]
    Auto,
    /// The processor only.
    Processor,
    /// The graphics card. The speech engine still falls back to the
    /// processor when the card cannot be used, so recognition never fails
    /// for want of one.
    GraphicsCard,
}

impl DeviceChoice {
    fn legacy(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Processor => "cpu",
            Self::GraphicsCard => "gpu",
        }
    }

    fn from_legacy(value: Option<&Value>) -> Self {
        match value.and_then(Value::as_str) {
            Some("cpu") => Self::Processor,
            Some("gpu") => Self::GraphicsCard,
            _ => Self::Auto,
        }
    }
}

/// How recordings are recognised, unless a recording was given its own
/// speed when it was imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RecognitionSettings {
    pub speed: Speed,
    pub device: DeviceChoice,
    /// Processor threads; 0 for as many as suit this computer (one fewer
    /// than it has). More than that is held to it when recognition starts.
    pub threads: u32,
}

/// Where files go.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileSettings {
    /// The folder each new recording's folder is made in. Empty for the
    /// usual one (`Documents\SermonStudio\output`).
    pub output_folder: String,
}

/// Every setting the interface uses.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub appearance: Appearance,
    pub recognition: RecognitionSettings,
    pub files: FileSettings,
}

const THEME: &str = "theme";
const FONT_SIZE: &str = "font_size_pt";
const HIGH_CONTRAST: &str = "high_contrast";
const REDUCED_MOTION: &str = "reduced_motion";
const THREADS: &str = "cpu_threads";
const DEVICE: &str = "speech_device";

/// Most threads a person may ask for.
pub const MAX_THREADS: u32 = 256;

/// Why settings were not saved. The words are for a volunteer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    #[error("Choose a whole folder, such as one in Documents, for your files.")]
    NotAFolder,
    #[error("Choose a number of threads from the list.")]
    Threads,
}

impl Theme {
    fn legacy(self) -> &'static str {
        match self {
            Self::Auto => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn from_legacy(value: Option<&Value>) -> Self {
        match value.and_then(Value::as_str) {
            Some("light") => Self::Light,
            Some("dark") => Self::Dark,
            _ => Self::Auto,
        }
    }
}

impl TextSize {
    /// The point size 1.1.1 saves for each choice (`ui/setup_dialog.py`).
    fn legacy(self) -> i64 {
        match self {
            Self::Standard => 11,
            Self::Large => 12,
            Self::ExtraLarge => 14,
        }
    }

    /// As 1.1.1 reads the point size back: 14 and up is extra large, 12 and
    /// up is large.
    fn from_legacy(value: Option<&Value>) -> Self {
        match value.and_then(Value::as_f64) {
            Some(pt) if pt >= 14.0 => Self::ExtraLarge,
            Some(pt) if pt >= 12.0 => Self::Large,
            _ => Self::Standard,
        }
    }
}

impl Speed {
    fn kept(self) -> KeptSpeed {
        match self {
            Self::Faster => KeptSpeed::Faster,
            Self::Balanced => KeptSpeed::Balanced,
            Self::MostAccurate => KeptSpeed::MostAccurate,
        }
    }

    fn from_kept(speed: KeptSpeed) -> Self {
        match speed {
            KeptSpeed::Faster => Self::Faster,
            KeptSpeed::Balanced => Self::Balanced,
            KeptSpeed::MostAccurate => Self::MostAccurate,
        }
    }
}

/// The recognition settings the speech engine reads each time a recording
/// is recognised, so a change applies from the next recording without a
/// restart. Cheap to clone; clones share the settings.
#[derive(Debug, Clone, Default)]
pub struct SpeechPrefs(Arc<RwLock<RecognitionSettings>>);

impl SpeechPrefs {
    /// Use `settings` from the next recording on.
    pub fn set(&self, settings: RecognitionSettings) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = settings;
    }

    #[must_use]
    pub fn get(&self) -> RecognitionSettings {
        *self.0.read().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the speech engine is loaded with for `settings`: where to run, and
/// how many processor threads (at most one fewer than the computer has).
#[must_use]
pub fn engine_choice(settings: RecognitionSettings) -> (ss_speech::DevicePreference, usize) {
    let device = match settings.device {
        DeviceChoice::Processor => ss_speech::DevicePreference::Cpu,
        // The engine tries the graphics card first and falls back.
        DeviceChoice::Auto | DeviceChoice::GraphicsCard => ss_speech::DevicePreference::Auto,
    };
    let threads = match usize::try_from(settings.threads) {
        Ok(0) | Err(_) => ss_speech::threads::max_threads(),
        Ok(n) => ss_speech::threads::cap_threads(n),
    };
    (device, threads)
}

/// Reads the settings, with the 1.1.1 defaults for anything not saved.
///
/// # Errors
///
/// Store errors.
pub fn read(reader: &Reader) -> Result<Settings, ss_store::StoreError> {
    let flag = |key: &str| -> Result<bool, ss_store::StoreError> {
        Ok(reader
            .setting(key)?
            .as_ref()
            .and_then(Value::as_bool)
            .unwrap_or(false))
    };
    let number = |key: &str| -> Result<Option<i64>, ss_store::StoreError> {
        Ok(reader.setting(key)?.as_ref().and_then(Value::as_i64))
    };
    let output_folder = reader
        .setting(OUTPUT_SETTING)?
        .as_ref()
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();
    Ok(Settings {
        appearance: Appearance {
            theme: Theme::from_legacy(reader.setting(THEME)?.as_ref()),
            text_size: TextSize::from_legacy(reader.setting(FONT_SIZE)?.as_ref()),
            higher_contrast: flag(HIGH_CONTRAST)?,
            reduced_motion: flag(REDUCED_MOTION)?,
        },
        recognition: RecognitionSettings {
            speed: Speed::from_kept(KeptSpeed::from_beam_size(number(SPEED_SETTING)?)),
            device: DeviceChoice::from_legacy(reader.setting(DEVICE)?.as_ref()),
            threads: number(THREADS)?
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n <= MAX_THREADS)
                .unwrap_or(0),
        },
        files: FileSettings { output_folder },
    })
}

/// Checks `settings` before they are saved.
///
/// # Errors
///
/// [`SettingsError`] for an output folder that is not a whole folder path,
/// or too many threads.
pub fn check(settings: &Settings) -> Result<(), SettingsError> {
    let folder = settings.files.output_folder.trim();
    if !folder.is_empty() && !Path::new(folder).is_absolute() {
        return Err(SettingsError::NotAFolder);
    }
    if settings.recognition.threads > MAX_THREADS {
        return Err(SettingsError::Threads);
    }
    Ok(())
}

/// The store changes that save `settings`, one row per setting.
#[must_use]
pub fn changes(settings: &Settings) -> Vec<Change> {
    let a = settings.appearance;
    let r = settings.recognition;
    [
        (THEME, Value::from(a.theme.legacy())),
        (FONT_SIZE, Value::from(a.text_size.legacy())),
        (HIGH_CONTRAST, Value::from(a.higher_contrast)),
        (REDUCED_MOTION, Value::from(a.reduced_motion)),
        (
            SPEED_SETTING,
            Value::from(i64::from(r.speed.kept().beam_size())),
        ),
        (DEVICE, Value::from(r.device.legacy())),
        (THREADS, Value::from(i64::from(r.threads))),
        (
            OUTPUT_SETTING,
            Value::from(settings.files.output_folder.trim()),
        ),
    ]
    .into_iter()
    .map(|(key, value)| Change::SetSetting {
        key: key.to_owned(),
        value,
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_text_sizes_read_as_1_1_1_reads_them() {
        let pt = |n: i64| Value::from(n);
        assert_eq!(TextSize::from_legacy(None), TextSize::Standard);
        assert_eq!(TextSize::from_legacy(Some(&pt(11))), TextSize::Standard);
        assert_eq!(TextSize::from_legacy(Some(&pt(13))), TextSize::Large);
        assert_eq!(TextSize::from_legacy(Some(&pt(16))), TextSize::ExtraLarge);
        for size in [TextSize::Standard, TextSize::Large, TextSize::ExtraLarge] {
            assert_eq!(TextSize::from_legacy(Some(&pt(size.legacy()))), size);
        }
    }

    #[test]
    fn legacy_themes_read_back() {
        for theme in [Theme::Auto, Theme::Light, Theme::Dark] {
            assert_eq!(
                Theme::from_legacy(Some(&Value::from(theme.legacy()))),
                theme
            );
        }
        assert_eq!(
            Theme::from_legacy(Some(&Value::from("purple"))),
            Theme::Auto
        );
    }

    #[test]
    fn devices_read_back_and_unknown_is_auto() {
        for device in [
            DeviceChoice::Auto,
            DeviceChoice::Processor,
            DeviceChoice::GraphicsCard,
        ] {
            assert_eq!(
                DeviceChoice::from_legacy(Some(&Value::from(device.legacy()))),
                device
            );
        }
        assert_eq!(
            DeviceChoice::from_legacy(Some(&Value::from("cuda"))),
            DeviceChoice::Auto
        );
    }

    #[test]
    fn a_folder_must_be_whole_and_threads_in_range() {
        let mut settings = Settings::default();
        assert_eq!(check(&settings), Ok(()));
        settings.files.output_folder = "output".into();
        assert_eq!(check(&settings), Err(SettingsError::NotAFolder));
        settings.files.output_folder = std::env::temp_dir().to_string_lossy().into_owned();
        assert_eq!(check(&settings), Ok(()));
        settings.recognition.threads = MAX_THREADS + 1;
        assert_eq!(check(&settings), Err(SettingsError::Threads));
    }

    #[test]
    fn the_engine_gets_the_device_and_at_most_the_threads_that_suit() {
        let most = ss_speech::threads::max_threads();
        let choice = |device, threads| {
            engine_choice(RecognitionSettings {
                speed: Speed::Balanced,
                device,
                threads,
            })
        };
        assert_eq!(
            choice(DeviceChoice::Auto, 0),
            (ss_speech::DevicePreference::Auto, most)
        );
        assert_eq!(
            choice(DeviceChoice::Processor, 1),
            (ss_speech::DevicePreference::Cpu, 1)
        );
        assert_eq!(
            choice(DeviceChoice::GraphicsCard, MAX_THREADS).1,
            most,
            "held to what suits the computer"
        );
        let prefs = SpeechPrefs::default();
        let shared = prefs.clone();
        prefs.set(RecognitionSettings {
            speed: Speed::Faster,
            device: DeviceChoice::Processor,
            threads: 2,
        });
        assert_eq!(shared.get().threads, 2);
    }

    /// A 1.1.1 library's settings, as its `settings.json` had them, read
    /// as the same choices.
    #[test]
    fn a_1_1_1_library_reads_as_balanced_on_every_thread() {
        let dir = tempfile::tempdir().unwrap();
        let store = ss_store::Store::open(&dir.path().join("s.sqlite3")).unwrap();
        let set = |key: &str, value: Value| Change::SetSetting {
            key: key.into(),
            value,
        };
        store
            .apply(
                vec![
                    set("beam_size", Value::from(5_i64)),
                    set("cpu_threads", Value::from(0_i64)),
                    set("device", Value::from("cpu")),
                    set("output_dir", Value::from("  ")),
                ],
                ss_store::Durability::Normal,
            )
            .unwrap();
        let settings = read(&store.reader().unwrap()).unwrap();
        assert_eq!(settings.recognition, RecognitionSettings::default());
        assert_eq!(settings.files, FileSettings::default());
    }
}
