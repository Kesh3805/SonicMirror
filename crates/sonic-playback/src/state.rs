//! What the rest of the application sees of playback.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sonic_core::media::MediaError;

/// A catalogued recording to play. The path never leaves the native side.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
    pub duration_ms: Option<u64>,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackSummary {
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
}

/// A stretch of a track, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassageMs {
    pub start_ms: f64,
    pub end_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// No track is loaded.
    Idle,
    /// Playback was requested but nothing has been heard yet.
    Loading,
    Playing,
    Paused,
    /// Played to the end of the track or passage.
    Ended,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorInfo {
    pub code: &'static str,
    pub message: String,
    pub recoverable: bool,
}

/// Authoritative playback state (SAD §49). `revision` changes whenever
/// anything but the position moving on does, so the interface knows when to
/// drop an interpolated position.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackState {
    pub revision: u64,
    pub status: Status,
    pub track: Option<TrackSummary>,
    pub position_ms: f64,
    pub duration_ms: Option<u64>,
    pub passage: Option<PassageMs>,
    pub looping: bool,
    /// Slider position, 0 to 1.
    pub volume: f32,
    /// Times decoded audio ran out, since the output opened.
    pub underruns: u64,
    pub error: Option<ErrorInfo>,
}

#[derive(Debug, thiserror::Error)]
pub enum PlaybackError {
    #[error("no audio output device was found")]
    NoDevice,
    #[error("the audio output could not be opened")]
    Device,
    #[error("the audio output was disconnected; press play to use the current one")]
    DeviceLost,
    #[error(transparent)]
    Media(#[from] MediaError),
}

impl PlaybackError {
    /// Stable code for the IPC error contract.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoDevice => "playback.no_device",
            Self::Device => "playback.device",
            Self::DeviceLost => "playback.device_lost",
            Self::Media(e) => e.code(),
        }
    }

    pub(crate) fn info(&self) -> ErrorInfo {
        ErrorInfo {
            code: self.code(),
            message: self.to_string(),
            recoverable: !matches!(
                self,
                Self::Media(
                    MediaError::Unsupported(_)
                        | MediaError::NoAudioTrack
                        | MediaError::MissingParameter(_)
                )
            ),
        }
    }
}
