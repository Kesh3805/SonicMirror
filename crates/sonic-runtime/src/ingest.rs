//! Background import and analysis (ADR-007).
//!
//! ```text
//! folders, files ─► scan thread ─► catalog ─► analysis workers ─► catalog
//!                   headers, tags   (tracks,   1. quick pass       (results)
//!                                   job queue) 2. hash, decode, measure
//! ```
//!
//! The queue lives in the catalog, so work survives the process. Threads only
//! hold the job they are on, which keeps memory independent of library size.

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sonic_catalog::{Claim, Job, Outcome, QueueCounts, Source};
use sonic_core::analysis::AnalysisError;

use crate::library::{LibraryService, Result, RuntimeError};
use crate::scan::{ScanOutcome, ScanProgress, ScanReport, name_of, scan_files, scan_folder};

/// Shortest time between two reports of activity.
const PUBLISH_INTERVAL: Duration = Duration::from_millis(250);
/// Wait before touching a catalog that just failed.
const CATALOG_RETRY: Duration = Duration::from_secs(1);

/// What the background is doing, for the interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    /// Grows with every report, so an older one can be told apart.
    pub revision: u64,
    pub scan: Option<ScanProgress>,
    pub last_scan: Option<ScanReport>,
    pub paused: bool,
    pub jobs: QueueCounts,
}

#[derive(Debug)]
enum Request {
    Folder(Source),
    Files(Vec<PathBuf>),
}

/// What a worker does next. Quick passes go first, so that everything found
/// so far becomes searchable before anything is measured in depth.
enum Work {
    Scout(Job),
    Analysis(Job, Arc<AtomicBool>),
}

/// Why a running job was told to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Release,
    Cancel,
}

#[derive(Debug)]
struct Running {
    cancelled: Arc<AtomicBool>,
    stop: Option<Stop>,
}

#[derive(Debug, Default)]
struct State {
    requests: VecDeque<Request>,
    scan: Option<ScanProgress>,
    last_scan: Option<ScanReport>,
    running: HashMap<String, Running>,
    paused: bool,
    shutdown: bool,
    /// Something changed since the last report.
    dirty: bool,
    revision: u64,
}

#[derive(Debug)]
struct Inner {
    library: Arc<LibraryService>,
    state: Mutex<State>,
    wake: Condvar,
    scan_cancelled: AtomicBool,
    /// Interrupts scouts, which are too short to be worth cancelling one by one.
    stopping: AtomicBool,
}

/// Owns the scan thread and the analysis workers. Dropping it stops them;
/// unfinished work resumes when the catalog is next opened.
#[derive(Debug)]
pub struct Ingest {
    inner: Arc<Inner>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

/// Workers for a machine with `cores` logical processors: two are left for the
/// interface and playback, and four bound the memory in use.
fn worker_count(cores: usize) -> usize {
    cores.saturating_sub(2).clamp(1, 4)
}

impl Ingest {
    /// Recover interrupted work and start. `report` is called from a background
    /// thread after changes, at most four times a second, and always with the
    /// latest state.
    ///
    /// # Errors
    ///
    /// Fails if the queue cannot be read or a thread cannot start.
    pub fn start(
        library: Arc<LibraryService>,
        report: impl Fn(&Activity) + Send + 'static,
    ) -> Result<Self> {
        let cores = thread::available_parallelism().map_or(1, std::num::NonZero::get);
        Self::with_workers(library, worker_count(cores), report)
    }

    fn with_workers(
        library: Arc<LibraryService>,
        workers: usize,
        report: impl Fn(&Activity) + Send + 'static,
    ) -> Result<Self> {
        let state = {
            let mut catalog = library.catalog();
            catalog.recover_jobs()?;
            State {
                requests: catalog
                    .pending_scans()?
                    .into_iter()
                    .map(Request::Folder)
                    .collect(),
                paused: catalog.queue_paused()?,
                ..State::default()
            }
        };
        let ingest = Self {
            inner: Arc::new(Inner {
                library,
                state: Mutex::new(state),
                wake: Condvar::new(),
                scan_cancelled: AtomicBool::new(false),
                stopping: AtomicBool::new(false),
            }),
            threads: Mutex::new(Vec::new()),
        };
        ingest.spawn("scan", Inner::scan_loop)?;
        ingest.spawn("activity", move |inner| inner.report_loop(&report))?;
        for _ in 0..workers {
            ingest.spawn("analysis", Inner::work_loop)?;
        }
        Ok(ingest)
    }

    fn spawn(&self, name: &str, run: impl FnOnce(&Inner) + Send + 'static) -> Result<()> {
        let inner = Arc::clone(&self.inner);
        let thread = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || run(&inner))?;
        lock(&self.threads).push(thread);
        Ok(())
    }

    /// Import a folder, or look through it again for changes.
    ///
    /// # Errors
    ///
    /// Fails if the folder does not exist or cannot be recorded.
    pub fn add_folder(&self, folder: &Path) -> Result<()> {
        let folder = folder.canonicalize()?;
        let source = self.inner.library.catalog().request_scan(&folder)?;
        self.inner
            .change(|s| s.requests.push_back(Request::Folder(source)));
        Ok(())
    }

    /// Import individual files.
    pub fn add_files(&self, files: Vec<PathBuf>) {
        if !files.is_empty() {
            self.inner
                .change(|s| s.requests.push_back(Request::Files(files)));
        }
    }

    /// Hold or continue analysis; remembered across restarts. Tracks being
    /// measured start over when it continues. Scans are not affected.
    ///
    /// # Errors
    ///
    /// Fails if the choice cannot be saved.
    pub fn set_paused(&self, paused: bool) -> Result<()> {
        self.inner.library.catalog().set_queue_paused(paused)?;
        self.inner.change(|s| {
            s.paused = paused;
            if paused {
                s.stop_running(Stop::Release);
            }
        });
        Ok(())
    }

    /// Stop scanning and drop all waiting analysis. Tracks already found stay
    /// in the library and can be measured later with [`Self::retry`].
    ///
    /// # Errors
    ///
    /// Fails if the queue cannot be written.
    pub fn cancel(&self) -> Result<()> {
        // Held throughout, so no worker can claim a job in between.
        let mut state = lock(&self.inner.state);
        if state.scan.is_some() {
            self.inner.scan_cancelled.store(true, Ordering::Relaxed);
        }
        state.stop_running(Stop::Cancel);
        state.dirty = true;
        self.inner.wake.notify_all();
        let mut catalog = self.inner.library.catalog();
        for request in state.requests.drain(..) {
            if let Request::Folder(source) = request {
                catalog.finish_scan(&source.id, &[])?;
            }
        }
        Ok(catalog.cancel_queued()?)
    }

    /// Queue failed and cancelled tracks again.
    ///
    /// # Errors
    ///
    /// Fails if the queue cannot be written.
    pub fn retry(&self) -> Result<()> {
        self.inner.library.catalog().retry_jobs()?;
        self.inner.change(|_| {});
        Ok(())
    }

    /// # Errors
    ///
    /// Fails if the queue cannot be read.
    pub fn activity(&self) -> Result<Activity> {
        self.inner.activity()
    }

    /// Stop all threads and wait for them. Running jobs go back in the queue.
    pub fn shutdown(&self) {
        self.inner.change(|s| {
            s.shutdown = true;
            s.stop_running(Stop::Release);
        });
        self.inner.scan_cancelled.store(true, Ordering::Relaxed);
        self.inner.stopping.store(true, Ordering::Relaxed);
        for t in std::mem::take(&mut *lock(&self.threads)) {
            // A thread that panicked has nothing left to stop.
            let _ = t.join();
        }
    }
}

impl Drop for Ingest {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Nothing here is left half-changed by a panic, so a poisoned lock is usable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    fn stop_running(&mut self, stop: Stop) {
        for job in self.running.values_mut() {
            // A cancellation is final; a pause that follows does not undo it.
            if job.stop != Some(Stop::Cancel) {
                job.stop = Some(stop);
            }
            job.cancelled.store(true, Ordering::Relaxed);
        }
    }
}

// Lock order: state, then catalog. Nothing takes the state while holding the
// catalog.
impl Inner {
    fn change(&self, f: impl FnOnce(&mut State)) {
        let mut state = lock(&self.state);
        f(&mut state);
        state.dirty = true;
        self.wake.notify_all();
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.wake
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn wait_for<'a>(&self, state: MutexGuard<'a, State>, time: Duration) -> MutexGuard<'a, State> {
        self.wake
            .wait_timeout(state, time)
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }

    fn activity(&self) -> Result<Activity> {
        let mut state = lock(&self.state);
        let jobs = self.library.catalog().queue_counts()?;
        state.revision += 1;
        Ok(Activity {
            revision: state.revision,
            scan: state.scan.clone(),
            last_scan: state.last_scan.clone(),
            paused: state.paused,
            jobs,
        })
    }

    fn report_loop(&self, report: &dyn Fn(&Activity)) {
        loop {
            {
                let mut state = lock(&self.state);
                while !state.dirty && !state.shutdown {
                    state = self.wait(state);
                }
                if state.shutdown {
                    return;
                }
                state.dirty = false;
            }
            if let Ok(activity) = self.activity() {
                report(&activity);
            }
            thread::sleep(PUBLISH_INTERVAL);
        }
    }

    fn scan_loop(&self) {
        loop {
            let request = {
                let mut state = lock(&self.state);
                loop {
                    if state.shutdown {
                        return;
                    }
                    if let Some(request) = state.requests.pop_front() {
                        self.scan_cancelled.store(false, Ordering::Relaxed);
                        state.scan = Some(ScanProgress {
                            folder: match &request {
                                Request::Folder(source) => Some(name_of(&source.path)),
                                Request::Files(_) => None,
                            },
                            files: 0,
                        });
                        state.dirty = true;
                        self.wake.notify_all();
                        break request;
                    }
                    state = self.wait(state);
                }
            };
            let progress = |files| {
                self.change(|s| {
                    if let Some(scan) = &mut s.scan {
                        scan.files = files;
                    }
                });
            };
            let cancelled = &self.scan_cancelled;
            let result = catch_unwind(AssertUnwindSafe(|| match &request {
                Request::Folder(source) => scan_folder(&self.library, source, cancelled, &progress),
                Request::Files(paths) => scan_files(&self.library, paths, cancelled, &progress),
            }));
            let mut state = lock(&self.state);
            let folder = state.scan.take().and_then(|s| s.folder);
            let report = match result {
                Ok(Ok(report)) => report,
                _ => ScanReport {
                    folder,
                    outcome: ScanOutcome::Failed,
                    added: 0,
                    updated: 0,
                    unchanged: 0,
                    moved: 0,
                    missing: 0,
                    skipped: 0,
                    skipped_files: Vec::new(),
                },
            };
            if report.outcome == ScanOutcome::Cancelled && !state.shutdown {
                let mut catalog = self.library.catalog();
                if let Request::Folder(source) = &request {
                    let _ = catalog.finish_scan(&source.id, &[]);
                }
                // Files recorded just as the user cancelled were queued too
                // late to be cancelled with the rest.
                let _ = catalog.cancel_queued();
            }
            state.last_scan = Some(report);
            state.dirty = true;
            self.wake.notify_all();
        }
    }

    fn work_loop(&self) {
        while let Some(work) = self.next_work() {
            let (job, cancelled) = match work {
                Work::Analysis(job, cancelled) => (job, cancelled),
                Work::Scout(job) => {
                    // A failure shows again, and is reported, in the analysis.
                    let _ = catch_unwind(AssertUnwindSafe(|| {
                        self.library.run_scout(&job, &self.stopping)
                    }));
                    self.change(|_| {});
                    continue;
                }
            };
            let result = catch_unwind(AssertUnwindSafe(|| self.library.run_job(&job, &cancelled)));
            // Stays registered until the outcome is stored, so a pause or
            // cancellation meanwhile is not lost.
            let mut state = lock(&self.state);
            let stop = state.running.remove(&job.track_id).and_then(|r| r.stop);
            // If this write fails the job stays marked as running, and is
            // recovered at the next start.
            let _ = self.settle(&job, result, stop);
            state.dirty = true;
            self.wake.notify_all();
        }
    }

    fn next_work(&self) -> Option<Work> {
        let mut state = lock(&self.state);
        loop {
            if state.shutdown {
                return None;
            }
            if state.paused {
                state = self.wait(state);
                continue;
            }
            let claim = {
                let mut catalog = self.library.catalog();
                if let Ok(Some(job)) = catalog.claim_scout() {
                    return Some(Work::Scout(job));
                }
                catalog.claim_job()
            };
            state = match claim {
                Ok(Claim::Job(job)) => {
                    let cancelled = Arc::new(AtomicBool::new(false));
                    state.running.insert(
                        job.track_id.clone(),
                        Running {
                            cancelled: Arc::clone(&cancelled),
                            stop: None,
                        },
                    );
                    state.dirty = true;
                    self.wake.notify_all();
                    return Some(Work::Analysis(job, cancelled));
                }
                Ok(Claim::Nothing(None)) => self.wait(state),
                Ok(Claim::Nothing(Some(at))) => self.wait_for(state, until(at)),
                Err(_) => self.wait_for(state, CATALOG_RETRY),
            };
        }
    }

    fn settle(
        &self,
        job: &Job,
        result: thread::Result<Result<bool>>,
        stop: Option<Stop>,
    ) -> Result<()> {
        let error = match result {
            // Attached, or queued again for a newer version of the file.
            Ok(Ok(_)) => return Ok(()),
            Ok(Err(e)) => Some(e),
            Err(_) => None,
        };
        let message = error.as_ref().map(ToString::to_string);
        let outcome = match (&error, &message) {
            (Some(RuntimeError::Analysis(AnalysisError::Cancelled)), _) => {
                if stop == Some(Stop::Cancel) {
                    Outcome::Cancelled
                } else {
                    Outcome::Released
                }
            }
            (Some(e), Some(message)) if e.recoverable() => Outcome::Transient {
                code: e.code(),
                message,
            },
            (Some(e), Some(message)) => Outcome::Failed {
                code: e.code(),
                message,
            },
            _ => Outcome::Failed {
                code: "analysis.internal",
                message: "analysis stopped unexpectedly",
            },
        };
        Ok(self.library.catalog().end_job(&job.track_id, outcome)?)
    }
}

/// Time from now until `at_ms`, with a floor so a clock change cannot spin.
fn until(at_ms: i64) -> Duration {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    Duration::from_millis(u64::try_from(at_ms - now).unwrap_or(0).max(10))
}

#[cfg(test)]
mod tests;
