//! Import and analysis-queue commands. Folders and files are chosen in the
//! operating system's own dialog; the webview never supplies a path.

use sonic_runtime::{AUDIO_EXTENSIONS, Activity, Ingest};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

use crate::commands::{CommandResult, blocking};

/// Carries an [`Activity`], at most four times a second while work is done.
pub const ACTIVITY_EVENT: &str = "library:activity";

/// Choose a folder and import it in the background. Returns false when the
/// dialog is dismissed.
#[tauri::command]
pub async fn library_import_folder(app: AppHandle) -> CommandResult<bool> {
    blocking(move || {
        let picked = app
            .dialog()
            .file()
            .set_title("Import a folder")
            .blocking_pick_folder()
            .and_then(|p| p.into_path().ok());
        let Some(folder) = picked else {
            return Ok(false);
        };
        app.state::<Ingest>().add_folder(&folder)?;
        Ok(true)
    })
    .await
}

/// Choose audio files and import them in the background. Returns false when
/// the dialog is dismissed.
#[tauri::command]
pub async fn library_import_files(app: AppHandle) -> CommandResult<bool> {
    blocking(move || {
        let picked = app
            .dialog()
            .file()
            .set_title("Import files")
            .add_filter("Audio", AUDIO_EXTENSIONS)
            .blocking_pick_files();
        let Some(files) = picked else {
            return Ok(false);
        };
        let paths = files.into_iter().filter_map(|p| p.into_path().ok());
        app.state::<Ingest>().add_files(paths.collect());
        Ok(true)
    })
    .await
}

#[tauri::command]
pub async fn library_get_activity(app: AppHandle) -> CommandResult<Activity> {
    blocking(move || app.state::<Ingest>().activity()).await
}

#[tauri::command]
pub async fn analysis_set_paused(app: AppHandle, paused: bool) -> CommandResult<()> {
    blocking(move || app.state::<Ingest>().set_paused(paused)).await
}

/// Stop the current scan and drop waiting analysis; found tracks stay.
#[tauri::command]
pub async fn analysis_cancel(app: AppHandle) -> CommandResult<()> {
    blocking(move || app.state::<Ingest>().cancel()).await
}

/// Queue failed and cancelled tracks again.
#[tauri::command]
pub async fn analysis_retry(app: AppHandle) -> CommandResult<()> {
    blocking(move || app.state::<Ingest>().retry()).await
}
