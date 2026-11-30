//! The typed bridge between the interface and the core.
//!
//! Commands are requests from the interface; events are pushed by the core
//! (`docs/PLAN.md`, section 3.5). Every command and event is listed once, in
//! `bridge_builder!`, which drives both the Tauri invoke handler and the generated
//! TypeScript bindings. A new command must also be listed in `build.rs` and granted
//! in a capability file, or the interface is refused when it calls it.
//!
//! Every event carries a `sequence` from one counter ([`EventSequence`]) that
//! only rises, so the interface can tell when it missed one and read again.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};
use specta_typescript::Typescript;
use ss_store::Durability;
use tauri::{AppHandle, Runtime, State};
use tauri_specta::{ErrorHandlingMode, Event};

use crate::library::{
    self, Activity, Library, LibraryCounts, LibraryCursor, LibraryError, LibraryFilter,
    LibraryPage, LibrarySort, ListRequest,
};
use crate::settings::{self, Settings, SpeechPrefs};
use crate::startup::{ReadyMark, Startup};

/// Header written at the top of the generated bindings.
const BINDINGS_HEADER: &str = "// Generated from src-tauri/src/bridge.rs. Regenerate with:\n// cargo test -p ss-app bindings_are_generated";

/// Every command the interface may call. `build.rs` lists the same names, and
/// a test checks the two lists and the capability file agree.
pub const COMMANDS: &[&str] = &[
    "app_ready",
    "boundaries_open",
    "cues_act",
    "cues_suggest",
    "cues_suggest_stop",
    "cues_tidy",
    "cues_view",
    "cut_add",
    "cut_approve",
    "cut_delete",
    "cut_rename",
    "cut_set_bounds",
    "details_get",
    "details_set",
    "import_cancel",
    "import_check",
    "import_choose",
    "import_defaults",
    "import_start",
    "job_cancel",
    "job_list",
    "job_pause",
    "job_resume",
    "job_start",
    "layout_get",
    "layout_set",
    "library_count",
    "library_list",
    "library_next_up",
    "model_import_pack",
    "output_open_folder",
    "passages_act",
    "passages_get",
    "passages_undo",
    "peaks_get",
    "project_find_recording",
    "project_open_folder",
    "project_remove",
    "project_restore",
    "project_save_report",
    "project_view",
    "report_problem",
    "settings_choose_output",
    "settings_get",
    "settings_set",
    "setup_check",
    "setup_status",
    "speakers_change",
    "speakers_get",
    "speakers_guess",
    "speakers_guess_stop",
    "speakers_undo",
    "transcript_add_word",
    "transcript_close",
    "transcript_edit",
    "transcript_open",
    "transcript_readable",
    "transcript_redo",
    "transcript_refresh",
    "transcript_replace_all",
    "transcript_spelling",
    "transcript_suggest",
    "transcript_undo",
    "transcript_version_delete",
    "transcript_version_diff",
    "transcript_version_go_back",
    "transcript_version_restore",
    "transcript_version_save",
    "transcript_versions",
    "vocabulary_add_bible_names",
    "vocabulary_add_term",
    "vocabulary_apply",
    "vocabulary_export",
    "vocabulary_get",
    "vocabulary_import",
    "vocabulary_preview",
    "vocabulary_remove_correction",
    "vocabulary_remove_term",
    "vocabulary_set_correction",
    "vocabulary_set_options",
    "vocabulary_undo",
    "vocabulary_undo_import",
    "workspace_check_files",
    "workspace_open",
    "workspace_repair_files",
    "workspace_so_far",
];

/// Lists every command and event once. `collect_commands!` needs the runtime type
/// spelled out, so this is a macro used by each [`Bridged`] runtime.
macro_rules! bridge_builder {
    ($runtime:ty) => {
        tauri_specta::Builder::<$runtime>::new()
            .error_handling(ErrorHandlingMode::Result)
            .commands(tauri_specta::collect_commands![
                app_ready::<$runtime>,
                crate::cuts::boundaries_open,
                crate::cues::cues_act,
                crate::cues::cues_suggest,
                crate::cues::cues_suggest_stop,
                crate::cues::cues_tidy,
                crate::cues::cues_view,
                crate::cuts::cut_add::<$runtime>,
                crate::cuts::cut_approve::<$runtime>,
                crate::cuts::cut_delete::<$runtime>,
                crate::cuts::cut_rename,
                crate::cuts::cut_set_bounds::<$runtime>,
                crate::sermon::details_get,
                crate::sermon::details_set::<$runtime>,
                crate::import::import_cancel,
                crate::import::import_check::<$runtime>,
                crate::import::import_choose,
                crate::import::import_defaults,
                crate::import::import_start::<$runtime>,
                crate::jobs::job_cancel,
                crate::jobs::job_list,
                crate::jobs::job_pause,
                crate::jobs::job_resume,
                crate::jobs::job_start,
                library_count,
                library_list,
                crate::library_actions::library_next_up,
                crate::setup::model_import_pack,
                crate::passages::passages_act,
                crate::passages::passages_get,
                crate::passages::passages_undo,
                crate::speakers::speakers_change,
                crate::speakers::speakers_get,
                crate::speakers::speakers_guess,
                crate::speakers::speakers_guess_stop,
                crate::speakers::speakers_undo,
                crate::peaks::peaks_get,
                crate::sermon::project_find_recording::<$runtime>,
                crate::library_actions::project_remove::<$runtime>,
                crate::library_actions::project_restore::<$runtime>,
                crate::sermon::project_save_report,
                crate::sermon::project_view,
                report_problem,
                crate::setup::settings_choose_output,
                settings_get,
                settings_set::<$runtime>,
                crate::setup::setup_check,
                crate::setup::setup_status,
                crate::transcript::transcript_add_word,
                crate::transcript::transcript_close,
                crate::transcript::transcript_edit,
                crate::transcript::transcript_open,
                crate::transcript::transcript_readable,
                crate::transcript::transcript_redo,
                crate::transcript::transcript_refresh,
                crate::transcript::transcript_replace_all,
                crate::transcript::transcript_spelling,
                crate::transcript::transcript_suggest,
                crate::transcript::transcript_undo,
                crate::transcript::transcript_version_delete,
                crate::transcript::transcript_version_diff,
                crate::transcript::transcript_version_go_back,
                crate::transcript::transcript_version_restore,
                crate::transcript::transcript_version_save,
                crate::transcript::transcript_versions,
                crate::vocabulary::vocabulary_add_bible_names,
                crate::vocabulary::vocabulary_add_term,
                crate::vocabulary::vocabulary_apply,
                crate::vocabulary::vocabulary_export,
                crate::vocabulary::vocabulary_get,
                crate::vocabulary::vocabulary_import,
                crate::vocabulary::vocabulary_preview,
                crate::vocabulary::vocabulary_remove_correction,
                crate::vocabulary::vocabulary_remove_term,
                crate::vocabulary::vocabulary_set_correction,
                crate::vocabulary::vocabulary_set_options,
                crate::vocabulary::vocabulary_undo,
                crate::vocabulary::vocabulary_undo_import,
                crate::workspace::layout_get,
                crate::workspace::layout_set,
                crate::workspace::output_open_folder,
                crate::workspace::project_open_folder,
                crate::workspace::workspace_check_files,
                crate::workspace::workspace_open,
                crate::workspace::workspace_repair_files,
                crate::workspace::workspace_so_far,
            ])
            .events(tauri_specta::collect_events![
                AppFailed,
                crate::import::ImportDragging,
                crate::import::ImportOffered,
                crate::import::ImportProgress,
                crate::jobs::JobChanged,
                crate::jobs::JobFailed,
                crate::jobs::JobFinished,
                crate::jobs::JobProgress,
                LibraryChanged,
                SettingsChanged
            ])
    };
}

/// A Tauri runtime the app's commands and events are registered for: the real
/// web view, and the mock runtime in tests.
pub trait Bridged: Runtime {
    /// The app's commands and events for this runtime.
    fn bridge() -> tauri_specta::Builder<Self>;
}

impl Bridged for tauri::Wry {
    fn bridge() -> tauri_specta::Builder<Self> {
        bridge_builder!(tauri::Wry)
    }
}

#[cfg(test)]
impl Bridged for tauri::test::MockRuntime {
    fn bridge() -> tauri_specta::Builder<Self> {
        bridge_builder!(tauri::test::MockRuntime)
    }
}

/// Writes the TypeScript bindings for every command and event to `path`.
///
/// # Errors
///
/// Returns an error if a type cannot be expressed in TypeScript or the file cannot
/// be written.
pub fn export_bindings(path: &Path) -> Result<(), specta_typescript::Error> {
    tauri::Wry::bridge().export(Typescript::default().header(BINDINGS_HEADER), path)
}

/// The one counter every event's `sequence` comes from.
#[derive(Debug, Default)]
pub struct EventSequence(AtomicU32);

impl EventSequence {
    /// The number for a new event: one more than the last.
    pub fn next(&self) -> u32 {
        self.0.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
    }

    /// The number of the last event sent (0 before the first).
    pub fn current(&self) -> u32 {
        self.0.load(Ordering::SeqCst)
    }
}

/// The core hit a problem it did not expect. The interface shows the
/// recovery screen.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event,
)]
#[serde(rename_all = "camelCase")]
pub struct AppFailed {
    pub sequence: u32,
}

/// Something in the Library changed. Read the list and the counts again.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event,
)]
#[serde(rename_all = "camelCase")]
pub struct LibraryChanged {
    pub sequence: u32,
}

/// The settings changed, perhaps in another window.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event,
)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChanged {
    pub sequence: u32,
    pub settings: Settings,
}

/// Something went wrong in the interface. Only the kind of error and where
/// in the interface's code it happened are sent, never the words on screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceProblem {
    /// The error's name, such as `TypeError`.
    pub kind: String,
    /// The file and line in the interface's code, such as `app.js:12`.
    pub location: String,
}

/// One page of the Library list.
///
/// `filter` is the sidebar choice, `query` the words in the search box and
/// `sort` the order. Each word matches the start of a word in the title,
/// the details, the recording's file name or a line of the transcript; a
/// row found by its transcript carries that line. Pass the page's `next` as
/// `after` for the page after it.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be opened or read.
#[tauri::command]
#[specta::specta]
// Three of the arguments are app state Tauri passes in, not the interface.
#[allow(clippy::too_many_arguments)]
pub async fn library_list(
    library: State<'_, Library>,
    sequence: State<'_, EventSequence>,
    activity: State<'_, Activity>,
    filter: LibraryFilter,
    query: String,
    sort: LibrarySort,
    after: Option<LibraryCursor>,
    limit: u32,
) -> Result<LibraryPage, LibraryError> {
    let at = sequence.current();
    let live = activity.snapshot();
    library
        .read(move |reader| {
            let request = ListRequest {
                filter,
                search: &query,
                sort,
                after: after.as_ref(),
                limit,
                now_ms: library::now_ms(),
            };
            library::list(reader, &request, &live, at)
        })
        .await
}

/// How many sermons each sidebar filter holds.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be opened or read.
#[tauri::command]
#[specta::specta]
pub async fn library_count(
    library: State<'_, Library>,
    sequence: State<'_, EventSequence>,
) -> Result<LibraryCounts, LibraryError> {
    let at = sequence.current();
    library
        .read(move |reader| library::counts(reader, at))
        .await
}

/// The saved settings.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be opened or read.
#[tauri::command]
#[specta::specta]
pub async fn settings_get(library: State<'_, Library>) -> Result<Settings, LibraryError> {
    library
        .read(|reader| settings::read(reader).map_err(LibraryError::from))
        .await
}

/// Saves every setting, one row each, and tells every window. Recognition
/// settings apply from the next recording recognised.
///
/// # Errors
///
/// [`LibraryError`] for an output folder that is not a whole folder path,
/// or if the library cannot be opened or saved.
#[tauri::command]
#[specta::specta]
pub async fn settings_set<R: Runtime>(
    app: AppHandle<R>,
    library: State<'_, Library>,
    sequence: State<'_, EventSequence>,
    prefs: State<'_, SpeechPrefs>,
    settings: Settings,
) -> Result<Settings, LibraryError> {
    settings::check(&settings).map_err(|error| LibraryError::Unavailable {
        message: error.to_string(),
    })?;
    let changes = settings::changes(&settings);
    library
        .write(move |store| {
            store
                .apply(changes, Durability::Normal)
                .map_err(LibraryError::from)
        })
        .await?;
    tracing::info!("settings saved");
    prefs.set(settings.recognition);
    let event = SettingsChanged {
        sequence: sequence.next(),
        settings: settings.clone(),
    };
    if let Err(error) = event.emit(&app) {
        tracing::warn!(%error, "the settings change could not be sent");
    }
    Ok(settings)
}

/// The interface has drawn: show the window, and note how long it took.
#[tauri::command]
#[specta::specta]
pub fn app_ready<R: Runtime>(app: AppHandle<R>, startup: State<'_, Startup>, mark: ReadyMark) {
    startup.ready(&app, mark);
}

/// Logs a problem in the interface.
#[tauri::command]
#[specta::specta]
pub fn report_problem(problem: InterfaceProblem) {
    let kind = crate::logging::redact(&problem.kind, 40);
    let location = crate::logging::redact(&problem.location, 80);
    tracing::error!(%kind, %location, "the interface hit a problem");
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use tauri::Manager;

    use crate::import::Speed;
    use crate::settings::{
        Appearance, DeviceChoice, FileSettings, RecognitionSettings, TextSize, Theme,
    };
    use crate::tests::{app, invoke, window};

    use super::*;

    fn bindings_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/lib/bindings.ts")
    }

    fn page(value: serde_json::Value) -> LibraryPage {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn the_library_lists_a_thousand_projects_a_page_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        crate::testing::make_library(&dir.path().join("library.sqlite3"), 1_000).unwrap();
        let app = app(&dir);
        let main = window(&app, "main");

        // The first call opens the store; time it separately from a warm page.
        let started = Instant::now();
        let first = page(
            invoke(
                &main,
                "library_list",
                serde_json::json!({ "filter": "all", "query": "", "sort": "newest", "after": null, "limit": 100 }),
            )
            .unwrap(),
        );
        let cold = started.elapsed();
        assert_eq!(first.items.len(), 100);
        assert!(first.next.is_some());

        let started = Instant::now();
        let again = page(
            invoke(
                &main,
                "library_list",
                serde_json::json!({ "filter": "all", "query": "", "sort": "newest", "after": null, "limit": 100 }),
            )
            .unwrap(),
        );
        let warm = started.elapsed();
        assert_eq!(again.items, first.items);
        println!("first page: {cold:?} opening the store, {warm:?} once open");
        assert!(warm < Duration::from_millis(50), "first page took {warm:?}");

        // Walk every page: each project once, newest first.
        let mut seen = first.items.clone();
        let mut next = first.next;
        while let Some(after) = next {
            let p = page(
                invoke(
                    &main,
                    "library_list",
                    serde_json::json!({ "filter": "all", "query": "", "sort": "newest", "after": after, "limit": 500 }),
                )
                .unwrap(),
            );
            seen.extend(p.items);
            next = p.next;
        }
        assert_eq!(seen.len(), 1_000);
        let mut ids: Vec<_> = seen.iter().map(|i| i.id.clone()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 1_000);

        let counts: LibraryCounts =
            serde_json::from_value(invoke(&main, "library_count", serde_json::json!({})).unwrap())
                .unwrap();
        assert_eq!(counts.all, 1_000);
        assert!(counts.needs_you > 0 && counts.working > 0);
        assert!(counts.needs_you + counts.working + counts.published <= 1_000);

        // A filter gives exactly the rows it counts, across pages.
        let mut published = 0;
        let mut after = serde_json::Value::Null;
        loop {
            let p = page(
                invoke(
                    &main,
                    "library_list",
                    serde_json::json!({ "filter": "published", "query": "", "sort": "newest", "after": after, "limit": 37 }),
                )
                .unwrap(),
            );
            assert!(p.items.iter().all(|i| i.status == "Published"));
            published += p.items.len();
            match p.next {
                Some(n) => after = serde_json::to_value(n).unwrap(),
                None => break,
            }
        }
        assert_eq!(published as u32, counts.published);
        assert!(published > 0);
    }

    #[test]
    fn a_search_is_fast_and_finds_by_word_start() {
        let dir = tempfile::tempdir().unwrap();
        crate::testing::make_library(&dir.path().join("library.sqlite3"), 1_000).unwrap();
        let app = app(&dir);
        let main = window(&app, "main");
        let list = |query: &str| {
            page(
                invoke(
                    &main,
                    "library_list",
                    serde_json::json!({ "filter": "all", "query": query, "sort": "newest", "after": null, "limit": 100 }),
                )
                .unwrap(),
            )
        };
        let _ = list("");
        let started = Instant::now();
        let found = list("gra");
        let took = started.elapsed();
        assert!(!found.items.is_empty());
        assert!(
            found
                .items
                .iter()
                .all(|i| i.title.to_lowercase().contains("gra")
                    || i.details.to_lowercase().contains("gra"))
        );
        println!("search: {took:?}");
        assert!(took < Duration::from_millis(30), "search took {took:?}");
        assert!(list("zzzz-no-such-word").items.is_empty());
    }

    #[test]
    fn settings_are_saved_and_announced() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(&dir);
        let main = window(&app, "main");
        let (sender, heard) = mpsc::channel();
        SettingsChanged::listen(&app, move |event| {
            sender.send(event.payload).unwrap();
        });

        let saved: Settings =
            serde_json::from_value(invoke(&main, "settings_get", serde_json::json!({})).unwrap())
                .unwrap();
        assert_eq!(saved, Settings::default());

        let wanted = Settings {
            appearance: Appearance {
                theme: Theme::Dark,
                text_size: TextSize::ExtraLarge,
                higher_contrast: true,
                reduced_motion: true,
            },
            recognition: RecognitionSettings {
                speed: Speed::MostAccurate,
                device: DeviceChoice::Processor,
                threads: 2,
            },
            files: FileSettings {
                output_folder: dir.path().join("sermons").to_string_lossy().into_owned(),
            },
        };
        let reply = invoke(
            &main,
            "settings_set",
            serde_json::json!({ "settings": wanted }),
        )
        .unwrap();
        assert_eq!(serde_json::from_value::<Settings>(reply).unwrap(), wanted);
        // The speech engine follows at once.
        assert_eq!(app.state::<SpeechPrefs>().get(), wanted.recognition);
        let first = heard.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first.settings, wanted);

        invoke(
            &main,
            "settings_set",
            serde_json::json!({ "settings": Settings::default() }),
        )
        .unwrap();
        let second = heard.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(second.sequence > first.sequence, "sequences must rise");

        invoke(
            &main,
            "settings_set",
            serde_json::json!({ "settings": wanted }),
        )
        .unwrap();
        drop(main);
        drop(app);

        // Saved in the store, under the keys and values 1.1.1 uses.
        let store = ss_store::Store::open(&dir.path().join("library.sqlite3")).unwrap();
        let reader = store.reader().unwrap();
        assert_eq!(
            reader.setting("theme").unwrap().unwrap().as_str(),
            Some("dark")
        );
        assert_eq!(
            reader.setting("font_size_pt").unwrap().unwrap().as_i64(),
            Some(14)
        );
        assert_eq!(
            reader.setting("beam_size").unwrap().unwrap().as_i64(),
            Some(8)
        );
        assert_eq!(
            reader.setting("cpu_threads").unwrap().unwrap().as_i64(),
            Some(2)
        );
        assert_eq!(
            reader.setting("speech_device").unwrap().unwrap().as_str(),
            Some("cpu")
        );
        assert_eq!(
            reader.setting("output_dir").unwrap().unwrap().as_str(),
            Some(wanted.files.output_folder.as_str())
        );
        assert_eq!(settings::read(&reader).unwrap(), wanted);
    }

    #[test]
    fn a_bad_setting_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(&dir);
        let main = window(&app, "main");
        let error = invoke(
            &main,
            "settings_set",
            serde_json::json!({ "settings": { "appearance": { "theme": "purple" } } }),
        )
        .unwrap_err();
        assert!(error.is_string(), "{error}");
        // A folder that is not a whole path is refused, and nothing is saved.
        let mut half = Settings::default();
        half.files.output_folder = "sermons".into();
        half.recognition.threads = 3;
        let error = invoke(
            &main,
            "settings_set",
            serde_json::json!({ "settings": half }),
        )
        .unwrap_err();
        let error: LibraryError = serde_json::from_value(error).unwrap();
        assert!(
            matches!(error, LibraryError::Unavailable { .. }),
            "{error:?}"
        );
        let saved: Settings =
            serde_json::from_value(invoke(&main, "settings_get", serde_json::json!({})).unwrap())
                .unwrap();
        assert_eq!(saved, Settings::default());
    }

    #[test]
    fn a_library_in_use_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite3");
        let _held = library::LibraryLock::acquire(&path).unwrap();
        let app = app(&dir);
        let main = window(&app, "main");
        let error = invoke(
            &main,
            "library_list",
            serde_json::json!({ "filter": "all", "query": "", "sort": "newest", "after": null, "limit": 10 }),
        )
        .unwrap_err();
        let error: LibraryError = serde_json::from_value(error).unwrap();
        assert_eq!(error, LibraryError::InUse);
    }

    #[test]
    fn commands_are_refused_outside_the_main_window() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(&dir);
        let other = window(&app, "other");
        let error = invoke(&other, "library_count", serde_json::json!({})).unwrap_err();
        assert!(
            error
                .as_str()
                .is_some_and(|text| text.contains("not allowed")),
            "expected an access refusal, got {error}"
        );
    }

    #[test]
    fn interface_problems_are_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(&dir);
        let main = window(&app, "main");
        invoke(
            &main,
            "report_problem",
            serde_json::json!({ "problem": { "kind": "TypeError", "location": "app.js:12" } }),
        )
        .unwrap();
    }

    /// The command lists in `build.rs`, here and in the capability file agree,
    /// and the capability grants nothing else.
    #[test]
    fn every_command_is_declared_and_granted() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let build = std::fs::read_to_string(root.join("build.rs")).unwrap();
        let capability: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(root.join("capabilities/main-window.json")).unwrap(),
        )
        .unwrap();
        let mut granted: Vec<String> = capability["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap().to_owned())
            .collect();
        granted.sort();
        let mut expected: Vec<String> = COMMANDS
            .iter()
            .map(|c| format!("allow-{}", c.replace('_', "-")))
            .chain([
                "core:event:allow-listen".into(),
                "core:event:allow-unlisten".into(),
            ])
            .collect();
        expected.sort();
        assert_eq!(granted, expected);
        for command in COMMANDS {
            assert!(
                build.contains(&format!("\"{command}\"")),
                "{command} missing from build.rs"
            );
        }
    }

    /// Regenerates `ui/src/lib/bindings.ts`. CI runs this and then fails if the
    /// committed file differs, so the bindings never fall behind the Rust types.
    #[test]
    fn bindings_are_generated() {
        let path = bindings_path();
        export_bindings(&path).unwrap();
        let bindings = std::fs::read_to_string(&path).unwrap();
        for needle in [
            "libraryList: (",
            "libraryCount: (",
            "settingsGet: (",
            "settingsSet: (",
            "appReady: (",
            "libraryChanged",
            "settingsChanged",
            "appFailed",
            "export type LibraryItem",
            "libraryNextUp: (",
            "projectRemove: (",
            "projectRestore: (",
            "export type LibraryLine",
            "export type LibrarySort",
            "importChoose: (",
            "importCheck: (",
            "importStart: (",
            "importOffered",
            "importProgress",
            "export type ImportBatch",
            "jobStart: (",
            "jobPause: (",
            "jobResume: (",
            "jobCancel: (",
            "jobList: (",
            "jobChanged",
            "jobProgress",
            "jobFinished",
            "jobFailed",
            "export type JobList",
            "settingsChooseOutput: (",
            "setupStatus: (",
            "setupCheck: (",
            "modelImportPack: (",
            "projectView: (",
            "projectFindRecording: (",
            "projectSaveReport: (",
            "detailsGet: (",
            "detailsSet: (",
            "export type SetupStatus",
            "export type SermonView",
            "export type SermonDetails",
            "workspaceOpen: (",
            "workspaceCheckFiles: (",
            "workspaceRepairFiles: (",
            "workspaceSoFar: (",
            "projectOpenFolder: (",
            "outputOpenFolder: (",
            "layoutGet: (",
            "layoutSet: (",
            "export type WorkspaceView",
            "export type FileCheck",
            "vocabularyGet: (",
            "vocabularyApply: (",
            "export type VocabularyView",
        ] {
            assert!(bindings.contains(needle), "{needle} missing:\n{bindings}");
        }
    }
}
