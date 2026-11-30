//! Compiles the app's permission manifest and Windows resources.
//!
//! Every command the interface can call must be listed in `COMMANDS`. Tauri then
//! generates an `allow-<command>` permission for it, and a command is refused unless
//! a capability file in `capabilities/` grants that permission.

const COMMANDS: &[&str] = &[
    "app_ready",
    "boundaries_open",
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
    "workspace_check_files",
    "workspace_open",
    "workspace_repair_files",
    "workspace_so_far",
];

fn main() {
    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS));
    if let Err(error) = tauri_build::try_build(attributes) {
        // A build script reports failure by panicking; there is no caller to return to.
        panic!("tauri build step failed: {error:#}");
    }
}
