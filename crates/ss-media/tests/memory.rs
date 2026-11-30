//! P2-02 acceptance: peak memory stays under 200 MB for a 3-hour recording.
//!
//! In its own test program so that nothing else runs in the same process.
//! Measures the peak resident memory of this process (`VmHWM`) and of every
//! FFmpeg it starts (sampled from `/proc` while they run), on a synthetic
//! 3-hour recording made by FFmpeg's tone generator. Linux only: that is
//! where `/proc` is; the code under test is the same on Windows.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ss_media::{Cancel, NoHashCache, Watchdog, WorkingAudioPaths};

use common::bundle;

const LIMIT_KB: u64 = 200 * 1024;

/// A `kB` field of a `/proc/<pid>/status` file.
fn status_kb(pid: &str, field: &str) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status
        .lines()
        .find_map(|l| l.strip_prefix(field))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
}

/// Children of this process, by scanning `/proc`.
fn children() -> Vec<String> {
    let me = std::process::id().to_string();
    let mut out = Vec::new();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) {
            let ppid = stat
                .rsplit(')')
                .next()
                .and_then(|s| s.split_whitespace().nth(1));
            if ppid == Some(me.as_str()) {
                out.push(name);
            }
        }
    }
    out
}

#[test]
fn peak_memory_stays_under_200_mb_for_three_hours() {
    let Some(ffmpeg) = bundle() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("three-hours.flac");
    // Three hours of a tone whose loudness rises and falls, 16 kHz mono FLAC
    // (about 190 MB).
    common::generate(
        &ffmpeg,
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=f=220:r=16000:d=10800,volume='0.5+0.4*sin(t/7)':eval=frame",
            "-c:a",
            "flac",
        ],
        &source,
    );

    // Sample every child's peak memory while the decode runs.
    let child_peak = Arc::new(AtomicU64::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let watcher = {
        let (peak, done) = (Arc::clone(&child_peak), Arc::clone(&done));
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                for pid in children() {
                    if let Some(kb) = status_kb(&pid, "VmHWM:") {
                        peak.fetch_max(kb, Ordering::Relaxed);
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        })
    };

    let started = Instant::now();
    let info = ffmpeg.probe(&source, &Cancel::new()).unwrap();
    assert_eq!(info.duration_seconds, 10_800.0);
    let out = tempfile::tempdir().unwrap();
    let made = ffmpeg
        .prepare_working_audio(
            &source,
            &info,
            &WorkingAudioPaths::in_folder(out.path()),
            &NoHashCache,
            None,
            &mut |_| {},
            Watchdog::default(),
            &Cancel::new(),
        )
        .unwrap();
    let took = started.elapsed();
    done.store(true, Ordering::Relaxed);
    watcher.join().unwrap();

    assert_eq!(made.samples, 10_800 * 16_000);
    assert_eq!(made.peaks.legacy().len(), 108_000);
    let ours = status_kb("self", "VmHWM:").unwrap();
    let theirs = child_peak.load(Ordering::Relaxed);
    eprintln!(
        "3-hour recording: {:.1} s; peak memory: this process {} MB, FFmpeg {} MB, together {} MB",
        took.as_secs_f64(),
        ours / 1024,
        theirs / 1024,
        (ours + theirs) / 1024
    );
    assert!(theirs > 0, "FFmpeg's memory was never sampled");
    assert!(ours < LIMIT_KB, "this process peaked at {ours} kB");
    assert!(
        ours + theirs < LIMIT_KB,
        "together they peaked at {} kB",
        ours + theirs
    );
}
