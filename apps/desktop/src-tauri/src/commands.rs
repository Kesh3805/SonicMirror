//! Typed IPC commands (SAD §29). Each command is a narrow application
//! operation; none exposes generic filesystem or database access.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde::Serialize;
use sonic_catalog::{CollectionSummary, MembershipChange, StoredAnalysis, TrackRecord};
use sonic_runtime::{
    AtlasNeighbour, AtlasSnapshot, LibraryService, RuntimeError, SpectrogramView, TrackComparison,
    WaveformView,
};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

/// Extensions offered in the import dialog. Content is still probed; the
/// extension never decides the format.
const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "wave", "ogg", "oga", "m4a", "mp4", "aif", "aiff",
];

pub type Library = Arc<LibraryService>;

/// IPC error contract. Messages never contain file paths or tag contents.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplicationError {
    pub code: String,
    pub message: String,
    pub recoverable: bool,
}

impl From<RuntimeError> for ApplicationError {
    fn from(e: RuntimeError) -> Self {
        Self {
            code: e.code().to_owned(),
            message: e.to_string(),
            recoverable: e.recoverable(),
        }
    }
}

impl From<tauri::Error> for ApplicationError {
    fn from(_: tauri::Error) -> Self {
        Self {
            code: "application.internal".into(),
            message: "an internal error occurred".into(),
            recoverable: true,
        }
    }
}

pub(crate) type CommandResult<T> = Result<T, ApplicationError>;

/// Versions shown in Settings › About (SET-003).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub app: &'static str,
    pub engine: &'static str,
    pub feature_schema: &'static str,
}

#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo {
        app: env!("CARGO_PKG_VERSION"),
        engine: sonic_core::analysis::ENGINE_VERSION,
        feature_schema: sonic_core::analysis::FEATURE_SCHEMA_VERSION,
    }
}

/// Outcome of importing one file.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportOutcome {
    /// File name only, never the full path.
    pub file_name: String,
    pub track_id: Option<String>,
    pub error: Option<ApplicationError>,
}

/// Open the native file picker and import the chosen files. Paths come from
/// the operating-system dialog, never from the webview. Returns an empty list
/// when the user cancels.
#[tauri::command]
pub async fn library_import_files(
    app: AppHandle,
    library: State<'_, Library>,
) -> CommandResult<Vec<ImportOutcome>> {
    let library = Arc::clone(&library);
    tauri::async_runtime::spawn_blocking(move || {
        let Some(picked) = app
            .dialog()
            .file()
            .set_title("Import music")
            .add_filter("Audio", AUDIO_EXTENSIONS)
            .blocking_pick_files()
        else {
            return Vec::new();
        };
        let cancelled = AtomicBool::new(false);
        picked
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .map(|path| {
                let file_name = path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                match library.import_and_analyze(&path, &cancelled) {
                    Ok(id) => ImportOutcome {
                        file_name,
                        track_id: Some(id),
                        error: None,
                    },
                    Err(e) => ImportOutcome {
                        file_name,
                        track_id: None,
                        error: Some(e.into()),
                    },
                }
            })
            .collect()
    })
    .await
    .map_err(ApplicationError::from)
}

#[tauri::command]
pub async fn library_list_tracks(library: State<'_, Library>) -> CommandResult<Vec<TrackRecord>> {
    let library = Arc::clone(&library);
    blocking(move || library.tracks()).await
}

#[tauri::command]
pub async fn library_get_track(
    library: State<'_, Library>,
    track_id: String,
) -> CommandResult<TrackRecord> {
    let library = Arc::clone(&library);
    blocking(move || library.track(&track_id)).await
}

#[tauri::command]
pub async fn analysis_get_features(
    library: State<'_, Library>,
    track_id: String,
) -> CommandResult<Option<StoredAnalysis>> {
    let library = Arc::clone(&library);
    blocking(move || library.analysis(&track_id)).await
}

#[tauri::command]
pub async fn analysis_get_waveform(
    library: State<'_, Library>,
    track_id: String,
    target_buckets: usize,
) -> CommandResult<WaveformView> {
    let library = Arc::clone(&library);
    blocking(move || library.waveform(&track_id, target_buckets)).await
}

#[tauri::command]
pub async fn analysis_get_spectrogram(
    library: State<'_, Library>,
    track_id: String,
    columns: usize,
    bands: usize,
) -> CommandResult<SpectrogramView> {
    let library = Arc::clone(&library);
    blocking(move || library.spectrogram(&track_id, columns, bands)).await
}

#[tauri::command]
pub async fn atlas_get_snapshot(library: State<'_, Library>) -> CommandResult<AtlasSnapshot> {
    let library = Arc::clone(&library);
    blocking(move || library.atlas()).await
}

/// Recompute the map from current measurements and save it as the new snapshot.
#[tauri::command]
pub async fn atlas_refresh(library: State<'_, Library>) -> CommandResult<AtlasSnapshot> {
    let library = Arc::clone(&library);
    blocking(move || library.refresh_atlas()).await
}

#[tauri::command]
pub async fn atlas_get_neighbors(
    library: State<'_, Library>,
    track_id: String,
    k: usize,
) -> CommandResult<Vec<AtlasNeighbour>> {
    let library = Arc::clone(&library);
    blocking(move || library.atlas_neighbours(&track_id, k)).await
}

/// Two tracks side by side (SAD §46).
#[tauri::command]
pub async fn comparison_get(
    library: State<'_, Library>,
    left_track_id: String,
    right_track_id: String,
) -> CommandResult<TrackComparison> {
    let library = Arc::clone(&library);
    blocking(move || library.compare(&left_track_id, &right_track_id)).await
}

#[tauri::command]
pub async fn collections_list(
    library: State<'_, Library>,
) -> CommandResult<Vec<CollectionSummary>> {
    let library = Arc::clone(&library);
    blocking(move || library.collections()).await
}

#[tauri::command]
pub async fn collections_get(
    library: State<'_, Library>,
    collection_id: String,
) -> CommandResult<CollectionSummary> {
    let library = Arc::clone(&library);
    blocking(move || library.collection(&collection_id)).await
}

#[tauri::command]
pub async fn collections_get_tracks(
    library: State<'_, Library>,
    collection_id: String,
) -> CommandResult<Vec<TrackRecord>> {
    let library = Arc::clone(&library);
    blocking(move || library.collection_tracks(&collection_id)).await
}

#[tauri::command]
pub async fn collections_create(
    library: State<'_, Library>,
    name: String,
    track_ids: Vec<String>,
) -> CommandResult<CollectionSummary> {
    let library = Arc::clone(&library);
    blocking(move || library.create_collection(&name, &track_ids)).await
}

#[tauri::command]
pub async fn collections_rename(
    library: State<'_, Library>,
    collection_id: String,
    name: String,
) -> CommandResult<CollectionSummary> {
    let library = Arc::clone(&library);
    blocking(move || library.rename_collection(&collection_id, &name)).await
}

/// Removes the collection only; tracks and source files are untouched.
#[tauri::command]
pub async fn collections_delete(
    library: State<'_, Library>,
    collection_id: String,
) -> CommandResult<()> {
    let library = Arc::clone(&library);
    blocking(move || library.delete_collection(&collection_id)).await
}

#[tauri::command]
pub async fn collections_add_tracks(
    library: State<'_, Library>,
    collection_id: String,
    track_ids: Vec<String>,
) -> CommandResult<MembershipChange> {
    let library = Arc::clone(&library);
    blocking(move || library.add_to_collection(&collection_id, &track_ids)).await
}

#[tauri::command]
pub async fn collections_remove_tracks(
    library: State<'_, Library>,
    collection_id: String,
    track_ids: Vec<String>,
) -> CommandResult<MembershipChange> {
    let library = Arc::clone(&library);
    blocking(move || library.remove_from_collection(&collection_id, &track_ids)).await
}

/// Run catalog work off the IPC thread so the interface never blocks on disk.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, RuntimeError> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(ApplicationError::from)?
        .map_err(ApplicationError::from)
}
