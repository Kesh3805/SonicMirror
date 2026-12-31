//! Track repository.

use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, Row};
use serde::Serialize;

use crate::{Catalog, CatalogError, Result};

/// A catalog track as exposed to the application.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackRecord {
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub disc_number: Option<u32>,
    pub track_number: Option<u32>,
    pub genre: Option<String>,
    pub release_year: Option<u32>,
    pub duration_ms: Option<u64>,
    pub sample_rate_hz: Option<u32>,
    pub channel_count: Option<u16>,
    pub codec: Option<String>,
    pub availability: String,
    #[serde(skip)]
    pub path: PathBuf,
    #[serde(skip)]
    pub content_hash: Option<String>,
    pub created_at_ms: i64,
    /// `none`, `queued`, `running`, `failed`, `cancelled` or `ready`.
    pub analysis_state: String,
    /// Why the last analysis failed.
    pub analysis_error: Option<String>,
    /// How much of the track its texture was measured from: `none`, `preview`
    /// (a few windows) or `full`.
    pub texture_coverage: String,
    /// A steady pulse was found, so there is a tempo.
    pub pulse_available: bool,
    /// It has full measurements, even while newer ones are being made.
    pub measured: bool,
    /// Pitch classes were measured, so its harmony can be read.
    pub harmony_available: bool,
}

pub(crate) const TRACK_COLUMNS: &str = "id, title, artist_display, album_display, genre, release_year, \
     duration_ms, sample_rate_hz, channel_count, codec, availability, path_display, \
     content_hash, created_at_ms, analysis_state, analysis_error, \
     album_artist, disc_number, track_number, texture_coverage, pulse_available, \
     measured, harmony_available";

pub(crate) fn track_from_row(row: &Row<'_>) -> rusqlite::Result<TrackRecord> {
    Ok(TrackRecord {
        id: row.get(0)?,
        title: row.get(1)?,
        artist: row.get(2)?,
        album: row.get(3)?,
        genre: row.get(4)?,
        release_year: row.get(5)?,
        duration_ms: row
            .get::<_, Option<i64>>(6)?
            .and_then(|d| u64::try_from(d).ok()),
        sample_rate_hz: row.get(7)?,
        channel_count: row.get(8)?,
        codec: row.get(9)?,
        availability: row.get(10)?,
        path: PathBuf::from(row.get::<_, String>(11)?),
        content_hash: row.get(12)?,
        created_at_ms: row.get(13)?,
        analysis_state: row.get(14)?,
        analysis_error: row.get(15)?,
        album_artist: row.get(16)?,
        disc_number: row.get(17)?,
        track_number: row.get(18)?,
        texture_coverage: row.get(19)?,
        pulse_available: row.get(20)?,
        measured: row.get(21)?,
        harmony_available: row.get(22)?,
    })
}

/// Case-insensitive identity key on Windows, exact elsewhere.
pub(crate) fn path_key(path: &Path) -> Vec<u8> {
    let display = path.to_string_lossy();
    if cfg!(windows) {
        display.to_lowercase().into_bytes()
    } else {
        display.into_owned().into_bytes()
    }
}

impl Catalog {
    /// # Errors
    ///
    /// Returns [`CatalogError::NotFound`] for an unknown id.
    pub fn track(&self, id: &str) -> Result<TrackRecord> {
        self.conn
            .query_row(
                &format!("SELECT {TRACK_COLUMNS} FROM track_list WHERE id = ?1"),
                [id],
                track_from_row,
            )
            .optional()?
            .ok_or(CatalogError::NotFound)
    }

    /// The track at `path`, if one is catalogued.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn track_id_at(&self, path: &Path) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM tracks WHERE path_key = ?1",
                [path_key(path)],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// All tracks ordered by title, then id for a stable tie-break.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn tracks(&self) -> Result<Vec<TrackRecord>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {TRACK_COLUMNS} FROM track_list ORDER BY title COLLATE NOCASE, id"
        ))?;
        let rows = stmt.query_map([], track_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::tests::file;

    #[test]
    fn insert_and_read_back() {
        let mut c = Catalog::open_in_memory().unwrap();
        let id = c.add(file("C:/music/Night Drive.flac"));
        let t = c.track(&id).unwrap();
        assert_eq!(t.availability, "available");
        assert_eq!(t.channel_count, Some(2));
        assert_eq!(t.analysis_state, "queued");
    }

    #[test]
    fn unknown_track_is_not_found() {
        let c = Catalog::open_in_memory().unwrap();
        assert!(matches!(c.track("nope"), Err(CatalogError::NotFound)));
    }

    #[test]
    fn list_is_sorted_by_title() {
        let mut c = Catalog::open_in_memory().unwrap();
        c.add(file("/m/b.wav"));
        c.add(file("/m/A.wav"));
        let titles: Vec<String> = c.tracks().unwrap().into_iter().map(|t| t.title).collect();
        assert_eq!(titles, vec!["A", "b"]);
    }
}
