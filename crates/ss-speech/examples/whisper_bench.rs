//! The benchmark's whisper.cpp runner. `tools/bench/speech/bench.py` starts
//! it once per recording and reads the JSON it writes.
//!
//! ```text
//! cargo run --release -p ss-speech --features whisper --example whisper_bench -- \
//!     --model DIR/ggml-small-q8_0.bin --model-id ggml-small-q8_0 \
//!     --vad DIR/ggml-silero-v6.2.0.bin --audio rec.wav \
//!     --ranges 0:305000,295000:605000 --threads 3 --out result.json
//! ```
//!
//! `--ranges` are start:end pairs in milliseconds; each is recognised on its
//! own, as the pipeline recognises chunks. The recogniser is loaded once.

use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use ss_core::Millis;
use ss_speech::{
    CancelFlag, DevicePreference, LoadOptions, Recognizer, SampleRange, TranscribeOptions,
    WhisperRecognizer, models, no_progress,
};

#[derive(Default)]
struct Args {
    model: PathBuf,
    model_id: String,
    vad: Option<PathBuf>,
    audio: PathBuf,
    ranges: Vec<(i64, i64)>,
    threads: usize,
    cpu: bool,
    beam: u8,
    context: bool,
    flash: bool,
    out: PathBuf,
}

fn parse() -> Result<Args, String> {
    let mut args = Args {
        threads: 4,
        beam: 5,
        ..Args::default()
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--model" => args.model = value()?.into(),
            "--model-id" => args.model_id = value()?,
            "--vad" => args.vad = Some(value()?.into()),
            "--audio" => args.audio = value()?.into(),
            "--threads" => {
                args.threads = value()?.parse().map_err(|e| format!("--threads: {e}"))?
            }
            "--beam" => args.beam = value()?.parse().map_err(|e| format!("--beam: {e}"))?,
            "--out" => args.out = value()?.into(),
            "--cpu" => args.cpu = true,
            "--context" => args.context = true,
            "--flash-attn" => args.flash = true,
            "--ranges" => {
                for pair in value()?.split(',') {
                    let (s, e) = pair.split_once(':').ok_or("--ranges: use start:end")?;
                    let s = s.parse().map_err(|e| format!("--ranges: {e}"))?;
                    let e = e.parse().map_err(|e| format!("--ranges: {e}"))?;
                    args.ranges.push((s, e));
                }
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(args)
}

fn read_wav(path: &PathBuf) -> Result<Vec<f32>, String> {
    let reader = hound::WavReader::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let spec = reader.spec();
    if spec.sample_rate != ss_speech::SAMPLE_RATE
        || spec.channels != 1
        || spec.bits_per_sample != 16
    {
        return Err("audio must be 16 kHz mono 16-bit WAV".to_owned());
    }
    reader
        .into_samples::<i16>()
        .map(|s| s.map(|v| f32::from(v) / 32768.0).map_err(|e| e.to_string()))
        .collect()
}

fn run() -> Result<(), String> {
    let args = parse()?;
    let pin = models::find(&args.model_id).map_err(|e| e.to_string())?;
    let audio = read_wav(&args.audio)?;
    let seconds = audio.len() as f64 / f64::from(ss_speech::SAMPLE_RATE);
    let ranges = if args.ranges.is_empty() {
        vec![(0, (seconds * 1000.0) as i64)]
    } else {
        args.ranges.clone()
    };

    let started = Instant::now();
    let options = LoadOptions {
        model_path: args.model.clone(),
        model: pin,
        vad: args.vad.clone().map(|p| (p, &models::SILERO_V6_2_0)),
        device: if args.cpu {
            DevicePreference::Cpu
        } else {
            DevicePreference::Auto
        },
        threads: args.threads,
        flash_attention: args.flash,
    };
    let mut recognizer = WhisperRecognizer::load(&options).map_err(|e| format!("{e} ({e:?})"))?;
    let load_seconds = started.elapsed().as_secs_f64();

    let transcribe = TranscribeOptions {
        beam_size: args.beam,
        carry_context: args.context,
        ..TranscribeOptions::default()
    };
    let cancel = CancelFlag::new();
    let progress = no_progress();
    let mut out = Vec::new();
    for &(start, end) in &ranges {
        let range = SampleRange::from_millis(Millis::from_millis(start), Millis::from_millis(end));
        let range = SampleRange {
            start: range.start.min(audio.len()),
            end: range.end.min(audio.len()),
        };
        let t = Instant::now();
        let transcript = recognizer
            .transcribe(&audio, range, &transcribe, &cancel, &progress)
            .map_err(|e| format!("{e} ({e:?})"))?;
        let took = t.elapsed().as_secs_f64();
        eprintln!("range {start}-{end} ms: {took:.1} s");
        out.push(serde_json::json!({
            "start_ms": start, "end_ms": end, "seconds": took,
            "segments": transcript.segments,
        }));
    }
    let result = serde_json::json!({
        "engine": "whisper.cpp 1.8.3 (whisper-rs 0.16.0)",
        "model": pin.id,
        "device": recognizer.device(),
        "flash_attention": args.flash,
        "beam_size": args.beam,
        "audio_seconds": seconds,
        "load_seconds": load_seconds,
        "transcribe_seconds": out.iter().filter_map(|r| r["seconds"].as_f64()).sum::<f64>(),
        "ranges": out,
    });
    let mut file = std::fs::File::create(&args.out).map_err(|e| e.to_string())?;
    file.write_all(result.to_string().as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn main() {
    if let Err(message) = run() {
        eprintln!("whisper_bench: {message}");
        std::process::exit(1);
    }
}
