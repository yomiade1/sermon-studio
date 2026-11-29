//! Showing the window once the interface has drawn, and timing it.
//!
//! The main window starts hidden (`tauri.conf.json`), so a half-drawn page
//! never flashes. The interface calls `app_ready` with
//! [`ReadyMark::FirstPaint`] as soon as the shell is on the page, and the
//! window is shown then. If that never comes, the window is shown anyway
//! after [`SHOW_ANYWAY`], so a broken page still shows its recovery screen.

use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime};

/// The label of the app's one window.
pub const MAIN_WINDOW: &str = "main";

/// How long to wait for the interface before showing the window anyway.
pub const SHOW_ANYWAY: Duration = Duration::from_secs(3);

/// How far the interface has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ReadyMark {
    /// The shell is on the page: show the window.
    FirstPaint,
    /// The first page of the Library list is on screen.
    LibraryShown,
}

/// When the app started, and what has been shown since.
#[derive(Debug)]
pub struct Startup {
    started: Instant,
    shown: AtomicBool,
    marks: Mutex<Vec<(ReadyMark, u128)>>,
    #[cfg(feature = "test-switches")]
    pub(crate) ready_file: Option<std::path::PathBuf>,
}

impl Startup {
    /// Starts the clock.
    #[must_use]
    pub fn new(started: Instant) -> Self {
        Self {
            started,
            shown: AtomicBool::new(false),
            marks: Mutex::new(Vec::new()),
            #[cfg(feature = "test-switches")]
            ready_file: crate::testing::switches::ready_file(),
        }
    }

    /// Milliseconds since the app started.
    #[must_use]
    pub fn elapsed_ms(&self) -> u128 {
        self.started.elapsed().as_millis()
    }

    /// Shows the main window, once.
    pub fn show<R: Runtime>(&self, app: &AppHandle<R>, why: &'static str) {
        if self.shown.swap(true, Ordering::SeqCst) {
            return;
        }
        let elapsed_ms = self.elapsed_ms();
        match app.get_webview_window(MAIN_WINDOW) {
            Some(window) => {
                if let Err(error) = window.show() {
                    tracing::error!(%error, "the window could not be shown");
                }
                let _ = window.set_focus();
                tracing::info!(elapsed_ms, why, "window shown");
            }
            None => tracing::warn!("there is no main window to show"),
        }
    }

    /// The interface reached `mark`.
    pub fn ready<R: Runtime>(&self, app: &AppHandle<R>, mark: ReadyMark) {
        let elapsed_ms = self.elapsed_ms();
        let first = {
            let mut marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
            let first = !marks.iter().any(|(m, _)| *m == mark);
            if first {
                marks.push((mark, elapsed_ms));
            }
            first
        };
        if !first {
            return;
        }
        tracing::info!(elapsed_ms, ?mark, "ready");
        match mark {
            ReadyMark::FirstPaint => self.show(app, "the interface drew"),
            ReadyMark::LibraryShown => {
                #[cfg(feature = "test-switches")]
                crate::testing::switches::report_ready(self, app);
            }
        }
    }

    /// Each mark reached so far, with its time in milliseconds.
    #[must_use]
    pub fn marks(&self) -> Vec<(ReadyMark, u128)> {
        self.marks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use crate::tests::{app, invoke, window};

    use super::*;

    #[test]
    fn ready_marks_are_recorded_once() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(&dir);
        let main = window(&app, "main");
        for mark in ["firstPaint", "firstPaint", "libraryShown"] {
            invoke(&main, "app_ready", serde_json::json!({ "mark": mark })).unwrap();
        }
        let marks = app.state::<Startup>().marks();
        assert_eq!(
            marks.iter().map(|(m, _)| *m).collect::<Vec<_>>(),
            [ReadyMark::FirstPaint, ReadyMark::LibraryShown]
        );
        assert!(marks[0].1 <= marks[1].1);
    }
}
