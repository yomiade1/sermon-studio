//! Settings the interface reads and changes. For now, appearance only.
//!
//! Each value is kept under the key and in the form 1.1.1 uses in
//! `settings.json` (`core/settings.py`), so the library's settings still
//! export to a file 1.1.1 can read.

use serde::{Deserialize, Serialize};
use ss_core::json::Value;
use ss_store::{Change, Reader};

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

/// Every setting the interface uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub appearance: Appearance,
}

const THEME: &str = "theme";
const FONT_SIZE: &str = "font_size_pt";
const HIGH_CONTRAST: &str = "high_contrast";
const REDUCED_MOTION: &str = "reduced_motion";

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
    Ok(Settings {
        appearance: Appearance {
            theme: Theme::from_legacy(reader.setting(THEME)?.as_ref()),
            text_size: TextSize::from_legacy(reader.setting(FONT_SIZE)?.as_ref()),
            higher_contrast: flag(HIGH_CONTRAST)?,
            reduced_motion: flag(REDUCED_MOTION)?,
        },
    })
}

/// The store changes that save `settings`, one row per setting.
#[must_use]
pub fn changes(settings: &Settings) -> Vec<Change> {
    let a = settings.appearance;
    [
        (THEME, Value::from(a.theme.legacy())),
        (FONT_SIZE, Value::from(a.text_size.legacy())),
        (HIGH_CONTRAST, Value::from(a.higher_contrast)),
        (REDUCED_MOTION, Value::from(a.reduced_motion)),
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
}
