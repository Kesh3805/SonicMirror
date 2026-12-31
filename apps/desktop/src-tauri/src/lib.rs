//! Desktop adapter: native IPC commands, events, capabilities and lifecycle.
//!
//! Commands expose narrow application operations, never generic native access.

mod commands;
mod ingest;
mod playback;

use std::sync::Arc;

use sonic_playback::{DeviceOutput, Player};
use sonic_runtime::{Ingest, LibraryService};
use tauri::{Emitter, Manager, RunEvent};

/// Build and run the Tauri application.
///
/// # Panics
///
/// Panics if the Tauri runtime fails to start.
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_local_data_dir()?;
            let library: commands::Library = Arc::new(LibraryService::open(&data_dir)?);
            app.manage(Arc::clone(&library));
            let handle = app.handle().clone();
            let ingest = Ingest::start(library, move |activity| {
                let _ = handle.emit(ingest::ACTIVITY_EVENT, activity);
            })?;
            app.manage(ingest);
            let handle = app.handle().clone();
            let player = Player::spawn(DeviceOutput::default, move |state| {
                // Nobody listening (e.g. during shutdown) is not an error.
                let _ = handle.emit(playback::STATE_EVENT, state);
            })?;
            app.manage(player);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            ingest::library_import_folder,
            ingest::library_import_files,
            ingest::library_get_activity,
            ingest::analysis_set_paused,
            ingest::analysis_cancel,
            ingest::analysis_retry,
            commands::library_list_tracks,
            commands::library_get_track,
            commands::analysis_get_features,
            commands::analysis_get_waveform,
            commands::analysis_get_spectrogram,
            commands::analysis_decompose,
            commands::analysis_get_lanes,
            commands::analysis_get_rhythm,
            commands::analysis_get_similarity_map,
            commands::analysis_get_preview,
            commands::texture_search,
            commands::atlas_get_snapshot,
            commands::atlas_refresh,
            commands::atlas_get_neighbors,
            commands::comparison_get,
            commands::collections_list,
            commands::collections_get,
            commands::collections_get_tracks,
            commands::collections_create,
            commands::collections_rename,
            commands::collections_delete,
            commands::collections_add_tracks,
            commands::collections_remove_tracks,
            playback::comparison_align,
            playback::comparison_match_levels,
            playback::playback_load,
            playback::playback_load_pair,
            playback::playback_control,
            playback::playback_get_state,
        ])
        .build(tauri::generate_context!())
        .expect("error while starting SonicMirror")
        .run(|app, event| {
            // Managed state is not dropped on exit; stop the workers so their
            // jobs go back in the queue.
            if let RunEvent::Exit = event
                && let Some(ingest) = app.try_state::<Ingest>()
            {
                ingest.shutdown();
            }
        });
}
