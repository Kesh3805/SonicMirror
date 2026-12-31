//! What the rest of the application sees of playback.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sonic_core::media::MediaError;

use crate::monitor::Band;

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

/// Two recordings locked to one timeline, of which one is heard at a time.
#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    pub a: Track,
    pub b: Track,
    /// B's position when A is at 0. The timeline is A's.
    pub offset_ms: f64,
    /// Fixed gain of each recording, in decibels.
    pub gains_db: [f64; 2],
    /// The gains make both equally loud.
    pub matched: bool,
    /// Hide which recording is heard until it is revealed. `Some(true)` calls
    /// B the first one, `Some(false)` A.
    pub blind: Option<bool>,
    /// What `blind` was, once revealed.
    pub revealed: Option<bool>,
    /// Start with B (in a blind pair: with the second one).
    pub second: bool,
}

/// What a listener may know of a [`Pair`]. In a blind pair this is all there
/// is: the state then names no track, and says nothing that differs between
/// the two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairState {
    pub side: Side,
    pub matched: bool,
    pub blind: bool,
    /// Which recording was the first one, after a reveal.
    pub first: Option<Side>,
    /// A and B; absent while blind.
    pub track_ids: Option<[String; 2]>,
}

/// The recording being heard: by name, or in a blind pair by number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    A,
    B,
    First,
    Second,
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
    /// The recording being heard; absent in a blind pair.
    pub track: Option<TrackSummary>,
    pub pair: Option<PairState>,
    pub position_ms: f64,
    pub duration_ms: Option<u64>,
    pub passage: Option<PassageMs>,
    pub looping: bool,
    /// Slider position, 0 to 1.
    pub volume: f32,
    /// The frequency band that is heard; stays until it is reset.
    pub band: Band,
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
