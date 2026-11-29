//! Reading what a recording holds, once, and pinning what later steps use.
//!
//! 1.1.1 let each step choose for itself: the review audio used FFmpeg's
//! automatic choice of audio stream (`core/ffmpeg.py:223`,
//! `convert_to_review_audio`), while the publication audio took the first
//! one, `-map 0:a:0` (`core/mastering.py:76`). In a video with two audio
//! tracks, the transcript and the published sound could come from different
//! tracks. Their times could disagree too: the review audio started at the
//! audio stream's first sample, while `-ss` on the original counts from the
//! file's start.
//!
//! Here the probe picks one audio stream, the one FFmpeg would choose by
//! itself (so the review audio is 1.1.1's), by its index in the file, and one
//! timeline: zero is the file's start time, as `-ss` counts it. Every later
//! step maps that stream with `-map 0:<index>` and pads the start with
//! silence when the audio begins after the file does, so a sample's position
//! is its time on the same clock every step uses.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use ss_core::Millis;

use super::args::{ALLOWED_DEMUXERS, Args, Demuxer};
use super::bundle::{Ffmpeg, Program};
use super::cancel::Cancel;
use super::child::Watchdog;
use super::error::{MediaError, Result};

/// The one audio stream every step uses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioStream {
    /// The stream's index in the file, across all kinds of streams.
    pub index: u32,
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u32,
    /// When the stream starts, in seconds on the file's own clock.
    pub start_seconds: Option<f64>,
    pub duration_seconds: Option<f64>,
}

/// What a recording holds, and the choices every later step must follow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaInfo {
    /// The container, passed to later steps with `-f`.
    pub demuxer: Demuxer,
    /// The recording's length in seconds, as ffprobe reports the container's
    /// duration: what 1.1.1 stores as the job's `duration`
    /// (`core/ffmpeg.py` `probe_duration`).
    pub duration_seconds: f64,
    /// Where the timeline's zero is, in seconds on the file's own clock.
    pub origin_seconds: f64,
    /// The chosen audio stream.
    pub audio: AudioStream,
    /// How many audio streams the file has.
    pub audio_streams: u32,
    pub has_video: bool,
}

impl MediaInfo {
    /// The length in whole milliseconds, rounded as 1.1.1 converts floats.
    pub fn duration(&self) -> Millis {
        Millis::from_secs_f64(self.duration_seconds).unwrap_or(Millis::ZERO)
    }

    /// The `-map` value for the chosen stream of input 0.
    pub fn map(&self) -> String {
        format!("0:{}", self.audio.index)
    }

    /// Silence to add at the start so the audio lines up with the timeline.
    pub fn lead_in_seconds(&self) -> f64 {
        (self.audio.start_seconds.unwrap_or(self.origin_seconds) - self.origin_seconds).max(0.0)
    }
}

impl Ffmpeg {
    /// Read `path` with ffprobe, restricted like every FFmpeg run.
    ///
    /// # Errors
    ///
    /// [`MediaError::NotSupported`] for a container outside the allow-list
    /// (a playlist or concat list renamed `.mp4`, for example),
    /// [`MediaError::NoAudio`], [`MediaError::Unreadable`], or a bundle,
    /// stall or stop error.
    pub fn probe(&self, path: &Path, cancel: &Cancel) -> Result<MediaInfo> {
        let mut args = Args::ffprobe();
        args.extend([
            "-show_entries",
            "format=format_name,duration,start_time:stream=index,codec_type,codec_name,sample_rate,channels,start_time,duration:stream_disposition=default,attached_pic",
            "-of",
            "json",
        ]);
        args.probe_input(path)?;
        let mut out = Vec::new();
        let watchdog = Watchdog {
            stall: Duration::from_secs(60),
            limit: Some(Duration::from_secs(120)),
        };
        let result = self.run_program(
            Program::Ffprobe,
            &args,
            &mut |bytes| {
                if out.len() + bytes.len() > MAX_PROBE_OUTPUT {
                    return Err(MediaError::Unreadable {
                        detail: "ffprobe output too large".to_owned(),
                    });
                }
                out.extend_from_slice(bytes);
                Ok(true)
            },
            watchdog,
            cancel,
        );
        match result {
            Ok(_) => parse(&out),
            Err(MediaError::Failed { detail, .. }) => Err(classify_failure(detail)),
            Err(e) => Err(e),
        }
    }
}

/// ffprobe's JSON for one file is a few kilobytes; anything far larger is
/// not what was asked for.
const MAX_PROBE_OUTPUT: usize = 4 << 20;

fn classify_failure(detail: String) -> MediaError {
    if detail.contains("not on whitelist") {
        MediaError::NotSupported { found: None }
    } else {
        MediaError::Unreadable { detail }
    }
}

#[derive(Deserialize)]
struct Probe {
    #[serde(default)]
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}

#[derive(Deserialize)]
struct ProbeFormat {
    format_name: Option<String>,
    duration: Option<String>,
    start_time: Option<String>,
}

#[derive(Deserialize)]
struct ProbeStream {
    index: u32,
    codec_type: Option<String>,
    codec_name: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
    start_time: Option<String>,
    duration: Option<String>,
    #[serde(default)]
    disposition: Disposition,
}

#[derive(Deserialize, Default)]
struct Disposition {
    #[serde(default)]
    default: u8,
    #[serde(default)]
    attached_pic: u8,
}

/// A finite, non-negative number from ffprobe's text ("N/A" is none).
fn seconds(text: Option<&String>) -> Option<f64> {
    let value: f64 = text?.trim().parse().ok()?;
    (value.is_finite() && value >= 0.0).then_some(value)
}

fn parse(json: &[u8]) -> Result<MediaInfo> {
    let probe: Probe = serde_json::from_slice(json).map_err(|e| MediaError::Unreadable {
        detail: format!("ffprobe output: {e}"),
    })?;
    let format = probe.format.ok_or_else(|| MediaError::Unreadable {
        detail: "no format section".to_owned(),
    })?;
    let format_name = format.format_name.unwrap_or_default();
    let demuxer = Demuxer::from_format_name(&format_name).ok_or_else(|| {
        tracing::info!(format = %format_name, allowed = ?ALLOWED_DEMUXERS, "refused a container");
        MediaError::NotSupported {
            found: Some(format_name.clone()),
        }
    })?;

    let audio: Vec<&ProbeStream> = probe
        .streams
        .iter()
        .filter(|s| s.codec_type.as_deref() == Some("audio"))
        .collect();
    let has_video = probe
        .streams
        .iter()
        .any(|s| s.codec_type.as_deref() == Some("video") && s.disposition.attached_pic == 0);
    // FFmpeg's own automatic choice, which 1.1.1's review audio used: a
    // stream marked as the default first, then the most channels, then the
    // earliest (fftools/ffmpeg_mux_init.c, map_auto_audio).
    let score = |s: &ProbeStream| (s.disposition.default != 0, s.channels.unwrap_or(0));
    let mut chosen: Option<&ProbeStream> = None;
    for s in &audio {
        if chosen.is_none_or(|c| score(s) > score(c)) {
            chosen = Some(s);
        }
    }
    let chosen = chosen.ok_or(MediaError::NoAudio)?;

    let origin_seconds = seconds(format.start_time.as_ref()).unwrap_or(0.0);
    let stream_duration = seconds(chosen.duration.as_ref());
    let duration_seconds = seconds(format.duration.as_ref())
        .filter(|d| *d > 0.0)
        .or(stream_duration.filter(|d| *d > 0.0))
        .ok_or_else(|| MediaError::Unreadable {
            detail: "no duration".to_owned(),
        })?;

    Ok(MediaInfo {
        demuxer,
        duration_seconds,
        origin_seconds,
        audio: AudioStream {
            index: chosen.index,
            codec: chosen.codec_name.clone().unwrap_or_default(),
            sample_rate: chosen
                .sample_rate
                .as_deref()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0),
            channels: chosen.channels.unwrap_or(0),
            start_seconds: seconds(chosen.start_time.as_ref()),
            duration_seconds: stream_duration,
        },
        audio_streams: u32::try_from(audio.len()).unwrap_or(u32::MAX),
        has_video,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(json: &str) -> Result<MediaInfo> {
        parse(json.as_bytes())
    }

    const TWO_TRACKS: &str = r#"{
        "streams": [
            {"index": 0, "codec_type": "video", "codec_name": "h264", "start_time": "0.000000", "disposition": {"default": 1, "attached_pic": 0}},
            {"index": 1, "codec_type": "audio", "codec_name": "aac", "sample_rate": "48000", "channels": 2, "start_time": "0.021333", "duration": "60.000000", "disposition": {"default": 0, "attached_pic": 0}},
            {"index": 2, "codec_type": "audio", "codec_name": "aac", "sample_rate": "44100", "channels": 6, "start_time": "0.500000", "duration": "59.5", "disposition": {"default": 1, "attached_pic": 0}}
        ],
        "format": {"format_name": "mov,mp4,m4a,3gp,3g2,mj2", "start_time": "0.000000", "duration": "60.021333"}
    }"#;

    #[test]
    fn one_stream_and_one_timeline_are_pinned() {
        let info = probe(TWO_TRACKS).unwrap();
        assert_eq!(info.demuxer, Demuxer::from_format_name("mov").unwrap());
        assert_eq!(info.audio.index, 2, "the default audio stream");
        assert_eq!(info.map(), "0:2");
        assert_eq!(info.audio_streams, 2);
        assert!(info.has_video);
        assert_eq!(info.duration_seconds, 60.021333);
        assert_eq!(info.duration(), Millis::from_millis(60_021));
        assert!((info.lead_in_seconds() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn without_a_default_the_most_channels_win_then_the_earliest() {
        let json = TWO_TRACKS.replace(
            r#""default": 1, "attached_pic": 0}}
        ],"#,
            r#""default": 0, "attached_pic": 0}}
        ],"#,
        );
        assert_eq!(
            probe(&json).unwrap().audio.index,
            2,
            "six channels beat two"
        );
        let same = json.replace(r#""channels": 6"#, r#""channels": 2"#);
        assert_eq!(
            probe(&same).unwrap().audio.index,
            1,
            "a tie goes to the earliest"
        );
    }

    #[test]
    fn a_default_stream_beats_more_channels() {
        let json = TWO_TRACKS
            .replace(r#""channels": 2, "start_time": "0.021333", "duration": "60.000000", "disposition": {"default": 0"#,
                     r#""channels": 2, "start_time": "0.021333", "duration": "60.000000", "disposition": {"default": 1"#)
            .replace(r#""duration": "59.5", "disposition": {"default": 1"#, r#""duration": "59.5", "disposition": {"default": 0"#);
        assert_eq!(probe(&json).unwrap().audio.index, 1);
    }

    #[test]
    fn containers_outside_the_allow_list_are_refused() {
        for name in ["hls", "concat", "image2", "lavfi", "ogg"] {
            let json = format!(
                r#"{{"streams": [{{"index": 0, "codec_type": "audio"}}], "format": {{"format_name": "{name}", "duration": "5"}}}}"#
            );
            assert!(
                matches!(probe(&json), Err(MediaError::NotSupported { .. })),
                "{name}"
            );
        }
    }

    #[test]
    fn a_file_without_sound_or_length_is_refused() {
        let no_audio = r#"{"streams": [{"index": 0, "codec_type": "video"}], "format": {"format_name": "matroska,webm", "duration": "5"}}"#;
        assert!(matches!(probe(no_audio), Err(MediaError::NoAudio)));
        let cover_only = r#"{"streams": [{"index": 0, "codec_type": "audio", "duration": "N/A"}], "format": {"format_name": "mp3", "duration": "N/A"}}"#;
        assert!(matches!(
            probe(cover_only),
            Err(MediaError::Unreadable { .. })
        ));
        assert!(matches!(
            probe("not json"),
            Err(MediaError::Unreadable { .. })
        ));
    }

    #[test]
    fn an_mp3_cover_picture_is_not_video() {
        let json = r#"{"streams": [
            {"index": 0, "codec_type": "audio", "codec_name": "mp3", "sample_rate": "44100", "channels": 2, "start_time": "0.025057", "duration": "10.0"},
            {"index": 1, "codec_type": "video", "codec_name": "mjpeg", "disposition": {"default": 0, "attached_pic": 1}}
        ], "format": {"format_name": "mp3", "start_time": "0.025057", "duration": "10.0"}}"#;
        let info = probe(json).unwrap();
        assert!(!info.has_video);
        assert_eq!(info.lead_in_seconds(), 0.0);
    }

    #[test]
    fn the_whitelist_refusal_reads_as_not_supported() {
        assert!(matches!(
            classify_failure("[concat @ 0x1] Format not on whitelist 'mp3,mov'".to_owned()),
            MediaError::NotSupported { .. }
        ));
        assert!(matches!(
            classify_failure("moov atom not found".to_owned()),
            MediaError::Unreadable { .. }
        ));
    }
}
