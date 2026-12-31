//! Playback commands (SAD §48). The webview names catalogued tracks; paths are
//! resolved here and never come from, or go to, the interface.

use std::sync::Arc;

use sonic_catalog::TrackRecord;
use sonic_playback::{Command, Control, PairOptions, PassageMs, PlaybackState, Player, Track};
use sonic_runtime::{LevelMatch, SignalComparison, Stretch};
use tauri::State;

use crate::commands::{CommandResult, Library, blocking};

/// Carries a [`PlaybackState`]: on every change, and four times a second while
/// playing.
pub const STATE_EVENT: &str = "playback:state";

fn playable(track: TrackRecord) -> Track {
    Track {
        id: track.id,
        title: track.title,
        artist: track.artist,
        duration_ms: track.duration_ms,
        path: track.path,
    }
}

/// Play a catalogued track, optionally from a position or within a passage.
#[tauri::command]
pub async fn playback_load(
    library: State<'_, Library>,
    player: State<'_, Player>,
    track_id: String,
    position_ms: Option<f64>,
    passage: Option<PassageMs>,
    looping: Option<bool>,
) -> CommandResult<()> {
    let library = Arc::clone(&library);
    let track = blocking(move || library.track(&track_id)).await?;
    player.send(Command::Load {
        track: playable(track),
        position_ms: position_ms.unwrap_or(0.0),
        passage,
        looping: looping.unwrap_or(false),
    });
    Ok(())
}

/// Play two tracks on one timeline, switching between them with
/// [`Control::Switch`].
#[tauri::command]
pub async fn playback_load_pair(
    library: State<'_, Library>,
    player: State<'_, Player>,
    left_track_id: String,
    right_track_id: String,
    options: PairOptions,
) -> CommandResult<()> {
    let library = Arc::clone(&library);
    let (a, b) = blocking(move || {
        Ok((
            library.track(&left_track_id)?,
            library.track(&right_track_id)?,
        ))
    })
    .await?;
    player.send(options.load(playable(a), playable(b)));
    Ok(())
}

/// Measure two tracks over the same stretch and find the gains that make them
/// equally loud. Decodes that stretch, so it can take a moment.
#[tauri::command]
pub async fn comparison_match_levels(
    library: State<'_, Library>,
    left_track_id: String,
    right_track_id: String,
    passage: Option<Stretch>,
    offset_ms: Option<f64>,
) -> CommandResult<LevelMatch> {
    let library = Arc::clone(&library);
    blocking(move || {
        library.match_levels(
            &left_track_id,
            &right_track_id,
            passage,
            offset_ms.unwrap_or(0.0),
        )
    })
    .await
}

/// Line two tracks up over a passage and compare them sample by sample where
/// that is justified. Takes seconds.
#[tauri::command]
pub async fn comparison_align(
    library: State<'_, Library>,
    left_track_id: String,
    right_track_id: String,
    passage: Option<Stretch>,
    allow_drift: bool,
) -> CommandResult<SignalComparison> {
    let library = Arc::clone(&library);
    blocking(move || library.compare_signals(&left_track_id, &right_track_id, passage, allow_drift))
        .await
}

#[allow(clippy::needless_pass_by_value)] // Tauri injects state by value
#[tauri::command]
pub fn playback_control(player: State<'_, Player>, control: Control) {
    player.send(control.into());
}

#[allow(clippy::needless_pass_by_value)] // Tauri injects state by value
#[tauri::command]
pub fn playback_get_state(player: State<'_, Player>) -> PlaybackState {
    player.state()
}
