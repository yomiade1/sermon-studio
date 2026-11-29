//! Finding and checking the bundled FFmpeg.
//!
//! There is one place FFmpeg can come from: the bundle folder the app was
//! installed with. Nothing searches `PATH`, the current folder or WinGet, and
//! no setting can point elsewhere (PLAN section 5, item 3; 1.1.1 searched all
//! of those, `core/ffmpeg.py` `find_ffmpeg`).
//!
//! Before every run the program and the libraries it loads are hashed and
//! compared with the compiled-in pins ([`super::pins`]). A changed or missing
//! file stops the run with a plain message. On Windows the checked files stay
//! open, refusing writes and deletes, until the run ends, so they cannot be
//! swapped between the check and the start. (Linux is only for development
//! and CI, and has no such lock.)

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::cancel::Cancel;
use super::error::{MediaError, Result};
use super::pins::{self, PinnedBundle, PinnedFile};

/// Name of the bundle folder beside the app's program.
pub const BUNDLE_FOLDER: &str = "ffmpeg";

/// The bundled FFmpeg. Cheap to clone; checks happen per run.
#[derive(Debug, Clone)]
pub struct Ffmpeg {
    folder: PathBuf,
    pins: &'static PinnedBundle,
}

/// Which bundled program to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Program {
    Ffmpeg,
    Ffprobe,
}

impl Ffmpeg {
    /// The bundle in the `ffmpeg` folder beside the running program, where
    /// the installer puts it.
    ///
    /// # Errors
    ///
    /// [`MediaError::NoBundleForPlatform`] or [`MediaError::FfmpegMissing`].
    pub fn beside_app() -> Result<Self> {
        let exe = std::env::current_exe().map_err(|e| MediaError::io("<program>", e))?;
        let folder = exe
            .parent()
            .map(|p| p.join(BUNDLE_FOLDER))
            .ok_or_else(|| MediaError::FfmpegMissing { file: exe.clone() })?;
        Self::in_folder(folder)
    }

    /// The bundle in `folder`. The app passes the folder it was installed
    /// with; tests pass the folder the fetch script filled. Every file is
    /// still checked against the compiled-in pins before each run.
    ///
    /// # Errors
    ///
    /// [`MediaError::NoBundleForPlatform`] or [`MediaError::FfmpegMissing`].
    pub fn in_folder(folder: impl Into<PathBuf>) -> Result<Self> {
        let pins = pins::bundled().ok_or(MediaError::NoBundleForPlatform)?;
        let folder = folder.into();
        for file in pins.files() {
            let path = folder.join(file.name);
            if !path.is_file() {
                return Err(MediaError::FfmpegMissing { file: path });
            }
        }
        Ok(Self { folder, pins })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The build this bundle must be.
    pub fn pins(&self) -> &'static PinnedBundle {
        self.pins
    }

    /// Check `program` and the libraries against the pins.
    ///
    /// # Errors
    ///
    /// [`MediaError::FfmpegMissing`], [`MediaError::FfmpegChanged`] or a read
    /// error.
    pub(crate) fn verify(&self, program: Program, cancel: &Cancel) -> Result<Verified> {
        let pin = match program {
            Program::Ffmpeg => &self.pins.ffmpeg,
            Program::Ffprobe => &self.pins.ffprobe,
        };
        let mut locks = Vec::with_capacity(1 + self.pins.libraries.len());
        for file in std::iter::once(pin).chain(self.pins.libraries.iter()) {
            locks.push(verify_file(&self.folder.join(file.name), file, cancel)?);
        }
        Ok(Verified {
            program: self.folder.join(pin.name),
            folder: self.folder.clone(),
            _locks: locks,
        })
    }

    /// Check every file of the bundle now, for a start-up or settings check.
    ///
    /// # Errors
    ///
    /// As [`Ffmpeg::verify`].
    pub fn check(&self) -> Result<()> {
        let cancel = Cancel::new();
        self.verify(Program::Ffmpeg, &cancel)?;
        self.verify(Program::Ffprobe, &cancel).map(|_| ())
    }
}

/// A program that has just been checked, with its files held open.
#[derive(Debug)]
pub(crate) struct Verified {
    pub program: PathBuf,
    pub folder: PathBuf,
    _locks: Vec<File>,
}

/// Open `path` for reading, refusing other writers and deleters on Windows.
fn open_locked(path: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_SHARE_READ`: others may read and run the file, but not
        /// write, rename or delete it while it is open.
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        options.share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

fn verify_file(path: &Path, pin: &PinnedFile, cancel: &Cancel) -> Result<File> {
    let mut file = open_locked(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            MediaError::FfmpegMissing {
                file: path.to_owned(),
            }
        } else {
            MediaError::io(path, e)
        }
    })?;
    if let Some(bytes) = pin.bytes {
        let len = file.metadata().map_err(|e| MediaError::io(path, e))?.len();
        if len != bytes {
            tracing::error!(
                file = pin.name,
                len,
                expected = bytes,
                "bundled FFmpeg file has the wrong size"
            );
            return Err(MediaError::FfmpegChanged {
                file: pin.name,
                actual_sha256: String::new(),
            });
        }
    }
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1 << 20];
    loop {
        if cancel.is_cancelled() {
            return Err(MediaError::Cancelled);
        }
        let n = file
            .read(&mut buffer)
            .map_err(|e| MediaError::io(path, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    let actual = crate::hash::hex(&hasher.finalize());
    if actual != pin.sha256 {
        tracing::error!(file = pin.name, actual = %actual, "bundled FFmpeg file does not match its pin");
        return Err(MediaError::FfmpegChanged {
            file: pin.name,
            actual_sha256: actual,
        });
    }
    Ok(file)
}
