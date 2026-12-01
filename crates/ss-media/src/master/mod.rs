//! The sermon's sound for a publication package (P4-03).
//!
//! A port of 1.1.1's `core/mastering.py`. The sermon is cut from the original
//! recording, never from the review audio, using the audio stream and the
//! timeline the probe pinned ([`MediaInfo`]): `-map 0:<index>`, and silence
//! added at the start when the audio begins after the file does, so time zero
//! of the cut is the cut's start on the clock the captions use.
//!
//! - **`untreated.wav`**: the plain cut, 24-bit PCM at the chosen rate and
//!   channels.
//! - **`sermon.wav`**: the plain cut, or with "Improve the sound" on, the cut
//!   with optional noise reduction (`afftdn`) and balance (`dynaudnorm`),
//!   then levelled in two passes with `loudnorm` to the chosen loudness and
//!   true-peak ceiling. 1.1.1's filters, numbers and order are kept, so with
//!   the build the goldens were captured with the files are 1.1.1's byte for
//!   byte.
//! - **`sermon.mp3`** (new): the same cut and the same optional noise
//!   reduction and balance, levelled to podcast loudness
//!   ([`PodcastSettings`]) and encoded as MP3.
//! - **Compare before and after**: up to 20 seconds of the cut rendered both
//!   ways, with both measurements ([`Ffmpeg::compare_sound`]).
//!
//! Every pass reports progress and stops within one poll of
//! [`Cancel::cancel`]. Each file is written under a `.partial` name and only
//! renamed when every check has passed: its length is within 25 ms of the
//! cut (so the captions stay in time), and improved sound is under its
//! true-peak ceiling. A stopped or failed render leaves nothing behind, an
//! existing file is never replaced, and no output may be the original
//! recording.

mod loudness;
mod settings;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::decode::guard_not_source;
use crate::ffmpeg::{
    Args, Cancel, Demuxer, Ffmpeg, MediaError, MediaInfo, ProgressParser, Watchdog,
};
use crate::hash::{self, FileIdentity};

pub use loudness::{Loudness, MEASURE_FILTER, normalize_filter, parse_measurement, py_float};
pub use settings::{MP3_ENCODER, PodcastSettings, SettingProblem, SoundSettings};

/// 1.1.1's file names in a package.
pub const SERMON_WAV: &str = "sermon.wav";
pub const UNTREATED_WAV: &str = "untreated.wav";
/// The new podcast file.
pub const SERMON_MP3: &str = "sermon.mp3";

/// How far a rendered file's length may be from the cut's, in seconds
/// (1.1.1: 0.025).
pub const DURATION_TOLERANCE: f64 = 0.025;

/// How far over its ceiling improved sound may measure, in dB (1.1.1: 0.1).
pub const PEAK_TOLERANCE: f64 = 0.1;

/// The longest passage Compare before and after renders, in seconds.
pub const COMPARE_SECONDS: f64 = 20.0;

/// What 1.1.1 records as each file's time origin.
pub const ORIGIN: &str = "original recording; cut-relative time starts at zero";

/// The timeline filter that starts every cut: silence where the audio begins
/// after the file does (and in gaps), so sample positions are times on the
/// clock `-ss` counts. On a recording whose audio starts with the file it
/// changes nothing: the files are 1.1.1's byte for byte.
const TIMELINE_FILTER: &str = "aresample=async=1:first_pts=0";

/// Why the sound could not be made. The messages are shown to volunteers.
#[derive(Debug, thiserror::Error)]
pub enum SoundError {
    /// A setting is out of range.
    #[error("{0}")]
    Settings(SettingProblem),
    /// The cut is not inside the recording.
    #[error("The sermon's start and end must be inside the recording. Check the boundaries.")]
    CutOutsideRecording,
    /// The original recording is not the one the project was made from.
    #[error(
        "The original recording has changed or cannot be found, so the sound was not made. Put the recording back where it was."
    )]
    SourceChanged,
    /// The rendered file is not the cut's length.
    #[error(
        "The sermon audio came out a different length from the captions, so Sermon Studio stopped to keep them in time."
    )]
    DurationChanged {
        expected_seconds: f64,
        actual_seconds: Option<f64>,
    },
    /// The passage is too quiet or silent to be measured and levelled.
    #[error(
        "This part of the recording is too quiet to level. Turn off Improve the sound, or choose another part."
    )]
    TooQuiet,
    /// The improved sound is louder at its peaks than the ceiling.
    #[error(
        "The improved sound came out too loud at its peaks. Change the settings and try again."
    )]
    PeakTooHigh {
        measured_dbtp: Option<f64>,
        ceiling_dbtp: f64,
    },
    /// FFmpeg gave no loudness measurement.
    #[error("Sermon Studio could not measure the sound. Try again.")]
    NoMeasurement,
    /// A file with the output's name is already there.
    #[error("A file with this name is already there, so it was not replaced.")]
    AlreadyExists { path: PathBuf },
    /// FFmpeg, a file, or a stop.
    #[error(transparent)]
    Media(#[from] MediaError),
}

impl SoundError {
    /// Whether the person stopped the step.
    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Media(MediaError::Cancelled))
    }
}

/// The original recording and what the probe pinned for it.
#[derive(Debug, Clone, Copy)]
pub struct SoundSource<'a> {
    pub path: &'a Path,
    /// The probe: the audio stream, the timeline and the known length.
    pub info: &'a MediaInfo,
    /// The size and modified time recorded for the recording, if known. A
    /// recording that no longer has them is refused (1.1.1
    /// `source_still_matches`).
    pub identity: Option<FileIdentity>,
}

/// A cut, in seconds on the recording's timeline, as 1.1.1 stores it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CutRange {
    pub start: f64,
    pub end: f64,
}

impl CutRange {
    pub fn new(start: f64, end: f64) -> Self {
        Self { start, end }
    }

    /// The cut's length: what every file must match.
    pub fn duration(&self) -> f64 {
        self.end - self.start
    }

    /// 1.1.1 `SermonCut.validate_bounds`.
    ///
    /// # Errors
    ///
    /// [`SoundError::CutOutsideRecording`].
    pub fn validate(&self, recording_seconds: f64) -> Result<(), SoundError> {
        let ok = self.start.is_finite()
            && self.end.is_finite()
            && self.start >= 0.0
            && self.end > self.start
            && recording_seconds.is_finite()
            && self.end <= recording_seconds;
        if ok {
            Ok(())
        } else {
            Err(SoundError::CutOutsideRecording)
        }
    }
}

/// Which file to make.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SoundOutput {
    /// `sermon.wav`: improved when the settings say so, else the plain cut.
    Sermon,
    /// `untreated.wav`: always the plain cut.
    Untreated,
    /// `sermon.mp3`: levelled to podcast loudness, with the settings' noise
    /// reduction and balance when the sound is improved.
    Podcast(PodcastSettings),
}

impl SoundOutput {
    pub fn file_name(&self) -> &'static str {
        match self {
            Self::Sermon => SERMON_WAV,
            Self::Untreated => UNTREATED_WAV,
            Self::Podcast(_) => SERMON_MP3,
        }
    }
}

/// A rendered file's entry in the package manifest's `audio` map, with
/// 1.1.1's keys in its order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundReport {
    pub integrated_lufs: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
    pub loudness_range_lu: Option<f64>,
    pub threshold_lufs: Option<f64>,
    pub duration_seconds: f64,
    pub sample_rate: u32,
    pub channels: u8,
    pub codec: String,
    /// The improvement filters and the levelling filter, as run.
    pub filters: Vec<String>,
    /// The measurement the levelling was based on.
    pub conditioned_input: Option<Loudness>,
    pub origin: String,
    /// MP3 only (new): the constant bit rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate_kbps: Option<u32>,
}

impl SoundReport {
    /// The final file's own measurement.
    pub fn loudness(&self) -> Loudness {
        Loudness {
            integrated_lufs: self.integrated_lufs,
            true_peak_dbtp: self.true_peak_dbtp,
            loudness_range_lu: self.loudness_range_lu,
            threshold_lufs: self.threshold_lufs,
        }
    }
}

/// A file [`Ffmpeg::render_sound`] made.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedSound {
    pub path: PathBuf,
    pub report: SoundReport,
}

/// What Compare before and after made: the same passage untreated and as it
/// will be published, with the same time origin.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    /// Where the passage starts and ends on the recording's timeline.
    pub passage: CutRange,
    /// `untreated.wav` in the comparison folder.
    pub before: RenderedSound,
    /// `sermon.wav` in the comparison folder.
    pub after: RenderedSound,
}

/// What a render is doing, for the progress bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundStep {
    /// Cutting the sermon from the original (and reducing noise, balancing).
    Cutting,
    /// Measuring the cut's loudness.
    Measuring,
    /// Levelling and writing the file.
    Levelling,
    /// Checking the finished file's length and loudness.
    Checking,
}

/// Progress of one render (or of a whole comparison).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SoundProgress {
    pub step: SoundStep,
    /// Fraction of the whole render done, 0 to 1.
    pub done: f64,
}

/// Removes a render's temporary files however it ends.
struct Leftovers(Vec<PathBuf>);

impl Drop for Leftovers {
    fn drop(&mut self) {
        for path in &self.0 {
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => tracing::warn!(error = %e, "could not remove a temporary sound file"),
            }
        }
    }
}

/// `sermon.wav` → `sermon.partial.wav`: the real extension last, so FFmpeg
/// picks the format.
fn partial_name(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem}.partial.{ext}"),
        None => format!("{name}.partial"),
    }
}

fn conditioned_name(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    format!(".{stem}.conditioned.partial.wav")
}

/// 1.1.1's noise reduction and balance filters (`core/mastering.py:63-72`).
fn improvement_filters(settings: &SoundSettings, cut: CutRange) -> Vec<String> {
    let mut filters = Vec::new();
    if settings.noise_reduction {
        // afftdn's overlap-add delays the sound by 25 ms at 48 kHz: pad the
        // end so its tail comes out, then trim only the delay, keeping the
        // cut's origin.
        filters.extend([
            "aresample=48000".to_owned(),
            "apad=pad_dur=0.1".to_owned(),
            "afftdn=nr=8:tn=1".to_owned(),
            format!("atrim=start=0.025:end={:.9}", cut.duration() + 0.025),
            "asetpts=PTS-STARTPTS".to_owned(),
        ]);
    }
    if settings.balance {
        filters.push("dynaudnorm=f=500:g=31:m=3".to_owned());
    }
    filters
}

/// The file format of one output.
struct Encoding {
    sample_rate: u32,
    channels: u8,
    codec: &'static str,
    demuxer: &'static str,
    args: Vec<String>,
    bitrate_kbps: Option<u32>,
}

impl Encoding {
    /// 1.1.1's `-ar <rate> -ac <channels> -c:a pcm_s24le`.
    fn wav(sample_rate: u32, channels: u8) -> Self {
        Self {
            sample_rate,
            channels,
            codec: "pcm_s24le",
            demuxer: "wav",
            args: vec![
                "-ar".to_owned(),
                sample_rate.to_string(),
                "-ac".to_owned(),
                channels.to_string(),
                "-c:a".to_owned(),
                "pcm_s24le".to_owned(),
            ],
            bitrate_kbps: None,
        }
    }

    /// Constant bit rate MP3. The recording's own tags are not copied into
    /// a file meant for the public.
    fn mp3(p: &PodcastSettings) -> Self {
        Self {
            sample_rate: p.sample_rate,
            channels: p.channels,
            codec: "mp3",
            demuxer: "mp3",
            args: vec![
                "-ar".to_owned(),
                p.sample_rate.to_string(),
                "-ac".to_owned(),
                p.channels.to_string(),
                "-map_metadata".to_owned(),
                "-1".to_owned(),
                "-c:a".to_owned(),
                p.encoder.to_owned(),
                "-b:a".to_owned(),
                format!("{}k", p.bitrate_kbps),
            ],
            bitrate_kbps: Some(p.bitrate_kbps),
        }
    }
}

fn demuxer(name: &str) -> Result<Demuxer, SoundError> {
    Demuxer::from_format_name(name).ok_or(SoundError::Media(MediaError::NotSupported {
        found: Some(name.to_owned()),
    }))
}

/// Reports one pass's progress as a share of the whole render.
struct Passes<'a> {
    progress: &'a mut dyn FnMut(SoundProgress),
    index: usize,
    count: usize,
}

impl Passes<'_> {
    fn report(&mut self, step: SoundStep, fraction: f64) {
        #[allow(clippy::cast_precision_loss)]
        let done = (self.index as f64 + fraction.clamp(0.0, 1.0)) / self.count as f64;
        (self.progress)(SoundProgress {
            step,
            done: done.min(1.0),
        });
    }
}

/// FFmpeg's standard output kept for the measurement: the JSON is short and
/// comes last.
const KEEP_OUTPUT: usize = 64 * 1024;

impl Ffmpeg {
    /// Make one of a package's sound files in `folder`, from the original
    /// recording. Blocking: run it on a worker thread.
    ///
    /// # Errors
    ///
    /// Bad settings or cut, a changed recording, an existing file, a file
    /// that fails its length or peak check, a stop, or an FFmpeg error. In
    /// every case nothing is left under the file's name or a temporary one.
    #[allow(clippy::too_many_arguments)]
    pub fn render_sound(
        &self,
        source: &SoundSource<'_>,
        cut: CutRange,
        output: SoundOutput,
        folder: &Path,
        settings: &SoundSettings,
        progress: &mut dyn FnMut(SoundProgress),
        watchdog: Watchdog,
        cancel: &Cancel,
    ) -> Result<RenderedSound, SoundError> {
        settings.validate()?;
        if let SoundOutput::Podcast(p) = &output {
            p.validate()?;
        }
        cut.validate(source.info.duration_seconds)?;
        check_source(source)?;
        if cancel.is_cancelled() {
            return Err(MediaError::Cancelled.into());
        }

        std::fs::create_dir_all(folder).map_err(|e| MediaError::io(folder, e))?;
        let name = output.file_name();
        let dest = folder.join(name);
        let partial = folder.join(partial_name(name));
        let conditioned = folder.join(conditioned_name(name));
        for path in [&dest, &partial, &conditioned] {
            guard_not_source(path, source.path)?;
        }
        refuse_existing(&dest)?;
        let _leftovers = Leftovers(vec![partial.clone(), conditioned.clone()]);

        let improve = settings.enabled && !matches!(output, SoundOutput::Untreated);
        let mut filters = if improve {
            improvement_filters(settings, cut)
        } else {
            Vec::new()
        };
        let level = match output {
            SoundOutput::Sermon if settings.enabled => {
                Some((settings.target_lufs, settings.peak_dbtp))
            }
            SoundOutput::Podcast(p) => Some((p.target_lufs, p.peak_dbtp)),
            _ => None,
        };
        let encoding = match &output {
            SoundOutput::Podcast(p) => Encoding::mp3(p),
            _ => Encoding::wav(settings.sample_rate, settings.channels),
        };
        let expected = cut.duration();
        let mut passes = Passes {
            progress,
            index: 0,
            count: if level.is_some() { 4 } else { 2 },
        };

        let mut cut_args = Args::ffmpeg(true);
        cut_args.extend(["-ss", &py_float(cut.start), "-t", &py_float(expected)]);
        cut_args.input(source.path, Some(source.info.demuxer))?;
        cut_args.extend(["-map", &source.info.map(), "-vn", "-sn", "-dn"]);
        let mut chain = vec![TIMELINE_FILTER.to_owned()];
        chain.extend(filters.iter().cloned());
        cut_args.extend(["-af".to_owned(), chain.join(",")]);

        let mut conditioned_input = None;
        if let Some((target, peak)) = level {
            // Cut (and improve) to a temporary file, measure it, then level.
            let wav = Encoding::wav(encoding.sample_rate, encoding.channels);
            cut_args.extend(wav.args.iter().cloned());
            cut_args.output_file(&conditioned)?;
            self.sound_pass(
                &cut_args,
                expected,
                SoundStep::Cutting,
                &mut passes,
                watchdog,
                cancel,
            )?;

            let measured = self.measure(
                &conditioned,
                demuxer("wav")?,
                expected,
                SoundStep::Measuring,
                &mut passes,
                watchdog,
                cancel,
            )?;
            let normalization = normalize_filter(target, peak, &measured)?;

            let mut level_args = Args::ffmpeg(true);
            level_args.input(&conditioned, Some(demuxer("wav")?))?;
            level_args.extend(["-af", &normalization]);
            level_args.extend(encoding.args.iter().cloned());
            level_args.output_file(&partial)?;
            self.sound_pass(
                &level_args,
                expected,
                SoundStep::Levelling,
                &mut passes,
                watchdog,
                cancel,
            )?;
            remove_file(&conditioned)?;
            filters.push(normalization);
            conditioned_input = Some(measured);
        } else {
            cut_args.extend(encoding.args.iter().cloned());
            cut_args.output_file(&partial)?;
            self.sound_pass(
                &cut_args,
                expected,
                SoundStep::Cutting,
                &mut passes,
                watchdog,
                cancel,
            )?;
        }

        passes.report(SoundStep::Checking, 0.0);
        let probed = self.probe(&partial, cancel)?;
        let duration = probed.duration_seconds;
        if !duration.is_finite() || (duration - expected).abs() > DURATION_TOLERANCE {
            tracing::warn!(
                expected,
                actual = duration,
                "rendered sound is not the cut's length"
            );
            return Err(SoundError::DurationChanged {
                expected_seconds: expected,
                actual_seconds: duration.is_finite().then_some(duration),
            });
        }
        let measurement = self.measure(
            &partial,
            demuxer(encoding.demuxer)?,
            expected,
            SoundStep::Checking,
            &mut passes,
            watchdog,
            cancel,
        )?;
        if let Some((_, peak)) = level {
            let ceiling = peak + PEAK_TOLERANCE;
            if measurement.true_peak_dbtp.is_none_or(|tp| tp > ceiling) {
                tracing::warn!(measured = ?measurement.true_peak_dbtp, ceiling = peak, "rendered sound is over its peak ceiling");
                return Err(SoundError::PeakTooHigh {
                    measured_dbtp: measurement.true_peak_dbtp,
                    ceiling_dbtp: peak,
                });
            }
        }

        if cancel.is_cancelled() {
            return Err(MediaError::Cancelled.into());
        }
        refuse_existing(&dest)?;
        rename(&partial, &dest)?;
        passes.index = passes.count;
        passes.report(SoundStep::Checking, 0.0);
        tracing::info!(
            file = name,
            duration_seconds = duration,
            integrated_lufs = ?measurement.integrated_lufs,
            improved = level.is_some(),
            "sound file ready"
        );
        Ok(RenderedSound {
            path: dest,
            report: SoundReport {
                integrated_lufs: measurement.integrated_lufs,
                true_peak_dbtp: measurement.true_peak_dbtp,
                loudness_range_lu: measurement.loudness_range_lu,
                threshold_lufs: measurement.threshold_lufs,
                duration_seconds: duration,
                sample_rate: encoding.sample_rate,
                channels: encoding.channels,
                codec: encoding.codec.to_owned(),
                filters,
                conditioned_input,
                origin: ORIGIN.to_owned(),
                bitrate_kbps: encoding.bitrate_kbps,
            },
        })
    }

    /// Compare before and after: up to [`COMPARE_SECONDS`] of the cut,
    /// starting `offset_seconds` into it, rendered as `untreated.wav` and
    /// `sermon.wav` in `folder` (a new, empty folder the caller removes
    /// afterwards). 1.1.1 `ui/publication_panel.py` `_preview`.
    ///
    /// # Errors
    ///
    /// As [`Ffmpeg::render_sound`]; an offset outside the cut is
    /// [`SoundError::CutOutsideRecording`].
    #[allow(clippy::too_many_arguments)]
    pub fn compare_sound(
        &self,
        source: &SoundSource<'_>,
        cut: CutRange,
        offset_seconds: f64,
        folder: &Path,
        settings: &SoundSettings,
        progress: &mut dyn FnMut(SoundProgress),
        watchdog: Watchdog,
        cancel: &Cancel,
    ) -> Result<Comparison, SoundError> {
        cut.validate(source.info.duration_seconds)?;
        if !offset_seconds.is_finite() || offset_seconds < 0.0 || offset_seconds >= cut.duration() {
            return Err(SoundError::CutOutsideRecording);
        }
        let start = cut.start + offset_seconds;
        let passage = CutRange::new(start, cut.end.min(start + COMPARE_SECONDS));
        let before = self.render_sound(
            source,
            passage,
            SoundOutput::Untreated,
            folder,
            settings,
            &mut |p| {
                progress(SoundProgress {
                    step: p.step,
                    done: p.done * 0.3,
                });
            },
            watchdog,
            cancel,
        )?;
        let after = self.render_sound(
            source,
            passage,
            SoundOutput::Sermon,
            folder,
            settings,
            &mut |p| {
                progress(SoundProgress {
                    step: p.step,
                    done: 0.3 + p.done * 0.7,
                });
            },
            watchdog,
            cancel,
        );
        match after {
            Ok(after) => Ok(Comparison {
                passage,
                before,
                after,
            }),
            Err(e) => {
                let _ = remove_file(&before.path);
                Err(e)
            }
        }
    }

    /// One FFmpeg pass with progress.
    fn sound_pass(
        &self,
        args: &Args,
        expected_seconds: f64,
        step: SoundStep,
        passes: &mut Passes<'_>,
        watchdog: Watchdog,
        cancel: &Cancel,
    ) -> Result<String, SoundError> {
        passes.report(step, 0.0);
        let mut parser = ProgressParser::new();
        let mut kept: Vec<u8> = Vec::new();
        self.run(
            args,
            &mut |bytes| {
                kept.extend_from_slice(bytes);
                if kept.len() > KEEP_OUTPUT * 2 {
                    let cut = kept.len() - KEEP_OUTPUT;
                    kept.drain(..cut);
                }
                let update = parser.feed(bytes);
                if let Some(t) = update.out_time
                    && expected_seconds > 0.0
                {
                    passes.report(step, t.as_secs_f64() / expected_seconds);
                }
                Ok(update.advanced())
            },
            watchdog,
            cancel,
        )?;
        passes.report(step, 1.0);
        passes.index += 1;
        Ok(String::from_utf8_lossy(&kept).into_owned())
    }

    /// A `loudnorm` measurement of a file this module wrote.
    #[allow(clippy::too_many_arguments)]
    fn measure(
        &self,
        path: &Path,
        demuxer: Demuxer,
        expected_seconds: f64,
        step: SoundStep,
        passes: &mut Passes<'_>,
        watchdog: Watchdog,
        cancel: &Cancel,
    ) -> Result<Loudness, SoundError> {
        let mut args = Args::ffmpeg(true);
        args.input(path, Some(demuxer))?;
        args.extend([
            "-map",
            "0:a:0",
            "-vn",
            "-af",
            MEASURE_FILTER,
            "-f",
            "null",
            "-",
        ]);
        let output = self.sound_pass(&args, expected_seconds, step, passes, watchdog, cancel)?;
        parse_measurement(&output)
    }
}

fn check_source(source: &SoundSource<'_>) -> Result<(), SoundError> {
    let current = hash::identity(source.path).map_err(|_| SoundError::SourceChanged)?;
    match source.identity {
        Some(expected) if expected != current => Err(SoundError::SourceChanged),
        _ => Ok(()),
    }
}

fn refuse_existing(path: &Path) -> Result<(), SoundError> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Err(SoundError::AlreadyExists {
            path: path.to_owned(),
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(MediaError::io(path, e).into()),
    }
}

fn remove_file(path: &Path) -> Result<(), SoundError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(MediaError::io(path, e).into()),
    }
}

/// Rename with a few retries for Windows, where a virus checker may hold a
/// new file open for a moment.
fn rename(from: &Path, to: &Path) -> Result<(), SoundError> {
    let mut wait = Duration::from_millis(50);
    let mut attempt = 0;
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if attempt < 5 && ss_core::atomic::is_transient(&e) => {
                std::thread::sleep(wait);
                wait *= 2;
                attempt += 1;
            }
            Err(e) => return Err(MediaError::io(to, e).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_names_keep_the_extension_last() {
        assert_eq!(partial_name("sermon.wav"), "sermon.partial.wav");
        assert_eq!(partial_name("sermon.mp3"), "sermon.partial.mp3");
        assert_eq!(
            conditioned_name("untreated.wav"),
            ".untreated.conditioned.partial.wav"
        );
    }

    #[test]
    fn cuts_are_checked_as_1_1_1_checks_them() {
        CutRange::new(0.0, 6.0).validate(6.0).unwrap();
        for (start, end) in [
            (-0.1, 2.0),
            (3.0, 3.0),
            (4.0, 2.0),
            (0.0, 6.01),
            (f64::NAN, 1.0),
        ] {
            assert!(
                CutRange::new(start, end).validate(6.0).is_err(),
                "{start} {end}"
            );
        }
        assert!(CutRange::new(0.0, 1.0).validate(f64::NAN).is_err());
    }

    #[test]
    fn noise_reduction_keeps_1_1_1_filters_and_numbers() {
        let settings = SoundSettings {
            enabled: true,
            noise_reduction: true,
            balance: true,
            ..SoundSettings::default()
        };
        assert_eq!(
            improvement_filters(&settings, CutRange::new(2.0, 10.0)),
            [
                "aresample=48000",
                "apad=pad_dur=0.1",
                "afftdn=nr=8:tn=1",
                "atrim=start=0.025:end=8.025000000",
                "asetpts=PTS-STARTPTS",
                "dynaudnorm=f=500:g=31:m=3"
            ]
        );
        assert!(improvement_filters(&SoundSettings::default(), CutRange::new(0.0, 1.0)).is_empty());
    }

    #[test]
    fn the_report_has_1_1_1_keys_in_order() {
        let report = SoundReport {
            integrated_lufs: Some(-22.86),
            true_peak_dbtp: Some(-12.04),
            loudness_range_lu: Some(11.8),
            threshold_lufs: Some(-33.35),
            duration_seconds: 1223.6,
            sample_rate: 44_100,
            channels: 1,
            codec: "pcm_s24le".to_owned(),
            filters: vec![],
            conditioned_input: None,
            origin: ORIGIN.to_owned(),
            bitrate_kbps: None,
        };
        assert_eq!(
            serde_json::to_string(&report).unwrap(),
            r#"{"integrated_lufs":-22.86,"true_peak_dbtp":-12.04,"loudness_range_lu":11.8,"threshold_lufs":-33.35,"duration_seconds":1223.6,"sample_rate":44100,"channels":1,"codec":"pcm_s24le","filters":[],"conditioned_input":null,"origin":"original recording; cut-relative time starts at zero"}"#
        );
    }
}
