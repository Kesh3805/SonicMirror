//! Read-only inspection of audio files.

use std::fs::{self, File};
use std::path::Path;
use std::time::UNIX_EPOCH;

use sonic_catalog::ScannedFile;
use sonic_core::analysis::AnalysisError;
use sonic_core::media::DecodedStream;
use sonic_core::media::metadata::read_metadata;

use crate::library::{Result, RuntimeError};

/// Extensions worth opening. Content is still probed; the extension never
/// decides the format.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "wave", "ogg", "oga", "m4a", "mp4", "aif", "aiff",
];

/// Size and modification time in milliseconds.
pub(crate) fn stamp(path: &Path) -> Result<(u64, Option<i64>)> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(RuntimeError::NotAFile);
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok());
    Ok((meta.len(), modified))
}

/// Open a file for decoding, using its extension as a hint.
pub(crate) fn open_stream(path: &Path) -> Result<DecodedStream> {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    Ok(
        DecodedStream::open(Box::new(File::open(path)?), extension.as_deref())
            .map_err(AnalysisError::from)?,
    )
}

/// Read a file's tags and header. `path` must be canonical.
pub(crate) fn inspect(path: &Path) -> Result<ScannedFile> {
    // The catalog stores paths as text, so one that is not text could never
    // be opened again.
    if path.to_str().is_none() {
        return Err(RuntimeError::UnsupportedName);
    }
    let (size_bytes, modified_at_ms) = stamp(path)?;
    let stream = open_stream(path)?;
    let p = stream.properties();
    Ok(ScannedFile {
        path: path.to_owned(),
        size_bytes,
        modified_at_ms,
        metadata: read_metadata(File::open(path)?),
        duration_ms: p
            .declared_frames
            .and_then(|f| f.checked_mul(1000))
            .map(|f| f / u64::from(p.sample_rate.max(1))),
        sample_rate_hz: Some(p.sample_rate),
        channel_count: Some(p.channels),
        codec: Some(p.codec.clone()),
    })
}
