//! Who is speaking: 1.1.1 `core/speakers.py` and the rules of its
//! `ui/speakers_dialog.py`, as row-level changes on the sermon's one
//! history.
//!
//! **Guessing** ([`Diarizer`], [`diarize`]) is 1.1.1's
//! `cepstral-clusters-v1`, step for step. It uses no trained model, stores
//! no voice prints, and runs on the computer:
//!
//! 1. The recognised lines of the service are joined into stretches of
//!    speech (overlapping lines become one stretch; lines with impossible
//!    times are skipped).
//! 2. Each stretch is cut into 2-second parts. Every part is listed, but
//!    only parts with at least 0.7 seconds of sound that is not near
//!    silence (root mean square at least 0.003) are measured.
//! 3. A part is measured by its sound's colour: 13 cepstral numbers from a
//!    24-band mel filter bank over 512-sample frames every 160 samples,
//!    averaged over the part, and how much each varies (26 numbers).
//! 4. The measurements are scaled, then put into as many groups as the
//!    person asked for (k-means, farthest-first start, at most 30 rounds).
//! 5. A part gets its group's speaker only when it is clearly nearer that
//!    group than the next one (15% margin); otherwise it stays "Not known".
//!    Every part starts unchecked. With fewer than two measured parts per
//!    group nothing is guessed.
//!
//! It reads the audio as it streams from FFmpeg, keeping only the samples
//! of the part being measured, so a long service is never held in memory
//! (1.1.1 held all of it).
//!
//! **Editing** ([`Speakers`]) turns each change a person makes into
//! [`SpeakerWrite`]s, checked as 1.1.1 `validate_turn` and `collect` check
//! them, and [`Speakers::save`] saves them as one undo step of kind
//! [`EditKind::Speakers`] on the sermon's history, so the transcript's
//! Undo reverses them too.

use std::f64::consts::PI;

use ss_store::{
    Change, Durability, MAX_SPEAKER_NAME, Reader, SpeakerLabel, SpeakerRows, SpeakerTurn,
    SpeakerWrite, Store, StoreError, TurnValues,
};

use crate::model::EditKind;

/// The guessing method, as 1.1.1 records it.
pub const METHOD: &str = "cepstral-clusters-v1";
/// The most groups a guess can be asked for (1.1.1's spin box).
pub const MAX_GROUPS: usize = 12;
/// A part's length when guessing, and a new part's length.
pub const PART_SECONDS: f64 = 2.0;
/// How long Listen plays at most, in milliseconds (1.1.1 `preview_turn`).
pub const LISTEN_MS: i64 = 10_000;

const NFFT: usize = 512;
const HOP: usize = 160;
const BANDS: usize = 24;
const CEPSTRA: usize = 13;
const FEATURE: usize = 2 * CEPSTRA;

/// What can go wrong with speakers. Messages are written for volunteers.
#[derive(Debug, thiserror::Error)]
pub enum SpeakersError {
    /// The number of groups or the sample rate cannot be used (1.1.1's
    /// message).
    #[error("Choose 1–12 acoustic groups and a sample rate of at least 8 kHz")]
    BadRequest,
    /// The person stopped the guess.
    #[error("The guess was stopped.")]
    Stopped,
    /// The audio was not as long as expected.
    #[error("The recording's audio changed while it was being read. Try again.")]
    AudioChanged,
    /// A change was refused, and nothing changed. The message says why.
    #[error("{0}")]
    Refused(String),
    /// Reading or saving failed.
    #[error(transparent)]
    Store(#[from] StoreError),
}

fn refused(message: &str) -> SpeakersError {
    SpeakersError::Refused(message.to_owned())
}

// ---------------------------------------------------------------------------
// Guessing
// ---------------------------------------------------------------------------

/// One part of a guess.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuessTurn {
    /// Seconds from the start of the recording, exactly as 1.1.1 works
    /// them out.
    pub start: f64,
    pub end: f64,
    /// The group it was put in (from 0), when it is clearly in one.
    pub group: Option<usize>,
}

/// What a guess found.
#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    /// The groups any measured part was put in, from 0, in order.
    pub groups: Vec<usize>,
    pub turns: Vec<GuessTurn>,
    /// `cepstral-clusters-v1`, with `; insufficient speech` when there was
    /// too little to guess from.
    pub method: String,
}

impl Guess {
    /// The speakers to name: `speaker_1` is "Speaker 1".
    #[must_use]
    pub fn labels(&self) -> Vec<SpeakerLabel> {
        self.groups
            .iter()
            .map(|g| SpeakerLabel {
                key: group_key(*g),
                name: format!("Speaker {}", g + 1),
            })
            .collect()
    }

    /// Whether anyone was told apart.
    #[must_use]
    pub fn found_anyone(&self) -> bool {
        !self.groups.is_empty()
    }
}

fn group_key(group: usize) -> String {
    format!("speaker_{}", group + 1)
}

/// The fixed numbers of the measurement: window, filter bank, transform.
struct Measure {
    hann: Vec<f64>,
    /// For each band: the first bin and its weights.
    bank: Vec<(usize, Vec<f64>)>,
    dct: Vec<[f64; BANDS]>,
    fft: Fft,
}

impl Measure {
    fn new(rate: u32) -> Self {
        let rate = f64::from(rate);
        // np.hanning: 0.5 + 0.5 cos(pi n / (M - 1)), n = 1 - M, 3 - M, …, M - 1.
        let m = NFFT as f64;
        let hann = (0..NFFT)
            .map(|k| {
                let n = (1.0 - m) + 2.0 * k as f64;
                0.5 + 0.5 * (PI * n / (m - 1.0)).cos()
            })
            .collect();
        // np.linspace(0, 2595 log10(1 + rate / 2 / 700), 26).
        let top = 2595.0 * (1.0 + rate / 2.0 / 700.0).log10();
        let step = top / 25.0;
        let mel: Vec<f64> = (0..26)
            .map(|i| if i == 25 { top } else { i as f64 * step })
            .collect();
        let half = NFFT / 2;
        let bins: Vec<usize> = mel
            .iter()
            .map(|m| {
                let hz = ((NFFT + 1) * 700) as f64 * (10f64.powf(m / 2595.0) - 1.0) / rate;
                let bin = hz.floor();
                if bin <= 0.0 {
                    0
                } else {
                    (bin as usize).min(half)
                }
            })
            .collect();
        let bank = (0..BANDS)
            .map(|i| {
                let (a, b, c) = (bins[i], bins[i + 1], bins[i + 2]);
                let rise = b.saturating_sub(a).max(1) as f64;
                let fall = c.saturating_sub(b).max(1) as f64;
                let weights = (a..c.max(a))
                    .map(|j| {
                        let up = (j as f64 - a as f64) / rise;
                        let down = (c as f64 - j as f64) / fall;
                        up.min(down).max(0.0)
                    })
                    .collect();
                (a, weights)
            })
            .collect();
        // cos(pi k (n + 0.5) / 24), k = 1..=13, in numpy's order.
        let dct = (1..=CEPSTRA)
            .map(|k| {
                let mut row = [0.0; BANDS];
                for (n, v) in row.iter_mut().enumerate() {
                    *v = (PI * k as f64 * (n as f64 + 0.5) / BANDS as f64).cos();
                }
                row
            })
            .collect();
        Self {
            hann,
            bank,
            dct,
            fft: Fft::new(NFFT),
        }
    }

    /// The 26 numbers of one part, from its samples after pre-emphasis.
    fn feature(&self, x: &[f32]) -> [f64; FEATURE] {
        let frames = if x.len() < NFFT {
            0
        } else {
            (x.len() - NFFT) / HOP + 1
        };
        let mut cepstra: Vec<[f64; CEPSTRA]> = Vec::with_capacity(frames);
        let mut re = vec![0.0; NFFT];
        let mut im = vec![0.0; NFFT];
        let mut power = [0.0; NFFT / 2 + 1];
        for f in 0..frames {
            let frame = &x[f * HOP..f * HOP + NFFT];
            for ((r, i), (s, w)) in re
                .iter_mut()
                .zip(im.iter_mut())
                .zip(frame.iter().zip(&self.hann))
            {
                *r = f64::from(*s) * w;
                *i = 0.0;
            }
            self.fft.run(&mut re, &mut im);
            for (k, p) in power.iter_mut().enumerate() {
                let magnitude = re[k].hypot(im[k]);
                *p = magnitude * magnitude;
            }
            let mut logs = [0.0; BANDS];
            for (l, (first, weights)) in logs.iter_mut().zip(&self.bank) {
                let mut sum = 0.0;
                for (j, w) in weights.iter().enumerate() {
                    sum += power[first + j] * w;
                }
                *l = (sum + 1e-9).ln();
            }
            let mut c = [0.0; CEPSTRA];
            for (out, row) in c.iter_mut().zip(&self.dct) {
                *out = logs.iter().zip(row).map(|(a, b)| a * b).sum();
            }
            cepstra.push(c);
        }
        let mut feature = [0.0; FEATURE];
        let count = cepstra.len().max(1) as f64;
        for k in 0..CEPSTRA {
            let mean = cepstra.iter().map(|c| c[k]).sum::<f64>() / count;
            let var = cepstra.iter().map(|c| (c[k] - mean).powi(2)).sum::<f64>() / count;
            feature[k] = mean;
            feature[CEPSTRA + k] = var.sqrt();
        }
        feature
    }
}

/// A radix-2 fast Fourier transform of one size.
struct Fft {
    n: usize,
    cos: Vec<f64>,
    sin: Vec<f64>,
}

impl Fft {
    fn new(n: usize) -> Self {
        let angle = |k: usize| -2.0 * PI * k as f64 / n as f64;
        Self {
            n,
            cos: (0..n / 2).map(|k| angle(k).cos()).collect(),
            sin: (0..n / 2).map(|k| angle(k).sin()).collect(),
        }
    }

    fn run(&self, re: &mut [f64], im: &mut [f64]) {
        let n = self.n;
        let mut j = 0;
        for i in 1..n {
            let mut bit = n >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j |= bit;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let stride = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..len / 2 {
                    let (wr, wi) = (self.cos[k * stride], self.sin[k * stride]);
                    let (a, b) = (start + k, start + k + len / 2);
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            len <<= 1;
        }
    }
}

/// One 2-second part to measure: its times and samples.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Window {
    start: f64,
    end: f64,
    lo: usize,
    hi: usize,
}

/// The parts 1.1.1 lists for `segments` in a recording of `total` samples.
fn windows_for(rate: u32, segments: &[(f64, f64)], total: usize) -> Vec<Window> {
    let rate_f = f64::from(rate);
    let duration = total as f64 / rate_f;
    let mut spans: Vec<(f64, f64)> = Vec::new();
    for &(start, end) in segments {
        if !(start.is_finite()
            && end.is_finite()
            && 0.0 <= start
            && start < end
            && end <= duration + 0.1)
        {
            continue;
        }
        match spans.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(duration.min(end)),
            _ => spans.push((start, duration.min(end))),
        }
    }
    let mut windows = Vec::new();
    for (a, b) in spans {
        // np.arange(a, b, 2): ceil((b - a) / 2) values, a + i (a + 2 - a).
        let length = ((b - a) / PART_SECONDS).ceil();
        if length.is_nan() || length <= 0.0 {
            continue;
        }
        let delta = (a + PART_SECONDS) - a;
        for i in 0..(length as usize) {
            let start = match i {
                0 => a,
                1 => a + PART_SECONDS,
                _ => a + i as f64 * delta,
            };
            let end = b.min(start + PART_SECONDS);
            // samples[int(start * rate):int(end * rate)]
            let lo = ((start * rate_f) as usize).min(total);
            let hi = ((end * rate_f) as usize).min(total).max(lo);
            windows.push(Window { start, end, lo, hi });
        }
    }
    windows
}

/// A guess in progress, fed the recording's samples as they are decoded.
///
/// The exact number of samples is only known once the audio has been read,
/// and 1.1.1 works the parts out from it. The guess is given the range it
/// lies in; parts that are the same for every length in the range are
/// measured as the samples arrive, and the samples the rest may need are
/// kept until the end (usually only the last seconds of the service).
pub struct Diarizer {
    rate: u32,
    count: usize,
    segments: Vec<(f64, f64)>,
    min_total: usize,
    max_total: usize,
    /// The parts that do not depend on the exact length.
    windows: Vec<Window>,
    /// The next of them to measure.
    next: usize,
    /// Samples from here on are kept until the end.
    hold_from: usize,
    /// Samples from `held_from` on.
    held: Vec<f32>,
    held_from: usize,
    received: usize,
    features: Vec<(usize, [f64; FEATURE])>,
    measure: Measure,
}

impl Diarizer {
    /// Starts a guess of `count` groups over a recording of between
    /// `min_total` and `max_total` samples at `rate`, for the recognised
    /// lines `segments` (start and end in seconds).
    ///
    /// # Errors
    ///
    /// [`SpeakersError::BadRequest`] for a count outside 1 to 12 or a rate
    /// under 8 kHz.
    pub fn new(
        rate: u32,
        segments: &[(f64, f64)],
        count: usize,
        min_total: usize,
        max_total: usize,
    ) -> Result<Self, SpeakersError> {
        if !(1..=MAX_GROUPS).contains(&count) || rate < 8_000 {
            return Err(SpeakersError::BadRequest);
        }
        let max_total = max_total.max(min_total);
        let mut sorted = segments.to_vec();
        // Python's sort is stable: equal starts keep their order.
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let shortest = windows_for(rate, &sorted, min_total);
        let longest = windows_for(rate, &sorted, max_total);
        let same = shortest
            .iter()
            .zip(&longest)
            .take_while(|(a, b)| a == b)
            .count();
        let hold_from = [shortest.get(same), longest.get(same)]
            .into_iter()
            .flatten()
            .map(|w| w.lo)
            .min()
            .unwrap_or(min_total);
        let mut windows = shortest;
        windows.truncate(same);
        Ok(Self {
            rate,
            count,
            segments: sorted,
            min_total,
            max_total,
            windows,
            next: 0,
            hold_from,
            held: Vec::new(),
            held_from: 0,
            received: 0,
            features: Vec::new(),
            measure: Measure::new(rate),
        })
    }

    /// How far through the recording the guess has read, from 0 to 1.
    #[must_use]
    pub fn fraction(&self) -> f64 {
        if self.max_total == 0 {
            1.0
        } else {
            (self.received as f64 / self.max_total as f64).min(1.0)
        }
    }

    /// Takes the next samples of the recording, measuring every part they
    /// complete.
    ///
    /// # Errors
    ///
    /// [`SpeakersError::Stopped`] when `stopped` says so;
    /// [`SpeakersError::AudioChanged`] for more samples than expected.
    pub fn feed(
        &mut self,
        samples: &[f32],
        stopped: &dyn Fn() -> bool,
    ) -> Result<(), SpeakersError> {
        if self.received + samples.len() > self.max_total {
            return Err(SpeakersError::AudioChanged);
        }
        self.held.extend_from_slice(samples);
        self.received += samples.len();
        self.measure_ready(stopped)?;
        // Keep only what a part still to measure needs.
        let next_lo = self.windows.get(self.next).map_or(usize::MAX, |w| w.lo);
        let keep_from = next_lo.min(self.hold_from).min(self.received);
        let drop = keep_from
            .saturating_sub(self.held_from)
            .min(self.held.len());
        if drop > 0 {
            self.held.drain(..drop);
            self.held_from += drop;
        }
        Ok(())
    }

    fn measure_ready(&mut self, stopped: &dyn Fn() -> bool) -> Result<(), SpeakersError> {
        while let Some(&w) = self.windows.get(self.next) {
            if w.hi > self.received {
                break;
            }
            if stopped() {
                return Err(SpeakersError::Stopped);
            }
            let index = self.next;
            self.next += 1;
            if let Some(feature) = self.measure_window(w)? {
                self.features.push((index, feature));
            }
        }
        Ok(())
    }

    /// The part's 26 numbers, or `None` when it is too short, quiet or
    /// damaged to measure (it stays not known).
    fn measure_window(&self, w: Window) -> Result<Option<[f64; FEATURE]>, SpeakersError> {
        if ((w.hi - w.lo) as f64) < f64::from(self.rate) * 0.7 {
            return Ok(None);
        }
        if w.lo < self.held_from {
            return Err(SpeakersError::AudioChanged);
        }
        let from = w.lo - self.held_from;
        let to = (w.hi - self.held_from).min(self.held.len());
        let x = self.held.get(from..to).unwrap_or(&[]);
        if x.iter().any(|v| !v.is_finite()) {
            return Ok(None);
        }
        let energy =
            x.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / x.len().max(1) as f64;
        if energy.sqrt() < 0.003 {
            return Ok(None);
        }
        // np.append(x[0], x[1:] - .97 * x[:-1]) in single precision.
        let mut y = Vec::with_capacity(x.len());
        if let Some(first) = x.first() {
            y.push(*first);
        }
        for pair in x.windows(2) {
            y.push(pair[1] - 0.97_f32 * pair[0]);
        }
        Ok(Some(self.measure.feature(&y)))
    }

    /// Ends the guess once every sample has been fed.
    ///
    /// # Errors
    ///
    /// [`SpeakersError::AudioChanged`] when the number of samples is not in
    /// the range given; [`SpeakersError::Stopped`].
    pub fn finish(mut self, stopped: &dyn Fn() -> bool) -> Result<Guess, SpeakersError> {
        if !(self.min_total..=self.max_total).contains(&self.received) {
            return Err(SpeakersError::AudioChanged);
        }
        self.measure_ready(stopped)?;
        let all = windows_for(self.rate, &self.segments, self.received);
        let known = self.windows.len();
        if all.get(..known) != Some(&self.windows[..]) {
            return Err(SpeakersError::AudioChanged);
        }
        for (index, w) in all.iter().enumerate().skip(known) {
            if stopped() {
                return Err(SpeakersError::Stopped);
            }
            if let Some(feature) = self.measure_window(*w)? {
                self.features.push((index, feature));
            }
        }
        let mut turns: Vec<GuessTurn> = all
            .iter()
            .map(|w| GuessTurn {
                start: w.start,
                end: w.end,
                group: None,
            })
            .collect();
        let count = self.count;
        if self.features.len() < count * 2 {
            return Ok(Guess {
                groups: Vec::new(),
                turns,
                method: format!("{METHOD}; insufficient speech"),
            });
        }
        let (assignments, distances) = cluster(&self.features, count, stopped)?;
        let mut groups: Vec<usize> = assignments.clone();
        groups.sort_unstable();
        groups.dedup();
        for (((index, _), group), row) in self.features.iter().zip(&assignments).zip(&distances) {
            let mut ordered = row.clone();
            ordered.sort_by(f64::total_cmp);
            // Ambiguous parts stay not known. This margin is not a probability.
            let clear = count == 1 || (ordered[1] - ordered[0]) / ordered[1].max(1e-9) >= 0.15;
            if clear && let Some(turn) = turns.get_mut(*index) {
                turn.group = Some(*group);
            }
        }
        Ok(Guess {
            groups,
            turns,
            method: METHOD.to_owned(),
        })
    }
}

/// The measurements scaled and grouped: each one's group and its squared
/// distance to every group's centre.
fn cluster(
    features: &[(usize, [f64; FEATURE])],
    count: usize,
    stopped: &dyn Fn() -> bool,
) -> Result<(Vec<usize>, Vec<Vec<f64>>), SpeakersError> {
    let n = features.len() as f64;
    let mut data: Vec<[f64; FEATURE]> = features.iter().map(|(_, f)| *f).collect();
    for k in 0..FEATURE {
        let mean = data.iter().map(|d| d[k]).sum::<f64>() / n;
        let std = (data.iter().map(|d| (d[k] - mean).powi(2)).sum::<f64>() / n).sqrt();
        let scale = std.max(0.1);
        for d in &mut data {
            d[k] = (d[k] - mean) / scale;
        }
    }
    let distance = |a: &[f64; FEATURE], b: &[f64; FEATURE]| -> f64 {
        a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()
    };
    let first_min = |row: &[f64]| -> usize {
        let mut best = 0;
        for (i, v) in row.iter().enumerate() {
            if *v < row[best] {
                best = i;
            }
        }
        best
    };
    // Farthest-first start.
    let mut centers: Vec<[f64; FEATURE]> = vec![data[0]];
    while centers.len() < count {
        let mut best = 0;
        let mut best_distance = f64::NEG_INFINITY;
        for (i, d) in data.iter().enumerate() {
            let nearest = centers
                .iter()
                .map(|c| distance(d, c))
                .fold(f64::INFINITY, f64::min);
            if nearest > best_distance {
                best = i;
                best_distance = nearest;
            }
        }
        centers.push(data[best]);
    }
    let mut assignments = Vec::new();
    let mut distances = Vec::new();
    for _ in 0..30 {
        if stopped() {
            return Err(SpeakersError::Stopped);
        }
        distances = data
            .iter()
            .map(|d| centers.iter().map(|c| distance(d, c)).collect::<Vec<_>>())
            .collect();
        assignments = distances.iter().map(|row| first_min(row)).collect();
        let updated: Vec<[f64; FEATURE]> = (0..count)
            .map(|g| {
                let members: Vec<&[f64; FEATURE]> = data
                    .iter()
                    .zip(&assignments)
                    .filter(|(_, a)| **a == g)
                    .map(|(d, _)| d)
                    .collect();
                if members.is_empty() {
                    return centers[g];
                }
                let mut mean = [0.0; FEATURE];
                for (k, m) in mean.iter_mut().enumerate() {
                    *m = members.iter().map(|d| d[k]).sum::<f64>() / members.len() as f64;
                }
                mean
            })
            .collect();
        // np.allclose(centers, updated)
        let close = centers.iter().zip(&updated).all(|(a, b)| {
            a.iter()
                .zip(b)
                .all(|(x, y)| (x - y).abs() <= 1e-8 + 1e-5 * y.abs())
        });
        if close {
            break;
        }
        centers = updated;
    }
    Ok((assignments, distances))
}

/// 1.1.1 `diarize` over samples already in memory.
///
/// # Errors
///
/// As [`Diarizer::new`] and [`Diarizer::finish`].
pub fn diarize(
    samples: &[f32],
    rate: u32,
    segments: &[(f64, f64)],
    count: usize,
    stopped: &dyn Fn() -> bool,
) -> Result<Guess, SpeakersError> {
    let mut diarizer = Diarizer::new(rate, segments, count, samples.len(), samples.len())?;
    for chunk in samples.chunks(80_000) {
        diarizer.feed(chunk, stopped)?;
    }
    diarizer.finish(stopped)
}

// ---------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------

/// What a person set for one part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnEdit {
    pub start_ms: i64,
    pub end_ms: i64,
    /// The speaker's key, or empty for "Not known".
    pub speaker: String,
    pub overlap: bool,
    pub verified: bool,
}

/// A recording's speakers as one sermon's page sees them.
#[derive(Debug, Clone, PartialEq)]
pub struct Speakers {
    /// The sermon (`cuts.key`) whose history changes go on.
    pub cut: i64,
    pub project: String,
    /// The recording's length, when known: parts must end inside it.
    pub duration_ms: Option<i64>,
    pub rows: SpeakerRows,
}

/// 1.1.1 `validate_turn`: a part inside the recording, naming a speaker
/// the recording has (or none).
///
/// # Errors
///
/// [`SpeakersError::Refused`] with the reason.
pub fn validate_turn(
    start_ms: i64,
    end_ms: i64,
    speaker: &str,
    duration_ms: Option<i64>,
    labels: &[SpeakerLabel],
) -> Result<(), SpeakersError> {
    if start_ms < 0 || end_ms <= start_ms || duration_ms.is_some_and(|d| end_ms > d) {
        return Err(refused(
            "A part must start before it ends, inside the recording.",
        ));
    }
    if !speaker.is_empty() && !labels.iter().any(|l| l.key == speaker) {
        return Err(refused("That speaker is not in this recording."));
    }
    Ok(())
}

fn overlaps(a: &SpeakerTurn, start_ms: i64, end_ms: i64) -> bool {
    a.start_ms < end_ms && a.end_ms > start_ms
}

impl Speakers {
    /// Reads the speakers of sermon `cut`'s recording.
    ///
    /// # Errors
    ///
    /// Store errors, or [`StoreError::NotFound`] for no such sermon.
    pub fn open(reader: &Reader, cut: i64) -> Result<Self, SpeakersError> {
        let project = reader.cut_project(cut)?;
        let duration_ms = reader
            .project(&project)?
            .ok_or(StoreError::NotFound { what: "recording" })?
            .duration_ms;
        let rows = reader.speakers(&project)?;
        Ok(Self {
            cut,
            project,
            duration_ms,
            rows,
        })
    }

    /// The speaker with `key`.
    #[must_use]
    pub fn label(&self, key: &str) -> Option<&SpeakerLabel> {
        self.rows.labels.iter().find(|l| l.key == key)
    }

    /// The part with identity `ord`.
    #[must_use]
    pub fn turn(&self, ord: i64) -> Option<&SpeakerTurn> {
        self.rows.turns.iter().find(|t| t.ord == ord)
    }

    fn check_name(name: &str) -> Result<String, SpeakersError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(refused("Type the speaker's name."));
        }
        // 1.1.1 cuts a long name to 200 characters.
        Ok(name.chars().take(MAX_SPEAKER_NAME).collect())
    }

    /// Adds a speaker called `name`. Returns the new key and the writes.
    /// The key is the first free `speaker_<n>` from the number of speakers
    /// plus one, so it never takes an existing speaker's key (1.1.1 could).
    ///
    /// # Errors
    ///
    /// [`SpeakersError::Refused`] for an empty name.
    pub fn add_speaker(&self, name: &str) -> Result<(String, Vec<SpeakerWrite>), SpeakersError> {
        let name = Self::check_name(name)?;
        let mut n = self.rows.labels.len() + 1;
        while self.label(&group_key(n - 1)).is_some() {
            n += 1;
        }
        let key = group_key(n - 1);
        Ok((key.clone(), vec![SpeakerWrite::Label { key, name }]))
    }

    /// Renames speaker `key`.
    ///
    /// # Errors
    ///
    /// [`SpeakersError::Refused`] for an empty name or an unknown speaker.
    pub fn rename_speaker(
        &self,
        key: &str,
        name: &str,
    ) -> Result<Vec<SpeakerWrite>, SpeakersError> {
        let name = Self::check_name(name)?;
        if self.label(key).is_none() {
            return Err(refused("That speaker is not in this recording."));
        }
        Ok(vec![SpeakerWrite::Label {
            key: key.to_owned(),
            name,
        }])
    }

    /// The writes that save part `ord` (or a new part) as `edit`, and mark
    /// it and every part it overlaps as talking over (1.1.1 `collect`).
    fn put_turn(
        &self,
        ord: Option<i64>,
        edit: &TurnEdit,
    ) -> Result<Vec<SpeakerWrite>, SpeakersError> {
        validate_turn(
            edit.start_ms,
            edit.end_ms,
            &edit.speaker,
            self.duration_ms,
            &self.rows.labels,
        )?;
        let others: Vec<&SpeakerTurn> = self
            .rows
            .turns
            .iter()
            .filter(|t| Some(t.ord) != ord && overlaps(t, edit.start_ms, edit.end_ms))
            .collect();
        let mut writes = vec![SpeakerWrite::Turn {
            ord,
            values: TurnValues {
                start_ms: edit.start_ms,
                end_ms: edit.end_ms,
                speaker: edit.speaker.clone(),
                overlap: edit.overlap || !others.is_empty(),
                verified: edit.verified,
                exact: None,
            },
        }];
        for other in others.into_iter().filter(|t| !t.overlap) {
            writes.push(SpeakerWrite::Turn {
                ord: Some(other.ord),
                values: TurnValues {
                    start_ms: other.start_ms,
                    end_ms: other.end_ms,
                    speaker: other.speaker.clone(),
                    overlap: true,
                    verified: other.verified,
                    exact: None,
                },
            });
        }
        Ok(writes)
    }

    /// Adds a 2-second part, not known and not checked, starting at
    /// `start_ms` (moved back to fit inside the recording).
    ///
    /// # Errors
    ///
    /// [`SpeakersError::Refused`] when the recording is too short.
    pub fn add_turn(&self, start_ms: i64) -> Result<Vec<SpeakerWrite>, SpeakersError> {
        let length = (PART_SECONDS * 1000.0) as i64;
        let mut start = start_ms.max(0);
        let mut end = start + length;
        if let Some(duration) = self.duration_ms
            && end > duration
        {
            end = duration;
            start = (duration - length).max(0);
        }
        self.put_turn(
            None,
            &TurnEdit {
                start_ms: start,
                end_ms: end,
                speaker: String::new(),
                overlap: false,
                verified: false,
            },
        )
    }

    /// Changes part `ord`.
    ///
    /// # Errors
    ///
    /// [`SpeakersError::Refused`] for a part outside the recording or an
    /// unknown speaker or part.
    pub fn set_turn(&self, ord: i64, edit: &TurnEdit) -> Result<Vec<SpeakerWrite>, SpeakersError> {
        if self.turn(ord).is_none() {
            return Err(refused("That part is not in this recording any more."));
        }
        self.put_turn(Some(ord), edit)
    }

    /// Removes part `ord`.
    ///
    /// # Errors
    ///
    /// [`SpeakersError::Refused`] for an unknown part.
    pub fn remove_turn(&self, ord: i64) -> Result<Vec<SpeakerWrite>, SpeakersError> {
        if self.turn(ord).is_none() {
            return Err(refused("That part is not in this recording any more."));
        }
        Ok(vec![SpeakerWrite::RemoveTurn { ord }])
    }

    /// Chooses the preacher (`""`: not chosen).
    ///
    /// # Errors
    ///
    /// [`SpeakersError::Refused`] for an unknown speaker.
    pub fn choose_preacher(&self, key: &str) -> Result<Vec<SpeakerWrite>, SpeakersError> {
        if !key.is_empty() && self.label(key).is_none() {
            return Err(refused("That speaker is not in this recording."));
        }
        Ok(vec![SpeakerWrite::Preacher {
            key: key.to_owned(),
        }])
    }

    /// The writes that replace every speaker and part with `guess`, as
    /// 1.1.1 replaced its table with a guess. Times keep the guess's exact
    /// seconds for the manifest.
    #[must_use]
    pub fn from_guess(guess: &Guess) -> Vec<SpeakerWrite> {
        let ms = |s: f64| {
            ss_core::Millis::from_secs_f64(s)
                .map(ss_core::Millis::as_millis)
                .unwrap_or(0)
        };
        let turns = guess
            .turns
            .iter()
            .filter(|t| ms(t.end) > ms(t.start))
            .map(|t| TurnValues {
                start_ms: ms(t.start),
                end_ms: ms(t.end),
                speaker: t.group.map(group_key).unwrap_or_default(),
                overlap: false,
                verified: false,
                exact: Some((t.start, t.end)),
            })
            .collect();
        vec![SpeakerWrite::Replace {
            labels: guess.labels(),
            turns,
            method: guess.method.clone(),
        }]
    }

    /// Saves `writes` as one undo step on the sermon's history, and reads
    /// the speakers again.
    ///
    /// # Errors
    ///
    /// The store's refusal, with nothing changed.
    pub fn save(&mut self, store: &Store, writes: Vec<SpeakerWrite>) -> Result<(), SpeakersError> {
        if !writes.is_empty() {
            store
                .apply(
                    vec![Change::Speakers {
                        cut: self.cut,
                        kind: EditKind::Speakers.as_str().to_owned(),
                        writes,
                    }],
                    Durability::Normal,
                )
                .map_err(|e| match e {
                    StoreError::Refused(message) => SpeakersError::Refused(message),
                    other => SpeakersError::Store(other),
                })?;
        }
        *self = Self::open(&store.reader()?, self.cut)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn the_fft_matches_a_plain_transform() {
        let n = 16;
        let fft = Fft::new(n);
        let input: Vec<f64> = (0..n).map(|i| ((i * 7) % 5) as f64 - 2.0).collect();
        let mut re = input.clone();
        let mut im = vec![0.0; n];
        fft.run(&mut re, &mut im);
        for k in 0..n {
            let (mut r, mut i) = (0.0, 0.0);
            for (t, x) in input.iter().enumerate() {
                let a = -2.0 * PI * (k * t) as f64 / n as f64;
                r += x * a.cos();
                i += x * a.sin();
            }
            assert!((re[k] - r).abs() < 1e-9 && (im[k] - i).abs() < 1e-9);
        }
    }

    #[test]
    fn requests_outside_the_limits_are_refused() {
        for (rate, count) in [(16_000, 0), (16_000, 13), (7_999, 2)] {
            assert!(matches!(
                Diarizer::new(rate, &[(0.0, 1.0)], count, 16_000, 16_000),
                Err(SpeakersError::BadRequest)
            ));
        }
    }

    #[test]
    fn a_short_or_long_feed_is_refused() {
        let mut d = Diarizer::new(16_000, &[(0.0, 1.0)], 1, 100, 100).unwrap();
        assert!(matches!(
            d.feed(&[0.0; 101], &|| false),
            Err(SpeakersError::AudioChanged)
        ));
        let mut d = Diarizer::new(16_000, &[(0.0, 1.0)], 1, 100, 100).unwrap();
        d.feed(&[0.0; 50], &|| false).unwrap();
        assert!(matches!(
            d.finish(&|| false),
            Err(SpeakersError::AudioChanged)
        ));
    }

    fn sample_rows() -> Speakers {
        Speakers {
            cut: 1,
            project: "p".into(),
            duration_ms: Some(10_000),
            rows: SpeakerRows {
                labels: vec![
                    SpeakerLabel {
                        key: "speaker_1".into(),
                        name: "Speaker 1".into(),
                    },
                    SpeakerLabel {
                        key: "speaker_3".into(),
                        name: "Speaker 3".into(),
                    },
                ],
                turns: vec![SpeakerTurn {
                    ord: 0,
                    start_ms: 0,
                    end_ms: 2_000,
                    speaker: "speaker_1".into(),
                    overlap: false,
                    verified: true,
                }],
                preacher: String::new(),
                method: None,
            },
        }
    }

    #[test]
    fn a_new_speaker_never_takes_a_key_in_use() {
        let s = sample_rows();
        // 1.1.1 would take speaker_3 (two speakers + 1) and rename Speaker 3.
        let (key, writes) = s.add_speaker("  Ann ").unwrap();
        assert_eq!(key, "speaker_4");
        assert_eq!(
            writes,
            [SpeakerWrite::Label {
                key: "speaker_4".into(),
                name: "Ann".into()
            }]
        );
        assert!(s.add_speaker("   ").is_err());
        assert!(s.rename_speaker("speaker_2", "Bob").is_err());
        let long = "x".repeat(300);
        let (_, writes) = s.add_speaker(&long).unwrap();
        assert!(
            matches!(&writes[0], SpeakerWrite::Label { name, .. } if name.chars().count() == 200)
        );
    }

    #[test]
    fn parts_are_checked_and_overlaps_marked() {
        let s = sample_rows();
        let edit = |start, end, speaker: &str| TurnEdit {
            start_ms: start,
            end_ms: end,
            speaker: speaker.into(),
            overlap: false,
            verified: false,
        };
        assert!(s.set_turn(0, &edit(0, 10_001, "")).is_err());
        assert!(s.set_turn(0, &edit(2_000, 2_000, "")).is_err());
        assert!(s.set_turn(0, &edit(0, 1_000, "speaker_2")).is_err());
        assert!(s.set_turn(5, &edit(0, 1_000, "")).is_err());
        // A new part over the first: both are marked as talking over.
        let writes = s.add_turn(1_000).unwrap();
        assert_eq!(writes.len(), 2);
        assert!(matches!(
            &writes[0],
            SpeakerWrite::Turn { ord: None, values } if values.overlap && values.start_ms == 1_000 && values.end_ms == 3_000
        ));
        assert!(matches!(
            &writes[1],
            SpeakerWrite::Turn { ord: Some(0), values } if values.overlap && values.verified
        ));
        // At the end of the recording, a new part moves back to fit.
        let writes = s.add_turn(9_500).unwrap();
        assert!(matches!(
            &writes[0],
            SpeakerWrite::Turn { values, .. } if values.start_ms == 8_000 && values.end_ms == 10_000
        ));
        assert!(s.choose_preacher("speaker_9").is_err());
        assert!(s.choose_preacher("").is_ok());
        assert!(s.remove_turn(3).is_err());
    }
}
