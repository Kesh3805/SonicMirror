-- 0005_albums_and_moves.sql
--
-- Album tags, and what is needed to recognise a moved file.

ALTER TABLE tracks ADD COLUMN album_artist TEXT;
ALTER TABLE tracks ADD COLUMN disc_number INTEGER;
ALTER TABLE tracks ADD COLUMN track_number INTEGER;

-- Which set of tags was read. A track from an older build has its header read
-- again by the next scan, without being measured again.
ALTER TABLE tracks ADD COLUMN tags_version INTEGER NOT NULL DEFAULT 0;

-- When the file was last found at this path. A missing track can only have
-- moved to a file catalogued after that.
ALTER TABLE tracks ADD COLUMN last_seen_at_ms INTEGER NOT NULL DEFAULT 0;
UPDATE tracks SET last_seen_at_ms = updated_at_ms;

DROP VIEW track_list;
CREATE VIEW track_list AS
SELECT t.*,
    COALESCE(
        j.status,
        CASE WHEN a.track_id IS NULL THEN 'none' ELSE 'ready' END
    ) AS analysis_state,
    j.error_message AS analysis_error
FROM tracks t
LEFT JOIN analysis_jobs j ON j.track_id = t.id
LEFT JOIN track_analysis a ON a.track_id = t.id;
