//! The working audio: one streaming pass over a recording (P2-02).
//!
//! One FFmpeg run reads the original recording once and writes the review
//! audio, `full_service.mp3`, with 1.1.1's settings (`core/ffmpeg.py`
//! `convert_to_review_audio`: mono, 16 kHz, `libmp3lame` at 64 kbit/s). In
//! the same run, FFmpeg's loopback decoder (`-dec`) decodes the MP3 it is
//! writing and sends those samples to this process as 16-bit PCM. They are
//! the same samples 1.1.1 got by decoding `full_service.mp3` again
//! (`decode_pcm`), so the waveform peaks are 1.1.1's exactly, and they are
//! what recognition hears. Meanwhile another thread hashes the original for
//! its SHA-256, unless the hash cache already knows it. Nothing holds the
//! whole recording: samples are folded into peaks (and handed to an optional
//! [`SampleSink`]) a block at a time.
//!
//! Later, [`Ffmpeg::decode_samples`] and [`Ffmpeg::stream_samples`] read any
//! range of samples back from `full_service.mp3`, exactly, for the speech
//! engine (`ss-speech` `Recognizer::transcribe` takes 16 kHz mono `f32`).
//!
//! The original is only ever read. Outputs go to a `.partial` file first and
//! are renamed when FFmpeg succeeds, and no output may be the original.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::thread;

use ss_core::Millis;

use crate::ffmpeg::{Args, Cancel, Demuxer, Ffmpeg, MediaError, MediaInfo, Result, Watchdog};
use crate::hash::{self, FileHash, HashCache, HashKey};
use crate::peaks::{self, PeakBuilder, Peaks, SAMPLE_RATE};

/// 1.1.1's review audio file name.
pub const SERVICE_AUDIO_FILE: &str = "full_service.mp3";

/// 1.1.1's peaks file name.
pub const PEAKS_FILE: &str = "waveform_peaks.npy";

/// 1.1.1's receipt id for the review audio (`core/pipeline.py:258`).
pub const REVIEW_AUDIO_ALGORITHM: &str = "review-mp3-mono-16k-64k-v1";

/// 1.1.1's receipt id for the peaks (`core/pipeline.py:293`).
pub const PEAKS_ALGORITHM: &str = "peaks-16k-10bins-v1";

/// Takes decoded samples as they arrive: 16 kHz mono, -1.0 to 1.0.
pub trait SampleSink {
    /// The next block, following straight on from the last.
    ///
    /// # Errors
    ///
    /// Any error stops the decode; it is returned to the caller.
    fn samples(&mut self, block: &[f32]) -> Result<()>;
}

impl SampleSink for Vec<f32> {
    fn samples(&mut self, block: &[f32]) -> Result<()> {
        self.extend_from_slice(block);
        Ok(())
    }
}

/// A file a step wrote, as a 1.1.1 receipt lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
}

/// What [`Ffmpeg::prepare_working_audio`] made.
#[derive(Debug, Clone)]
pub struct WorkingAudio {
    /// The original recording's identity and SHA-256.
    pub source: FileHash,
    /// `full_service.mp3`.
    pub audio: Artifact,
    /// `waveform_peaks.npy`.
    pub peaks_file: Artifact,
    pub peaks: Peaks,
    /// Samples in the working audio.
    pub samples: u64,
}

impl WorkingAudio {
    /// The working audio's length, from its sample count: the one length
    /// every later step can rely on.
    pub fn duration(&self) -> Millis {
        samples_to_millis(self.samples)
    }
}

/// The time of a sample offset, rounded down to the millisecond.
pub fn samples_to_millis(samples: u64) -> Millis {
    Millis::from_millis(i64::try_from(samples / u64::from(SAMPLE_RATE / 1000)).unwrap_or(i64::MAX))
}

/// Where the working audio goes.
#[derive(Debug, Clone)]
pub struct WorkingAudioPaths {
    pub audio: PathBuf,
    pub peaks: PathBuf,
}

impl WorkingAudioPaths {
    /// 1.1.1's names inside a project folder.
    pub fn in_folder(folder: &Path) -> Self {
        Self {
            audio: folder.join(SERVICE_AUDIO_FILE),
            peaks: folder.join(PEAKS_FILE),
        }
    }
}

/// `full_service.mp3` → `full_service.partial.mp3`: the real extension last,
/// so FFmpeg picks the format (1.1.1 `_partial`).
fn partial_path(dest: &Path) -> PathBuf {
    let stem = dest
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = dest
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    dest.with_file_name(format!("{stem}.partial{ext}"))
}

/// Refuse a destination that is, or would replace, the original.
///
/// # Errors
///
/// [`MediaError::WouldOverwriteSource`].
pub fn guard_not_source(dest: &Path, source: &Path) -> Result<()> {
    let refuse = || MediaError::WouldOverwriteSource {
        path: dest.to_owned(),
    };
    let source_real = std::fs::canonicalize(source).map_err(|e| MediaError::io(source, e))?;
    // The destination may not exist yet: compare its folder's real path.
    let dest_real = match std::fs::canonicalize(dest) {
        Ok(p) => p,
        Err(_) => {
            let parent = dest
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let parent = std::fs::canonicalize(parent).map_err(|e| MediaError::io(parent, e))?;
            match dest.file_name() {
                Some(name) => parent.join(name),
                None => return Err(refuse()),
            }
        }
    };
    if dest_real == source_real || same_file(&dest_real, &source_real) {
        return Err(refuse());
    }
    Ok(())
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(a: &Path, b: &Path) -> bool {
    // Real paths are compared above; on Windows they also differ only by
    // letter case.
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

/// Turns the PCM byte stream into samples, whatever size the pipe reads are.
#[derive(Debug, Default)]
struct PcmReader {
    odd: Option<u8>,
    block: Vec<i16>,
    floats: Vec<f32>,
}

impl PcmReader {
    fn feed(&mut self, bytes: &[u8]) -> &[i16] {
        self.block.clear();
        let mut bytes = bytes;
        if let Some(low) = self.odd.take() {
            if let Some((&high, rest)) = bytes.split_first() {
                self.block.push(i16::from_le_bytes([low, high]));
                bytes = rest;
            } else {
                self.odd = Some(low);
            }
        }
        let (pairs, rest) = bytes.as_chunks::<2>();
        self.block
            .extend(pairs.iter().map(|p| i16::from_le_bytes(*p)));
        if let [last] = rest {
            self.odd = Some(*last);
        }
        &self.block
    }

    fn floats(&mut self) -> &[f32] {
        self.floats.clear();
        self.floats
            .extend(self.block.iter().map(|s| f32::from(*s) / 32768.0));
        &self.floats
    }
}

impl Ffmpeg {
    /// Make the working audio for a recording: `full_service.mp3`, its peaks
    /// (written to `waveform_peaks.npy`) and the original's SHA-256, in one
    /// pass. `info` is the recording's probe, whose stream and timeline are
    /// used. `sink`, if given, gets every sample as it is decoded.
    /// `progress` gets the fraction done.
    ///
    /// A second run on an unchanged original takes the SHA-256 from `cache`
    /// and does not hash it again.
    ///
    /// # Errors
    ///
    /// [`MediaError::WouldOverwriteSource`] before anything is written; a
    /// bundle, FFmpeg, stall or stop error; [`MediaError::FileChanged`] if the
    /// original changed while it was read; a write error.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_working_audio(
        &self,
        source: &Path,
        info: &MediaInfo,
        paths: &WorkingAudioPaths,
        cache: &dyn HashCache,
        mut sink: Option<&mut dyn SampleSink>,
        progress: &mut dyn FnMut(f64),
        watchdog: Watchdog,
        cancel: &Cancel,
    ) -> Result<WorkingAudio> {
        let partial = partial_path(&paths.audio);
        for dest in [&paths.audio, &paths.peaks] {
            if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).map_err(|e| MediaError::io(parent, e))?;
            }
        }
        for dest in [&paths.audio, &paths.peaks, &partial] {
            guard_not_source(dest, source)?;
        }
        remove_if_present(&partial)?;

        let (key, cached) = hash::cached(cache, source)?;
        let hash_cancel = Cancel::new();
        let expected_samples = info.duration_seconds * f64::from(SAMPLE_RATE);

        let mut args = Args::ffmpeg(false);
        args.input(source, Some(info.demuxer))?;
        args.extend(["-map", &info.map(), "-vn", "-sn", "-dn"]);
        // One timeline: pad the start with silence if the audio begins after
        // the file does, so sample n is time n / 16000 on the clock `-ss` uses.
        args.extend(["-af", "aresample=async=1:first_pts=0"]);
        args.extend([
            "-ac",
            "1",
            "-ar",
            "16000",
            "-codec:a",
            "libmp3lame",
            "-b:a",
            "64k",
        ]);
        args.output_file(&partial)?;
        // Decode the MP3 being written, and send its samples here.
        args.extend([
            "-dec",
            "0:0",
            "-filter_complex",
            "[dec:0]aformat=sample_fmts=s16:channel_layouts=mono[pcm]",
            "-map",
            "[pcm]",
            "-f",
            "s16le",
            "-codec:a",
            "pcm_s16le",
            "pipe:1",
        ]);

        let mut builder = PeakBuilder::new();
        let mut pcm = PcmReader::default();
        let outcome = thread::scope(|scope| {
            let hasher = cached.is_none().then(|| {
                let hash_cancel = &hash_cancel;
                scope.spawn(move || hash::sha256_file(source, hash_cancel))
            });
            let ran = self.run(
                &args,
                &mut |bytes| {
                    let block = pcm.feed(bytes);
                    builder.push_i16(block);
                    if let Some(sink) = sink.as_deref_mut() {
                        sink.samples(pcm.floats())?;
                    }
                    if expected_samples > 0.0 {
                        #[allow(clippy::cast_precision_loss)]
                        let done = builder.samples() as f64 / expected_samples;
                        progress(done.min(1.0));
                    }
                    Ok(!bytes.is_empty())
                },
                watchdog,
                cancel,
            );
            if ran.is_err() {
                hash_cancel.cancel();
            }
            let hashed = hasher.map(|h| {
                h.join().unwrap_or_else(|_| {
                    Err(MediaError::Unreadable {
                        detail: "the hashing thread stopped".to_owned(),
                    })
                })
            });
            (ran, hashed)
        });
        let (ran, hashed) = outcome;
        if let Err(e) = ran {
            let _ = remove_if_present(&partial);
            return Err(e);
        }
        let source_hash = match cached {
            Some(sha256) => FileHash {
                identity: key.identity,
                sha256,
                from_cache: true,
            },
            None => {
                let checked = hashed
                    .unwrap_or_else(|| {
                        Err(MediaError::Unreadable {
                            detail: "no checksum was computed".to_owned(),
                        })
                    })
                    .and_then(|(identity, sha256)| {
                        if identity == key.identity {
                            Ok((identity, sha256))
                        } else {
                            Err(MediaError::FileChanged {
                                path: source.to_owned(),
                            })
                        }
                    });
                let (identity, sha256) = match checked {
                    Ok(v) => v,
                    Err(e) => {
                        let _ = remove_if_present(&partial);
                        return Err(e);
                    }
                };
                hash::remember(cache, &HashKey::new(source, identity), &sha256);
                FileHash {
                    identity,
                    sha256,
                    from_cache: false,
                }
            }
        };

        let peaks = builder.finish();
        if peaks.samples == 0 {
            let _ = remove_if_present(&partial);
            return Err(MediaError::NoAudio);
        }
        rename(&partial, &paths.audio)?;
        let audio = artifact(&paths.audio, cancel)?;
        peaks::write_npy(&paths.peaks, peaks.legacy())?;
        let peaks_file = artifact(&paths.peaks, cancel)?;
        progress(1.0);
        tracing::info!(
            samples = peaks.samples,
            source_hash_cached = source_hash.from_cache,
            "working audio ready"
        );
        Ok(WorkingAudio {
            source: source_hash,
            audio,
            peaks_file,
            samples: peaks.samples,
            peaks,
        })
    }

    /// Samples `range` (in samples from the start) of a working audio file
    /// such as `full_service.mp3`, exactly as a whole decode gives them.
    ///
    /// # Errors
    ///
    /// A bundle, FFmpeg, stall or stop error.
    pub fn decode_samples(
        &self,
        audio: &Path,
        range: Range<u64>,
        cancel: &Cancel,
    ) -> Result<Vec<f32>> {
        let mut out =
            Vec::with_capacity(usize::try_from(range.end.saturating_sub(range.start)).unwrap_or(0));
        self.stream_samples(audio, Some(range), &mut out, cancel)?;
        Ok(out)
    }

    /// Stream samples of a working audio file to `sink`: all of them, or
    /// `range` (in samples). Returns how many were sent.
    ///
    /// # Errors
    ///
    /// A bundle, FFmpeg, stall or stop error, or one from `sink`.
    pub fn stream_samples(
        &self,
        audio: &Path,
        range: Option<Range<u64>>,
        sink: &mut dyn SampleSink,
        cancel: &Cancel,
    ) -> Result<u64> {
        let mut args = Args::ffmpeg(false);
        args.input(audio, Some(Demuxer::MP3))?;
        args.extend(["-map", "0:a:0", "-vn"]);
        let mut filter = String::new();
        if let Some(r) = &range {
            if r.end <= r.start {
                return Ok(0);
            }
            filter = format!("atrim=start_sample={}:end_sample={},", r.start, r.end);
        }
        filter.push_str("aformat=sample_fmts=s16:channel_layouts=mono");
        args.extend(["-af", &filter, "-ar", "16000"]);
        args.extend(["-f", "s16le", "-codec:a", "pcm_s16le", "pipe:1"]);
        let mut pcm = PcmReader::default();
        let mut sent = 0_u64;
        self.run(
            &args,
            &mut |bytes| {
                let n = pcm.feed(bytes).len();
                sent += n as u64;
                sink.samples(pcm.floats())?;
                Ok(!bytes.is_empty())
            },
            Watchdog::default(),
            cancel,
        )?;
        Ok(sent)
    }
}

fn artifact(path: &Path, cancel: &Cancel) -> Result<Artifact> {
    let (identity, sha256) = hash::sha256_file(path, cancel)?;
    Ok(Artifact {
        path: path.to_owned(),
        size: u64::try_from(identity.size).unwrap_or(0),
        sha256,
    })
}

fn remove_if_present(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(MediaError::io(path, e)),
    }
}

/// Rename with a few retries for Windows, where a virus checker may hold a
/// new file open for a moment.
fn rename(from: &Path, to: &Path) -> Result<()> {
    let mut wait = std::time::Duration::from_millis(50);
    for attempt in 0..6 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if attempt < 5 && ss_core::atomic::is_transient(&e) => {
                thread::sleep(wait);
                wait *= 2;
            }
            Err(e) => return Err(MediaError::io(to, e)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_names_keep_the_extension_last() {
        assert_eq!(
            partial_path(Path::new("/p/full_service.mp3")),
            PathBuf::from("/p/full_service.partial.mp3")
        );
    }

    #[test]
    fn pcm_split_across_reads_is_joined() {
        let samples: Vec<i16> = vec![1, -2, 300, i16::MIN, i16::MAX];
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        for split in 0..bytes.len() {
            let mut r = PcmReader::default();
            let mut got = r.feed(&bytes[..split]).to_vec();
            got.extend_from_slice(r.feed(&bytes[split..]));
            assert_eq!(got, samples, "split at {split}");
        }
        let mut r = PcmReader::default();
        r.feed(&[0x00, 0x80]);
        assert_eq!(r.floats(), &[-1.0]);
    }

    #[test]
    fn the_original_is_never_a_destination() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("service.mp3");
        std::fs::write(&source, b"x").unwrap();
        assert!(matches!(
            guard_not_source(&source, &source),
            Err(MediaError::WouldOverwriteSource { .. })
        ));
        let sneaky = dir.path().join("sub").join("..").join("service.mp3");
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        assert!(matches!(
            guard_not_source(&sneaky, &source),
            Err(MediaError::WouldOverwriteSource { .. })
        ));
        #[cfg(unix)]
        {
            let link = dir.path().join("link.mp3");
            std::os::unix::fs::symlink(&source, &link).unwrap();
            assert!(guard_not_source(&link, &source).is_err());
            let hard = dir.path().join("hard.mp3");
            std::fs::hard_link(&source, &hard).unwrap();
            assert!(guard_not_source(&hard, &source).is_err());
        }
        assert!(guard_not_source(&dir.path().join(SERVICE_AUDIO_FILE), &source).is_ok());
    }

    #[test]
    fn sample_times_round_down() {
        assert_eq!(samples_to_millis(15), Millis::from_millis(0));
        assert_eq!(
            samples_to_millis(16_000 * 90 + 31),
            Millis::from_millis(90_001)
        );
    }
}
