//! P2-02 acceptance with a real FFmpeg: the working audio and peaks match
//! the golden files, a second run does no hashing, the speech engine's
//! samples are the working audio's, and one stream and one timeline are used.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use ss_media::hash::{CacheError, HashKey};
use ss_media::peaks::read_npy;
use ss_media::{
    Cancel, Ffmpeg, HashCache, MemoryHashCache, NoHashCache, Watchdog, WorkingAudio,
    WorkingAudioPaths,
};

use common::{bundle, fixtures, is_golden_build, sha256};

fn golden(fixture: &str, file: &str) -> serde_json::Value {
    let path = fixtures().join("golden").join(fixture).join(file);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn prepare(ffmpeg: &Ffmpeg, source: &Path, out: &Path, cache: &dyn HashCache) -> WorkingAudio {
    let info = ffmpeg.probe(source, &Cancel::new()).unwrap();
    ffmpeg
        .prepare_working_audio(
            source,
            &info,
            &WorkingAudioPaths::in_folder(out),
            cache,
            None,
            &mut |_| {},
            Watchdog::default(),
            &Cancel::new(),
        )
        .unwrap()
}

/// Acceptance (P2-02): peaks match the golden files. With the build the
/// goldens were captured with, the review audio, the peaks file and the
/// receipts' checksums are identical byte for byte; with another build the
/// peaks must agree within 0.02 and have the same length.
#[test]
fn working_audio_matches_the_golden_files() {
    let Some(ffmpeg) = bundle() else { return };
    let exact = is_golden_build(&ffmpeg);
    for (fixture, file) in [
        ("short-clip", "short-clip.wav"),
        ("speech-clip", "speech-clip.flac"),
        ("service-a", "service-a.flac"),
        ("service-b", "service-b.flac"),
    ] {
        let source = fixtures().join("media").join(file);
        let probe = golden(fixture, "probe.json");
        let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
        assert_eq!(
            info.duration_seconds,
            probe["job_duration"].as_f64().unwrap(),
            "{fixture}: probed duration"
        );

        let out = tempfile::tempdir().unwrap();
        let made = prepare(&ffmpeg, &source, out.path(), &NoHashCache);
        let manifest = golden(fixture, "job_manifest/02-after-analysis.json");
        let records = &manifest["processing_records"];
        let audio_receipt = &records["service/audio"];
        let peaks_receipt = &records["service/waveform"]["artifacts"][0];

        assert_eq!(
            made.source.sha256,
            audio_receipt["inputs"]["source_sha256"].as_str().unwrap(),
            "{fixture}: source checksum"
        );
        assert!(!made.source.from_cache);

        let golden_peaks =
            read_npy(&fixtures().join("golden").join(fixture).join("peaks.npy")).unwrap();
        let ours = read_npy(&made.peaks_file.path).unwrap();
        assert_eq!(ours.len(), golden_peaks.len(), "{fixture}: peak count");
        assert_eq!(
            ours,
            made.peaks.legacy(),
            "{fixture}: file and memory agree"
        );
        let worst = ours
            .iter()
            .zip(&golden_peaks)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        eprintln!("{fixture}: largest peak difference {worst}");
        assert!(worst <= 0.02, "{fixture}: peaks differ by {worst}");

        if exact {
            let audio = &audio_receipt["artifacts"][0];
            assert_eq!(
                made.audio.sha256,
                audio["sha256"].as_str().unwrap(),
                "{fixture}: MP3"
            );
            assert_eq!(
                made.audio.size,
                audio["size"].as_u64().unwrap(),
                "{fixture}: MP3 size"
            );
            assert_eq!(worst, 0.0, "{fixture}: peaks");
            assert_eq!(
                made.peaks_file.sha256,
                peaks_receipt["sha256"].as_str().unwrap(),
                "{fixture}: waveform_peaks.npy"
            );
            assert_eq!(
                made.peaks_file.size,
                peaks_receipt["size"].as_u64().unwrap()
            );
            assert_eq!(sha256(&made.audio.path), made.audio.sha256);
        }
        // One authoritative length: the samples cover the probed duration.
        let probed = info.duration_seconds * 16_000.0;
        #[allow(clippy::cast_precision_loss)]
        let samples = made.samples as f64;
        assert!(
            (samples - probed).abs() <= 1.0,
            "{fixture}: {samples} samples for {probed}"
        );
        // Nothing but the two outputs is left.
        let mut left: Vec<String> = std::fs::read_dir(out.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["full_service.mp3", "waveform_peaks.npy"]);
    }
}

/// Counts what is remembered.
#[derive(Default)]
struct Counting {
    inner: MemoryHashCache,
    remembered: AtomicUsize,
}

impl HashCache for Counting {
    fn lookup(&self, key: &HashKey) -> Result<Option<String>, CacheError> {
        self.inner.lookup(key)
    }
    fn remember(&self, key: &HashKey, sha: &str) -> Result<(), CacheError> {
        self.remembered.fetch_add(1, Ordering::Relaxed);
        self.inner.remember(key, sha)
    }
}

/// Acceptance (P2-02): a second run does no hashing of the original.
#[test]
fn a_second_run_does_no_hashing() {
    let Some(ffmpeg) = bundle() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("service.flac");
    std::fs::copy(fixtures().join("media/service-a.flac"), &source).unwrap();
    let cache = Counting::default();

    let first = prepare(&ffmpeg, &source, &dir.path().join("one"), &cache);
    assert!(!first.source.from_cache);
    assert_eq!(cache.remembered.load(Ordering::Relaxed), 1);

    let second = prepare(&ffmpeg, &source, &dir.path().join("two"), &cache);
    assert!(
        second.source.from_cache,
        "the second run hashed the original again"
    );
    assert_eq!(cache.remembered.load(Ordering::Relaxed), 1);
    assert_eq!(
        first.source,
        ss_media::hash::FileHash {
            from_cache: false,
            ..second.source.clone()
        }
    );
    assert_eq!(first.peaks, second.peaks);

    // A changed original is hashed again.
    std::fs::copy(fixtures().join("media/short-clip.wav"), &source).unwrap();
    let third = prepare(&ffmpeg, &source, &dir.path().join("three"), &cache);
    assert!(!third.source.from_cache);
    assert_ne!(third.source.sha256, first.source.sha256);
}

/// The speech engine's samples: handed out while decoding, and read back by
/// range later, are the same samples.
#[test]
fn samples_for_the_speech_engine_are_the_working_audio() {
    let Some(ffmpeg) = bundle() else { return };
    let source = fixtures().join("media/speech-clip.flac");
    let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
    let out = tempfile::tempdir().unwrap();
    let mut streamed: Vec<f32> = Vec::new();
    let mut fractions = Vec::new();
    let made = ffmpeg
        .prepare_working_audio(
            &source,
            &info,
            &WorkingAudioPaths::in_folder(out.path()),
            &NoHashCache,
            Some(&mut streamed),
            &mut |f| fractions.push(f),
            Watchdog::default(),
            &Cancel::new(),
        )
        .unwrap();
    assert_eq!(streamed.len() as u64, made.samples);
    assert_eq!(fractions.last().copied(), Some(1.0));
    assert!(fractions.windows(2).all(|w| w[0] <= w[1]));

    let whole = ffmpeg
        .decode_samples(&made.audio.path, 0..made.samples, &Cancel::new())
        .unwrap();
    assert_eq!(
        whole, streamed,
        "decoding full_service.mp3 again gives the same samples"
    );

    for range in [
        0..16_000_u64,
        12_345..67_890,
        (made.samples - 100)..made.samples,
    ] {
        let part = ffmpeg
            .decode_samples(&made.audio.path, range.clone(), &Cancel::new())
            .unwrap();
        let (a, b) = (
            usize::try_from(range.start).unwrap(),
            usize::try_from(range.end).unwrap(),
        );
        assert_eq!(part, streamed[a..b], "range {range:?}");
    }
    // A range past the end gives what there is.
    let tail = ffmpeg
        .decode_samples(
            &made.audio.path,
            made.samples - 10..made.samples + 1000,
            &Cancel::new(),
        )
        .unwrap();
    assert_eq!(tail.len(), 10);
    assert!(streamed.iter().all(|s| (-1.0..=1.0).contains(s)));
}

/// One audio stream and one timeline for every step (fixes 1.1.1's
/// `core/ffmpeg.py:223` against `core/mastering.py:76`): the default audio
/// stream is the one decoded, and audio that starts after the file does is
/// padded so sample times are file times.
#[test]
fn one_stream_and_one_timeline() {
    let Some(ffmpeg) = bundle() else { return };
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("two-tracks.mkv");
    // Track 1: silence (not default). Track 2: a tone (default), starting
    // half a second after the picture.
    common::generate(
        &ffmpeg,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=32x32:r=10:d=4",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=stereo:d=4",
            "-itsoffset",
            "0.5",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:r=44100:d=3",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "2:a",
            "-c:v",
            "ffv1",
            "-c:a",
            "flac",
            "-disposition:a:0",
            "0",
            "-disposition:a:1",
            "default",
        ],
        &video,
    );
    let info = ffmpeg.probe(&video, &Cancel::new()).unwrap();
    assert_eq!(info.audio_streams, 2);
    assert_eq!(info.audio.index, 2, "{info:?}");
    assert!(info.has_video);
    assert!((info.lead_in_seconds() - 0.5).abs() < 0.01, "{info:?}");

    let out = tempfile::tempdir().unwrap();
    let mut samples: Vec<f32> = Vec::new();
    ffmpeg
        .prepare_working_audio(
            &video,
            &info,
            &WorkingAudioPaths::in_folder(out.path()),
            &NoHashCache,
            Some(&mut samples),
            &mut |_| {},
            Watchdog::default(),
            &Cancel::new(),
        )
        .unwrap();
    let loudest = |from: f64, to: f64| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (a, b) = ((from * 16_000.0) as usize, (to * 16_000.0) as usize);
        samples[a..b.min(samples.len())]
            .iter()
            .fold(0.0_f32, |m, s| m.max(s.abs()))
    };
    // Silence until the tone starts at 0.5 s on the file's clock; then the
    // tone, from the default track, not the silent first one.
    assert!(loudest(0.0, 0.45) < 0.01, "lead-in {}", loudest(0.0, 0.45));
    // FFmpeg's sine source plays at one eighth of full scale.
    assert!(loudest(0.6, 3.0) > 0.1, "tone {}", loudest(0.6, 3.0));
    // The timeline reaches the end of the tone: 0.5 s + 3 s.
    #[allow(clippy::cast_precision_loss)]
    let seconds = samples.len() as f64 / 16_000.0;
    assert!((seconds - 3.5).abs() < 0.1, "{seconds} s");
}

#[test]
fn a_recording_without_sound_is_refused() {
    let Some(ffmpeg) = bundle() else { return };
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("silent-film.mkv");
    common::generate(
        &ffmpeg,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=32x32:r=10:d=2",
            "-c:v",
            "ffv1",
        ],
        &video,
    );
    assert!(matches!(
        ffmpeg.probe(&video, &Cancel::new()),
        Err(ss_media::MediaError::NoAudio)
    ));
}
