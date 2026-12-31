//! Typed IPC commands (SAD §29). Each command is a narrow application
//! operation; none exposes generic filesystem or database access.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde::Serialize;
use sonic_catalog::{
    CollectionSummary, MembershipChange, StoredAnalysis, StoredScout, TrackRecord,
};
use sonic_runtime::{
    AtlasNeighbour, AtlasSnapshot, DecompositionView, LanesView, LibraryService, RhythmView,
    RuntimeError, SimilarityMap, SpectrogramView, Stretch, TextureSearch, TrackComparison,
    WaveformView,
};
use tauri::State;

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

/// Harmonic, percussive and residual views of a track, computed now.
#[tauri::command]
pub async fn analysis_decompose(
    library: State<'_, Library>,
    track_id: String,
    buckets: usize,
    columns: usize,
    bands: usize,
) -> CommandResult<DecompositionView> {
    let library = Arc::clone(&library);
    let never = AtomicBool::new(false);
    blocking(move || library.decompose(&track_id, buckets, columns, bands, &never)).await
}

/// What happens within a track: changes, repeats, keys and onsets.
#[tauri::command]
pub async fn analysis_get_lanes(
    library: State<'_, Library>,
    track_id: String,
    columns: usize,
) -> CommandResult<LanesView> {
    let library = Arc::clone(&library);
    blocking(move || library.lanes(&track_id, columns)).await
}

/// The rhythm of a track or a passage of it, which may be marked as one cycle.
#[tauri::command]
pub async fn analysis_get_rhythm(
    library: State<'_, Library>,
    track_id: String,
    passage: Option<Stretch>,
    one_cycle: bool,
) -> CommandResult<RhythmView> {
    let library = Arc::clone(&library);
    blocking(move || library.rhythm(&track_id, passage, one_cycle)).await
}

/// How alike every two moments of a track are.
#[tauri::command]
pub async fn analysis_get_similarity_map(
    library: State<'_, Library>,
    track_id: String,
    size: usize,
) -> CommandResult<SimilarityMap> {
    let library = Arc::clone(&library);
    blocking(move || library.similarity_map(&track_id, size)).await
}

/// The quick first pass of a track that has not been analyzed yet.
#[tauri::command]
pub async fn analysis_get_preview(
    library: State<'_, Library>,
    track_id: String,
) -> CommandResult<Option<StoredScout>> {
    let library = Arc::clone(&library);
    blocking(move || library.preview(&track_id)).await
}

/// Tracks closest in texture, among all heard so far.
#[tauri::command]
pub async fn texture_search(
    library: State<'_, Library>,
    track_id: String,
    k: usize,
) -> CommandResult<TextureSearch> {
    let library = Arc::clone(&library);
    blocking(move || library.texture_search(&track_id, k)).await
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
