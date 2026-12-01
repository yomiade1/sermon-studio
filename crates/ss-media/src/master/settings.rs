//! What a person chooses under "Improve the sound", and the new podcast MP3's
//! settings.

use serde::{Deserialize, Serialize};

use super::SoundError;

/// The `mastering` choices of a publication, with 1.1.1's keys and checks
/// (`core/mastering.py` `validate_settings`, defaults from
/// `core/publication.py` `default_options`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SoundSettings {
    /// Improve the sound. Off: `sermon.wav` is the plain cut.
    pub enabled: bool,
    /// Loudness to level to, in LUFS: -30 to -10.
    pub target_lufs: f64,
    /// True-peak ceiling, in dBTP: -9 to -1.
    pub peak_dbtp: f64,
    /// Reduce steady background noise.
    pub noise_reduction: bool,
    /// Even out loud and quiet speech.
    pub balance: bool,
    /// 44100 or 48000.
    pub sample_rate: u32,
    /// 1 (mono) or 2 (stereo).
    pub channels: u8,
}

impl Default for SoundSettings {
    /// 1.1.1's defaults: off, -18 LUFS, -2 dBTP, 48 kHz stereo.
    fn default() -> Self {
        Self {
            enabled: false,
            target_lufs: -18.0,
            peak_dbtp: -2.0,
            noise_reduction: false,
            balance: false,
            sample_rate: 48_000,
            channels: 2,
        }
    }
}

impl SoundSettings {
    /// 1.1.1's checks, in its order.
    ///
    /// # Errors
    ///
    /// [`SoundError::Settings`] naming what is out of range.
    pub fn validate(&self) -> Result<(), SoundError> {
        check_level(self.target_lufs, -30.0, -10.0, SettingProblem::Loudness)?;
        check_level(self.peak_dbtp, -9.0, -1.0, SettingProblem::Peak)?;
        check_format(self.sample_rate, self.channels)
    }
}

/// The new `sermon.mp3`: the sermon levelled to podcast loudness.
///
/// The defaults follow the common podcast delivery advice: -16 LUFS
/// integrated with peaks at or below -1 dBTP, so lossy encoding has room;
/// 44.1 kHz, which every podcast player takes; mono at 96 kbit/s constant
/// bit rate, plenty for one voice.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PodcastSettings {
    /// Loudness to level to, in LUFS: -30 to -10.
    pub target_lufs: f64,
    /// True-peak ceiling before encoding, in dBTP: -9 to -1.
    pub peak_dbtp: f64,
    /// 44100 or 48000.
    pub sample_rate: u32,
    /// 1 (mono) or 2 (stereo).
    pub channels: u8,
    /// Constant bit rate, in kbit/s: 32 to 320.
    pub bitrate_kbps: u32,
    /// The FFmpeg MP3 encoder. A compile-time name, never one from a file or
    /// a person, so it cannot carry other FFmpeg options.
    pub encoder: &'static str,
}

/// The MP3 encoder in the bundled FFmpeg builds (LAME, which is LGPL).
pub const MP3_ENCODER: &str = "libmp3lame";

impl Default for PodcastSettings {
    fn default() -> Self {
        Self {
            target_lufs: -16.0,
            peak_dbtp: -1.0,
            sample_rate: 44_100,
            channels: 1,
            bitrate_kbps: 96,
            encoder: MP3_ENCODER,
        }
    }
}

impl PodcastSettings {
    /// # Errors
    ///
    /// [`SoundError::Settings`] naming what is out of range.
    pub fn validate(&self) -> Result<(), SoundError> {
        check_level(self.target_lufs, -30.0, -10.0, SettingProblem::Loudness)?;
        check_level(self.peak_dbtp, -9.0, -1.0, SettingProblem::Peak)?;
        check_format(self.sample_rate, self.channels)?;
        if !(32..=320).contains(&self.bitrate_kbps) {
            return Err(SoundError::Settings(SettingProblem::Bitrate));
        }
        let encoder_ok = !self.encoder.is_empty()
            && self
                .encoder
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !encoder_ok {
            return Err(SoundError::Settings(SettingProblem::Encoder));
        }
        Ok(())
    }
}

/// Which setting is out of range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingProblem {
    Loudness,
    Peak,
    Format,
    Bitrate,
    Encoder,
}

impl std::fmt::Display for SettingProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Loudness => "Choose a loudness from -30 to -10 LUFS.",
            Self::Peak => "Choose a peak limit from -9 to -1 dBTP.",
            Self::Format => "Choose 44.1 or 48 kHz, and mono or stereo.",
            Self::Bitrate => "Choose an MP3 quality from 32 to 320 kbit/s.",
            Self::Encoder => "The MP3 encoder name is not valid.",
        })
    }
}

fn check_level(value: f64, low: f64, high: f64, problem: SettingProblem) -> Result<(), SoundError> {
    if value.is_finite() && (low..=high).contains(&value) {
        Ok(())
    } else {
        Err(SoundError::Settings(problem))
    }
}

fn check_format(sample_rate: u32, channels: u8) -> Result<(), SoundError> {
    if matches!(sample_rate, 44_100 | 48_000) && matches!(channels, 1 | 2) {
        Ok(())
    } else {
        Err(SoundError::Settings(SettingProblem::Format))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_legacy_keys_and_defaults_round_trip() {
        let json = r#"{"enabled": true, "target_lufs": -18.0, "peak_dbtp": -2.0,
            "noise_reduction": false, "balance": false, "sample_rate": 44100, "channels": 1}"#;
        let s: SoundSettings = serde_json::from_str(json).unwrap();
        assert!(s.enabled);
        assert_eq!((s.sample_rate, s.channels), (44_100, 1));
        s.validate().unwrap();
        assert_eq!(
            serde_json::to_string(&SoundSettings::default()).unwrap(),
            r#"{"enabled":false,"target_lufs":-18.0,"peak_dbtp":-2.0,"noise_reduction":false,"balance":false,"sample_rate":48000,"channels":2}"#
        );
    }

    #[test]
    fn out_of_range_choices_are_refused() {
        let ok = SoundSettings::default();
        for bad in [
            SoundSettings {
                target_lufs: -31.0,
                ..ok
            },
            SoundSettings {
                target_lufs: -9.0,
                ..ok
            },
            SoundSettings {
                target_lufs: f64::NAN,
                ..ok
            },
            SoundSettings {
                peak_dbtp: -0.5,
                ..ok
            },
            SoundSettings {
                peak_dbtp: -9.5,
                ..ok
            },
            SoundSettings {
                sample_rate: 22_050,
                ..ok
            },
            SoundSettings { channels: 6, ..ok },
        ] {
            assert!(
                matches!(bad.validate(), Err(SoundError::Settings(_))),
                "{bad:?}"
            );
        }
        // The edges are allowed, as in 1.1.1.
        SoundSettings {
            target_lufs: -30.0,
            peak_dbtp: -1.0,
            ..ok
        }
        .validate()
        .unwrap();
    }

    #[test]
    fn podcast_settings_are_checked() {
        PodcastSettings::default().validate().unwrap();
        let ok = PodcastSettings::default();
        for bad in [
            PodcastSettings {
                bitrate_kbps: 8,
                ..ok
            },
            PodcastSettings {
                encoder: "libmp3lame -i x",
                ..ok
            },
            PodcastSettings { encoder: "", ..ok },
            PodcastSettings {
                target_lufs: 0.0,
                ..ok
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }
}
