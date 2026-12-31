//! The durable analysis queue (ADR-007). At most one job per track: it exists
//! while work is outstanding or has failed, and goes when the result lands.

use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use sonic_core::domain::ContentDigest;

use crate::analysis::{attach, save_run};
use crate::moves::follow;
use crate::{Catalog, CatalogError, NewAnalysis, Result, now_ms};

/// Attempts at a job before a transient failure is final.
pub const MAX_ATTEMPTS: u32 = 3;
/// Wait before the second attempt; doubled for each one after.
const RETRY_DELAY_MS: i64 = 5_000;

/// A job handed to a worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub track_id: String,
    pub path: PathBuf,
    /// The file as catalogued when the job was claimed.
    pub content_revision: i64,
    pub size_bytes: u64,
    pub modified_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    Job(Job),
    /// Nothing can start now. Holds the time a retry becomes possible, if one
    /// is waiting.
    Nothing(Option<i64>),
}

/// How an unsuccessful job ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome<'a> {
    /// Stopped by a pause or shutdown; the attempt does not count.
    Released,
    Cancelled,
    /// May succeed later: retried until the attempts run out.
    Transient {
        code: &'a str,
        message: &'a str,
    },
    Failed {
        code: &'a str,
        message: &'a str,
    },
}

/// What analysis established about the file itself.
#[derive(Debug, Clone)]
pub struct FileFacts {
    pub content_hash: ContentDigest,
    pub duration_ms: u64,
}

/// A finished measurement: new, or one made earlier from identical audio.
#[derive(Debug)]
pub enum Finished<'a> {
    New(&'a NewAnalysis<'a>),
    Reused { analysis_id: &'a str },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueCounts {
    pub queued: u64,
    /// Queued tracks still waiting for their quick first pass.
    pub unscouted: u64,
    pub running: u64,
    pub failed: u64,
    pub cancelled: u64,
}

/// Queue a track, starting over if an earlier job for it ended badly. A
/// running job is left alone: it notices a changed file when it finishes.
pub(crate) fn enqueue(conn: &Connection, track_id: &str, now: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO analysis_jobs (track_id, status, created_at_ms, updated_at_ms)
         VALUES (?1, 'queued', ?2, ?2)
         ON CONFLICT(track_id) DO UPDATE SET status = 'queued', attempt_count = 0,
            eligible_at_ms = 0, diagnostic_code = NULL, error_message = NULL,
            updated_at_ms = excluded.updated_at_ms
         WHERE status IN ('failed', 'cancelled')",
        params![track_id, now],
    )?;
    Ok(())
}

/// The work to do for a track, as it is catalogued now.
pub(crate) fn job_of(conn: &Connection, track_id: &str) -> Result<Job> {
    Ok(conn.query_row(
        "SELECT path_display, content_revision, size_bytes, modified_at_ms
         FROM tracks WHERE id = ?1",
        [track_id],
        |r| {
            Ok(Job {
                track_id: track_id.to_owned(),
                path: PathBuf::from(r.get::<_, String>(0)?),
                content_revision: r.get(1)?,
                size_bytes: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
                modified_at_ms: r.get(3)?,
            })
        },
    )?)
}

impl Catalog {
    /// Put jobs a previous process left running back in the queue. Their
    /// attempts count, so a file that brings the process down is given up
    /// rather than retried forever.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn recover_jobs(&mut self) -> Result<()> {
        self.conn.execute(
            "UPDATE analysis_jobs SET
                status = CASE WHEN attempt_count >= ?1 THEN 'failed' ELSE 'queued' END,
                diagnostic_code = CASE WHEN attempt_count >= ?1 THEN 'analysis.interrupted' END,
                error_message = CASE WHEN attempt_count >= ?1
                    THEN 'analysis kept being interrupted' END,
                updated_at_ms = ?2
             WHERE status = 'running'",
            params![MAX_ATTEMPTS, now_ms()],
        )?;
        Ok(())
    }

    /// Take the oldest job that may run now.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn claim_job(&mut self) -> Result<Claim> {
        self.claim(None)
    }

    /// Take the job of one track, whatever its place in the queue.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn claim_job_for(&mut self, track_id: &str) -> Result<Claim> {
        self.claim(Some(track_id))
    }

    fn claim(&mut self, track_id: Option<&str>) -> Result<Claim> {
        let now = now_ms();
        let tx = self.conn.transaction()?;
        let id: Option<String> = match track_id {
            Some(t) => tx.query_row(
                "SELECT track_id FROM analysis_jobs WHERE track_id = ?1 AND status <> 'running'",
                [t],
                |r| r.get(0),
            ),
            None => tx.query_row(
                "SELECT track_id FROM analysis_jobs
                 WHERE status = 'queued' AND eligible_at_ms <= ?1
                 ORDER BY created_at_ms, track_id LIMIT 1",
                [now],
                |r| r.get(0),
            ),
        }
        .optional()?;
        let Some(id) = id else {
            let next = tx.query_row(
                "SELECT MIN(eligible_at_ms) FROM analysis_jobs WHERE status = 'queued'",
                [],
                |r| r.get(0),
            )?;
            return Ok(Claim::Nothing(next));
        };
        tx.execute(
            "UPDATE analysis_jobs SET status = 'running', attempt_count = attempt_count + 1,
                updated_at_ms = ?2 WHERE track_id = ?1",
            params![id, now],
        )?;
        let job = job_of(&tx, &id)?;
        tx.commit()?;
        Ok(Claim::Job(job))
    }

    /// Attach a finished analysis and drop its job, in one transaction. If the
    /// file changed after the job was claimed, nothing is attached and the job
    /// goes back in the queue; returns whether the result was kept.
    ///
    /// The digest may show that the file is a missing track at a new path. That
    /// track then takes over the path, and the job's track id ceases to exist.
    ///
    /// # Errors
    ///
    /// Fails on a database error; nothing is committed in that case.
    pub fn complete_job(
        &mut self,
        job: &Job,
        facts: &FileFacts,
        finished: &Finished<'_>,
    ) -> Result<bool> {
        let now = now_ms();
        let tx = self.conn.transaction()?;
        let revision: i64 = tx
            .query_row(
                "SELECT content_revision FROM tracks WHERE id = ?1",
                [&job.track_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(CatalogError::NotFound)?;
        if revision != job.content_revision {
            tx.execute(
                "UPDATE analysis_jobs SET status = 'queued', attempt_count = 0, updated_at_ms = ?2
                 WHERE track_id = ?1",
                params![job.track_id, now],
            )?;
            tx.commit()?;
            return Ok(false);
        }
        let run = match finished {
            Finished::New(new) => save_run(&tx, new, now)?,
            Finished::Reused { analysis_id } => (*analysis_id).to_owned(),
        };
        attach(&tx, &job.track_id, &run, now)?;
        tx.execute(
            "UPDATE tracks SET content_hash = ?2, duration_ms = ?3, updated_at_ms = ?4
             WHERE id = ?1",
            params![
                job.track_id,
                facts.content_hash.as_str(),
                i64::try_from(facts.duration_ms).ok(),
                now
            ],
        )?;
        tx.execute(
            "DELETE FROM analysis_jobs WHERE track_id = ?1",
            [&job.track_id],
        )?;
        tx.execute(
            "DELETE FROM track_scouts WHERE track_id = ?1",
            [&job.track_id],
        )?;
        follow(&tx, &job.track_id, now)?;
        tx.commit()?;
        Ok(true)
    }

    /// Record how a job ended without a result.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn end_job(&mut self, track_id: &str, outcome: Outcome<'_>) -> Result<()> {
        let now = now_ms();
        let (status, refund, code, message) = match outcome {
            Outcome::Released => ("queued", 1, None, None),
            Outcome::Cancelled => ("cancelled", 0, None, None),
            Outcome::Transient { code, message } => ("queued", 0, Some(code), Some(message)),
            Outcome::Failed { code, message } => ("failed", 0, Some(code), Some(message)),
        };
        let transient = matches!(outcome, Outcome::Transient { .. });
        self.conn.execute(
            "UPDATE analysis_jobs SET
                status = CASE WHEN ?6 AND attempt_count >= ?7 THEN 'failed' ELSE ?2 END,
                attempt_count = MAX(attempt_count - ?3, 0),
                eligible_at_ms = CASE WHEN ?6
                    THEN ?8 + (?9 << MAX(attempt_count - 1, 0)) ELSE 0 END,
                diagnostic_code = ?4, error_message = ?5, updated_at_ms = ?8
             WHERE track_id = ?1 AND status = 'running'",
            params![
                track_id,
                status,
                refund,
                code,
                message,
                transient,
                MAX_ATTEMPTS,
                now,
                RETRY_DELAY_MS
            ],
        )?;
        Ok(())
    }

    /// Cancel everything still waiting. Running jobs are stopped by their
    /// workers, which record it once they have.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn cancel_queued(&mut self) -> Result<()> {
        self.conn.execute(
            "UPDATE analysis_jobs SET status = 'cancelled', updated_at_ms = ?1
             WHERE status = 'queued'",
            [now_ms()],
        )?;
        Ok(())
    }

    /// Queue failed and cancelled jobs again with a fresh attempt budget.
    ///
    /// # Errors
    ///
    /// Fails on a database error.
    pub fn retry_jobs(&mut self) -> Result<()> {
        self.conn.execute(
            "UPDATE analysis_jobs SET status = 'queued', attempt_count = 0, eligible_at_ms = 0,
                diagnostic_code = NULL, error_message = NULL, updated_at_ms = ?1
             WHERE status IN ('failed', 'cancelled')",
            [now_ms()],
        )?;
        Ok(())
    }

    /// # Errors
    ///
    /// Fails on a database error.
    pub fn queue_counts(&self) -> Result<QueueCounts> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT status, COUNT(*), SUM(scout_pending) FROM analysis_jobs GROUP BY status",
        )?;
        let mut counts = QueueCounts::default();
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        for row in rows {
            let (status, n, unscouted) = row?;
            let n = u64::try_from(n).unwrap_or(0);
            match status.as_str() {
                "queued" => {
                    counts.queued = n;
                    counts.unscouted = u64::try_from(unscouted).unwrap_or(0);
                }
                "running" => counts.running = n,
                "failed" => counts.failed = n,
                _ => counts.cancelled = n,
            }
        }
        Ok(counts)
    }

    /// # Errors
    ///
    /// Fails on a database error.
    pub fn queue_paused(&self) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT paused FROM analysis_queue", [], |r| r.get(0))?)
    }

    /// # Errors
    ///
    /// Fails on a database error.
    pub fn set_queue_paused(&mut self, paused: bool) -> Result<()> {
        self.conn
            .execute("UPDATE analysis_queue SET paused = ?1", [paused])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::tests::file;

    const GONE: Outcome<'static> = Outcome::Transient {
        code: "library.io",
        message: "the file could not be read",
    };

    fn claimed(c: &mut Catalog) -> Job {
        match c.claim_job().unwrap() {
            Claim::Job(job) => job,
            Claim::Nothing(next) => panic!("no job, next at {next:?}"),
        }
    }

    fn finish(c: &mut Catalog, job: &Job) -> bool {
        let hash = ContentDigest::of_bytes(b"audio");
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
            duration_ms: 990,
        };
        c.complete_job(job, &facts, &Finished::New(&new)).unwrap()
    }

    fn state(c: &Catalog, id: &str) -> String {
        c.track(id).unwrap().analysis_state
    }

    /// Make every waiting retry possible now.
    fn skip_backoff(c: &Catalog) {
        c.conn
            .execute("UPDATE analysis_jobs SET eligible_at_ms = 0", [])
            .unwrap();
    }

    #[test]
    fn jobs_run_in_order_and_disappear_when_done() {
        let mut c = Catalog::open_in_memory().unwrap();
        let a = c.add(file("/m/a.wav"));
        let b = c.add(file("/m/b.wav"));
        let first = claimed(&mut c);
        assert_eq!(first.track_id, a);
        assert_eq!(claimed(&mut c).track_id, b);
        assert_eq!(c.claim_job().unwrap(), Claim::Nothing(None));
        assert!(finish(&mut c, &first));
        assert_eq!(state(&c, &a), "ready");
        assert_eq!(c.track(&a).unwrap().duration_ms, Some(990));
        assert_eq!(state(&c, &b), "running");
        assert_eq!(c.queue_counts().unwrap().running, 1);
        // An analyzed file is not queued again.
        c.add(file("/m/a.wav"));
        assert_eq!(state(&c, &a), "ready");
    }

    #[test]
    fn a_result_for_an_older_version_of_the_file_is_not_attached() {
        let mut c = Catalog::open_in_memory().unwrap();
        let id = c.add(file("/m/a.wav"));
        let job = claimed(&mut c);
        let mut edited = file("/m/a.wav");
        edited.size_bytes = 9;
        c.add(edited);
        assert!(!finish(&mut c, &job));
        assert_eq!(c.analysis_for_track(&id).unwrap(), None);
        let again = claimed(&mut c);
        assert_eq!(again.size_bytes, 9);
        assert!(finish(&mut c, &again));

        // Editing an analyzed file drops its measurements and queues it.
        c.add(file("/m/a.wav"));
        assert_eq!(c.analysis_for_track(&id).unwrap(), None);
        assert_eq!(state(&c, &id), "queued");
    }

    #[test]
    fn transient_failures_back_off_then_give_up() {
        let mut c = Catalog::open_in_memory().unwrap();
        let id = c.add(file("/m/a.wav"));
        for attempt in 1..=MAX_ATTEMPTS {
            claimed(&mut c);
            c.end_job(&id, GONE).unwrap();
            if attempt < MAX_ATTEMPTS {
                let Claim::Nothing(Some(next)) = c.claim_job().unwrap() else {
                    panic!("retried without waiting");
                };
                assert!(next > now_ms());
                skip_backoff(&c);
            }
        }
        assert_eq!(state(&c, &id), "failed");
        let error = c.track(&id).unwrap().analysis_error;
        assert_eq!(error.as_deref(), Some("the file could not be read"));
        c.retry_jobs().unwrap();
        assert_eq!(state(&c, &id), "queued");
        assert_eq!(c.track(&id).unwrap().analysis_error, None);
    }

    #[test]
    fn interrupted_work_resumes_but_not_forever() {
        let mut c = Catalog::open_in_memory().unwrap();
        let id = c.add(file("/m/a.wav"));
        for _ in 1..MAX_ATTEMPTS {
            claimed(&mut c);
            c.recover_jobs().unwrap();
            assert_eq!(state(&c, &id), "queued");
        }
        claimed(&mut c);
        c.recover_jobs().unwrap();
        assert_eq!(state(&c, &id), "failed");
    }

    #[test]
    fn pausing_costs_no_attempt_and_is_remembered() {
        let mut c = Catalog::open_in_memory().unwrap();
        let id = c.add(file("/m/a.wav"));
        for _ in 0..10 {
            claimed(&mut c);
            c.end_job(&id, Outcome::Released).unwrap();
        }
        assert_eq!(state(&c, &id), "queued");
        assert!(!c.queue_paused().unwrap());
        c.set_queue_paused(true).unwrap();
        assert!(c.queue_paused().unwrap());
    }

    #[test]
    fn cancelling_leaves_running_jobs_to_their_workers() {
        let mut c = Catalog::open_in_memory().unwrap();
        let a = c.add(file("/m/a.wav"));
        let b = c.add(file("/m/b.wav"));
        claimed(&mut c);
        c.cancel_queued().unwrap();
        assert_eq!(
            (state(&c, &a), state(&c, &b)),
            ("running".into(), "cancelled".into())
        );
        c.end_job(&a, Outcome::Cancelled).unwrap();
        assert_eq!(c.queue_counts().unwrap().cancelled, 2);
        assert_eq!(c.claim_job().unwrap(), Claim::Nothing(None));
    }
}
