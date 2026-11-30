//! One speech model kept loaded for the session.
//!
//! Loading the model takes about a second and its memory (PLAN section 3.3,
//! ENGINE_DECISION section 2). The pipeline shares one [`ModelCache`]
//! (behind an `Arc`) between every recognition job: the first job loads the
//! model, later jobs reuse it, and it is loaded again only when the settings
//! change (another model, device or thread count). Only one recognition runs
//! at a time; a second caller waits for the first.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use crate::error::SpeechError;
use crate::models::PinnedModel;
use crate::recognizer::{Device, DevicePreference, LoadOptions, Recognizer};

/// The settings a loaded recognizer was made with.
#[derive(Debug, Clone, PartialEq)]
struct Key {
    model: &'static str,
    model_path: PathBuf,
    vad: Option<(&'static str, PathBuf)>,
    device: DevicePreference,
    threads: usize,
    flash_attention: bool,
}

impl Key {
    fn of(options: &LoadOptions) -> Self {
        Self {
            model: options.model.id,
            model_path: options.model_path.clone(),
            vad: options
                .vad
                .as_ref()
                .map(|(path, pin)| (pin.id, path.clone())),
            device: options.device,
            threads: options.threads,
            flash_attention: options.flash_attention,
        }
    }
}

struct Loaded<R> {
    key: Key,
    recognizer: R,
}

/// A shared slot for the one loaded recognizer.
pub struct ModelCache<R: Recognizer> {
    slot: Mutex<Option<Loaded<R>>>,
}

impl<R: Recognizer> Default for ModelCache<R> {
    fn default() -> Self {
        Self {
            slot: Mutex::new(None),
        }
    }
}

impl<R: Recognizer> std::fmt::Debug for ModelCache<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelCache")
            .field("loaded", &self.loaded())
            .finish()
    }
}

impl<R: Recognizer> ModelCache<R> {
    pub fn new() -> Self {
        Self::default()
    }

    /// The slot. A thread that panicked while recognising may have left the
    /// engine half-way through a run, so its recognizer is dropped and the
    /// next caller loads a fresh one.
    fn lock(&self) -> MutexGuard<'_, Option<Loaded<R>>> {
        match self.slot.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                tracing::warn!(
                    "a recognition thread panicked; the speech model will be loaded again"
                );
                let mut guard = poisoned.into_inner();
                *guard = None;
                self.slot.clear_poison();
                guard
            }
        }
    }

    /// Run `work` with the recognizer for `options`, loading it first if
    /// none is loaded or the loaded one was made with other settings. Waits
    /// while another caller is using it.
    pub fn with<T>(
        &self,
        options: &LoadOptions,
        work: impl FnOnce(&mut R) -> T,
    ) -> Result<T, SpeechError> {
        let key = Key::of(options);
        let mut slot = self.lock();
        if slot.as_ref().is_some_and(|loaded| loaded.key != key) {
            tracing::info!(
                model = options.model.id,
                "speech settings changed; loading again"
            );
            // Free the old model before the new one is read.
            *slot = None;
        }
        let loaded = match slot.as_mut() {
            Some(loaded) => loaded,
            None => slot.insert(Loaded {
                recognizer: R::load(options)?,
                key,
            }),
        };
        Ok(work(&mut loaded.recognizer))
    }

    /// The loaded model and where it runs, if one is loaded.
    pub fn loaded(&self) -> Option<(&'static PinnedModel, Device)> {
        self.lock().as_ref().map(|loaded| {
            (
                loaded.recognizer.model(),
                loaded.recognizer.device().clone(),
            )
        })
    }

    /// Free the model. Returns whether one was loaded.
    pub fn unload(&self) -> bool {
        self.lock().take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::models::{BASE_Q8_0, TINY_EN_Q5_1};
    use crate::recognizer::{CancelFlag, Progress, SampleRange, TranscribeOptions, Transcript};

    static LOADS: AtomicUsize = AtomicUsize::new(0);

    struct Counting {
        model: &'static PinnedModel,
        device: Device,
    }

    impl Recognizer for Counting {
        fn load(options: &LoadOptions) -> Result<Self, SpeechError> {
            if options.model_path.as_os_str() == "missing" {
                return Err(SpeechError::ModelMissing);
            }
            LOADS.fetch_add(1, Ordering::SeqCst);
            Ok(Self {
                model: options.model,
                device: Device::Cpu {
                    threads: options.threads,
                },
            })
        }
        fn transcribe(
            &mut self,
            _: &[f32],
            _: SampleRange,
            _: &TranscribeOptions,
            _: &CancelFlag,
            _: &Progress,
        ) -> Result<Transcript, SpeechError> {
            Ok(Transcript::default())
        }
        fn device(&self) -> &Device {
            &self.device
        }
        fn model(&self) -> &'static PinnedModel {
            self.model
        }
    }

    fn options(model: &'static PinnedModel, threads: usize) -> LoadOptions {
        LoadOptions {
            model_path: model.file_name.into(),
            model,
            vad: None,
            device: DevicePreference::Cpu,
            threads,
            flash_attention: false,
        }
    }

    // One test, so the load counter is not shared with another test thread.
    #[test]
    fn the_model_is_loaded_once_and_again_only_when_settings_change() {
        let cache = Arc::new(ModelCache::<Counting>::new());
        assert!(cache.loaded().is_none());
        let start = LOADS.load(Ordering::SeqCst);
        let loads = || LOADS.load(Ordering::SeqCst) - start;

        // Shared between threads, one load.
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let cache = cache.clone();
                std::thread::spawn(move || {
                    cache
                        .with(&options(&TINY_EN_Q5_1, 2), |r| r.model().id)
                        .unwrap()
                })
            })
            .collect();
        for worker in workers {
            assert_eq!(worker.join().unwrap(), TINY_EN_Q5_1.id);
        }
        assert_eq!(loads(), 1);
        assert_eq!(
            cache.loaded(),
            Some((&TINY_EN_Q5_1, Device::Cpu { threads: 2 }))
        );

        // Other settings load again.
        cache.with(&options(&TINY_EN_Q5_1, 3), |_| ()).unwrap();
        assert_eq!(loads(), 2);
        cache.with(&options(&BASE_Q8_0, 3), |_| ()).unwrap();
        assert_eq!(loads(), 3);
        cache.with(&options(&BASE_Q8_0, 3), |_| ()).unwrap();
        assert_eq!(loads(), 3);

        // A failed load leaves nothing loaded and is reported.
        let mut missing = options(&BASE_Q8_0, 1);
        missing.model_path = "missing".into();
        assert!(matches!(
            cache.with(&missing, |_| ()),
            Err(SpeechError::ModelMissing)
        ));
        assert!(cache.loaded().is_none());

        // A panic while recognising drops the recognizer; the next caller
        // loads a fresh one.
        cache.with(&options(&BASE_Q8_0, 3), |_| ()).unwrap();
        let panicking = cache.clone();
        let result = std::thread::spawn(move || {
            panicking.with(&options(&BASE_Q8_0, 3), |_| panic!("engine"))
        })
        .join();
        assert!(result.is_err());
        assert!(cache.loaded().is_none());
        cache.with(&options(&BASE_Q8_0, 3), |_| ()).unwrap();
        assert_eq!(loads(), 5);

        assert!(cache.unload());
        assert!(!cache.unload());
    }
}
