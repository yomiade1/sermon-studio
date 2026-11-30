//! The Sermon Studio desktop app: Tauri commands, events and windowing.
//!
//! The interface talks to the core only through the typed commands and events
//! registered in [`bridge`]. TypeScript bindings for them are generated into
//! `ui/src/lib/bindings.ts` by the `bindings_are_generated` test.
//!
//! Start-up, in order: one copy of the app per person
//! ([`tauri_plugin_single_instance`]: a second launch focuses the first window
//! and exits); the log; the library opens in the background, guarded by an
//! exclusive lock file beside it ([`library::LibraryLock`]); the file picker
//! and drag and drop for [`import`]; the player's audio through the
//! `ss-media` protocol ([`protocol_media`]); the Transcript page's editor
//! ([`transcript`]), its Speakers panel ([`speakers`]) and Names and words
//! beside it ([`vocabulary`]); the job queue ([`jobs`]), which carries
//! on with what was being processed once the library is open; the panic hook;
//! the window stays hidden until the interface has drawn ([`startup`]). On
//! close, the running job stops before the library closes.
#![forbid(unsafe_code)]

pub mod bridge;
pub mod cues;
pub mod cuts;
pub mod dialogs;
mod error;
pub mod import;
pub mod jobs;
pub mod library;
pub mod library_actions;
pub mod logging;
mod navigation;
mod panic;
pub mod passages;
pub mod peaks;
pub mod protocol_media;
pub mod sermon;
pub mod settings;
pub mod setup;
pub mod speakers;
pub mod startup;
#[cfg(any(test, feature = "test-switches"))]
pub mod testing;
pub mod transcript;
pub mod vocabulary;
pub mod workspace;

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

pub use error::AppError;

use bridge::{Bridged, EventSequence, LibraryChanged};
use library::{Activity, Library};
use startup::{MAIN_WINDOW, Startup};
use tauri::Manager;
use tauri_specta::Event;

/// The library file's name in the app's data folder.
pub const LIBRARY_FILE: &str = "library.sqlite3";

/// What to build the app with.
#[derive(Debug, Clone)]
pub struct Options {
    /// When the app started, for the start-up timings.
    pub started: Instant,
    /// The library file. `None` uses [`LIBRARY_FILE`] in the app's data folder.
    pub library: Option<PathBuf>,
    /// Write the log to the app's log folder.
    pub log: bool,
    /// Where new projects' folders go when the settings name no output
    /// folder. `None` uses [`OUTPUT_FOLDER`] in the Documents folder.
    pub output: Option<PathBuf>,
    /// The speech models folder. `None` uses `models` in the app's local
    /// data folder.
    pub models: Option<PathBuf>,
}

/// The output folder in the Documents folder, as 1.1.1 has it.
pub const OUTPUT_FOLDER: &str = "SermonStudio/output";

/// Keeps the log writing until the app exits.
struct LogGuard(Mutex<Option<tracing_appender::non_blocking::WorkerGuard>>);

/// Starts the log in the app's log folder. Problems go to the console: there
/// is nowhere else to put them yet.
fn start_log<R: tauri::Runtime>(app: &tauri::App<R>) {
    let guard = match app.path().app_log_dir() {
        Ok(dir) => logging::init(&dir)
            .map_err(|error| eprintln!("{error}"))
            .ok(),
        Err(error) => {
            eprintln!("The log folder could not be found. {error}");
            None
        }
    };
    app.manage(LogGuard(Mutex::new(guard)));
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "Sermon Studio started");
}

/// Builds the app: its state, commands and events on top of a Tauri builder.
///
/// Shared by [`run`] and the tests, so the tests exercise the same wiring as the app.
/// Events are mounted as soon as the app is built, before anything can send one.
///
/// # Errors
///
/// Returns [`AppError::Run`] if Tauri cannot build the app from `context`.
pub fn build<R: Bridged>(
    builder: tauri::Builder<R>,
    context: tauri::Context<R>,
    options: Options,
) -> Result<tauri::App<R>, AppError> {
    let bridge = R::bridge();
    let app = builder
        .manage(EventSequence::default())
        .manage(Activity::default())
        .manage(Startup::new(options.started))
        .manage(import::Picker::default())
        .manage(import::Inspector::default())
        .manage(import::Queue::default())
        .manage(jobs::Jobs::default())
        .manage(dialogs::Chooser::default())
        .manage(settings::SpeechPrefs::default())
        .manage(std::sync::Arc::new(peaks::PeaksCache::default()))
        .manage(workspace::Folders::default())
        .manage(workspace::Repairs::default())
        .manage(transcript::Transcripts::default())
        .manage(std::sync::Arc::new(speakers::Guesses::default()))
        .manage(vocabulary::Vocabularies::default())
        .manage(cues::Wording::shipped())
        .on_window_event(|window, event| {
            workspace::on_window_event(window, event);
            import::on_window_event(window, event);
        })
        .register_asynchronous_uri_scheme_protocol(
            protocol_media::SCHEME,
            protocol_media::handle::<R>,
        )
        .invoke_handler(bridge.invoke_handler())
        .build(context)
        .map_err(AppError::Run)?;
    bridge.mount_events(&app);
    if options.log {
        start_log(&app);
    }
    let path = match options.library {
        Some(path) => path,
        None => app
            .path()
            .app_data_dir()
            .map_err(AppError::Run)?
            .join(LIBRARY_FILE),
    };
    app.manage(Library::new(path));
    let output = match options.output {
        Some(output) => output,
        None => match app.path().document_dir() {
            Ok(documents) => documents.join(OUTPUT_FOLDER),
            Err(_) => app
                .path()
                .app_data_dir()
                .map_err(AppError::Run)?
                .join("output"),
        },
    };
    app.manage(import::Imports::new(output.clone()));
    // The job queue, and Start processing in the import sheet hands to it.
    let models = match options.models {
        Some(models) => models,
        None => app
            .path()
            .app_local_data_dir()
            .map_err(AppError::Run)?
            .join("models"),
    };
    app.manage(setup::Setup::new(models.clone(), None, output.clone()));
    let prefs = app.state::<settings::SpeechPrefs>().inner().clone();
    let library = app.state::<Library>().handle();
    let jobs = app.state::<jobs::Jobs>();
    jobs.install(
        app.handle(),
        jobs::app_runner(
            library.clone(),
            models,
            output,
            prefs.clone(),
            app.state::<workspace::Repairs>().inner().clone(),
        ),
    )
    .map_err(|error| AppError::Run(error.into()))?;
    app.state::<import::Queue>()
        .set(std::sync::Arc::new(jobs.handle()));
    let queue = jobs.handle();
    // Open the library now, while the web view loads, then carry on with
    // what was being processed when the app last closed.
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        if handle.state::<Library>().warm().await {
            // The window, still hidden, takes the size it was left at.
            workspace::restore_window(&handle);
            // The engine follows the saved recognition settings.
            let saved = handle
                .state::<Library>()
                .read(|reader| settings::read(reader).map_err(Into::into))
                .await;
            match saved {
                Ok(saved) => prefs.set(saved.recognition),
                Err(error) => tracing::warn!(%error, "the recognition settings could not be read"),
            }
            let sequence = handle.state::<EventSequence>().next();
            if let Err(error) = (LibraryChanged { sequence }).emit(&handle) {
                tracing::warn!(%error, "the library change could not be sent");
            }
            let resumed = tauri::async_runtime::spawn_blocking(move || {
                jobs::resume_requested(&library, &queue);
            })
            .await;
            if let Err(error) = resumed {
                tracing::warn!(%error, "processing did not carry on");
            }
        }
    });
    Ok(app)
}

/// Brings the main window to the front, for a second launch of the app.
#[cfg_attr(not(windows), allow(dead_code))]
fn focus_main<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    tracing::info!("a second copy was started; showing this one");
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The library to use: the test switch's, in a build that has them.
fn library_override() -> Option<PathBuf> {
    #[cfg(feature = "test-switches")]
    {
        testing::switches::library()
    }
    #[cfg(not(feature = "test-switches"))]
    {
        None
    }
}

/// Opens the main window and runs until the last window closes.
///
/// # Errors
///
/// Returns [`AppError::Run`] if Tauri cannot start, for example when the web view
/// runtime is missing.
pub fn run(started: Instant) -> Result<(), AppError> {
    let builder = tauri::Builder::default();
    // First, so a second copy hands over and exits before doing anything else.
    // Elsewhere (Linux, for development) the library lock alone keeps a second
    // copy from opening the library.
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        focus_main(app);
    }));
    let builder = builder.plugin(navigation::plugin());
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_dialog::init());
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_notification::init());
    let app = build(
        builder,
        tauri::generate_context!(),
        Options {
            started,
            library: library_override(),
            log: true,
            output: None,
            models: None,
        },
    )?;
    #[cfg(windows)]
    app.state::<import::Picker>()
        .set(import::dialog_picker(app.handle().clone()));
    #[cfg(windows)]
    app.state::<dialogs::Chooser>()
        .set(dialogs::dialog_chooser(app.handle().clone()));
    panic::install(app.handle().clone());

    // If the interface never says it has drawn, show the window anyway.
    let handle = app.handle().clone();
    let waiter = std::thread::Builder::new()
        .name("ss-show-anyway".into())
        .spawn(move || {
            std::thread::sleep(startup::SHOW_ANYWAY);
            handle
                .state::<Startup>()
                .show(&handle, "the interface did not answer in time");
        });
    if let Err(error) = waiter {
        tracing::warn!(%error, "the window timer could not start");
    }

    app.run(|app, event| {
        if let tauri::RunEvent::Exit = event {
            // The running job stops at its next checkpoint, keeping its
            // finished chunks, and carries on at the next start.
            if !app.state::<jobs::Jobs>().shutdown(jobs::CLOSE_WAIT) {
                tracing::warn!("processing did not stop in time");
            }
            app.state::<Library>().close();
            tracing::info!("Sermon Studio closed");
            if let Some(guard) = app.try_state::<LogGuard>() {
                drop(
                    guard
                        .0
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .take(),
                );
            }
        }
    });
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
    use tauri::webview::InvokeRequest;
    use tauri::{App, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

    use super::*;

    /// The app on the mock runtime, with its library in `dir`.
    pub fn app(dir: &tempfile::TempDir) -> App<MockRuntime> {
        build(
            mock_builder(),
            tauri::generate_context!(),
            Options {
                started: Instant::now(),
                library: Some(dir.path().join(LIBRARY_FILE)),
                log: false,
                output: Some(dir.path().join("output")),
                models: Some(dir.path().join("models")),
            },
        )
        .unwrap()
    }

    pub fn window(app: &App<MockRuntime>, label: &str) -> WebviewWindow<MockRuntime> {
        WebviewWindowBuilder::new(app, label, WebviewUrl::default())
            .build()
            .unwrap()
    }

    pub fn invoke(
        window: &WebviewWindow<MockRuntime>,
        cmd: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, serde_json::Value> {
        let url = if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        get_ipc_response(
            window,
            InvokeRequest {
                cmd: cmd.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: url.parse().unwrap(),
                body: InvokeBody::Json(body),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .map(|body| body.deserialize::<serde_json::Value>().unwrap())
    }
}
