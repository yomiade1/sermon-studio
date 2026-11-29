//! What happens when the core fails in a way it did not expect: the failure
//! is logged, and the interface is told, so it can show the recovery screen
//! instead of waiting for an answer that will not come.

use tauri::{AppHandle, Runtime};
use tauri_specta::Event;

use crate::bridge::{AppFailed, EventSequence};
use crate::logging::redact;

/// Longest panic message kept in the log.
const MAX_MESSAGE: usize = 200;

/// The words of a panic, with paths taken out.
fn message(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_default();
    redact(&payload, MAX_MESSAGE)
}

/// Logs every panic and sends [`AppFailed`] to the interface. The default
/// hook still runs after, so a panic also prints in a debug build.
pub fn install<R: Runtime>(app: AppHandle<R>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // The location is in the app's own source, never a person's files.
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let thread = std::thread::current();
        tracing::error!(
            thread = thread.name().unwrap_or("unnamed"),
            %location,
            message = %message(info),
            "the app hit a problem it did not expect"
        );
        let sequence = tauri::Manager::try_state::<EventSequence>(&app).map_or(0, |s| s.next());
        if let Err(error) = (AppFailed { sequence }).emit(&app) {
            tracing::error!(%error, "the interface could not be told about the problem");
        }
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_panic_is_reported_to_the_interface() {
        let app = crate::tests::app(&tempfile::tempdir().unwrap());
        let (sender, heard) = mpsc::channel();
        AppFailed::listen(&app, move |event| {
            sender.send(event.payload).unwrap();
        });
        install(app.handle().clone());
        let result = std::thread::spawn(|| panic!("broke reading /home/someone/file")).join();
        let _ = std::panic::take_hook();
        assert!(result.is_err());
        let event = heard.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(event.sequence >= 1);
    }
}
