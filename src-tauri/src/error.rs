//! Errors from starting and running the app.

/// Something stopped the app from starting or running.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Tauri could not start the window or its web view.
    #[error("Sermon Studio could not open its window. {0}")]
    Run(#[source] tauri::Error),
}
