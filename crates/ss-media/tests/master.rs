//! P4-03 acceptance with a real FFmpeg: the package sound files match 1.1.1's
//! golden packages, durations match the captions within 25 ms on multi-track
//! and offset-start recordings, the podcast MP3 is at podcast loudness,
//! Compare before and after works, the original is never written, and a stop
//! returns within a second and leaves nothing behind.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ss_media::master::{
    CutRange, PodcastSettings, SoundError, SoundOutput, SoundProgress, SoundSettings, SoundSource,
};
use ss_media::{Cancel, Ffmpeg, MediaError, MediaInfo, Watchdog};

use common::{bundle, ffmpeg_program, fixtures, is_golden_build, sha256};

fn golden(path: &str) -> serde_json::Value {
    let path = fixtures().join("golden").join(path);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

struct Rendered {
    path: PathBuf,
    report: ss_media::master::SoundReport,
    progress: Vec<SoundProgress>,
}

#[allow(clippy::too_many_arguments)]
fn render(
    ffmpeg: &Ffmpeg,
    source: &Path,
    info: &MediaInfo,
    cut: CutRange,
    output: SoundOutput,
    folder: &Path,
    settings: &SoundSettings,
) -> Rendered {
    let mut progress = Vec::new();
    let r = ffmpeg
        .render_sound(
            &SoundSource {
                path: source,
                info,
                identity: Some(ss_media::hash::identity(source).unwrap()),
            },
            cut,
            output,
            folder,
            settings,
            &mut |p| progress.push(p),
            Watchdog::default(),
            &Cancel::new(),
        )
        .unwrap();
    Rendered {
        path: r.path,
        report: r.report,
        progress,
    }
}

/// A file decoded to 16 kHz mono, by the bundle's FFmpeg run directly.
fn decode(ffmpeg: &Ffmpeg, path: &Path) -> Vec<f32> {
    let out = std::process::Command::new(ffmpeg_program(ffmpeg))
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
        .arg(path)
        .args([
            "-ac",
            "1",
            "-ar",
            "16000",
            "-f",
            "s16le",
            "-c:a",
            "pcm_s16le",
            "-",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    out.stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
        .collect()
}

/// When the sound first rises above a tenth of its loudest, in seconds.
#[allow(clippy::cast_precision_loss)]
fn onset(samples: &[f32]) -> f64 {
    let loudest = samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    let i = samples
        .iter()
        .position(|s| s.abs() > loudest * 0.1)
        .unwrap();
    i as f64 / 16_000.0
}

/// The main frequency of a stretch of samples, from zero crossings.
#[allow(clippy::cast_precision_loss)]
fn frequency(samples: &[f32]) -> f64 {
    let crossings = samples
        .windows(2)
        .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
        .count();
    crossings as f64 / 2.0 / (samples.len() as f64 / 16_000.0)
}

fn listing(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .map(|d| {
            d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// The duration check of the acceptance test: the reported (probed) length
/// and the decoded sample count are both within 25 ms of the cut.
#[allow(clippy::cast_precision_loss)]
fn assert_caption_length(ffmpeg: &Ffmpeg, r: &Rendered, cut: CutRange) {
    let expected = cut.duration();
    let probed = r.report.duration_seconds;
    let decoded = decode(ffmpeg, &r.path).len() as f64 / 16_000.0;
    eprintln!(
        "{}: cut {expected:.3} s, probed {probed:.4} s, decoded {decoded:.4} s",
        r.path.file_name().unwrap().to_string_lossy()
    );
    assert!((probed - expected).abs() <= 0.025, "probed {probed}");
    assert!((decoded - expected).abs() <= 0.025, "decoded {decoded}");
}

fn improved() -> SoundSettings {
    SoundSettings {
        enabled: true,
        noise_reduction: true,
        balance: true,
        sample_rate: 44_100,
        channels: 1,
        ..SoundSettings::default()
    }
}

/// Acceptance: with the build the goldens were captured with, `sermon.wav`
/// and `untreated.wav` are 1.1.1's byte for byte, and their manifest entries
/// are 1.1.1's exactly: an improved package (`service-a` Podcast with sound
/// improvement: 44.1 kHz mono, levelled to -18 LUFS), and plain ones at
/// 48 kHz mono (`service-b` `cut_2`) and stereo (`short-clip`). With another
/// build, lengths, formats and loudness must agree within tolerance.
fn package_sound_matches(fixture: &str, package: &str, outputs: &[SoundOutput]) {
    let Some(ffmpeg) = bundle() else { return };
    let exact = is_golden_build(&ffmpeg);
    let ext = if fixture == "short-clip" {
        "wav"
    } else {
        "flac"
    };
    let source = fixtures().join(format!("media/{fixture}.{ext}"));
    let before = sha256(&source);
    let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
    let manifest = golden(&format!("{package}/manifest.json"));
    let checksums = golden(&format!("{package}/checksums.json"));
    let options = golden(&format!("{package}/package.json"))["options"]["mastering"].clone();
    let settings: SoundSettings = serde_json::from_value(options).unwrap();
    let cut = CutRange::new(
        manifest["cut_start"].as_f64().unwrap(),
        manifest["cut_end"].as_f64().unwrap(),
    );
    let out = tempfile::tempdir().unwrap();
    for &output in outputs {
        let r = render(&ffmpeg, &source, &info, cut, output, out.path(), &settings);
        let name = output.file_name();
        let want = &manifest["audio"][name];
        let got = serde_json::to_value(&r.report).unwrap();
        eprintln!("{fixture} {name}: {got}");
        assert_eq!(r.progress.last().unwrap().done, 1.0);
        assert!(r.progress.windows(2).all(|w| w[0].done <= w[1].done));
        if exact {
            assert_eq!(&got, want, "{fixture} {name}");
            assert_eq!(
                sha256(&r.path),
                checksums["sha256"][name].as_str().unwrap(),
                "{fixture} {name}"
            );
        } else {
            assert!((r.report.duration_seconds - cut.duration()).abs() <= 0.025);
            assert_eq!(r.report.sample_rate, settings.sample_rate);
            assert_eq!(r.report.channels, settings.channels);
            assert_eq!(
                r.report.filters.len(),
                want["filters"].as_array().unwrap().len()
            );
            let lufs = r.report.integrated_lufs.unwrap();
            assert!(
                (lufs - want["integrated_lufs"].as_f64().unwrap()).abs() < 0.5,
                "{lufs}"
            );
        }
    }
    assert_eq!(sha256(&source), before, "the original was changed");
    assert_eq!(listing(out.path()).len(), outputs.len());
}

/// The improved package: `service-a` Podcast with sound improvement, 44.1 kHz
/// mono, levelled to -18 LUFS, with its untreated copy. About a minute and a
/// half: three `loudnorm` passes over a 20-minute sermon.
#[test]
fn improved_sound_matches_the_golden_package() {
    package_sound_matches(
        "service-a",
        "service-a/cut_1/packages/podcast-mastered",
        &[SoundOutput::Sermon, SoundOutput::Untreated],
    );
}

/// A plain package at 48 kHz mono (`service-b` `cut_2`, which starts after
/// the recording does).
#[test]
fn plain_mono_sound_matches_the_golden_package() {
    package_sound_matches(
        "service-b",
        "service-b/cut_2/packages/podcast",
        &[SoundOutput::Sermon],
    );
}

/// A plain package at 48 kHz stereo from a WAV (`short-clip`, the whole
/// recording).
#[test]
fn plain_stereo_sound_matches_the_golden_package() {
    package_sound_matches(
        "short-clip",
        "short-clip/cut_1/packages/sermon-archive",
        &[SoundOutput::Sermon, SoundOutput::Untreated],
    );
}

/// Two audio tracks: a 1 kHz tone first (not default), a 440 Hz tone second
/// (the default). Every file comes from the default track, the one the
/// transcript was made from.
fn multi_track(ffmpeg: &Ffmpeg, dir: &Path) -> PathBuf {
    let path = dir.join("two-tracks.mkv");
    common::generate(
        ffmpeg,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=32x32:r=10:d=6",
            "-f",
            "lavfi",
            "-i",
            "sine=f=1000:r=48000:d=6",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:r=44100:d=6",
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
        &path,
    );
    path
}

/// A video whose sound starts 0.7 s after its picture, with AAC sound in MP4
/// (whose encoder delay is undone by an edit list).
fn offset_start(ffmpeg: &Ffmpeg, dir: &Path) -> PathBuf {
    let path = dir.join("late-sound.mp4");
    common::generate(
        ffmpeg,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=32x32:r=10:d=6",
            "-itsoffset",
            "0.7",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:r=48000:d=5",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac",
            "-b:a",
            "96k",
        ],
        &path,
    );
    path
}

/// Acceptance: on multi-track and offset-start recordings, untreated,
/// improved (noise reduction, balance, levelling) and podcast files all
/// match the cut's length within 25 ms, start at the cut's start on the
/// recording's clock, and come from the pinned track.
#[test]
fn durations_match_the_captions_on_multi_track_and_offset_start_recordings() {
    let Some(ffmpeg) = bundle() else { return };
    let dir = tempfile::tempdir().unwrap();

    // Multi-track: cut 1.0 to 4.5 s.
    let source = multi_track(&ffmpeg, dir.path());
    let before = sha256(&source);
    let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
    assert_eq!((info.audio_streams, info.audio.index), (2, 2));
    let cut = CutRange::new(1.0, 4.5);
    let out = tempfile::tempdir().unwrap();
    for (output, settings) in [
        (SoundOutput::Untreated, SoundSettings::default()),
        (SoundOutput::Sermon, improved()),
        (SoundOutput::Podcast(PodcastSettings::default()), improved()),
    ] {
        let r = render(&ffmpeg, &source, &info, cut, output, out.path(), &settings);
        assert_caption_length(&ffmpeg, &r, cut);
        let samples = decode(&ffmpeg, &r.path);
        let f = frequency(&samples[8_000..40_000]);
        assert!((f - 440.0).abs() < 10.0, "{}: {f} Hz", output.file_name());
    }
    assert_eq!(sha256(&source), before, "the original was changed");

    // Offset start: the sound starts at 0.7 s; cut 0.2 to 3.7 s, so the
    // tone must start 0.5 s into every file.
    let source = offset_start(&ffmpeg, dir.path());
    let before = sha256(&source);
    let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
    assert!((info.lead_in_seconds() - 0.7).abs() < 0.03, "{info:?}");
    let cut = CutRange::new(0.2, 3.7);
    let out = tempfile::tempdir().unwrap();
    for (output, settings) in [
        (SoundOutput::Untreated, SoundSettings::default()),
        (SoundOutput::Sermon, improved()),
        (SoundOutput::Podcast(PodcastSettings::default()), improved()),
    ] {
        let r = render(&ffmpeg, &source, &info, cut, output, out.path(), &settings);
        assert_caption_length(&ffmpeg, &r, cut);
        let start = onset(&decode(&ffmpeg, &r.path));
        eprintln!("{}: sound starts at {start:.4} s", output.file_name());
        assert!(
            (start - 0.5).abs() < 0.03,
            "{}: {start}",
            output.file_name()
        );
    }
    assert_eq!(sha256(&source), before, "the original was changed");
}

/// The new `sermon.mp3`: podcast loudness (-16 LUFS within 1 LU, peaks
/// under the ceiling), MP3 at the chosen rate, the cut's length, none of the
/// recording's own tags.
#[test]
fn the_podcast_mp3_is_at_podcast_loudness() {
    let Some(ffmpeg) = bundle() else { return };
    let source = fixtures().join("media/service-a.flac");
    let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
    // The sermon's opening minute and a half.
    let cut = CutRange::new(568.0, 658.0);
    let out = tempfile::tempdir().unwrap();
    let podcast = PodcastSettings::default();
    let r = render(
        &ffmpeg,
        &source,
        &info,
        cut,
        SoundOutput::Podcast(podcast),
        out.path(),
        &SoundSettings::default(),
    );
    eprintln!("sermon.mp3: {}", serde_json::to_string(&r.report).unwrap());
    assert_eq!(r.path.file_name().unwrap(), "sermon.mp3");
    assert_eq!(r.report.codec, "mp3");
    assert_eq!(r.report.bitrate_kbps, Some(96));
    assert_eq!((r.report.sample_rate, r.report.channels), (44_100, 1));
    let lufs = r.report.integrated_lufs.unwrap();
    assert!((lufs + 16.0).abs() <= 1.0, "{lufs} LUFS");
    assert!(r.report.true_peak_dbtp.unwrap() <= -0.9);
    assert_eq!(r.report.filters.len(), 1);
    assert!(r.report.filters[0].starts_with("loudnorm=I=-16.0:TP=-1.0:LRA=11:"));
    assert_caption_length(&ffmpeg, &r, cut);
    let probed = ffmpeg.probe(&r.path, &Cancel::new()).unwrap();
    assert_eq!(probed.audio.codec, "mp3");
    assert_eq!(probed.audio.sample_rate, 44_100);
    assert_eq!(listing(out.path()), ["sermon.mp3"]);
}

/// Compare before and after: up to 20 seconds, both ways, same origin.
#[test]
fn compare_before_and_after() {
    let Some(ffmpeg) = bundle() else { return };
    let source = fixtures().join("media/speech-clip.flac");
    let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
    let cut = CutRange::new(0.0, info.duration_seconds);
    let settings = improved();
    let out = tempfile::tempdir().unwrap();
    let mut progress = Vec::new();
    let c = ffmpeg
        .compare_sound(
            &SoundSource {
                path: &source,
                info: &info,
                identity: None,
            },
            cut,
            1.0,
            out.path(),
            &settings,
            &mut |p| progress.push(p.done),
            Watchdog::default(),
            &Cancel::new(),
        )
        .unwrap();
    assert_eq!(c.passage.start, 1.0);
    assert_eq!(c.passage.end, info.duration_seconds);
    assert_eq!(listing(out.path()), ["sermon.wav", "untreated.wav"]);
    assert!(c.before.report.filters.is_empty());
    assert_eq!(
        c.after.report.filters.len(),
        7,
        "{:?}",
        c.after.report.filters
    );
    assert!((c.after.report.integrated_lufs.unwrap() + 18.0).abs() <= 1.0);
    for r in [&c.before, &c.after] {
        assert!((r.report.duration_seconds - c.passage.duration()).abs() <= 0.025);
    }
    // The same moment in both: a delay in the improvement would show here.
    let (a, b) = (
        decode(&ffmpeg, &c.before.path),
        decode(&ffmpeg, &c.after.path),
    );
    assert!(
        (onset(&a) - onset(&b)).abs() < 0.005,
        "{} {}",
        onset(&a),
        onset(&b)
    );
    assert!(progress.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(progress.last().copied(), Some(1.0));

    // A passage is never longer than 20 seconds.
    let long = fixtures().join("media/service-b.flac");
    let info = ffmpeg.probe(&long, &Cancel::new()).unwrap();
    let out = tempfile::tempdir().unwrap();
    let c = ffmpeg
        .compare_sound(
            &SoundSource {
                path: &long,
                info: &info,
                identity: None,
            },
            CutRange::new(1018.0, 2100.0),
            30.0,
            out.path(),
            &SoundSettings::default(),
            &mut |_| {},
            Watchdog::default(),
            &Cancel::new(),
        )
        .unwrap();
    assert_eq!(c.passage, CutRange::new(1048.0, 1068.0));
    assert!((c.after.report.duration_seconds - 20.0).abs() <= 0.025);
}

fn cancel_after(delay: Duration) -> (Cancel, std::thread::JoinHandle<Instant>) {
    let cancel = Cancel::new();
    let c = cancel.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(delay);
        c.cancel();
        Instant::now()
    });
    (cancel, t)
}

/// Acceptance: a stop from another thread, as the interface sends it,
/// returns within a second and leaves no file behind, under its final name or
/// a temporary one.
#[test]
fn cancel_stops_within_a_second_and_leaves_nothing() {
    let Some(ffmpeg) = bundle() else { return };
    let source = fixtures().join("media/service-a.flac");
    let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
    let cut = CutRange::new(568.0, 1791.6);
    let settings = SoundSettings {
        enabled: true,
        ..SoundSettings::default()
    };
    let src = SoundSource {
        path: &source,
        info: &info,
        identity: None,
    };
    // Already stopped: nothing runs.
    let out = tempfile::tempdir().unwrap();
    let stopped = Cancel::new();
    stopped.cancel();
    let err = ffmpeg
        .render_sound(
            &src,
            cut,
            SoundOutput::Sermon,
            out.path(),
            &settings,
            &mut |_| {},
            Watchdog::default(),
            &stopped,
        )
        .unwrap_err();
    assert!(err.is_cancelled(), "{err:?}");
    assert!(listing(out.path()).is_empty());

    // Stopped while running, at several points.
    for delay in [300, 1500, 4000] {
        let out = tempfile::tempdir().unwrap();
        let (cancel, t) = cancel_after(Duration::from_millis(delay));
        let mut step = None;
        let err = ffmpeg
            .render_sound(
                &src,
                cut,
                SoundOutput::Sermon,
                out.path(),
                &settings,
                &mut |p| step = Some(p.step),
                Watchdog::default(),
                &cancel,
            )
            .unwrap_err();
        let took = Instant::now() - t.join().unwrap();
        assert!(err.is_cancelled(), "{err:?}");
        eprintln!(
            "stopped after {delay} ms during {step:?}: returned in {} ms",
            took.as_millis()
        );
        assert!(took < Duration::from_secs(1), "took {took:?}");
        assert!(listing(out.path()).is_empty(), "{:?}", listing(out.path()));
    }

    // The MP3 too.
    let out = tempfile::tempdir().unwrap();
    let (cancel, t) = cancel_after(Duration::from_millis(800));
    let err = ffmpeg
        .render_sound(
            &src,
            cut,
            SoundOutput::Podcast(PodcastSettings::default()),
            out.path(),
            &settings,
            &mut |_| {},
            Watchdog::default(),
            &cancel,
        )
        .unwrap_err();
    let took = Instant::now() - t.join().unwrap();
    assert!(err.is_cancelled(), "{err:?}");
    eprintln!("sermon.mp3: returned in {} ms", took.as_millis());
    assert!(took < Duration::from_secs(1), "took {took:?}");
    assert!(listing(out.path()).is_empty());
}

/// Acceptance: a stop in the middle of each pass, of an improved
/// `sermon.wav` and of `sermon.mp3`, returns within a second and leaves
/// nothing behind. The stop comes from the progress report, so it lands in
/// the pass named, whatever the speed of the computer.
#[test]
fn cancel_works_in_every_pass() {
    use ss_media::master::SoundStep;
    let Some(ffmpeg) = bundle() else { return };
    let source = fixtures().join("media/service-a.flac");
    let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
    let cut = CutRange::new(568.0, 748.0);
    let settings = SoundSettings {
        enabled: true,
        ..SoundSettings::default()
    };
    let src = SoundSource {
        path: &source,
        info: &info,
        identity: None,
    };
    for output in [
        SoundOutput::Sermon,
        SoundOutput::Podcast(PodcastSettings::default()),
    ] {
        for target in [
            SoundStep::Cutting,
            SoundStep::Measuring,
            SoundStep::Levelling,
            SoundStep::Checking,
        ] {
            let out = tempfile::tempdir().unwrap();
            let cancel = Cancel::new();
            let mut seen = 0;
            let mut stopped_at = None;
            let err = ffmpeg
                .render_sound(
                    &src,
                    cut,
                    output,
                    out.path(),
                    &settings,
                    &mut |p| {
                        if p.step == target {
                            seen += 1;
                            // The first report starts the pass; the next is
                            // from inside it.
                            if seen == 2 && stopped_at.is_none() {
                                cancel.cancel();
                                stopped_at = Some(Instant::now());
                            }
                        }
                    },
                    Watchdog::default(),
                    &cancel,
                )
                .unwrap_err();
            let took = stopped_at.expect("the pass was reached").elapsed();
            assert!(err.is_cancelled(), "{err:?}");
            eprintln!(
                "{} stopped while {target:?}: returned in {} ms",
                output.file_name(),
                took.as_millis()
            );
            assert!(took < Duration::from_secs(1), "took {took:?}");
            assert!(listing(out.path()).is_empty(), "{:?}", listing(out.path()));
        }
    }
}

/// The original is never a destination, an existing file is never replaced,
/// a changed recording is refused, and silence is not levelled; none of them
/// leaves a file behind.
#[test]
fn refusals_leave_the_original_and_the_folder_alone() {
    let Some(ffmpeg) = bundle() else { return };
    let dir = tempfile::tempdir().unwrap();

    // A recording called sermon.wav in the package folder.
    let source = dir.path().join("sermon.wav");
    std::fs::copy(fixtures().join("media/short-clip.wav"), &source).unwrap();
    let before = sha256(&source);
    let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
    let src = SoundSource {
        path: &source,
        info: &info,
        identity: None,
    };
    let cut = CutRange::new(0.0, 6.0);
    let settings = SoundSettings::default();
    let run =
        |folder: &Path, src: &SoundSource<'_>, output: SoundOutput, settings: &SoundSettings| {
            ffmpeg.render_sound(
                src,
                cut,
                output,
                folder,
                settings,
                &mut |_| {},
                Watchdog::default(),
                &Cancel::new(),
            )
        };
    let err = run(dir.path(), &src, SoundOutput::Sermon, &settings).unwrap_err();
    assert!(
        matches!(
            err,
            SoundError::Media(MediaError::WouldOverwriteSource { .. })
        ),
        "{err:?}"
    );
    assert_eq!(sha256(&source), before);
    assert_eq!(listing(dir.path()), ["sermon.wav"]);

    // An existing file is not replaced.
    let out = tempfile::tempdir().unwrap();
    std::fs::write(out.path().join("untreated.wav"), b"keep").unwrap();
    let err = run(out.path(), &src, SoundOutput::Untreated, &settings).unwrap_err();
    assert!(matches!(err, SoundError::AlreadyExists { .. }), "{err:?}");
    assert_eq!(
        std::fs::read(out.path().join("untreated.wav")).unwrap(),
        b"keep"
    );
    assert_eq!(listing(out.path()), ["untreated.wav"]);

    // A recording that changed since the project was made.
    let changed = SoundSource {
        identity: Some(ss_media::hash::FileIdentity {
            size: 1,
            mtime_ns: 1,
        }),
        ..src
    };
    let out = tempfile::tempdir().unwrap();
    let err = run(out.path(), &changed, SoundOutput::Untreated, &settings).unwrap_err();
    assert!(matches!(err, SoundError::SourceChanged), "{err:?}");

    // A cut past the end, and bad settings.
    let err = ffmpeg
        .render_sound(
            &src,
            CutRange::new(1.0, 7.0),
            SoundOutput::Untreated,
            out.path(),
            &settings,
            &mut |_| {},
            Watchdog::default(),
            &Cancel::new(),
        )
        .unwrap_err();
    assert!(matches!(err, SoundError::CutOutsideRecording), "{err:?}");
    let bad = SoundSettings {
        sample_rate: 32_000,
        ..settings
    };
    assert!(matches!(
        run(out.path(), &src, SoundOutput::Untreated, &bad),
        Err(SoundError::Settings(_))
    ));

    // Silence cannot be levelled.
    let silent = dir.path().join("silent.wav");
    common::generate(
        &ffmpeg,
        &["-f", "lavfi", "-i", "anullsrc=r=16000:cl=mono:d=3"],
        &silent,
    );
    let info = ffmpeg.probe(&silent, &Cancel::new()).unwrap();
    let err = ffmpeg
        .render_sound(
            &SoundSource {
                path: &silent,
                info: &info,
                identity: None,
            },
            CutRange::new(0.0, 3.0),
            SoundOutput::Sermon,
            out.path(),
            &SoundSettings {
                enabled: true,
                ..settings
            },
            &mut |_| {},
            Watchdog::default(),
            &Cancel::new(),
        )
        .unwrap_err();
    assert!(matches!(err, SoundError::TooQuiet), "{err:?}");
    assert!(listing(out.path()).is_empty(), "{:?}", listing(out.path()));
}
