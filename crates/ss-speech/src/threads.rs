//! How many threads recognition uses, and at what priority (PLAN section 3.3).
//!
//! Recognition uses at most `cores − 1` threads, so the interface and the
//! rest of the app always have a processor to run on, and it runs below
//! normal priority, so a volunteer editing another sermon does not feel it.
//!
//! "Cores" here is what the operating system reports as available
//! ([`std::thread::available_parallelism`]): logical processors, after any
//! limit placed on the process.
//!
//! The priority is set with the `thread-priority` crate, which keeps the
//! system calls out of this crate. whisper.cpp's worker threads are started
//! from the calling thread. On Linux they inherit its lower priority. On
//! Windows a new thread starts at normal priority whatever its creator's, so
//! only the calling thread (which does its share of the work) is lowered;
//! lowering the workers needs the Windows-interop module (see the crate's
//! open risks).

use std::num::NonZeroUsize;
use std::thread::{Builder, JoinHandle};

use thread_priority::{ThreadPriority, ThreadPriorityValue, set_current_thread_priority};

/// The platform-neutral priority the `thread-priority` crate maps to
/// `THREAD_PRIORITY_BELOW_NORMAL` on Windows and to a niceness of 7 on Linux.
const BELOW_NORMAL: u8 = 30;

/// The most threads recognition may use: the available processors minus
/// one, and at least one.
pub fn max_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, NonZeroUsize::get)
        .saturating_sub(1)
        .max(1)
}

/// `requested` threads, held between one and [`max_threads`].
pub fn cap_threads(requested: usize) -> usize {
    requested.clamp(1, max_threads())
}

/// Lower the calling thread to below-normal priority. Failing to do so is
/// not an error for recognition; it is logged and reported.
pub fn lower_current_thread_priority() -> bool {
    let priority = match ThreadPriorityValue::try_from(BELOW_NORMAL) {
        Ok(value) => ThreadPriority::Crossplatform(value),
        Err(error) => {
            tracing::warn!(%error, "no below-normal thread priority");
            return false;
        }
    };
    match set_current_thread_priority(priority) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(?error, "could not lower the recognition thread's priority");
            false
        }
    }
}

/// Start a named thread for recognition at below-normal priority. The job
/// runner runs every [`crate::Recognizer::transcribe`] call on one of these.
pub fn spawn_recognition_thread<F, T>(name: &str, work: F) -> std::io::Result<JoinHandle<T>>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    Builder::new().name(name.to_owned()).spawn(move || {
        lower_current_thread_priority();
        work()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cap_leaves_one_processor_free() {
        let available = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        let max = max_threads();
        assert!(max >= 1);
        assert_eq!(max, available.saturating_sub(1).max(1));
        assert_eq!(cap_threads(0), 1);
        assert_eq!(cap_threads(1), 1);
        assert_eq!(cap_threads(usize::MAX), max);
    }

    /// This thread's priority as the system reports it: the niceness on
    /// Linux (higher is lower priority), the Windows priority elsewhere.
    #[cfg(target_os = "linux")]
    fn current_priority() -> i64 {
        let stat = std::fs::read_to_string("/proc/thread-self/stat").unwrap();
        // Field 19 is the niceness; the fields after the command name start at 3.
        let after_name = &stat[stat.rfind(')').unwrap() + 1..];
        after_name
            .split_whitespace()
            .nth(16)
            .unwrap()
            .parse()
            .unwrap()
    }

    #[cfg(not(target_os = "linux"))]
    fn current_priority() -> ThreadPriority {
        thread_priority::get_current_thread_priority().unwrap()
    }

    #[test]
    fn a_recognition_thread_runs_below_normal_priority() {
        let normal = current_priority();
        let lowered = spawn_recognition_thread("ss-test-recognition", current_priority)
            .unwrap()
            .join()
            .unwrap();
        assert_ne!(lowered, normal, "the priority did not change");
        #[cfg(target_os = "linux")]
        assert!(lowered > normal, "niceness {lowered} is not above {normal}");
        // The caller's own thread is not changed.
        assert_eq!(current_priority(), normal);
    }
}
