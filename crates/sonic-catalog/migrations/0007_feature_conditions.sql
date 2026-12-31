-- 0007_feature_conditions.sql
--
-- What a measurement takes for granted, such as an assumed playback level, and
-- whether a track has measurements at all.

ALTER TABLE audio_features ADD COLUMN conditions TEXT;

-- `measured` is apart from the job state: a track queued to be measured anew
-- keeps the measurements it has until then.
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
    a.track_id IS NOT NULL AS measured
FROM tracks t
LEFT JOIN analysis_jobs j ON j.track_id = t.id
LEFT JOIN track_analysis a ON a.track_id = t.id
LEFT JOIN track_scouts s ON s.track_id = t.id;
