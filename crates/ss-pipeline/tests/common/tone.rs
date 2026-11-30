//! A synthetic church service made of tones, and a recognizer that hears
//! it from the decoded audio, for the Phase 2 gate tests.
//!
//! **The recording.** Each spoken word is a short tone whose pitch names
//! the word ([`vocabulary`]); a hymn is a run of long notes. The service
//! has an opening hymn, a welcome with announcements and a prayer, a
//! second hymn, a sermon ("please open your bibles to romans 8" ... "as we
//! close let us pray" ... "amen") and a closing hymn, laid out for any
//! length ([`plan`]). [`write_recording`] writes it with the bundled FFmpeg
//! as 44.1 kHz stereo FLAC, as a church's recorder might, so the code under
//! test downmixes, resamples and encodes it like any other recording.
//!
//! **The recognizer.** [`ToneRecognizer`] measures the audio it is given,
//! as the pipeline decoded it from the working audio: loud stretches are
//! words, a stretch over [`NOTE_MS`] is "♪", and a word's pitch, counted
//! from zero crossings, picks it from the vocabulary. So what it "hears"
//! depends on the real decode and chunking, and is the same every time
//! the same audio is given. It is quick, so CI need not run a speech
//! model.
//!
//! Shared by `ss-pipeline`'s `process_kill` test and `ss-app`'s gate test
//! (included there with `#[path]`). Synthetic only.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use ss_core::Millis;
use ss_speech::models::{PinnedModel, TINY_EN_Q5_1};
use ss_speech::{
    CancelFlag, Device, LoadOptions, Progress, Recognizer, SampleRange, Segment, SpeechError,
    TranscribeOptions, Transcript, Word,
};

/// Samples a second, as generated and as the recognizer is given.
pub const RATE: usize = 16_000;
/// A spoken word's tone.
pub const WORD_MS: u64 = 300;
/// The pause between words.
pub const WORD_GAP_MS: u64 = 120;
/// The pause between sentences.
pub const SENTENCE_GAP_MS: u64 = 700;
/// A hymn's note; anything this long or longer is heard as "♪".
pub const NOTE_MS: u64 = 1_200;
const HYMN_NOTE_MS: u64 = 2_000;
const HYMN_GAP_MS: u64 = 250;
const HYMN_LINE_GAP_MS: u64 = 700;
/// The lowest word's pitch, and the step between words.
const BASE_HZ: f64 = 400.0;
const STEP_HZ: f64 = 40.0;
const AMPLITUDE: f64 = 0.4;

const WELCOME: [&str; 6] = [
    "good morning church and welcome",
    "a few announcements this week",
    "the potluck is next sunday after the service",
    "let us pray",
    "heavenly father we thank you for this day",
    "in jesus name amen",
];

const SERMON_START: [&str; 3] = [
    "please open your bibles to romans 8",
    "our text this morning is romans 8 verse 28",
    "we know that in all things god works for the good",
];

/// The sermon's body: every sentence is one part from each list, so no
/// line repeats the way a song's do (512 sentences, about 25 minutes).
const SERMON_BODY: [[&str; 8]; 3] = [
    [
        "god is faithful",
        "his grace is enough",
        "the lord is near",
        "hope does not fail",
        "his love is patient",
        "the spirit helps us",
        "jesus calls us",
        "our father knows us",
    ],
    [
        "in every season",
        "when the storm comes",
        "in our weakness",
        "for each of us",
        "in the dark night",
        "when we are weary",
        "at home and at work",
        "in all things",
    ],
    [
        "so we can rest",
        "and we walk by faith",
        "so do not fear",
        "and he is still with us",
        "so trust him today",
        "and love one another",
        "so lift your eyes",
        "and give thanks",
    ],
];

/// Sermon sentence `i`.
fn body(i: usize) -> String {
    let [a, b, c] = &SERMON_BODY;
    format!("{} {} {}", a[i % 8], b[(i / 8) % 8], c[(i / 64) % 8])
}

const SERMON_END: [&str; 4] = [
    "as we close let us pray",
    "dear lord help us to trust you this week",
    "in jesus name amen",
    "let's stand and sing",
];

/// Every word the service uses, in a fixed order; word `k` is a tone of
/// `400 + 40 k` Hz.
pub fn vocabulary() -> Vec<&'static str> {
    let mut words: Vec<&'static str> = Vec::new();
    for sentence in WELCOME
        .iter()
        .chain(&SERMON_START)
        .chain(SERMON_BODY.iter().flatten())
        .chain(&SERMON_END)
    {
        for word in sentence.split_whitespace() {
            if !words.contains(&word) {
                words.push(word);
            }
        }
    }
    words
}

fn pitch(k: usize) -> f64 {
    BASE_HZ + STEP_HZ * k as f64
}

/// One tone in the recording.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tone {
    pub start_ms: u64,
    pub len_ms: u64,
    pub hz: f64,
    /// What it means: a word, or "♪" for a note.
    pub word: &'static str,
}

/// What the recording holds, and where its sermon is.
#[derive(Debug, Clone)]
pub struct Service {
    pub tones: Vec<Tone>,
    pub duration_ms: u64,
    /// The sermon's first and last tone.
    pub sermon_ms: (u64, u64),
}

struct Writer {
    at: u64,
    tones: Vec<Tone>,
    vocabulary: Vec<&'static str>,
}

impl Writer {
    fn sentence(&mut self, text: &str) {
        for word in text.split_whitespace() {
            let k = self.vocabulary.iter().position(|w| *w == word).unwrap();
            self.tones.push(Tone {
                start_ms: self.at,
                len_ms: WORD_MS,
                hz: pitch(k),
                word: self.vocabulary[k],
            });
            self.at += WORD_MS + WORD_GAP_MS;
        }
        self.at += SENTENCE_GAP_MS - WORD_GAP_MS;
    }

    fn sentence_ms(text: &str) -> u64 {
        let n = text.split_whitespace().count() as u64;
        n * (WORD_MS + WORD_GAP_MS) + SENTENCE_GAP_MS - WORD_GAP_MS
    }

    fn hymn_until(&mut self, end: u64) {
        let mut note = 0_u64;
        while self.at + HYMN_NOTE_MS <= end {
            self.tones.push(Tone {
                start_ms: self.at,
                len_ms: HYMN_NOTE_MS,
                hz: 330.0 + 55.0 * (note % 5) as f64,
                word: "♪",
            });
            note += 1;
            self.at += HYMN_NOTE_MS
                + if note.is_multiple_of(4) {
                    HYMN_LINE_GAP_MS
                } else {
                    HYMN_GAP_MS
                };
        }
        self.at = self.at.max(end);
    }

    fn talk_until(
        &mut self,
        first: &[&str],
        body: Option<fn(usize) -> String>,
        last: &[&str],
        end: u64,
    ) {
        for s in first {
            self.sentence(s);
        }
        let closing: u64 = last.iter().map(|s| Self::sentence_ms(s)).sum();
        if let Some(body) = body {
            let mut i = 0;
            while self.at + Self::sentence_ms(&body(i)) + closing <= end {
                self.sentence(&body(i));
                i += 1;
            }
        }
        for s in last {
            self.sentence(s);
        }
        self.at = self.at.max(end);
    }
}

/// The service for a recording of `minutes` minutes: hymn (10%), welcome
/// (8%), hymn (7%), sermon (60%), closing hymn (15%).
pub fn plan(minutes: u64) -> Service {
    let total = minutes * 60_000;
    let mark = |percent: u64| total * percent / 100;
    let mut w = Writer {
        at: 2_000,
        tones: Vec::new(),
        vocabulary: vocabulary(),
    };
    w.hymn_until(mark(10));
    w.talk_until(&WELCOME[..3], None, &WELCOME[3..], mark(18));
    w.hymn_until(mark(25));
    let sermon_first = w.at;
    w.talk_until(&SERMON_START, Some(body), &SERMON_END, mark(85));
    let sermon_last = w.tones.last().map_or(w.at, |t| t.start_ms + t.len_ms);
    w.hymn_until(total - 2_000);
    Service {
        tones: w.tones,
        duration_ms: total,
        sermon_ms: (sermon_first, sermon_last),
    }
}

impl Service {
    /// The recording's samples at [`RATE`], mono, as 16-bit integers.
    fn pcm(&self) -> Vec<u8> {
        let n = usize::try_from(self.duration_ms).unwrap() * RATE / 1_000;
        let mut out = vec![0_u8; n * 2];
        let ramp = RATE / 200; // 5 ms
        for tone in &self.tones {
            let a = usize::try_from(tone.start_ms).unwrap() * RATE / 1_000;
            let len = usize::try_from(tone.len_ms).unwrap() * RATE / 1_000;
            let step = std::f64::consts::TAU * tone.hz / RATE as f64;
            for i in 0..len.min(n.saturating_sub(a)) {
                let edge = i.min(len - 1 - i);
                let gain = if edge < ramp {
                    edge as f64 / ramp as f64
                } else {
                    1.0
                };
                #[allow(clippy::cast_possible_truncation)]
                let s = ((step * i as f64).sin() * AMPLITUDE * gain * 32_767.0) as i16;
                out[(a + i) * 2..(a + i) * 2 + 2].copy_from_slice(&s.to_le_bytes());
            }
        }
        out
    }
}

/// Writes the recording of `service` to `out` (FLAC, 44.1 kHz stereo)
/// with `ffmpeg_program`, the bundled FFmpeg's `ffmpeg`. For making test
/// inputs only; the code under test never runs FFmpeg this way.
pub fn write_recording(ffmpeg_program: &Path, service: &Service, out: &Path) {
    let mut child = Command::new(ffmpeg_program)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(["-f", "s16le", "-ar", "16000", "-ac", "1", "-i", "pipe:0"])
        .args(["-ar", "44100", "-ac", "2", "-c:a", "flac"])
        .arg(out)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let pcm = service.pcm();
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(&pcm).unwrap();
    }
    let status = child.wait().unwrap();
    assert!(status.success(), "could not write {}", out.display());
}

/// The bundled FFmpeg's folder for the tests: `SS_FFMPEG_DIR`, or else
/// the folder `crates/ss-media/tests/fetch-ffmpeg.sh` fills (under
/// `~/.cache/ss-media-ffmpeg` on Linux, `vendor/ffmpeg/dist` in `root` on
/// Windows). `None` skips the test, unless `SS_FFMPEG_REQUIRED` is set, as
/// in CI, where a missing FFmpeg fails it.
pub fn ffmpeg_dir(root: &Path) -> Option<PathBuf> {
    let dir = std::env::var_os("SS_FFMPEG_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            if cfg!(windows) {
                return Some(root.join("vendor/ffmpeg/dist"));
            }
            std::env::var_os("HOME").map(|h| {
                PathBuf::from(h).join(".cache/ss-media-ffmpeg/linux64-n8.1.3-1004-g8524289d26")
            })
        });
    let why = match dir.as_ref().map(|d| ss_media::Ffmpeg::in_folder(d.clone())) {
        Some(Ok(_)) => return dir,
        Some(Err(e)) => format!("{e:?}"),
        None => "no folder".to_owned(),
    };
    assert!(
        std::env::var_os("SS_FFMPEG_REQUIRED").is_none(),
        "SS_FFMPEG_REQUIRED is set but no FFmpeg bundle was found ({why}); run crates/ss-media/tests/fetch-ffmpeg.sh --fetch"
    );
    eprintln!(
        "skipped: no FFmpeg bundle ({why}); run crates/ss-media/tests/fetch-ffmpeg.sh --fetch"
    );
    None
}

/// The bundle's `ffmpeg` program in `dir`, for making test inputs only.
pub fn ffmpeg_program(dir: &Path) -> PathBuf {
    let ffmpeg = ss_media::Ffmpeg::in_folder(dir.to_path_buf()).unwrap();
    ffmpeg.folder().join(ffmpeg.pins().ffmpeg.name)
}

/// A recognizer that measures the tones in the audio it is given.
pub struct ToneRecognizer {
    vocabulary: Vec<&'static str>,
    device: Device,
    /// Wait this long per chunk, as a slower engine would.
    pub delay: Duration,
    /// Append each chunk's length in samples to this file before
    /// recognising it.
    pub log: Option<PathBuf>,
    /// Chunks recognised.
    pub calls: usize,
}

impl ToneRecognizer {
    pub fn new() -> Self {
        Self {
            vocabulary: vocabulary(),
            device: Device::Cpu { threads: 1 },
            delay: Duration::ZERO,
            log: None,
            calls: 0,
        }
    }

    /// The words in `audio`, timed from its start.
    pub fn hear(&self, audio: &[f32]) -> Vec<Word> {
        const FRAME: usize = RATE / 100; // 10 ms
        let loud: Vec<bool> = audio
            .chunks(FRAME)
            .map(|f| {
                let energy: f32 = f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32;
                energy > 0.05 * 0.05
            })
            .collect();
        let mut words = Vec::new();
        let mut i = 0;
        while i < loud.len() {
            if !loud[i] {
                i += 1;
                continue;
            }
            let first = i;
            while i < loud.len() && loud[i] {
                i += 1;
            }
            let (start_ms, end_ms) = (first as i64 * 10, i as i64 * 10);
            let text = if end_ms - start_ms >= i64::try_from(NOTE_MS).unwrap() {
                "♪".to_owned()
            } else {
                // Zero crossings inside the tone, away from its edges.
                let a = (first * FRAME + FRAME * 2).min(audio.len());
                let b = (i * FRAME).saturating_sub(FRAME * 2).min(audio.len());
                if b <= a + FRAME {
                    "~".to_owned()
                } else {
                    let part = &audio[a..b];
                    let crossings = part
                        .windows(2)
                        .filter(|p| (p[0] < 0.0) != (p[1] < 0.0))
                        .count();
                    let hz = crossings as f64 * RATE as f64 / (2.0 * part.len() as f64);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let k = ((hz - BASE_HZ) / STEP_HZ).round().max(0.0) as usize;
                    self.vocabulary.get(k).copied().unwrap_or("~").to_owned()
                }
            };
            words.push(Word {
                start: Millis::from_millis(start_ms),
                end: Millis::from_millis(end_ms),
                text: format!(" {text}"),
                probability: 0.9,
            });
        }
        words
    }
}

impl Default for ToneRecognizer {
    fn default() -> Self {
        Self::new()
    }
}

/// Lines end at a pause this long or longer.
const LINE_GAP_MS: i64 = 450;

fn lines_of(words: Vec<Word>) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    let mut current: Vec<Word> = Vec::new();
    for word in words {
        if let Some(last) = current.last()
            && word.start.as_millis() - last.end.as_millis() >= LINE_GAP_MS
        {
            segments.push(segment_of(std::mem::take(&mut current)));
        }
        current.push(word);
    }
    if !current.is_empty() {
        segments.push(segment_of(current));
    }
    segments
}

fn segment_of(words: Vec<Word>) -> Segment {
    Segment {
        start: words[0].start,
        end: words[words.len() - 1].end,
        text: words.iter().map(|w| w.text.as_str()).collect(),
        words,
    }
}

impl Recognizer for ToneRecognizer {
    fn load(_: &LoadOptions) -> Result<Self, SpeechError> {
        Err(SpeechError::LoadFailed("scripted".into()))
    }

    fn transcribe(
        &mut self,
        audio: &[f32],
        range: SampleRange,
        _options: &TranscribeOptions,
        cancel: &CancelFlag,
        progress: &Progress,
    ) -> Result<Transcript, SpeechError> {
        let from = range.start.min(audio.len());
        let audio = &audio[from..range.end.min(audio.len()).max(from)];
        // Times are from the start of all of `audio`, as an engine gives them.
        let offset = range.start_time().as_millis();
        if let Some(log) = &self.log {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)
                .unwrap();
            writeln!(file, "{}", audio.len()).unwrap();
            file.sync_all().unwrap();
        }
        self.calls += 1;
        progress(0.1);
        // Wait in small steps, so a stop is noticed as an engine would.
        let mut waited = Duration::ZERO;
        while waited < self.delay {
            if cancel.is_cancelled() {
                return Err(SpeechError::Cancelled);
            }
            let step = Duration::from_millis(10).min(self.delay - waited);
            std::thread::sleep(step);
            waited += step;
        }
        if cancel.is_cancelled() {
            return Err(SpeechError::Cancelled);
        }
        let mut words = self.hear(audio);
        for w in &mut words {
            w.start = Millis::from_millis(w.start.as_millis() + offset);
            w.end = Millis::from_millis(w.end.as_millis() + offset);
        }
        let segments = lines_of(words);
        progress(1.0);
        Ok(Transcript { segments })
    }

    fn device(&self) -> &Device {
        &self.device
    }

    fn model(&self) -> &'static PinnedModel {
        &TINY_EN_Q5_1
    }
}
