//! The whisper.cpp engine, through `whisper-rs` 0.16 (whisper.cpp 1.8.3).
//!
//! Settings follow 1.1.1 (`core/transcriber.py`): English, beam search with
//! 5 beams, voice-activity detection on. Word times come from whisper.cpp's
//! token timestamps; with voice-activity detection the adapter joins the
//! speech itself and maps the times back (see [`crate::speech_map`]).
//!
//! The model bytes are hash-checked in memory and loaded from that same
//! buffer. The voice-activity model can only be loaded from a path, so it is
//! hash-checked just before; it is under 1 MB and read in one go.

use std::sync::Once;

use ss_core::Millis;
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
    WhisperVadContext, WhisperVadContextParams, WhisperVadParams,
};

use crate::error::SpeechError;
use crate::models::{self, ModelKind, PinnedModel};
use crate::recognizer::{
    CancelFlag, Device, DevicePreference, LoadOptions, Progress, Recognizer, SAMPLE_RATE,
    SampleRange, Segment, TranscribeOptions, Transcript, samples_to_millis,
};
use crate::speech_map::SpeechMap;
use crate::words::{Token, words_from_tokens};

/// whisper.cpp times are in hundredths of a second.
const SAMPLES_PER_CENTISECOND: i64 = (SAMPLE_RATE / 100) as i64;

/// whisper.cpp warns on, and can mis-handle, buffers under a second; shorter
/// speech is padded with silence.
const MIN_SAMPLES: usize = SAMPLE_RATE as usize + SAMPLE_RATE as usize / 10;

static LOG_HOOKS: Once = Once::new();

/// A loaded whisper.cpp model, kept loaded between ranges.
pub struct WhisperRecognizer {
    context: WhisperContext,
    state: WhisperState,
    vad: Option<WhisperVadContext>,
    model: &'static PinnedModel,
    device: Device,
    threads: usize,
}

impl std::fmt::Debug for WhisperRecognizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WhisperRecognizer")
            .field("model", &self.model.id)
            .field("device", &self.device)
            .field("vad", &self.vad.is_some())
            .finish()
    }
}

fn engine_error(what: &str, error: whisper_rs::WhisperError) -> SpeechError {
    tracing::error!(%what, ?error, "whisper.cpp failed");
    SpeechError::EngineFailed(format!("{what}: {error:?}"))
}

/// The graphics card this build can use, if any.
fn gpu_device(preference: DevicePreference) -> Option<Device> {
    if preference == DevicePreference::Cpu {
        return None;
    }
    #[cfg(feature = "whisper-vulkan")]
    {
        let devices = whisper_rs::vulkan::list_devices();
        if let Some(first) = devices.first() {
            tracing::info!(name = %first.name, total = first.vram.total, "using a graphics card through Vulkan");
            return Some(Device::Gpu {
                backend: "vulkan".to_owned(),
                index: usize::try_from(first.id).unwrap_or(0),
            });
        }
    }
    #[cfg(feature = "whisper-cuda")]
    {
        return Some(Device::Gpu {
            backend: "cuda".to_owned(),
            index: 0,
        });
    }
    #[allow(unreachable_code)]
    None
}

impl Recognizer for WhisperRecognizer {
    fn load(options: &LoadOptions) -> Result<Self, SpeechError> {
        LOG_HOOKS.call_once(whisper_rs::install_logging_hooks);
        if options.model.kind != ModelKind::WhisperGgml {
            return Err(SpeechError::UnknownModel);
        }
        let bytes = models::read_verified(&options.model_path, options.model)?;

        let gpu = gpu_device(options.device);
        let mut params = WhisperContextParameters::default();
        params.use_gpu(gpu.is_some());
        params.flash_attn(options.flash_attention);
        let context = WhisperContext::new_from_buffer_with_params(&bytes, params)
            .map_err(|e| SpeechError::LoadFailed(format!("{e:?}")))?;
        drop(bytes);
        let state = context
            .create_state()
            .map_err(|e| SpeechError::LoadFailed(format!("{e:?}")))?;

        let threads = options.threads.max(1);
        let vad = match &options.vad {
            None => None,
            Some((path, pin)) => {
                if pin.kind != ModelKind::VadGgml {
                    return Err(SpeechError::UnknownModel);
                }
                models::verify_file(path, pin)?;
                let path = path.to_str().ok_or_else(|| {
                    SpeechError::LoadFailed(
                        "the voice-activity model path is not valid text".to_owned(),
                    )
                })?;
                if path.contains('\0') {
                    return Err(SpeechError::ModelMissing);
                }
                let mut vad_params = WhisperVadContextParams::new();
                vad_params.set_n_threads(i32::try_from(threads).unwrap_or(1));
                vad_params.set_use_gpu(false);
                Some(
                    WhisperVadContext::new(path, vad_params)
                        .map_err(|e| SpeechError::LoadFailed(format!("{e:?}")))?,
                )
            }
        };

        let device = gpu.unwrap_or(Device::Cpu { threads });
        tracing::info!(
            model = options.model.id,
            ?device,
            vad = vad.is_some(),
            "speech model loaded"
        );
        Ok(Self {
            context,
            state,
            vad,
            model: options.model,
            device,
            threads,
        })
    }

    fn transcribe(
        &mut self,
        audio: &[f32],
        range: SampleRange,
        options: &TranscribeOptions,
        cancel: &CancelFlag,
        progress: &Progress,
    ) -> Result<Transcript, SpeechError> {
        if range.start > range.end || range.end > audio.len() {
            return Err(SpeechError::RangeOutOfBounds);
        }
        if cancel.is_cancelled() {
            return Err(SpeechError::Cancelled);
        }
        let slice = &audio[range.start..range.end];
        if slice.is_empty() {
            return Ok(Transcript::default());
        }

        let (map, mut buffer) = match self.vad.as_mut() {
            Some(vad) => {
                let parts = speech_parts(vad, slice)?;
                SpeechMap::join(slice, &parts)
            }
            None => (SpeechMap::whole(0, slice.len()), slice.to_vec()),
        };
        if map.is_empty() {
            progress(1.0);
            return Ok(Transcript::default());
        }
        if buffer.len() < MIN_SAMPLES {
            buffer.resize(MIN_SAMPLES, 0.0);
        }

        let mut params = FullParams::new(SamplingStrategy::BeamSearch {
            beam_size: i32::from(options.beam_size.max(1)),
            patience: -1.0,
        });
        params.set_n_threads(i32::try_from(self.threads).unwrap_or(1));
        params.set_language(Some(&options.language));
        params.set_translate(false);
        params.set_no_context(!options.carry_context);
        params.set_token_timestamps(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        if let Some(prompt) = &options.initial_prompt {
            let prompt: String = prompt.chars().filter(|c| *c != '\0').collect();
            params.set_initial_prompt(&prompt);
        }
        // whisper-rs 0.16.0's `set_abort_callback_safe` boxes the closure as
        // `Box<dyn FnMut() -> bool>` but its trampoline reads the pointer as
        // the closure's own type. With a plain closure that reads garbage and
        // whisper.cpp aborts at random (`GenericError(-6)`, "failed to
        // encode"). Passing a closure that already is a
        // `Box<dyn FnMut() -> bool>` makes the two types the same, so the
        // trampoline reads what was stored. Remove when whisper-rs fixes it.
        let flag = cancel.clone();
        let abort: Box<dyn FnMut() -> bool> = Box::new(move || flag.is_cancelled());
        params.set_abort_callback_safe(abort);
        let report = progress.clone();
        params.set_progress_callback_safe(move |percent: i32| {
            // Percent is 0 to 100; the conversion is exact.
            report(percent.clamp(0, 100) as f32 / 100.0);
        });

        let result = self.state.full(params, &buffer);
        if cancel.is_cancelled() {
            return Err(SpeechError::Cancelled);
        }
        result.map_err(|e| engine_error("recognition", e))?;

        let offset = range.start;
        let to_time = |centiseconds: i64| -> Millis {
            let joined =
                usize::try_from(centiseconds.max(0) * SAMPLES_PER_CENTISECOND).unwrap_or(0);
            samples_to_millis(offset + map.to_original(joined))
        };
        let eot = self.context.token_eot();
        let mut segments = Vec::new();
        for segment in self.state.as_iter() {
            let text = segment
                .to_str_lossy()
                .map_err(|e| engine_error("segment text", e))?
                .into_owned();
            let mut tokens = Vec::new();
            for i in 0..segment.n_tokens() {
                let Some(token) = segment.get_token(i) else {
                    continue;
                };
                if token.token_id() >= eot {
                    continue; // timestamps, language and other special tokens
                }
                let data = token.token_data();
                let bytes = token
                    .to_bytes()
                    .map_err(|e| engine_error("token text", e))?;
                tokens.push(Token {
                    bytes: bytes.to_vec(),
                    start: to_time(data.t0),
                    end: to_time(data.t1),
                    probability: data.p,
                });
            }
            segments.push(Segment {
                start: to_time(segment.start_timestamp()),
                end: to_time(segment.end_timestamp()),
                text,
                words: words_from_tokens(&tokens),
            });
        }
        progress(1.0);
        Ok(Transcript { segments })
    }

    fn device(&self) -> &Device {
        &self.device
    }

    fn model(&self) -> &'static PinnedModel {
        self.model
    }
}

/// The parts of `slice` with speech, as sample ranges, using the settings
/// 1.1.1 gets from faster-whisper 1.2.1's defaults (`VadOptions`): threshold
/// 0.5, no minimum speech length, 2 s of silence to end speech, 0.4 s of
/// padding each side.
fn speech_parts(
    vad: &mut WhisperVadContext,
    slice: &[f32],
) -> Result<Vec<(usize, usize)>, SpeechError> {
    let mut params = WhisperVadParams::new();
    params.set_threshold(0.5);
    params.set_min_speech_duration(0);
    params.set_min_silence_duration(2000);
    params.set_speech_pad(400);
    params.set_samples_overlap(0.0);
    let segments = vad
        .segments_from_samples(params, slice)
        .map_err(|e| engine_error("voice-activity detection", e))?;
    // Segment times are centiseconds as f32.
    let to_samples = |cs: f32| -> usize {
        let samples = (f64::from(cs) * SAMPLES_PER_CENTISECOND as f64).round();
        if samples <= 0.0 {
            0
        } else {
            (samples as usize).min(slice.len())
        }
    };
    let mut parts: Vec<(usize, usize)> = Vec::new();
    for segment in segments {
        let (start, end) = (to_samples(segment.start), to_samples(segment.end));
        match parts.last_mut() {
            // Padding can make neighbours touch or overlap; join them.
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ if start < end => parts.push((start, end)),
            _ => {}
        }
    }
    Ok(parts)
}
