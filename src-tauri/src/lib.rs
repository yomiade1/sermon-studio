//! The Sermon Studio desktop app: Tauri commands, events and windowing.
//!
//! The interface talks to the core only through the typed commands and events
//! registered in [`bridge`]. TypeScript bindings for them are generated into
//! `ui/src/lib/bindings.ts` by the `bindings_are_generated` test.
#![forbid(unsafe_code)]

pub mod bridge;
mod error;

pub use error::AppError;

use bridge::Bridged;

/// Builds the app: its state, commands and events on top of a Tauri builder.
///
/// Shared by [`run`] and the tests, so the tests exercise the same wiring as the app.
/// Events are mounted here rather than in a setup hook, so they work as soon as the
/// app exists.
///
/// # Errors
///
/// Returns [`AppError::Run`] if Tauri cannot build the app from `context`.
pub fn build<R: Bridged>(
    builder: tauri::Builder<R>,
    context: tauri::Context<R>,
) -> Result<tauri::App<R>, AppError> {
    let bridge = R::bridge();
    let app = builder
        .manage(bridge::PingCounter::default())
        .invoke_handler(bridge.invoke_handler())
        .build(context)
        .map_err(AppError::Run)?;
    bridge.mount_events(&app);
    Ok(app)
}

/// Opens the main window and runs until the last window closes.
///
/// # Errors
///
/// Returns [`AppError::Run`] if Tauri cannot start, for example when the web view
/// runtime is missing.
pub fn run() -> Result<(), AppError> {
    build(tauri::Builder::default(), tauri::generate_context!())?.run(|_app, _event| {});
    Ok(())
}
