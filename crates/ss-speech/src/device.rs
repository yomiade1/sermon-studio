//! Device choice: the graphics card when there is one, the processor when
//! the card cannot start or fails during a run.
//!
//! An engine is split in two so the choice can be tested without a card:
//!
//! - an [`EngineFactory`] knows the model files, lists the graphics cards
//!   this build can use and starts an [`Engine`] on one device: this is the
//!   device-start seam;
//! - [`DeviceFallback`] makes the choice and implements [`Recognizer`].
//!
//! The rules:
//!
//! 1. With [`DevicePreference::Auto`], each card the factory lists is tried in
//!    turn. If none starts, the processor is used.
//! 2. With [`DevicePreference::Cpu`], no card is tried.
//! 3. If a range fails on a card with [`SpeechError::EngineFailed`], the
//!    engine is started again on the processor and the same range is
//!    recognised there. The processor is kept for the rest of the session.
//! 4. A missing or changed model file is never a reason to try another
//!    device: the error is returned at once.

use crate::error::SpeechError;
use crate::models::PinnedModel;
use crate::recognizer::{
    CancelFlag, Device, DevicePreference, LoadOptions, Progress, Recognizer, SampleRange,
    TranscribeOptions, Transcript,
};
use crate::threads::cap_threads;

/// A speech engine started on one device.
pub trait Engine: Send {
    /// As [`Recognizer::transcribe`].
    fn transcribe(
        &mut self,
        audio: &[f32],
        range: SampleRange,
        options: &TranscribeOptions,
        cancel: &CancelFlag,
        progress: &Progress,
    ) -> Result<Transcript, SpeechError>;
}

/// Starts an [`Engine`] on a device. The seam a test uses to make a
/// graphics card fail.
pub trait EngineFactory: Send + Sized {
    type Engine: Engine;

    /// Check what can be checked before any device is started: the model's
    /// kind, the processor.
    fn new(options: &LoadOptions) -> Result<Self, SpeechError>;

    /// The model this factory loads.
    fn model(&self) -> &'static PinnedModel;

    /// The graphics cards this build can use, best first. Empty in a build
    /// without a graphics-card backend.
    fn gpus(&mut self) -> Vec<Device>;

    /// Check the model files and start the engine on `device`.
    fn start(&mut self, device: &Device) -> Result<Self::Engine, SpeechError>;
}

/// Whether an error from starting or running on a card means "try the
/// processor": anything but a problem with the model files, a cancel or a
/// bad request.
fn is_device_failure(error: &SpeechError) -> bool {
    matches!(
        error,
        SpeechError::LoadFailed(_) | SpeechError::EngineFailed(_)
    )
}

/// A [`Recognizer`] that picks the device and falls back to the processor.
pub struct DeviceFallback<F: EngineFactory> {
    factory: F,
    engine: F::Engine,
    device: Device,
    threads: usize,
}

impl<F: EngineFactory> std::fmt::Debug for DeviceFallback<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceFallback")
            .field("model", &self.factory.model().id)
            .field("device", &self.device)
            .finish_non_exhaustive()
    }
}

impl<F: EngineFactory> DeviceFallback<F> {
    fn cpu(&self) -> Device {
        Device::Cpu {
            threads: self.threads,
        }
    }

    /// Start again on the processor after a card failed mid-run.
    fn fall_back(&mut self, why: &SpeechError) -> Result<(), SpeechError> {
        tracing::warn!(
            device = ?self.device,
            error = %why,
            detail = ?why,
            "the graphics card failed during recognition; continuing on the processor"
        );
        let cpu = self.cpu();
        self.engine = self.factory.start(&cpu)?;
        self.device = cpu;
        Ok(())
    }
}

impl<F: EngineFactory> Recognizer for DeviceFallback<F> {
    fn load(options: &LoadOptions) -> Result<Self, SpeechError> {
        let threads = cap_threads(options.threads);
        let mut factory = F::new(options)?;
        if options.device == DevicePreference::Auto {
            for gpu in factory.gpus() {
                match factory.start(&gpu) {
                    Ok(engine) => {
                        tracing::info!(device = ?gpu, model = factory.model().id, "speech engine started");
                        return Ok(Self {
                            factory,
                            engine,
                            device: gpu,
                            threads,
                        });
                    }
                    Err(error) if is_device_failure(&error) => {
                        tracing::warn!(device = ?gpu, %error, detail = ?error, "the graphics card could not start; trying the next device");
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        let cpu = Device::Cpu { threads };
        let engine = factory.start(&cpu)?;
        tracing::info!(device = ?cpu, model = factory.model().id, "speech engine started");
        Ok(Self {
            factory,
            engine,
            device: cpu,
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
        let result = self
            .engine
            .transcribe(audio, range, options, cancel, progress);
        match result {
            Err(error)
                if matches!(self.device, Device::Gpu { .. }) && is_device_failure(&error) =>
            {
                self.fall_back(&error)?;
                if cancel.is_cancelled() {
                    return Err(SpeechError::Cancelled);
                }
                progress(0.0);
                self.engine
                    .transcribe(audio, range, options, cancel, progress)
            }
            other => other,
        }
    }

    fn device(&self) -> &Device {
        &self.device
    }

    fn model(&self) -> &'static PinnedModel {
        self.factory.model()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::models::TINY_EN_Q5_1;
    use crate::{Segment, no_progress};

    /// What the fake factory should do, and what it saw.
    #[derive(Default)]
    struct Script {
        gpus: Vec<Device>,
        /// Devices whose start fails with this error.
        start_fails: Vec<(Device, fn() -> SpeechError)>,
        /// Devices whose runs fail.
        run_fails: Vec<Device>,
        started: Vec<Device>,
        ran: Vec<Device>,
    }

    type Shared = Arc<Mutex<Script>>;

    thread_local! {
        static SCRIPT: std::cell::RefCell<Option<Shared>> = const { std::cell::RefCell::new(None) };
    }

    struct FakeFactory(Shared);
    struct FakeEngine(Shared, Device);

    impl EngineFactory for FakeFactory {
        type Engine = FakeEngine;
        fn new(_: &LoadOptions) -> Result<Self, SpeechError> {
            Ok(Self(SCRIPT.with(|s| s.borrow().clone()).unwrap()))
        }
        fn model(&self) -> &'static PinnedModel {
            &TINY_EN_Q5_1
        }
        fn gpus(&mut self) -> Vec<Device> {
            self.0.lock().unwrap().gpus.clone()
        }
        fn start(&mut self, device: &Device) -> Result<FakeEngine, SpeechError> {
            let mut script = self.0.lock().unwrap();
            script.started.push(device.clone());
            if let Some((_, error)) = script.start_fails.iter().find(|(d, _)| d == device) {
                return Err(error());
            }
            Ok(FakeEngine(self.0.clone(), device.clone()))
        }
    }

    impl Engine for FakeEngine {
        fn transcribe(
            &mut self,
            _: &[f32],
            _: SampleRange,
            _: &TranscribeOptions,
            _: &CancelFlag,
            _: &Progress,
        ) -> Result<Transcript, SpeechError> {
            let mut script = self.0.lock().unwrap();
            script.ran.push(self.1.clone());
            if script.run_fails.contains(&self.1) {
                return Err(SpeechError::EngineFailed("device lost".to_owned()));
            }
            Ok(Transcript {
                segments: vec![Segment {
                    start: ss_core::Millis::from_millis(0),
                    end: ss_core::Millis::from_millis(10),
                    text: format!(" heard on {:?}", self.1),
                    words: Vec::new(),
                }],
            })
        }
    }

    fn gpu(index: usize) -> Device {
        Device::Gpu {
            backend: "test".to_owned(),
            index,
        }
    }

    fn options(device: DevicePreference) -> LoadOptions {
        LoadOptions {
            model_path: "unused".into(),
            model: &TINY_EN_Q5_1,
            vad: None,
            device,
            threads: 1,
            flash_attention: false,
        }
    }

    fn with_script(script: Script) -> Shared {
        let shared = Arc::new(Mutex::new(script));
        SCRIPT.with(|s| *s.borrow_mut() = Some(shared.clone()));
        shared
    }

    fn load(device: DevicePreference) -> Result<DeviceFallback<FakeFactory>, SpeechError> {
        DeviceFallback::<FakeFactory>::load(&options(device))
    }

    fn run(recognizer: &mut DeviceFallback<FakeFactory>) -> Result<Transcript, SpeechError> {
        recognizer.transcribe(
            &[0.0; 16],
            SampleRange { start: 0, end: 16 },
            &TranscribeOptions::default(),
            &CancelFlag::new(),
            &no_progress(),
        )
    }

    const CPU: Device = Device::Cpu { threads: 1 };

    #[test]
    fn a_working_card_is_used() {
        let script = with_script(Script {
            gpus: vec![gpu(0)],
            ..Script::default()
        });
        let mut recognizer = load(DevicePreference::Auto).unwrap();
        assert_eq!(recognizer.device(), &gpu(0));
        run(&mut recognizer).unwrap();
        assert_eq!(script.lock().unwrap().ran, [gpu(0)]);
    }

    #[test]
    fn a_card_that_cannot_start_falls_back_to_the_processor() {
        let script = with_script(Script {
            gpus: vec![gpu(0), gpu(1)],
            start_fails: vec![
                (gpu(0), || SpeechError::LoadFailed("no memory".to_owned())),
                (gpu(1), || SpeechError::EngineFailed("driver".to_owned())),
            ],
            ..Script::default()
        });
        let mut recognizer = load(DevicePreference::Auto).unwrap();
        assert_eq!(recognizer.device(), &CPU);
        let heard = run(&mut recognizer).unwrap();
        assert!(heard.segments[0].text.contains("Cpu"));
        let script = script.lock().unwrap();
        assert_eq!(script.started, [gpu(0), gpu(1), CPU]);
        assert_eq!(script.ran, [CPU]);
    }

    #[test]
    fn a_card_that_fails_mid_run_falls_back_and_the_range_is_recognised() {
        let script = with_script(Script {
            gpus: vec![gpu(0)],
            run_fails: vec![gpu(0)],
            ..Script::default()
        });
        let mut recognizer = load(DevicePreference::Auto).unwrap();
        assert_eq!(recognizer.device(), &gpu(0));
        let heard = run(&mut recognizer).unwrap();
        assert!(heard.segments[0].text.contains("Cpu"));
        assert_eq!(recognizer.device(), &CPU);
        // The processor is kept for the next range.
        run(&mut recognizer).unwrap();
        let script = script.lock().unwrap();
        assert_eq!(script.started, [gpu(0), CPU]);
        assert_eq!(script.ran, [gpu(0), CPU, CPU]);
    }

    #[test]
    fn the_processor_preference_never_tries_a_card() {
        let script = with_script(Script {
            gpus: vec![gpu(0)],
            ..Script::default()
        });
        let recognizer = load(DevicePreference::Cpu).unwrap();
        assert_eq!(recognizer.device(), &CPU);
        assert_eq!(script.lock().unwrap().started, [CPU]);
    }

    #[test]
    fn a_changed_model_is_not_retried_on_another_device() {
        let script = with_script(Script {
            gpus: vec![gpu(0)],
            start_fails: vec![(gpu(0), || SpeechError::ModelMismatch {
                model: "test",
                actual: "0".to_owned(),
            })],
            ..Script::default()
        });
        assert!(matches!(
            load(DevicePreference::Auto),
            Err(SpeechError::ModelMismatch { .. })
        ));
        assert_eq!(script.lock().unwrap().started, [gpu(0)]);
    }

    #[test]
    fn a_processor_that_fails_is_an_error() {
        with_script(Script {
            gpus: vec![gpu(0)],
            start_fails: vec![
                (gpu(0), || SpeechError::LoadFailed("card".to_owned())),
                (CPU, || SpeechError::LoadFailed("processor".to_owned())),
            ],
            ..Script::default()
        });
        assert!(matches!(
            load(DevicePreference::Auto),
            Err(SpeechError::LoadFailed(why)) if why == "processor"
        ));
    }

    #[test]
    fn a_processor_run_failure_is_returned_not_retried() {
        let script = with_script(Script {
            run_fails: vec![CPU],
            ..Script::default()
        });
        let mut recognizer = load(DevicePreference::Auto).unwrap();
        assert!(matches!(
            run(&mut recognizer),
            Err(SpeechError::EngineFailed(_))
        ));
        assert_eq!(script.lock().unwrap().ran, [CPU]);
    }
}
