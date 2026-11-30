//! Waveform peaks: the loudest sample in each short slice of the working
//! audio, at several zoom levels.
//!
//! 1.1.1 keeps one level, 10 bins a second, in `waveform_peaks.npy`: a NumPy
//! file of little-endian `float32`, one dimension, where each value is the
//! largest `|sample|` (16-bit samples over 32768) in 1,600 samples of the
//! 16 kHz review audio, and the last bin is padded with silence
//! (`core/ffmpeg.py` `compute_peaks`, algorithm id `peaks-16k-10bins-v1`).
//!
//! [`PeakBuilder`] takes samples as they are decoded and keeps only the
//! finest level (100 bins a second, 1.4 MB an hour); coarser levels are the
//! maximum over groups of finer bins. Because 1,600 is ten bins of 160, the
//! 10-a-second level is exactly 1.1.1's.

use std::path::Path;

use crate::ffmpeg::{MediaError, Result};

/// Samples per second of the working audio.
pub const SAMPLE_RATE: u32 = 16_000;

/// 1.1.1's level: the one written to `waveform_peaks.npy`.
pub const LEGACY_BINS_PER_SECOND: u32 = 10;

/// The levels kept, finest first, in bins per second.
pub const LEVELS: [u32; 4] = [100, 10, 1, 0];

/// The finest level's bin, in samples.
const FINEST: usize = (SAMPLE_RATE / LEVELS[0]) as usize;

/// One zoom level.
#[derive(Debug, Clone, PartialEq)]
pub struct PeakLevel {
    /// Samples of 16 kHz audio in each bin.
    pub samples_per_bin: u32,
    /// The loudest `|sample|` in each bin, 0 to 1.
    pub values: Vec<f32>,
}

impl PeakLevel {
    /// The bins covering `start..end` milliseconds, clamped to the level.
    pub fn range_ms(&self, start: i64, end: i64) -> &[f32] {
        let per_ms = f64::from(self.samples_per_bin) / f64::from(SAMPLE_RATE / 1000);
        let to_bin = |ms: i64| {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss
            )]
            let bin = (ms.max(0) as f64 / per_ms).floor() as usize;
            bin.min(self.values.len())
        };
        let (a, b) = (to_bin(start), to_bin(end));
        &self.values[a..b.max(a)]
    }
}

/// Every level of one recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Peaks {
    /// Finest first.
    pub levels: Vec<PeakLevel>,
    /// How many samples the peaks were made from.
    pub samples: u64,
}

impl Peaks {
    /// The level with this many bins a second (0 means one bin per ten
    /// seconds).
    pub fn level(&self, bins_per_second: u32) -> Option<&PeakLevel> {
        let samples_per_bin = samples_per_bin(bins_per_second);
        self.levels
            .iter()
            .find(|l| l.samples_per_bin == samples_per_bin)
    }

    /// 1.1.1's 10-a-second level, as written to `waveform_peaks.npy`.
    pub fn legacy(&self) -> &[f32] {
        self.level(LEGACY_BINS_PER_SECOND)
            .map_or(&[][..], |l| l.values.as_slice())
    }
}

fn samples_per_bin(bins_per_second: u32) -> u32 {
    SAMPLE_RATE
        .checked_div(bins_per_second)
        .unwrap_or(SAMPLE_RATE * 10)
}

/// Builds peaks from 16 kHz mono samples as they arrive.
#[derive(Debug, Default)]
pub struct PeakBuilder {
    fine: Vec<f32>,
    current: f32,
    in_bin: usize,
    samples: u64,
}

impl PeakBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add 16-bit samples.
    pub fn push_i16(&mut self, samples: &[i16]) {
        for &s in samples {
            self.push(f32::from(s) / 32768.0);
        }
    }

    /// Add samples from -1.0 to 1.0.
    pub fn push_f32(&mut self, samples: &[f32]) {
        for &s in samples {
            self.push(s);
        }
    }

    fn push(&mut self, sample: f32) {
        let a = sample.abs();
        if a > self.current {
            self.current = a;
        }
        self.in_bin += 1;
        self.samples += 1;
        if self.in_bin == FINEST {
            self.fine.push(self.current);
            self.current = 0.0;
            self.in_bin = 0;
        }
    }

    pub fn samples(&self) -> u64 {
        self.samples
    }

    /// Finish: the last partial bin is kept, as if padded with silence.
    pub fn finish(mut self) -> Peaks {
        if self.in_bin > 0 {
            self.fine.push(self.current);
        }
        let mut levels = vec![PeakLevel {
            samples_per_bin: samples_per_bin(LEVELS[0]),
            values: self.fine,
        }];
        for &bins in &LEVELS[1..] {
            let per_bin = samples_per_bin(bins);
            let group = (per_bin / levels[0].samples_per_bin) as usize;
            let values = levels[0]
                .values
                .chunks(group)
                .map(|c| c.iter().copied().fold(0.0_f32, f32::max))
                .collect();
            levels.push(PeakLevel {
                samples_per_bin: per_bin,
                values,
            });
        }
        Peaks {
            levels,
            samples: self.samples,
        }
    }
}

/// The bytes of a NumPy `.npy` file holding `values` as 1-D little-endian
/// `float32`, exactly as `numpy.save` (format 1.0, header padded to 64
/// bytes) writes it.
pub fn npy_bytes(values: &[f32]) -> Vec<u8> {
    let dict = format!(
        "{{'descr': '<f4', 'fortran_order': False, 'shape': ({},), }}",
        values.len()
    );
    // magic (6) + version (2) + header length (2) + header, padded with
    // spaces and ended with a newline to a multiple of 64.
    let unpadded = 10 + dict.len() + 1;
    let total = unpadded.div_ceil(64) * 64;
    let header_len = total - 10;
    let mut out = Vec::with_capacity(total + values.len() * 4);
    out.extend_from_slice(b"\x93NUMPY\x01\x00");
    // A 1-D header is far below 64 KiB.
    #[allow(clippy::cast_possible_truncation)]
    out.extend_from_slice(&(header_len as u16).to_le_bytes());
    out.extend_from_slice(dict.as_bytes());
    out.resize(total - 1, b' ');
    out.push(b'\n');
    for v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Write `values` to `path` as 1.1.1's `waveform_peaks.npy`, atomically.
///
/// # Errors
///
/// The file cannot be written.
pub fn write_npy(path: &Path, values: &[f32]) -> Result<()> {
    ss_core::atomic::atomic_write(path, &npy_bytes(values))?;
    Ok(())
}

/// Read a 1-D `float32` `.npy` file, as 1.1.1 checks one before reusing it
/// (`core/pipeline.py` `_peaks_valid`: one dimension, every value finite).
///
/// # Errors
///
/// [`MediaError::BadPeaksFile`] for anything else, or a read error.
pub fn read_npy(path: &Path) -> Result<Vec<f32>> {
    let bytes = std::fs::read(path).map_err(|e| MediaError::io(path, e))?;
    parse_npy(&bytes).ok_or_else(|| MediaError::BadPeaksFile {
        path: path.to_owned(),
    })
}

fn parse_npy(bytes: &[u8]) -> Option<Vec<f32>> {
    let rest = bytes.strip_prefix(b"\x93NUMPY")?;
    let (major, rest) = (rest.first()?, rest.get(2..)?);
    let (header_len, rest) = match major {
        1 => (
            usize::from(u16::from_le_bytes(rest.get(..2)?.try_into().ok()?)),
            rest.get(2..)?,
        ),
        2 | 3 => (
            usize::try_from(u32::from_le_bytes(rest.get(..4)?.try_into().ok()?)).ok()?,
            rest.get(4..)?,
        ),
        _ => return None,
    };
    let header = std::str::from_utf8(rest.get(..header_len)?).ok()?;
    let data = rest.get(header_len..)?;
    let compact: String = header.chars().filter(|c| !c.is_whitespace()).collect();
    if !compact.contains("'descr':'<f4'") || !compact.contains("'fortran_order':False") {
        return None;
    }
    let shape = compact.split("'shape':(").nth(1)?.split(')').next()?;
    let mut dims = shape.split(',').filter(|d| !d.is_empty());
    let n: usize = dims.next()?.parse().ok()?;
    if dims.next().is_some() || data.len() != n.checked_mul(4)? {
        return None;
    }
    let values: Vec<f32> = data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect();
    values.iter().all(|v| v.is_finite()).then_some(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1.1.1's `compute_peaks`, written out the slow way.
    fn legacy(samples: &[i16]) -> Vec<f32> {
        samples
            .chunks(1600)
            .map(|c| {
                c.iter()
                    .map(|s| (f32::from(*s) / 32768.0).abs())
                    .fold(0.0, f32::max)
            })
            .collect()
    }

    fn samples(n: usize) -> Vec<i16> {
        (0..n)
            .map(|i| {
                #[allow(clippy::cast_possible_truncation)]
                let v = ((i * 7919) % 65536) as i32 - 32768;
                i16::try_from(v).unwrap()
            })
            .collect()
    }

    #[test]
    fn the_ten_a_second_level_is_the_legacy_one() {
        for n in [0, 1, 159, 160, 1599, 1600, 1601, 16_000 * 3 + 17] {
            let s = samples(n);
            let mut b = PeakBuilder::new();
            // Arbitrary block sizes, as pipe reads deliver them.
            for chunk in s.chunks(333) {
                b.push_i16(chunk);
            }
            let peaks = b.finish();
            assert_eq!(peaks.legacy(), legacy(&s).as_slice(), "n = {n}");
            assert_eq!(peaks.samples, n as u64);
        }
    }

    #[test]
    fn coarser_levels_are_maxima_of_finer_ones() {
        let s = samples(16_000 * 25 + 5);
        let mut b = PeakBuilder::new();
        b.push_i16(&s);
        let p = b.finish();
        assert_eq!(p.level(100).unwrap().values.len(), 2501);
        assert_eq!(p.level(10).unwrap().values.len(), 251);
        assert_eq!(p.level(1).unwrap().values.len(), 26);
        assert_eq!(p.level(0).unwrap().values.len(), 3);
        let fine = &p.level(100).unwrap().values;
        let top = fine.iter().copied().fold(0.0, f32::max);
        assert_eq!(
            p.level(0)
                .unwrap()
                .values
                .iter()
                .copied()
                .fold(0.0, f32::max),
            top
        );
        assert_eq!(p.level(10).unwrap().range_ms(1000, 2000).len(), 10);
        assert_eq!(p.level(10).unwrap().range_ms(24_000, 99_000).len(), 11);
        assert!(p.level(10).unwrap().range_ms(5000, 1000).is_empty());
    }

    #[test]
    fn full_scale_negative_is_one() {
        let mut b = PeakBuilder::new();
        b.push_i16(&[i16::MIN, 0, 5]);
        assert_eq!(b.finish().legacy(), &[1.0]);
    }

    #[test]
    fn npy_files_are_byte_for_byte_numpy_and_read_back() {
        let golden = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/golden/short-clip/peaks.npy"
        ))
        .unwrap();
        let values = parse_npy(&golden).unwrap();
        assert_eq!(values.len(), 60);
        assert_eq!(npy_bytes(&values), golden);
        assert_eq!(parse_npy(&npy_bytes(&[])).unwrap(), Vec::<f32>::new());
        assert_eq!(npy_bytes(&[]).len() % 64, 0);
    }

    #[test]
    fn damaged_or_foreign_npy_files_are_refused() {
        let good = npy_bytes(&[0.5, 0.25]);
        assert!(parse_npy(&good).is_some());
        assert!(parse_npy(&good[..good.len() - 1]).is_none(), "short data");
        assert!(parse_npy(b"\x93NUMPY").is_none());
        assert!(parse_npy(b"not numpy at all").is_none());
        let f8 = String::from_utf8_lossy(&good).replace("<f4", "<f8");
        assert!(parse_npy(f8.as_bytes()).is_none());
        let mut nan = npy_bytes(&[0.5]);
        let len = nan.len();
        nan[len - 4..].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(parse_npy(&nan).is_none(), "1.1.1 refuses non-finite peaks");
        let two_d = String::from_utf8_lossy(&npy_bytes(&[0.5, 0.25])).replace("(2,)", "(1,2)");
        assert!(parse_npy(two_d.as_bytes()).is_none());
    }
}
