//! A stop request shared between the thread that runs a step and the one
//! that asks it to stop.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set by any clone; seen by every clone. A running FFmpeg is killed within
/// one polling interval of [`Cancel::cancel`] (25 ms), so a stop always works,
/// even when FFmpeg itself is stuck.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Share a flag another part of the app already owns, such as the job
    /// queue's.
    pub fn from_flag(flag: Arc<AtomicBool>) -> Self {
        Self(flag)
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
