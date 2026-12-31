-- 0008_streams.sql
--
-- Streams over time as a third kind of artifact, and whether a track's harmony
-- has been measured. A CHECK cannot be altered, so the table is rebuilt.

CREATE TABLE analysis_artifacts_new (
    analysis_id TEXT NOT NULL
        REFERENCES analysis_runs(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('waveform', 'spectrogram', 'streams')),
    format_version INTEGER NOT NULL CHECK (format_version > 0),
    relative_path TEXT NOT NULL,
    content_hash TEXT NOT NULL CHECK (length(content_hash) = 64),
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    created_at_ms INTEGER NOT NULL,

    PRIMARY KEY (analysis_id, kind)
);
INSERT INTO analysis_artifacts_new
SELECT analysis_id, kind, format_version, relative_path, content_hash, size_bytes, created_at_ms
FROM analysis_artifacts;
DROP TABLE analysis_artifacts;
ALTER TABLE analysis_artifacts_new RENAME TO analysis_artifacts;

DROP VIEW track_list;
CREATE VIEW track_list AS
SELECT t.*,
    COALESCE(
        j.status,
        CASE WHEN a.track_id IS NULL THEN 'none' ELSE 'ready' END
    ) AS analysis_state,
    j.error_message AS analysis_error,
    CASE
        WHEN (
            SELECT COUNT(*) FROM audio_features f
            WHERE f.analysis_id = a.analysis_id AND f.status = 'valid'
                AND f.feature_key IN (
                    'mfcc_mean', 'spectral_centroid_mean', 'spectral_bandwidth_mean',
                    'spectral_rolloff_mean', 'spectral_flatness_mean', 'spectral_flux_mean'
                )
        ) = 6 THEN 'full'
        WHEN s.searchable = 1 THEN 'preview'
        ELSE 'none'
    END AS texture_coverage,
    EXISTS (
        SELECT 1 FROM audio_features f
        WHERE f.analysis_id = a.analysis_id AND f.feature_key = 'tempo_bpm'
            AND f.status = 'valid'
    ) AS pulse_available,
    a.track_id IS NOT NULL AS measured,
    EXISTS (
        SELECT 1 FROM audio_features f
        WHERE f.analysis_id = a.analysis_id AND f.feature_key = 'chroma_mean'
            AND f.status = 'valid'
    ) AS harmony_available
FROM tracks t
LEFT JOIN analysis_jobs j ON j.track_id = t.id
LEFT JOIN track_analysis a ON a.track_id = t.id
LEFT JOIN track_scouts s ON s.track_id = t.id;
