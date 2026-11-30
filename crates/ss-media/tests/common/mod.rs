//! Shared by the tests that need a real FFmpeg.
//!
//! They use the bundle in `SS_FFMPEG_DIR`, or else in the folder
//! `fetch-ffmpeg.sh` fills (`~/.cache/ss-media-ffmpeg/...` on Linux,
//! `vendor/ffmpeg/dist` on Windows). Without one they
//! are skipped, unless `SS_FFMPEG_REQUIRED` is set, as it is in CI, where a
//! missing FFmpeg fails the run.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use ss_media::Ffmpeg;
use ss_media::ffmpeg::pins::LINUX_X64_N8_1_3_1004;

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn default_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        // The bundle the app ships, which `vendor/ffmpeg/fetch_bundle.py`
        // builds (and `fetch-ffmpeg.sh` runs on Windows).
        return Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/ffmpeg/dist"));
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".cache/ss-media-ffmpeg/linux64-n8.1.3-1004-g8524289d26"))
}

/// The FFmpeg to test with, or `None` to skip.
pub fn bundle() -> Option<Ffmpeg> {
    let dir = std::env::var_os("SS_FFMPEG_DIR")
        .map(PathBuf::from)
        .or_else(default_dir);
    let found = dir.as_ref().map(|d| Ffmpeg::in_folder(d.clone()));
    match found {
        Some(Ok(ffmpeg)) => Some(ffmpeg),
        other => {
            let why = match other {
                Some(Err(e)) => format!("{e:?}"),
                _ => "no folder".to_owned(),
            };
            assert!(
                std::env::var_os("SS_FFMPEG_REQUIRED").is_none(),
                "SS_FFMPEG_REQUIRED is set but no FFmpeg bundle was found ({why}); run crates/ss-media/tests/fetch-ffmpeg.sh"
            );
            eprintln!(
                "skipped: no FFmpeg bundle ({why}); run crates/ss-media/tests/fetch-ffmpeg.sh"
            );
            None
        }
    }
}

/// Whether this is the build the golden files were captured with, so audio
/// bytes must match exactly.
pub fn is_golden_build(ffmpeg: &Ffmpeg) -> bool {
    ffmpeg.pins().id == LINUX_X64_N8_1_3_1004.id
}

/// The bundle's `ffmpeg` program, for making test inputs only. The code
/// under test never runs FFmpeg this way.
pub fn ffmpeg_program(ffmpeg: &Ffmpeg) -> PathBuf {
    ffmpeg.folder().join(ffmpeg.pins().ffmpeg.name)
}

/// Make a test recording with FFmpeg's own generators.
pub fn generate(ffmpeg: &Ffmpeg, args: &[&str], out: &Path) {
    let status = std::process::Command::new(ffmpeg_program(ffmpeg))
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(args)
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success(), "could not generate {}", out.display());
}

/// The SHA-256 of a file, independently of the code under test.
pub fn sha256(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).unwrap();
    Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
