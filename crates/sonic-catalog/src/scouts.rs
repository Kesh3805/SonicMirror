//! Results of the quick first pass (ADR-017).

use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use sonic_core::domain::AudioFeature;
use sonic_core::scout::{SCOUT_VERSION, Scout, Window};
use sonic_core::similarity::vector::TEXTURE_KEYS;

use crate::jobs::job_of;
use crate::{Catalog, CatalogError, Job, Result, now_ms};

/// A stored sample of a track that has not been analyzed in full.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredScout {
    pub version: String,
    pub windows: Vec<Window>,
    pub features: Vec<AudioFeature>,
}

/// A track's texture measurements, from its analysis or its scout.
#[derive(Debug, Clone, PartialEq)]
pub struct TextureRow {
    pub track_id: String,
    pub title: String,
    pub artist: Option<String>,
    /// `full` or `preview`.
    pub coverage: &'static str,
    pub features: Vec<AudioFeature>,
}

impl Catalog {
    /// Texture measurements of every track that has any, in track-id order.
    ///
    /// # Errors
    ///
    /// Fails on a database error or invalid stored data.
    pub fn texture_rows(&self) -> Result<Vec<TextureRow>> {
        let mut rows: Vec<TextureRow> = Vec::new();
        let keys = TEXTURE_KEYS.map(|k| format!("'{k}'")).join(", ");
        let mut measured = self.conn.prepare(&format!(
            "SELECT t.id, t.title, t.artist_display, f.feature_key, f.scalar_value,
                f.vector_json, f.algorithm_version
             FROM tracks t
             JOIN track_analysis a ON a.track_id = t.id
             JOIN audio_features f ON f.analysis_id = a.analysis_id
             WHERE f.status = 'valid' AND f.feature_key IN ({keys})
             ORDER BY t.id"
        ))?;
        let mut found = measured.query([])?;
        while let Some(r) = found.next()? {
            let id: String = r.get(0)?;
            let key: String = r.get(3)?;
            let version: String = r.get(6)?;
            let feature = match (r.get::<_, Option<f64>>(4)?, r.get::<_, Option<String>>(5)?) {
                (Some(v), _) => AudioFeature::scalar(key, v, None, version),
                (None, Some(v)) => {
                    let v = serde_json::from_str(&v)
                        .map_err(|_| CatalogError::Invalid("feature vector"))?;
                    AudioFeature::vector(key, v, None, version)
                }
                (None, None) => return Err(CatalogError::Invalid("feature value")),
            };
            match rows.last_mut() {
                Some(last) if last.track_id == id => last.features.push(feature),
                _ => rows.push(TextureRow {
                    track_id: id,
                    title: r.get(1)?,
                    artist: r.get(2)?,
                    coverage: "full",
                    features: vec![feature],
                }),
            }
        }
        let mut scouted = self.conn.prepare(
            "SELECT t.id, t.title, t.artist_display, s.features_json
             FROM track_scouts s JOIN tracks t ON t.id = s.track_id
             WHERE s.searchable = 1",
        )?;
        let mut found = scouted.query([])?;
        while let Some(r) = found.next()? {
            rows.push(TextureRow {
                track_id: r.get(0)?,
                title: r.get(1)?,
                artist: r.get(2)?,
                coverage: "preview",
                features: serde_json::from_str(&r.get::<_, String>(3)?)
                    .map_err(|_| CatalogError::Invalid("scout features"))?,
            });
        }
        rows.sort_by(|a, b| a.track_id.cmp(&b.track_id));
        Ok(rows)
    }

    /// Take the oldest waiting track that has not been scouted yet. The job
    /// itself stays in the queue.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn claim_scout(&mut self) -> Result<Option<Job>> {
        let tx = self.conn.transaction()?;
        let id: Option<String> = tx
            .prepare_cached(
                "UPDATE analysis_jobs SET scout_pending = 0 WHERE track_id = (
                    SELECT track_id FROM analysis_jobs
                    WHERE scout_pending = 1 AND status = 'queued'
                    ORDER BY created_at_ms, track_id LIMIT 1)
                 RETURNING track_id",
            )?
            .query_row([], |r| r.get(0))
            .optional()?;
        let job = id.map(|id| job_of(&tx, &id)).transpose()?;
        tx.commit()?;
        Ok(job)
    }

    /// Store a scout, unless the file changed or was analyzed meanwhile.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn save_scout(&mut self, job: &Job, scout: &Scout, searchable: bool) -> Result<()> {
        let json = |e: serde_json::Error| {
            debug_assert!(false, "{e}");
            CatalogError::Invalid("scout")
        };
        self.conn.execute(
            "INSERT OR REPLACE INTO track_scouts
                (track_id, version, windows_json, features_json, searchable, created_at_ms)
             SELECT id, ?3, ?4, ?5, ?6, ?7 FROM tracks
             WHERE id = ?1 AND content_revision = ?2
                AND NOT EXISTS (SELECT 1 FROM track_analysis WHERE track_id = ?1)",
            params![
                job.track_id,
                job.content_revision,
                SCOUT_VERSION,
                serde_json::to_string(&scout.windows).map_err(json)?,
                serde_json::to_string(&scout.features).map_err(json)?,
                searchable,
                now_ms()
            ],
        )?;
        Ok(())
    }

    /// The scout of a track, if it has one and no full analysis yet.
    ///
    /// # Errors
    ///
    /// Fails on a database error or invalid stored data.
    pub fn scout_for_track(&self, track_id: &str) -> Result<Option<StoredScout>> {
        let row: Option<(String, String, String)> = self
            .conn
            .prepare_cached(
                "SELECT version, windows_json, features_json FROM track_scouts
                 WHERE track_id = ?1",
            )?
            .query_row([track_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        row.map(|(version, windows, features)| {
            Ok(StoredScout {
                version,
                windows: serde_json::from_str(&windows)
                    .map_err(|_| CatalogError::Invalid("scout windows"))?,
                features: serde_json::from_str(&features)
                    .map_err(|_| CatalogError::Invalid("scout features"))?,
            })
        })
        .transpose()
    }
}

#[cfg(test)]
mod tests {
    use sonic_core::domain::ContentDigest;

    use super::*;
    use crate::sources::tests::file;
    use crate::{Claim, FileFacts, Finished, NewAnalysis};

    fn scout() -> Scout {
        Scout {
            windows: vec![Window {
                start_ms: 0,
                end_ms: 5000,
            }],
            features: vec![AudioFeature::scalar("x", 1.0, None, "v")],
        }
    }

    #[test]
    fn each_track_is_scouted_once_and_the_job_stays() {
        let mut c = Catalog::open_in_memory().unwrap();
        let a = c.add(file("/m/a.wav"));
        let b = c.add(file("/m/b.wav"));
        assert_eq!(c.queue_counts().unwrap().unscouted, 2);
        let first = c.claim_scout().unwrap().unwrap();
        assert_eq!(first.track_id, a);
        c.save_scout(&first, &scout(), true).unwrap();
        assert_eq!(c.claim_scout().unwrap().unwrap().track_id, b);
        assert_eq!(c.claim_scout().unwrap(), None);
        let counts = c.queue_counts().unwrap();
        assert_eq!((counts.queued, counts.unscouted), (2, 0));
        assert_eq!(c.track(&a).unwrap().texture_coverage, "preview");
        assert_eq!(c.track(&b).unwrap().texture_coverage, "none");
        let stored = c.scout_for_track(&a).unwrap().unwrap();
        assert_eq!(stored.windows, scout().windows);
        assert_eq!(stored.features, scout().features);
    }

    #[test]
    fn a_changed_file_drops_its_scout_and_is_scouted_again() {
        let mut c = Catalog::open_in_memory().unwrap();
        let id = c.add(file("/m/a.wav"));
        let old = c.claim_scout().unwrap().unwrap();
        c.save_scout(&old, &scout(), true).unwrap();
        let mut edited = file("/m/a.wav");
        edited.size_bytes = 9;
        c.add(edited);
        assert_eq!(c.scout_for_track(&id).unwrap(), None);
        // The result for the old file arrives late.
        c.save_scout(&old, &scout(), true).unwrap();
        assert_eq!(c.scout_for_track(&id).unwrap(), None);
        assert_eq!(c.claim_scout().unwrap().unwrap().size_bytes, 9);
    }

    #[test]
    fn a_full_analysis_replaces_the_scout() {
        let mut c = Catalog::open_in_memory().unwrap();
        let id = c.add(file("/m/a.wav"));
        let s = c.claim_scout().unwrap().unwrap();
        c.save_scout(&s, &scout(), true).unwrap();
        let Claim::Job(job) = c.claim_job().unwrap() else {
            panic!("no job");
        };
        let hash = ContentDigest::of_bytes(b"a");
        let new = NewAnalysis {
            cache_key: hash.as_str(),
            content_hash: &hash,
            engine_version: "e",
            feature_schema_version: sonic_core::analysis::FEATURE_SCHEMA_VERSION,
            configuration_json: "{}",
            features: &[],
            artifacts: &[],
        };
        let facts = FileFacts {
            content_hash: hash.clone(),
            duration_ms: 1,
        };
        c.complete_job(&job, &facts, &Finished::New(&new)).unwrap();
        assert_eq!(c.scout_for_track(&id).unwrap(), None);
        c.save_scout(&s, &scout(), true).unwrap();
        assert_eq!(c.scout_for_track(&id).unwrap(), None);
    }
}
