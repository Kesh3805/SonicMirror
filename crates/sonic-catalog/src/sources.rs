//! Imported folders and the files found in them.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use sonic_core::analysis::FEATURE_SCHEMA_VERSION;
use sonic_core::media::metadata::TrackMetadata;

use crate::jobs::enqueue;
use crate::moves::follow_missing;
use crate::tracks::path_key;
use crate::{Catalog, CatalogError, Result, now_ms};

/// The set of tags read from files. Raising it makes the next scan read the
/// headers of unchanged files again.
const TAGS_VERSION: i64 = 1;

/// What a scan learned about a file without decoding it.
#[derive(Debug, Clone)]
pub struct ScannedFile {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub modified_at_ms: Option<i64>,
    pub metadata: TrackMetadata,
    /// Length declared by the container, if any.
    pub duration_ms: Option<u64>,
    pub sample_rate_hz: Option<u32>,
    pub channel_count: Option<u16>,
    pub codec: Option<String>,
}

/// One file met by a scan.
#[derive(Debug, Clone)]
pub enum Seen {
    /// Catalogued already, with the same size and modification time.
    Unchanged(String),
    File(Box<ScannedFile>),
}

/// The folder scan that met a file.
#[derive(Debug, Clone, Copy)]
pub struct ScanPass<'a> {
    pub source_id: &'a str,
    pub generation: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub id: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registered {
    pub added: u64,
    pub updated: u64,
    pub unchanged: u64,
    /// Track ids, in the order the files were given.
    pub track_ids: Vec<String>,
}

impl Catalog {
    /// Remember a folder and mark it for scanning. The same folder is never
    /// recorded twice.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn request_scan(&mut self, folder: &Path) -> Result<Source> {
        let id = self.conn.query_row(
            "INSERT INTO library_sources (id, path_display, path_key, scan_pending, created_at_ms)
             VALUES (?1, ?2, ?3, 1, ?4)
             ON CONFLICT(path_key) DO UPDATE SET scan_pending = 1
             RETURNING id",
            params![
                uuid::Uuid::now_v7().to_string(),
                folder.to_string_lossy(),
                path_key(folder),
                now_ms()
            ],
            |r| r.get(0),
        )?;
        Ok(Source {
            id,
            path: folder.to_owned(),
        })
    }

    /// Folders whose scan was requested but never finished.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn pending_scans(&self) -> Result<Vec<Source>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, path_display FROM library_sources WHERE scan_pending = 1
             ORDER BY created_at_ms, id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Source {
                id: r.get(0)?,
                path: PathBuf::from(r.get::<_, String>(1)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Start a new generation for a scan of `source_id`.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::NotFound`] for an unknown source.
    pub fn begin_scan(&mut self, source_id: &str) -> Result<i64> {
        self.conn
            .query_row(
                "UPDATE library_sources SET scan_generation = scan_generation + 1
                 WHERE id = ?1 RETURNING scan_generation",
                [source_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(CatalogError::NotFound)
    }

    /// The available track at `path`, if its size and modification time still
    /// match. A hint that saves reading the file, never proof of identity.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn unchanged_track(
        &self,
        path: &Path,
        size_bytes: u64,
        modified_at_ms: Option<i64>,
    ) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT id FROM tracks WHERE path_key = ?1 AND size_bytes = ?2
                    AND modified_at_ms IS ?3 AND availability = 'available'
                    AND tags_version = ?4",
            )?
            .query_row(
                params![
                    path_key(path),
                    size(size_bytes)?,
                    modified_at_ms,
                    TAGS_VERSION
                ],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Record a batch of files in one transaction and queue analysis for each
    /// that needs it. A changed file loses its old measurements at once: they
    /// describe audio that is no longer there.
    ///
    /// # Errors
    ///
    /// Fails on a database error; nothing is recorded in that case.
    pub fn register(&mut self, batch: &[Seen], pass: Option<ScanPass<'_>>) -> Result<Registered> {
        let now = now_ms();
        let tx = self.conn.transaction()?;
        let mut out = Registered::default();
        for seen in batch {
            let id = match seen {
                Seen::Unchanged(id) => {
                    out.unchanged += 1;
                    tx.prepare_cached("UPDATE tracks SET last_seen_at_ms = ?2 WHERE id = ?1")?
                        .execute(params![id, now])?;
                    id.clone()
                }
                Seen::File(file) => upsert(&tx, file, now, &mut out)?,
            };
            // Which measurements there are, if any. Those of an earlier build
            // stay in place until the new ones arrive.
            let schema: Option<String> = tx
                .query_row(
                    "SELECT r.feature_schema_version
                     FROM track_analysis a JOIN analysis_runs r ON r.id = a.analysis_id
                     WHERE a.track_id = ?1",
                    [&id],
                    |r| r.get(0),
                )
                .optional()?;
            if schema.as_deref() != Some(FEATURE_SCHEMA_VERSION) {
                enqueue(&tx, &id, now)?;
                if schema.is_some() {
                    // Already heard in full: a quick pass would add nothing.
                    tx.execute(
                        "UPDATE analysis_jobs SET scout_pending = 0 WHERE track_id = ?1",
                        [&id],
                    )?;
                }
            }
            if let Some(p) = pass {
                tx.execute(
                    "INSERT INTO source_tracks (source_id, track_id, last_seen_generation)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(source_id, track_id)
                        DO UPDATE SET last_seen_generation = excluded.last_seen_generation",
                    params![p.source_id, id, p.generation],
                )?;
            }
            out.track_ids.push(id);
        }
        tx.commit()?;
        Ok(out)
    }

    /// Tracks known under this source that the pass did not meet.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn unseen(&self, pass: ScanPass<'_>) -> Result<Vec<(String, PathBuf)>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.path_display FROM source_tracks s JOIN tracks t ON t.id = s.track_id
             WHERE s.source_id = ?1 AND s.last_seen_generation < ?2
                AND t.availability <> 'missing'",
        )?;
        let rows = stmt.query_map(params![pass.source_id, pass.generation], |r| {
            Ok((r.get(0)?, PathBuf::from(r.get::<_, String>(1)?)))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// End a scan. `missing` are tracks whose files are confirmed gone; they
    /// keep their entry and measurements. Returns how many of them turned out to
    /// be files that moved.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn finish_scan(&mut self, source_id: &str, missing: &[String]) -> Result<u64> {
        let now = now_ms();
        let tx = self.conn.transaction()?;
        for id in missing {
            tx.execute(
                "UPDATE tracks SET availability = 'missing', updated_at_ms = ?2 WHERE id = ?1",
                params![id, now],
            )?;
            tx.execute(
                "DELETE FROM analysis_jobs WHERE track_id = ?1 AND status <> 'running'",
                [id],
            )?;
        }
        let moved = follow_missing(&tx, missing, now)?;
        tx.execute(
            "UPDATE library_sources SET scan_pending = 0, last_scan_at_ms = ?2 WHERE id = ?1",
            params![source_id, now],
        )?;
        tx.commit()?;
        Ok(moved)
    }
}

fn size(bytes: u64) -> Result<i64> {
    i64::try_from(bytes).map_err(|_| CatalogError::Invalid("file size"))
}

fn title_for(file: &ScannedFile) -> String {
    file.metadata.title.clone().unwrap_or_else(|| {
        file.path.file_stem().map_or_else(
            || "Untitled".to_owned(),
            |s| s.to_string_lossy().into_owned(),
        )
    })
}

fn existing(conn: &Connection, key: &[u8]) -> Result<Option<(String, i64, Option<i64>)>> {
    Ok(conn
        .prepare_cached("SELECT id, size_bytes, modified_at_ms FROM tracks WHERE path_key = ?1")?
        .query_row([key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?)
}

fn upsert(
    tx: &Transaction<'_>,
    file: &ScannedFile,
    now: i64,
    out: &mut Registered,
) -> Result<String> {
    let key = path_key(&file.path);
    let display = file.path.to_string_lossy().into_owned();
    let bytes = size(file.size_bytes)?;
    let id = if let Some((id, old_bytes, old_modified)) = existing(tx, &key)? {
        if (old_bytes, old_modified) == (bytes, file.modified_at_ms) {
            out.unchanged += 1;
        } else {
            out.updated += 1;
            tx.execute(
                "UPDATE tracks SET content_hash = NULL, content_revision = content_revision + 1
                 WHERE id = ?1",
                [&id],
            )?;
            tx.execute("DELETE FROM track_analysis WHERE track_id = ?1", [&id])?;
            tx.execute("DELETE FROM track_scouts WHERE track_id = ?1", [&id])?;
            tx.execute(
                "UPDATE analysis_jobs SET scout_pending = 1 WHERE track_id = ?1",
                [&id],
            )?;
        }
        id
    } else {
        out.added += 1;
        let id = uuid::Uuid::now_v7().to_string();
        tx.execute(
            "INSERT INTO tracks (id, path_native, path_display, path_key, size_bytes, title,
                availability, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, '', 'available', ?6, ?6)",
            params![id, display.as_bytes(), display, key, bytes, now],
        )?;
        id
    };
    let m = &file.metadata;
    tx.execute(
        "UPDATE tracks SET path_native = ?2, path_display = ?3, size_bytes = ?4,
            modified_at_ms = ?5, title = ?6, artist_display = ?7, album_display = ?8,
            genre = ?9, release_year = ?10, duration_ms = ?11, sample_rate_hz = ?12,
            channel_count = ?13, codec = ?14, availability = 'available',
            diagnostic_code = NULL, updated_at_ms = ?15, last_seen_at_ms = ?15,
            album_artist = ?16, disc_number = ?17, track_number = ?18, tags_version = ?19
         WHERE id = ?1",
        params![
            id,
            display.as_bytes(),
            display,
            bytes,
            file.modified_at_ms,
            title_for(file),
            m.artist,
            m.album,
            m.genre,
            m.year,
            file.duration_ms.and_then(|d| i64::try_from(d).ok()),
            file.sample_rate_hz,
            file.channel_count,
            file.codec,
            now,
            m.album_artist,
            m.disc_number,
            m.track_number,
            TAGS_VERSION
        ],
    )?;
    Ok(id)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn file(path: &str) -> ScannedFile {
        ScannedFile {
            path: PathBuf::from(path),
            size_bytes: 5,
            modified_at_ms: Some(1),
            metadata: TrackMetadata::default(),
            duration_ms: Some(1000),
            sample_rate_hz: Some(44_100),
            channel_count: Some(2),
            codec: Some("pcm_s16le".into()),
        }
    }

    impl Catalog {
        /// Add one file outside any folder.
        pub(crate) fn add(&mut self, file: ScannedFile) -> String {
            self.register(&[Seen::File(Box::new(file))], None)
                .unwrap()
                .track_ids
                .remove(0)
        }
    }

    #[test]
    fn registering_twice_does_not_duplicate() {
        let mut c = Catalog::open_in_memory().unwrap();
        let a = c.add(file("/m/a.wav"));
        let again = c
            .register(&[Seen::File(Box::new(file("/m/a.wav")))], None)
            .unwrap();
        assert_eq!((again.added, again.unchanged), (0, 1));
        assert_eq!(again.track_ids, vec![a]);
        assert_eq!(c.tracks().unwrap().len(), 1);
    }

    #[test]
    fn titles_come_from_tags_then_the_file_name() {
        let mut c = Catalog::open_in_memory().unwrap();
        let plain = c.add(file("/m/Night Drive.flac"));
        assert_eq!(c.track(&plain).unwrap().title, "Night Drive");
        let mut tagged = file("/m/01.mp3");
        tagged.metadata.title = Some("Real Title".into());
        let id = c.add(tagged);
        assert_eq!(c.track(&id).unwrap().title, "Real Title");
    }

    #[test]
    fn tracks_measured_by_an_earlier_build_are_queued_and_keep_what_they_have() {
        use crate::analysis::tests::measured;
        let mut c = Catalog::open_in_memory().unwrap();
        let again = |c: &mut Catalog, id: &str| {
            c.register(&[Seen::Unchanged(id.into())], None).unwrap();
            c.queue_counts().unwrap()
        };
        let (old, new) = (c.add(file("/m/old.wav")), c.add(file("/m/new.wav")));
        c.conn.execute("DELETE FROM analysis_jobs", []).unwrap();
        c.save_analysis(&old, &measured(&"a".repeat(64), "features/0.3.0"))
            .unwrap();
        c.save_analysis(&new, &measured(&"b".repeat(64), FEATURE_SCHEMA_VERSION))
            .unwrap();
        assert_eq!(again(&mut c, &new).queued, 0);
        let counts = again(&mut c, &old);
        assert_eq!((counts.queued, counts.unscouted), (1, 0));
        let kept = c.analysis_for_track(&old).unwrap().unwrap();
        assert_eq!(kept.feature_schema_version, "features/0.3.0");
        let track = c.track(&old).unwrap();
        assert_eq!(
            (track.analysis_state.as_str(), track.measured),
            ("queued", true)
        );
    }

    #[test]
    fn size_and_time_decide_whether_a_file_is_read_again() {
        let mut c = Catalog::open_in_memory().unwrap();
        let path = Path::new("/m/a.wav");
        let id = c.add(file("/m/a.wav"));
        assert_eq!(c.unchanged_track(path, 5, Some(1)).unwrap(), Some(id));
        assert_eq!(c.unchanged_track(path, 6, Some(1)).unwrap(), None);
        assert_eq!(c.unchanged_track(path, 5, None).unwrap(), None);
    }

    #[test]
    fn overlapping_folders_share_a_track_and_only_confirmed_files_go_missing() {
        let mut c = Catalog::open_in_memory().unwrap();
        let outer = c.request_scan(Path::new("/m")).unwrap();
        let inner = c.request_scan(Path::new("/m/sub")).unwrap();
        assert_eq!(c.request_scan(Path::new("/m")).unwrap(), outer);
        assert_eq!(c.pending_scans().unwrap().len(), 2);

        let seen = [Seen::File(Box::new(file("/m/sub/a.wav")))];
        for s in [&outer, &inner] {
            let generation = c.begin_scan(&s.id).unwrap();
            let pass = ScanPass {
                source_id: &s.id,
                generation,
            };
            c.register(&seen, Some(pass)).unwrap();
            assert_eq!(c.unseen(pass).unwrap(), Vec::new());
            c.finish_scan(&s.id, &[]).unwrap();
        }
        assert_eq!(c.tracks().unwrap().len(), 1);
        assert_eq!(c.pending_scans().unwrap(), Vec::new());

        let pass = ScanPass {
            source_id: &outer.id,
            generation: c.begin_scan(&outer.id).unwrap(),
        };
        let unseen = c.unseen(pass).unwrap();
        assert_eq!(unseen.len(), 1);
        c.finish_scan(&outer.id, &[unseen[0].0.clone()]).unwrap();
        assert_eq!(c.track(&unseen[0].0).unwrap().availability, "missing");
        // It comes back when the file does.
        c.register(&seen, None).unwrap();
        assert_eq!(c.track(&unseen[0].0).unwrap().availability, "available");
    }
}
