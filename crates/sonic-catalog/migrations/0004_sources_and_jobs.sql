-- 0004_sources_and_jobs.sql
--
-- Imported folders and the durable analysis queue (ADR-007). A job row is
-- outstanding or unsuccessful work: it is deleted in the same transaction
-- that attaches the finished analysis, so a track has at most one.

CREATE TABLE library_sources (
    id TEXT PRIMARY KEY NOT NULL,
    path_display TEXT NOT NULL,
    path_key BLOB NOT NULL UNIQUE,
    -- Set when a scan is requested and cleared when it ends, so a scan cut
    -- short by the process ending is run again at the next start.
    scan_pending INTEGER NOT NULL DEFAULT 0 CHECK (scan_pending IN (0, 1)),
    scan_generation INTEGER NOT NULL DEFAULT 0 CHECK (scan_generation >= 0),
    created_at_ms INTEGER NOT NULL,
    last_scan_at_ms INTEGER
);

-- A track belongs to every imported folder it was found under.
CREATE TABLE source_tracks (
    source_id TEXT NOT NULL
        REFERENCES library_sources(id) ON DELETE CASCADE,
    track_id TEXT NOT NULL
        REFERENCES tracks(id) ON DELETE CASCADE,
    last_seen_generation INTEGER NOT NULL,

    PRIMARY KEY (source_id, track_id)
);

CREATE INDEX idx_source_tracks_track ON source_tracks(track_id);

CREATE TABLE analysis_jobs (
    track_id TEXT PRIMARY KEY NOT NULL
        REFERENCES tracks(id) ON DELETE CASCADE,
    status TEXT NOT NULL
        CHECK (status IN ('queued', 'running', 'failed', 'cancelled')),
    attempt_count INTEGER NOT NULL DEFAULT 0 CHECK (attempt_count >= 0),
    diagnostic_code TEXT,
    error_message TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    -- Earliest time of the next attempt, after a transient failure.
    eligible_at_ms INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX idx_analysis_jobs_dispatch
    ON analysis_jobs(status, created_at_ms, track_id);

-- One row: the user's choice to pause survives a restart.
CREATE TABLE analysis_queue (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    paused INTEGER NOT NULL DEFAULT 0 CHECK (paused IN (0, 1))
);
INSERT INTO analysis_queue (id) VALUES (1);

-- Tracks with where their analysis stands. An outstanding job wins over an
-- attached result.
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
