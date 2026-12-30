//! Playback commands (SAD §48). The webview names catalogued tracks; paths are
//! resolved here and never come from, or go to, the interface.

use std::sync::Arc;

use sonic_playback::{Command, Control, PassageMs, PlaybackState, Player, Track};
use tauri::State;

use crate::commands::{CommandResult, Library, blocking};

/// Carries a [`PlaybackState`]: on every change, and four times a second while
/// playing.
pub const STATE_EVENT: &str = "playback:state";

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
        track: Track {
            id: track.id,
            title: track.title,
            artist: track.artist,
            duration_ms: track.duration_ms,
            path: track.path,
        },
        position_ms: position_ms.unwrap_or(0.0),
        passage,
        looping: looping.unwrap_or(false),
    });
    Ok(())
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
