//! The Windows file and folder pickers the core opens for settings and the
//! failure view: find a recording, import a model pack, choose the output
//! folder, and save a report; and for Names and words, import and export a
//! list.
//!
//! As with import ([`crate::import::Picker`]), the interface never opens a
//! picker or sees a path it did not choose to show: it asks the core, the
//! core opens the picker through Tauri's dialog plugin (Windows only), and
//! answers with what the person needs to see. Tests use a stand-in.

use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

/// What to ask the person for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// One service recording, to find a recording that moved.
    Recording,
    /// A model pack file (`.ssmodel`).
    ModelPack,
    /// A folder for new recordings' folders.
    OutputFolder,
    /// Where to save a support report, starting with this file name.
    SaveReport { file_name: String },
    /// A Names and words list to import (`.json`).
    WordListOpen,
    /// Where to export a Names and words list, starting with this file name.
    WordListSave { file_name: String },
}

/// Asks the person: the picker in the app, a stand-in in tests. `None`
/// when the person cancelled. Blocks, so it is only called from a blocking
/// thread.
pub type AskFn = dyn Fn(Ask) -> Option<PathBuf> + Send + Sync;

/// The pickers the app uses. Starts with none (always cancelled) until
/// [`Chooser::set`]; the app sets the dialog plugin's in [`crate::run`].
pub struct Chooser(RwLock<Arc<AskFn>>);

impl Default for Chooser {
    fn default() -> Self {
        Self(RwLock::new(Arc::new(|_| None)))
    }
}

impl std::fmt::Debug for Chooser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Chooser").finish_non_exhaustive()
    }
}

impl Chooser {
    /// Use `ask` from now on.
    pub fn set(&self, ask: Arc<AskFn>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = ask;
    }

    pub(crate) fn get(&self) -> Arc<AskFn> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Asks on a blocking thread and waits for the answer.
    pub(crate) async fn ask(&self, what: Ask) -> Option<PathBuf> {
        let ask = self.get();
        match tauri::async_runtime::spawn_blocking(move || ask(what)).await {
            Ok(answer) => answer,
            Err(error) => {
                tracing::error!(%error, "a file picker stopped");
                None
            }
        }
    }
}

/// The Windows pickers, through Tauri's dialog plugin, over the main window.
#[cfg(windows)]
pub fn dialog_chooser<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Arc<AskFn> {
    use tauri::Manager;
    use tauri_plugin_dialog::DialogExt;
    Arc::new(move |what| {
        let mut dialog = app.dialog().file();
        if let Some(window) = app.get_webview_window(crate::startup::MAIN_WINDOW) {
            dialog = dialog.set_parent(&window);
        }
        let chosen = match what {
            Ask::Recording => dialog
                .set_title("Find the recording")
                .add_filter("Service recordings", &crate::import::EXTENSIONS)
                .add_filter("All files", &["*"])
                .blocking_pick_file()?,
            Ask::ModelPack => dialog
                .set_title("Import a model pack")
                .add_filter("Model pack", &["ssmodel"])
                .blocking_pick_file()?,
            Ask::OutputFolder => dialog
                .set_title("Choose where to save files")
                .blocking_pick_folder()?,
            Ask::SaveReport { file_name } => dialog
                .set_title("Save a report for support")
                .set_file_name(file_name)
                .add_filter("Report", &["json"])
                .blocking_save_file()?,
            Ask::WordListOpen => dialog
                .set_title("Import a list")
                .add_filter("Word list", &["json"])
                .blocking_pick_file()?,
            Ask::WordListSave { file_name } => dialog
                .set_title("Export this list")
                .set_file_name(file_name)
                .add_filter("Word list", &["json"])
                .blocking_save_file()?,
        };
        chosen.into_path().ok()
    })
}
