//! The whisper.cpp engine, through `whisper-rs` 0.16 (whisper.cpp 1.8.3).
//!
//! Settings follow 1.1.1 (`core/transcriber.py`): English, beam search with
//! 5 beams, voice-activity detection on. Word times come from whisper.cpp's
//! token timestamps; with voice-activity detection the adapter joins the
//! speech itself and maps the times back (see [`crate::speech_map`]).
//!
//! The model bytes are hash-checked in memory and loaded from that same
//! buffer. The voice-activity model can only be loaded from a path, so it is
//! hash-checked just before; it is under 1 MB.
//!
//! [`WhisperFactory`] starts the engine on a device and [`WhisperRecognizer`]
//! adds the device choice and the fall-back to the processor
//! ([`crate::device`]).
//!
//! The build must be portable: whisper.cpp is compiled with
//! `GGML_NATIVE=OFF` (set in `.cargo/config.toml` and in CI), which builds
//! for a fixed AVX2 baseline instead of the compiling machine. A processor
//! without that baseline would crash on the first instruction it lacks, so
//! [`WhisperFactory`] checks for it first and refuses with a plain message.

use std::sync::Once;

use ss_core::Millis;
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
    WhisperVadContext, WhisperVadContextParams, WhisperVadParams,
};

use crate::device::{DeviceFallback, Engine, EngineFactory};
use crate::error::SpeechError;
use crate::hints::is_language_code;
use crate::models::{self, ModelKind, PinnedModel};
use crate::recognizer::{
    CancelFlag, Device, LoadOptions, Progress, SAMPLE_RATE, SampleRange, Segment,
    TranscribeOptions, Transcript, samples_to_millis,
};
use crate::speech_map::SpeechMap;
use crate::threads::cap_threads;
use crate::words::{Token, words_from_tokens};

/// whisper.cpp times are in hundredths of a second.
const SAMPLES_PER_CENTISECOND: i64 = (SAMPLE_RATE / 100) as i64;

/// whisper.cpp warns on, and can mis-handle, buffers under a second; shorter
/// speech is padded with silence.
const MIN_SAMPLES: usize = SAMPLE_RATE as usize + SAMPLE_RATE as usize / 10;

static LOG_HOOKS: Once = Once::new();

/// whisper.cpp on the best device, falling back to the processor.
pub type WhisperRecognizer = DeviceFallback<WhisperFactory>;

/// The only closure type `FullParams::set_abort_callback_safe` handles
/// soundly in whisper-rs 0.16.0 (the latest release, checked 2026-11-29;
/// the upstream source is unchanged).
///
/// That function stores the closure as `Box<Box<dyn FnMut() -> bool>>` but
/// its trampoline casts the pointer back to `*mut F`, the caller's closure
/// type. For any `F` other than `Box<dyn FnMut() -> bool>` that reads a
/// vtable pointer as a closure: undefined behaviour, which showed up as
/// random aborts ("failed to encode", `GenericError(-6)`). With exactly this
/// `F` the cast is to the type that was stored, so it is sound. The call
/// below names `F` explicitly, so the type cannot drift. Fixing it inside
/// whisper-rs needs `unsafe`, which this crate forbids; the fix belongs
/// upstream (or in a vendored copy, ENGINE_DECISION risk 3).
///
/// whisper-rs also never frees the boxed closure (`Box::into_raw` without a
/// matching drop). Each range leaks one box holding a [`CancelFlag`] clone,
/// and the progress callback another: about a hundred bytes a range, under
/// 10 KB for a day of services.
type AbortCallback = Box<dyn FnMut() -> bool>;

fn set_abort(params: &mut FullParams<'_, '_>, cancel: &CancelFlag) {
    let flag = cancel.clone();
    let abort: AbortCallback = Box::new(move || flag.is_cancelled());
    params.set_abort_callback_safe::<Option<AbortCallback>, AbortCallback>(Some(abort));
}

fn engine_error(what: &str, error: whisper_rs::WhisperError) -> SpeechError {
    tracing::error!(%what, ?error, "whisper.cpp failed");
    SpeechError::EngineFailed(format!("{what}: {error:?}"))
}

/// Whether this processor has the instructions the portable build uses:
/// ggml's x86-64 baseline when `GGML_NATIVE` is off (SSE4.2, AVX, AVX2, FMA,
/// F16C, BMI2).
pub(crate) fn processor_supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("sse4.2")
            && std::arch::is_x86_feature_detected!("avx")
            && std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("fma")
            && std::arch::is_x86_feature_detected!("f16c")
            && std::arch::is_x86_feature_detected!("bmi2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        true
    }
}

/// Starts whisper.cpp on a device. Holds the checked model bytes only until
/// an engine has started from them.
pub struct WhisperFactory {
    options: LoadOptions,
    threads: usize,
    /// The checked model, kept between a failed start and the next try.
    bytes: Option<Vec<u8>>,
}

impl WhisperFactory {
    fn start_from(&self, bytes: &[u8], device: &Device) -> Result<WhisperEngine, SpeechError> {
        let mut params = WhisperContextParameters::default();
        match device {
            Device::Cpu { .. } => {
                params.use_gpu(false);
            }
            Device::Gpu { index, .. } => {
                params.use_gpu(true);
                params.gpu_device(i32::try_from(*index).unwrap_or(0));
            }
        }
        params.flash_attn(self.options.flash_attention);
        let context = WhisperContext::new_from_buffer_with_params(bytes, params)
            .map_err(|e| SpeechError::LoadFailed(format!("{e:?}")))?;
        let state = context
            .create_state()
            .map_err(|e| SpeechError::LoadFailed(format!("{e:?}")))?;

        let vad = match &self.options.vad {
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
                vad_params.set_n_threads(i32::try_from(self.threads).unwrap_or(1));
                vad_params.set_use_gpu(false);
                Some(
                    WhisperVadContext::new(path, vad_params)
                        .map_err(|e| SpeechError::LoadFailed(format!("{e:?}")))?,
                )
            }
        };
        let multilingual = context.is_multilingual();
        Ok(WhisperEngine {
            context,
            state,
            vad,
            threads: self.threads,
            multilingual,
        })
    }
}

impl EngineFactory for WhisperFactory {
    type Engine = WhisperEngine;

    fn new(options: &LoadOptions) -> Result<Self, SpeechError> {
        LOG_HOOKS.call_once(whisper_rs::install_logging_hooks);
        if options.model.kind != ModelKind::WhisperGgml {
            return Err(SpeechError::UnknownModel);
        }
        if !processor_supported() {
            tracing::error!("the processor lacks the instructions the speech engine was built for");
            return Err(SpeechError::ProcessorNotSupported);
        }
        let bytes = models::read_verified(&options.model_path, options.model)?;
        Ok(Self {
            options: options.clone(),
            threads: cap_threads(options.threads),
            bytes: Some(bytes),
        })
    }

    fn model(&self) -> &'static PinnedModel {
        self.options.model
    }

    fn gpus(&mut self) -> Vec<Device> {
        #[allow(unused_mut)]
        let mut gpus = Vec::new();
        #[cfg(feature = "whisper-vulkan")]
        for card in whisper_rs::vulkan::list_devices() {
            tracing::info!(name = %card.name, total = card.vram.total, "graphics card found through Vulkan");
            gpus.push(Device::Gpu {
                backend: "vulkan".to_owned(),
                index: usize::try_from(card.id).unwrap_or(0),
            });
        }
        #[cfg(feature = "whisper-cuda")]
        gpus.push(Device::Gpu {
            backend: "cuda".to_owned(),
            index: 0,
        });
        gpus
    }

    fn start(&mut self, device: &Device) -> Result<WhisperEngine, SpeechError> {
        let bytes = match self.bytes.take() {
            Some(bytes) => bytes,
            // After a fall-back mid-run: the file is checked again.
            None => models::read_verified(&self.options.model_path, self.options.model)?,
        };
        let started = self.start_from(&bytes, device);
        if started.is_err() {
            // Keep the checked bytes for the next device.
            self.bytes = Some(bytes);
        }
        started
    }
}

/// whisper.cpp started on one device, kept loaded between ranges.
pub struct WhisperEngine {
    context: WhisperContext,
    state: WhisperState,
    vad: Option<WhisperVadContext>,
    threads: usize,
    multilingual: bool,
}

impl std::fmt::Debug for WhisperEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WhisperEngine")
            .field("vad", &self.vad.is_some())
            .field("threads", &self.threads)
            .field("multilingual", &self.multilingual)
            .finish_non_exhaustive()
    }
}

impl WhisperEngine {
    /// Refuse a language the model cannot recognise, before whisper-rs sees
    /// it (it panics on a NUL character).
    fn check_language(&self, language: &str) -> Result<(), SpeechError> {
        let known = is_language_code(language)
            && (language == "auto" || whisper_rs::get_lang_id(language).is_some());
        let allowed = self.multilingual || language == "en" || language == "auto";
        if known && allowed {
            Ok(())
        } else {
            tracing::warn!(%language, multilingual = self.multilingual, "language refused");
            Err(SpeechError::LanguageNotSupported(language.to_owned()))
        }
    }
}

impl Engine for WhisperEngine {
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
        self.check_language(&options.language)?;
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
        set_abort(&mut params, cancel);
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
