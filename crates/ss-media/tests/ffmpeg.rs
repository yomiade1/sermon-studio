//! P2-01 acceptance with a real FFmpeg: a changed bundle is refused, hostile
//! file names and disguised playlists are handled safely, a stalled input
//! can be stopped within a second, and a killed parent leaves no FFmpeg.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

use ss_media::ffmpeg::{Args, Demuxer};
use ss_media::{Cancel, Ffmpeg, MediaError, Watchdog};

use common::{bundle, fixtures, sha256};

/// A copy of the bundle in `dir`, with `tamper` changed by one byte.
fn copy_bundle(ffmpeg: &Ffmpeg, dir: &Path, tamper: Option<&str>) -> Ffmpeg {
    for file in ffmpeg.pins().files() {
        let from = ffmpeg.folder().join(file.name);
        let to = dir.join(file.name);
        std::fs::copy(&from, &to).unwrap();
        if tamper == Some(file.name) {
            let mut bytes = std::fs::read(&to).unwrap();
            let middle = bytes.len() / 2;
            bytes[middle] ^= 0x01;
            std::fs::write(&to, bytes).unwrap();
        }
    }
    Ffmpeg::in_folder(dir).unwrap()
}

#[test]
fn a_changed_ffmpeg_is_refused_before_it_runs() {
    let Some(ffmpeg) = bundle() else { return };
    let clip = fixtures().join("media/short-clip.wav");

    let dir = tempfile::tempdir().unwrap();
    let copy = copy_bundle(&ffmpeg, dir.path(), None);
    assert_eq!(
        copy.probe(&clip, &Cancel::new()).unwrap().duration_seconds,
        6.0
    );

    for program in [ffmpeg.pins().ffprobe.name, ffmpeg.pins().ffmpeg.name] {
        let dir = tempfile::tempdir().unwrap();
        let tampered = copy_bundle(&ffmpeg, dir.path(), Some(program));
        let err = if program == ffmpeg.pins().ffprobe.name {
            tampered.probe(&clip, &Cancel::new()).unwrap_err()
        } else {
            let mut args = Args::ffmpeg(false);
            args.input(&clip, None).unwrap();
            args.extend(["-f", "null", "-"]);
            tampered
                .run(
                    &args,
                    &mut |_| Ok(true),
                    Watchdog::default(),
                    &Cancel::new(),
                )
                .unwrap_err()
        };
        match err {
            MediaError::FfmpegChanged {
                file,
                actual_sha256,
            } => {
                assert_eq!(file, program);
                assert_eq!(actual_sha256.len(), 64);
            }
            other => panic!("{program}: {other:?}"),
        }
        assert!(err_is_plain(program, &tampered));
    }
}

/// The refusal message names no path and no hash.
fn err_is_plain(program: &str, tampered: &Ffmpeg) -> bool {
    let message = tampered.check().unwrap_err().to_string();
    !message.contains(program) && !message.contains('/') && !message.contains('\\')
}

#[test]
fn a_missing_bundle_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        Ffmpeg::in_folder(dir.path()),
        Err(MediaError::FfmpegMissing { .. })
    ));
}

#[test]
fn a_file_name_starting_with_a_dash_is_read_as_a_file() {
    let Some(ffmpeg) = bundle() else { return };
    let dir = tempfile::tempdir().unwrap();
    // Names FFmpeg would take as options if they were passed bare: "-y"
    // (overwrite), "-i" (an input), and one that looks like a protocol.
    // Windows does not allow ":" in a file name ("pipe:0.wav" would be an
    // alternate data stream of a file called "pipe"), so that case is
    // Unix-only there.
    let mut names = vec!["-y.wav", "-i", "-f lavfi.wav"];
    if cfg!(not(windows)) {
        names.push("pipe:0.wav");
    }
    for name in &names {
        let name = *name;
        let source = dir.path().join(name);
        std::fs::copy(fixtures().join("media/short-clip.wav"), &source).unwrap();
        let before = sha256(&source);
        let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
        assert_eq!(info.duration_seconds, 6.0, "{name}");
        assert_eq!(info.demuxer.name(), "wav");

        let out = dir
            .path()
            .join(format!("out-{}", name.trim_start_matches('-')));
        let made = ffmpeg
            .prepare_working_audio(
                &source,
                &info,
                &ss_media::WorkingAudioPaths::in_folder(&out),
                &ss_media::NoHashCache,
                None,
                &mut |_| {},
                Watchdog::default(),
                &Cancel::new(),
            )
            .unwrap();
        assert_eq!(made.samples, 96_000, "{name}");
        assert_eq!(sha256(&source), before, "{name}: the original changed");
    }
    // Nothing else appeared beside the recordings.
    let mut found: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    assert_eq!(found.len(), names.len() * 2, "{found:?}");
}

fn write_disguises(dir: &Path) -> Vec<std::path::PathBuf> {
    let target = fixtures().join("media/short-clip.wav");
    let target = std::path::absolute(target).unwrap();
    let hls = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nfile://{t}\n#EXTINF:6,\nhttp://127.0.0.1:9/a.ts\n#EXT-X-ENDLIST\n",
        t = target.display()
    );
    let concat = format!("ffconcat version 1.0\nfile '{}'\n", target.display());
    let mut paths = Vec::new();
    for (name, text) in [
        ("playlist.mp4", hls.as_str()),
        ("playlist.m3u8", hls.as_str()),
        ("list.mp4", concat.as_str()),
        ("list.ffconcat", concat.as_str()),
    ] {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        paths.push(path);
    }
    paths
}

#[test]
fn a_playlist_disguised_as_a_video_is_refused() {
    let Some(ffmpeg) = bundle() else { return };
    let dir = tempfile::tempdir().unwrap();
    for path in write_disguises(dir.path()) {
        let err = ffmpeg.probe(&path, &Cancel::new()).unwrap_err();
        assert!(
            matches!(
                err,
                MediaError::NotSupported { .. } | MediaError::Unreadable { .. }
            ),
            "{}: {err:?}",
            path.display()
        );
        // FFmpeg itself, given the file without a container named, refuses it
        // too, and so never opens what the list points to.
        let mut args = Args::ffmpeg(false);
        args.input(&path, None).unwrap();
        args.extend(["-f", "null", "-"]);
        let err = ffmpeg
            .run(
                &args,
                &mut |_| Ok(true),
                Watchdog::default(),
                &Cancel::new(),
            )
            .unwrap_err();
        assert!(
            matches!(err, MediaError::Failed { .. }),
            "{}: {err:?}",
            path.display()
        );
        // Naming a container that is not allowed is refused as well.
        let mut args = Args::ffmpeg(false);
        args.input(&path, Some(Demuxer::MP3)).unwrap();
        args.extend(["-f", "null", "-"]);
        assert!(
            ffmpeg
                .run(
                    &args,
                    &mut |_| Ok(true),
                    Watchdog::default(),
                    &Cancel::new()
                )
                .is_err()
        );
    }
}

#[test]
fn every_accepted_container_probes() {
    let Some(ffmpeg) = bundle() else { return };
    let dir = tempfile::tempdir().unwrap();
    let clip = fixtures().join("media/speech-clip.flac");
    for (ext, extra) in [
        ("mp3", &["-c:a", "libmp3lame"][..]),
        ("m4a", &["-c:a", "aac"][..]),
        ("mp4", &["-c:a", "aac"][..]),
        ("mov", &["-c:a", "aac"][..]),
        ("mkv", &["-c:a", "flac"][..]),
        ("wav", &["-c:a", "pcm_s16le"][..]),
    ] {
        let out = dir.path().join(format!("clip.{ext}"));
        let mut args: Vec<&str> = vec!["-i"];
        let clip_str = clip.to_str().unwrap();
        args.push(clip_str);
        args.extend_from_slice(extra);
        common::generate(&ffmpeg, &args, &out);
        let info = ffmpeg.probe(&out, &Cancel::new()).unwrap();
        assert!((info.duration_seconds - 7.0).abs() < 0.2, "{ext}: {info:?}");
        assert_eq!(info.audio.channels, 1, "{ext}");
    }
}

/// A named pipe that gives FFmpeg the start of a WAV file and then nothing,
/// while staying open: what a recording on a network share that stopped
/// answering looks like.
#[cfg(target_os = "linux")]
struct StalledInput {
    path: std::path::PathBuf,
    _dir: tempfile::TempDir,
    writer: Option<std::thread::JoinHandle<()>>,
    release: std::sync::mpsc::Sender<()>,
}

#[cfg(target_os = "linux")]
impl StalledInput {
    fn new() -> Self {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stalled.wav");
        let status = std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let p = path.clone();
        let writer = std::thread::spawn(move || {
            let mut f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
            let clip = std::fs::read(fixtures().join("media/short-clip.wav")).unwrap();
            let _ = f.write_all(&clip[..44 + 16_000]);
            let _ = f.flush();
            let _ = wait.recv_timeout(Duration::from_secs(60));
        });
        Self {
            path,
            _dir: dir,
            writer: Some(writer),
            release,
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for StalledInput {
    fn drop(&mut self) {
        use std::os::unix::fs::OpenOptionsExt;
        // A reader that opens without waiting (`O_NONBLOCK`), so a writer
        // still waiting for one is let go; then let it finish.
        const O_NONBLOCK: i32 = 0o4000;
        let _reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(O_NONBLOCK)
            .open(&self.path);
        let _ = self.release.send(());
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
    }
}

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
#[test]
fn cancel_returns_within_a_second_on_a_stalled_input() {
    let Some(ffmpeg) = bundle() else { return };

    // While probing.
    let stalled = StalledInput::new();
    let (cancel, t) = cancel_after(Duration::from_millis(500));
    let err = ffmpeg.probe(&stalled.path, &cancel).unwrap_err();
    let returned = Instant::now();
    let took = returned - t.join().unwrap();
    assert!(matches!(err, MediaError::Cancelled), "{err:?}");
    eprintln!("probe: cancel returned in {} ms", took.as_millis());
    assert!(took < Duration::from_secs(1), "probe took {took:?} to stop");

    // While decoding.
    let stalled = StalledInput::new();
    let info = ffmpeg
        .probe(&fixtures().join("media/short-clip.wav"), &Cancel::new())
        .unwrap();
    // The checksum is known, so only FFmpeg reads the pipe.
    let cache = ss_media::MemoryHashCache::new();
    let id = ss_media::hash::identity(&stalled.path).unwrap();
    ss_media::HashCache::remember(
        &cache,
        &ss_media::hash::HashKey::new(&stalled.path, id),
        &"0".repeat(64),
    )
    .unwrap();
    let out = tempfile::tempdir().unwrap();
    let (cancel, t) = cancel_after(Duration::from_millis(500));
    let err = ffmpeg
        .prepare_working_audio(
            &stalled.path,
            &info,
            &ss_media::WorkingAudioPaths::in_folder(out.path()),
            &cache,
            None,
            &mut |_| {},
            Watchdog::default(),
            &cancel,
        )
        .unwrap_err();
    let took = Instant::now() - t.join().unwrap();
    assert!(matches!(err, MediaError::Cancelled), "{err:?}");
    eprintln!("decode: cancel returned in {} ms", took.as_millis());
    assert!(
        took < Duration::from_secs(1),
        "decode took {took:?} to stop"
    );
    assert!(
        std::fs::read_dir(out.path()).unwrap().next().is_none(),
        "a stopped decode leaves no files"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn the_watchdog_stops_a_stalled_input() {
    let Some(ffmpeg) = bundle() else { return };
    let stalled = StalledInput::new();
    let started = Instant::now();
    let mut args = Args::ffmpeg(true);
    args.input(
        &stalled.path,
        Some(ss_media::ffmpeg::Demuxer::from_format_name("wav").unwrap()),
    )
    .unwrap();
    args.extend(["-f", "null", "-"]);
    let err = ffmpeg
        .run_with_progress(
            &args,
            None,
            &mut |_| {},
            Watchdog {
                stall: Duration::from_millis(1500),
                limit: None,
            },
            &Cancel::new(),
        )
        .unwrap_err();
    assert!(matches!(err, MediaError::Stalled { .. }), "{err:?}");
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn progress_is_reported_from_ffmpeg() {
    let Some(ffmpeg) = bundle() else { return };
    let source = fixtures().join("media/service-a.flac");
    let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
    let mut args = Args::ffmpeg(true);
    args.input(&source, Some(info.demuxer)).unwrap();
    args.extend(["-map", &info.map(), "-f", "null", "-"]);
    let mut seen = Vec::new();
    ffmpeg
        .run_with_progress(
            &args,
            Some(info.duration()),
            &mut |f| seen.push(f),
            Watchdog::default(),
            &Cancel::new(),
        )
        .unwrap();
    assert!(!seen.is_empty());
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
    assert_eq!(seen.last().copied().flatten(), Some(1.0));
}

/// Acceptance (P2-01): a killed parent leaves no FFmpeg. The parent is this
/// test program run again: it starts ffprobe on a stalled input and is then
/// killed outright.
#[cfg(target_os = "linux")]
#[test]
fn a_killed_parent_leaves_no_ffmpeg_running() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    if let Some(fifo) = std::env::var_os("SS_MEDIA_PARENT_HELPER") {
        // The parent's side: probe a pipe that never finishes.
        let Some(ffmpeg) = bundle() else { return };
        println!("probing");
        let _ = ffmpeg.probe(Path::new(&fifo), &Cancel::new());
        return;
    }
    let Some(_) = bundle() else { return };
    // This process holds the pipe open, so the stalled input outlives the
    // parent: only the parent's death can end ffprobe.
    let stalled = StalledInput::new();
    let fifo = stalled.path.display().to_string();
    let mut parent = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "a_killed_parent_leaves_no_ffmpeg_running",
            "--nocapture",
            "--test-threads",
            "1",
        ])
        .env("SS_MEDIA_PARENT_HELPER", &stalled.path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut started = false;
    for line in BufReader::new(parent.stdout.take().unwrap()).lines() {
        if line.unwrap().contains("probing") {
            started = true;
            break;
        }
    }
    assert!(started, "the parent did not start");
    // Wait for ffprobe to appear with the pipe on its command line.
    let deadline = Instant::now() + Duration::from_secs(10);
    let probe_pid = loop {
        if let Some(pid) = find_process_with_arg(&fifo) {
            break pid;
        }
        assert!(Instant::now() < deadline, "ffprobe never started");
        std::thread::sleep(Duration::from_millis(20));
    };
    parent.kill().unwrap();
    parent.wait().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while is_running(probe_pid) {
        assert!(
            Instant::now() < deadline,
            "ffprobe {probe_pid} outlived its killed parent"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(target_os = "linux")]
fn find_process_with_arg(needle: &str) -> Option<u32> {
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid == std::process::id() {
            continue;
        }
        let Ok(cmdline) = std::fs::read(entry.path().join("cmdline")) else {
            continue;
        };
        let args: Vec<String> = cmdline
            .split(|b| *b == 0)
            .map(|a| String::from_utf8_lossy(a).into_owned())
            .collect();
        let is_probe = args.first().is_some_and(|a| a.ends_with("ffprobe"));
        if is_probe && args.iter().any(|a| a.contains(needle)) && is_running(pid) {
            return Some(pid);
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn is_running(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => false,
        Ok(stat) => !matches!(
            stat.rsplit(')')
                .next()
                .and_then(|s| s.trim().chars().next()),
            Some('Z' | 'X') | None
        ),
    }
}
