//! Analysis run repository.

use rusqlite::{OptionalExtension, Transaction, params};
use serde::Serialize;
use sonic_core::domain::{AudioFeature, ContentDigest, FeatureStatus, FeatureValue};

use crate::artifacts::StoredArtifact;
use crate::{Catalog, CatalogError, Result};

/// A completed analysis.
#[derive(Debug, Clone)]
pub struct NewAnalysis<'a> {
    pub cache_key: &'a str,
    pub content_hash: &'a ContentDigest,
    pub engine_version: &'a str,
    pub feature_schema_version: &'a str,
    pub configuration_json: &'a str,
    pub features: &'a [AudioFeature],
    pub artifacts: &'a [StoredArtifact],
}

/// The analysis currently attached to a track.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAnalysis {
    pub analysis_id: String,
    pub engine_version: String,
    pub feature_schema_version: String,
    pub status: String,
    pub completed_at_ms: i64,
    pub features: Vec<AudioFeature>,
    #[serde(skip)]
    pub waveform_path: Option<String>,
    #[serde(skip)]
    pub spectrogram_path: Option<String>,
    #[serde(skip)]
    pub streams_path: Option<String>,
}

fn status_str(status: FeatureStatus) -> &'static str {
    match status {
        FeatureStatus::Valid => "valid",
        FeatureStatus::Unavailable => "unavailable",
        FeatureStatus::Failed => "failed",
    }
}

fn parse_status(s: &str) -> Result<FeatureStatus> {
    match s {
        "valid" => Ok(FeatureStatus::Valid),
        "unavailable" => Ok(FeatureStatus::Unavailable),
        "failed" => Ok(FeatureStatus::Failed),
        _ => Err(CatalogError::Invalid("feature status")),
    }
}

/// Record a run, or find the one already made for the same cache key.
pub(crate) fn save_run(tx: &Transaction<'_>, new: &NewAnalysis<'_>, now: i64) -> Result<String> {
    let existing: Option<String> = tx
        .query_row(
            "SELECT id FROM analysis_runs WHERE cache_key = ?1",
            [new.cache_key],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        return Ok(id);
    }
    let id = uuid::Uuid::now_v7().to_string();
    let any_unavailable = new.features.iter().any(|f| !f.is_valid());
    let config_hash = ContentDigest::of_bytes(new.configuration_json.as_bytes());
    tx.execute(
        "INSERT INTO analysis_runs (id, cache_key, content_hash, engine_version,
            feature_schema_version, configuration_hash, configuration_json, status,
            completed_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            id,
            new.cache_key,
            new.content_hash.as_str(),
            new.engine_version,
            new.feature_schema_version,
            config_hash.as_str(),
            new.configuration_json,
            if any_unavailable {
                "partial"
            } else {
                "complete"
            },
            now
        ],
    )?;
    insert_features(tx, &id, new.features)?;
    for a in new.artifacts {
        tx.execute(
            "INSERT INTO analysis_artifacts (analysis_id, kind, format_version,
                relative_path, content_hash, size_bytes, created_at_ms)
             VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6)",
            params![
                id,
                a.kind.as_str(),
                a.relative_path,
                a.content_hash.as_str(),
                i64::try_from(a.size_bytes).unwrap_or(i64::MAX),
                now
            ],
        )?;
    }
    Ok(id)
}

/// Make `analysis_id` the analysis of a track.
pub(crate) fn attach(
    tx: &Transaction<'_>,
    track_id: &str,
    analysis_id: &str,
    now: i64,
) -> Result<()> {
    let attached = tx.execute(
        "INSERT INTO track_analysis (track_id, analysis_id, content_revision, attached_at_ms)
         SELECT id, ?2, content_revision, ?3 FROM tracks WHERE id = ?1
         ON CONFLICT(track_id) DO UPDATE SET analysis_id = excluded.analysis_id,
            content_revision = excluded.content_revision,
            attached_at_ms = excluded.attached_at_ms",
        params![track_id, analysis_id, now],
    )?;
    if attached == 0 {
        return Err(CatalogError::NotFound);
    }
    Ok(())
}

impl Catalog {
    /// Find a completed run by cache key, so identical content is not re-analyzed.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn analysis_id_for_cache_key(&self, cache_key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM analysis_runs WHERE cache_key = ?1",
                [cache_key],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Where a run's artifacts are stored.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn artifact_paths(&self, analysis_id: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT relative_path FROM analysis_artifacts WHERE analysis_id = ?1 ORDER BY kind",
        )?;
        let rows = stmt.query_map([analysis_id], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn artifact_path(&self, analysis_id: &str, kind: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT relative_path FROM analysis_artifacts
                 WHERE analysis_id = ?1 AND kind = ?2",
                params![analysis_id, kind],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// The analysis attached to a track, if any.
    ///
    /// # Errors
    ///
    /// Fails on a database error or invalid stored data.
    pub fn analysis_for_track(&self, track_id: &str) -> Result<Option<StoredAnalysis>> {
        let run = self
            .conn
            .query_row(
                "SELECT r.id, r.engine_version, r.feature_schema_version, r.status,
                    r.completed_at_ms
                 FROM track_analysis ta JOIN analysis_runs r ON r.id = ta.analysis_id
                 WHERE ta.track_id = ?1",
                [track_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((analysis_id, engine_version, feature_schema_version, status, completed_at_ms)) =
            run
        else {
            return Ok(None);
        };

        let mut stmt = self.conn.prepare(
            "SELECT feature_key, value_kind, scalar_value, vector_json, unit, status,
                algorithm_version, confidence, diagnostic_code, conditions
             FROM audio_features WHERE analysis_id = ?1 ORDER BY rowid",
        )?;
        let rows = stmt.query_map([&analysis_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<f64>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Option<f64>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?,
            ))
        })?;
        let mut features = Vec::new();
        for row in rows {
            let (
                key,
                kind,
                scalar,
                vector,
                unit,
                status,
                version,
                confidence,
                diagnostic,
                conditions,
            ) = row?;
            let value = match kind.as_str() {
                "scalar" => scalar.map(FeatureValue::Scalar),
                "vector" => vector
                    .as_deref()
                    .map(serde_json::from_str::<Vec<f64>>)
                    .transpose()
                    .map_err(|_| CatalogError::Invalid("feature vector"))?
                    .map(FeatureValue::Vector),
                _ => None,
            };
            features.push(AudioFeature {
                key,
                value,
                unit,
                status: parse_status(&status)?,
                algorithm_version: version,
                confidence,
                diagnostic_code: diagnostic,
                conditions,
            });
        }

        let waveform_path = self.artifact_path(&analysis_id, "waveform")?;
        let spectrogram_path = self.artifact_path(&analysis_id, "spectrogram")?;
        let streams_path = self.artifact_path(&analysis_id, "streams")?;

        Ok(Some(StoredAnalysis {
            analysis_id,
            engine_version,
            feature_schema_version,
            status,
            completed_at_ms,
            features,
            waveform_path,
            spectrogram_path,
            streams_path,
        }))
    }
}

fn insert_features(
    tx: &Transaction<'_>,
    analysis_id: &str,
    features: &[AudioFeature],
) -> Result<()> {
    let mut stmt = tx.prepare(
        "INSERT INTO audio_features (analysis_id, feature_key, value_kind, scalar_value,
            vector_json, unit, status, algorithm_version, confidence, diagnostic_code,
            conditions)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?;
    for f in features {
        let (kind, scalar, vector) = match (&f.value, f.status) {
            (Some(FeatureValue::Scalar(v)), FeatureStatus::Valid) => ("scalar", Some(*v), None),
            (Some(FeatureValue::Vector(v)), FeatureStatus::Valid) => (
                "vector",
                None,
                Some(serde_json::to_string(v).map_err(|_| CatalogError::Invalid("vector"))?),
            ),
            _ => ("none", None, None),
        };
        stmt.execute(params![
            analysis_id,
            f.key,
            kind,
            scalar,
            vector,
            f.unit,
            status_str(f.status),
            f.algorithm_version,
            f.confidence,
            f.diagnostic_code,
            f.conditions
        ])?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::artifacts::ArtifactKind;
    use crate::sources::tests::file;

    /// A run without results, under its own cache key.
    pub(crate) fn measured<'a>(key: &'a str, schema: &'a str) -> NewAnalysis<'a> {
        static HASH: std::sync::OnceLock<ContentDigest> = std::sync::OnceLock::new();
        NewAnalysis {
            cache_key: key,
            content_hash: HASH.get_or_init(|| ContentDigest::of_bytes(b"audio")),
            engine_version: "e",
            feature_schema_version: schema,
            configuration_json: "{}",
            features: &[],
            artifacts: &[],
        }
    }

    impl Catalog {
        pub(crate) fn save_analysis(
            &mut self,
            track_id: &str,
            new: &NewAnalysis<'_>,
        ) -> Result<String> {
            let tx = self.conn.transaction()?;
            let id = save_run(&tx, new, 1)?;
            attach(&tx, track_id, &id, 1)?;
            tx.commit()?;
            Ok(id)
        }
    }

    fn catalog_with_track() -> (Catalog, String, ContentDigest) {
        let mut c = Catalog::open_in_memory().unwrap();
        let hash = ContentDigest::of_bytes(b"audio");
        let id = c.add(file("/m/a.wav"));
        (c, id, hash)
    }

    fn features() -> Vec<AudioFeature> {
        vec![
            AudioFeature::scalar("rms_dbfs", -9.03, Some("dBFS"), "level/1.0.0"),
            AudioFeature::unavailable("tempo", Some("BPM"), "tempo/0", "low_confidence"),
        ]
    }

    #[test]
    fn save_and_load_round_trip() {
        let (mut c, track, hash) = catalog_with_track();
        let key = ContentDigest::of_bytes(b"key").to_string();
        let artifact = StoredArtifact {
            kind: ArtifactKind::Waveform,
            relative_path: format!("waveform/{}/{key}.smwf", &key[..2]),
            content_hash: ContentDigest::of_bytes(b"wf"),
            size_bytes: 2,
        };
        let spectrogram = StoredArtifact {
            kind: ArtifactKind::Spectrogram,
            relative_path: format!("spectrogram/{}/{key}.smsg", &key[..2]),
            content_hash: ContentDigest::of_bytes(b"sg"),
            size_bytes: 2,
        };
        let feats = features();
        c.save_analysis(
            &track,
            &NewAnalysis {
                cache_key: &key,
                content_hash: &hash,
                engine_version: "e",
                feature_schema_version: "s",
                configuration_json: "{}",
                features: &feats,
                artifacts: &[artifact.clone(), spectrogram.clone()],
            },
        )
        .unwrap();

        let stored = c.analysis_for_track(&track).unwrap().unwrap();
        assert_eq!(stored.spectrogram_path, Some(spectrogram.relative_path));
        assert_eq!(stored.features, feats);
        assert_eq!(stored.status, "partial");
        assert_eq!(stored.waveform_path, Some(artifact.relative_path));
        assert_eq!(
            c.analysis_id_for_cache_key(&key).unwrap(),
            Some(stored.analysis_id)
        );
    }

    #[test]
    fn same_cache_key_reuses_run() {
        let (mut c, track, hash) = catalog_with_track();
        let key = ContentDigest::of_bytes(b"key").to_string();
        let feats = features();
        let new = NewAnalysis {
            cache_key: &key,
            content_hash: &hash,
            engine_version: "e",
            feature_schema_version: "s",
            configuration_json: "{}",
            features: &feats,
            artifacts: &[],
        };
        let a = c.save_analysis(&track, &new).unwrap();
        let b = c.save_analysis(&track, &new).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn database_rejects_value_on_unavailable_feature() {
        let (c, _, _) = catalog_with_track();
        c.conn
            .execute(
                "INSERT INTO analysis_runs VALUES ('r', ?1, ?1, 'e', 's', 'h', '{}', 'complete', NULL, 0)",
                [ContentDigest::of_bytes(b"z").as_str()],
            )
            .unwrap();
        let err = c.conn.execute(
            "INSERT INTO audio_features (analysis_id, feature_key, value_kind, scalar_value,
                status, algorithm_version) VALUES ('r', 'tempo', 'scalar', 0.0, 'unavailable', 'v')",
            [],
        );
        assert!(err.is_err(), "a silent zero must be rejected by the schema");
    }

    #[test]
    fn untouched_track_has_no_analysis() {
        let (c, track, _) = catalog_with_track();
        assert_eq!(c.analysis_for_track(&track).unwrap(), None);
    }
}
