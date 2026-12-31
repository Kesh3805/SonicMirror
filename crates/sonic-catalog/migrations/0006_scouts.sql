-- 0006_scouts.sql
--
-- The quick first pass (ADR-017). A scout is a sample of a track, kept apart
-- from analyses and deleted when the full one lands.

CREATE TABLE track_scouts (
    track_id TEXT PRIMARY KEY NOT NULL
        REFERENCES tracks(id) ON DELETE CASCADE,
    version TEXT NOT NULL,
    windows_json TEXT NOT NULL,
    features_json TEXT NOT NULL,
    -- Every texture measurement is there, so the track can be compared.
    searchable INTEGER NOT NULL CHECK (searchable IN (0, 1)),
    created_at_ms INTEGER NOT NULL
);

-- Cleared when a worker takes the scout up, so it is tried at most once.
ALTER TABLE analysis_jobs ADD COLUMN scout_pending INTEGER NOT NULL DEFAULT 1
    CHECK (scout_pending IN (0, 1));

CREATE INDEX idx_analysis_jobs_scout
    ON analysis_jobs(created_at_ms, track_id) WHERE scout_pending = 1;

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
    ) AS pulse_available
FROM tracks t
LEFT JOIN analysis_jobs j ON j.track_id = t.id
LEFT JOIN track_analysis a ON a.track_id = t.id
LEFT JOIN track_scouts s ON s.track_id = t.id;
