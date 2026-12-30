//! Read-only discovery of audio files. A scan reads headers and tags only, so
//! tracks can be listed and played long before they are measured.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::Serialize;
use sonic_catalog::{ScanPass, ScannedFile, Seen, Source};
use sonic_core::analysis::AnalysisError;
use sonic_core::media::DecodedStream;
use sonic_core::media::metadata::read_metadata;

use crate::library::{LibraryService, Result, RuntimeError};

/// Extensions worth opening. Content is still probed; the extension never
/// decides the format.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "wave", "ogg", "oga", "m4a", "mp4", "aif", "aiff",
];

/// Deepest folder nesting followed below the imported folder.
const MAX_DEPTH: usize = 128;
/// Files recorded per transaction.
const BATCH: usize = 100;
/// Longest a found file waits to appear in the catalog.
const BATCH_AGE: Duration = Duration::from_millis(500);
/// Skipped files named in a report; all of them are counted.
pub const MAX_NAMED_SKIPS: usize = 20;

/// A scan under way.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    /// Folder name only, never the path. `None` for individually chosen files.
    pub folder: Option<String>,
    /// Audio files met so far.
    pub files: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanOutcome {
    Complete,
    /// Part of the folder could not be read.
    Incomplete,
    Cancelled,
    /// The folder itself could not be read.
    Unavailable,
    /// The catalog could not be written.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedFile {
    pub file_name: String,
    pub message: String,
}

/// What a finished scan did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub folder: Option<String>,
    pub outcome: ScanOutcome,
    pub added: u64,
    pub updated: u64,
    pub unchanged: u64,
    /// Files found again under a new path. Those not measured yet when the scan
    /// ends are recognised later and not counted here.
    pub moved: u64,
    /// Files known from before that are no longer there.
    pub missing: u64,
    pub skipped: u64,
    /// The first [`MAX_NAMED_SKIPS`] of them.
    pub skipped_files: Vec<SkippedFile>,
}

pub(crate) fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Size and modification time in milliseconds.
pub(crate) fn stamp(path: &Path) -> Result<(u64, Option<i64>)> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(RuntimeError::NotAFile);
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok());
    Ok((meta.len(), modified))
}

/// Open a file for decoding, using its extension as a hint.
pub(crate) fn open_stream(path: &Path) -> Result<DecodedStream> {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    Ok(
        DecodedStream::open(Box::new(File::open(path)?), extension.as_deref())
            .map_err(AnalysisError::from)?,
    )
}

/// Read a file's tags and header. `path` must be canonical.
pub(crate) fn inspect(path: &Path) -> Result<ScannedFile> {
    // The catalog stores paths as text, so one that is not text could never
    // be opened again.
    if path.to_str().is_none() {
        return Err(RuntimeError::UnsupportedName);
    }
    let (size_bytes, modified_at_ms) = stamp(path)?;
    let stream = open_stream(path)?;
    let p = stream.properties();
    Ok(ScannedFile {
        path: path.to_owned(),
        size_bytes,
        modified_at_ms,
        metadata: read_metadata(File::open(path)?),
        duration_ms: p
            .declared_frames
            .and_then(|f| f.checked_mul(1000))
            .map(|f| f / u64::from(p.sample_rate.max(1))),
        sample_rate_hz: Some(p.sample_rate),
        channel_count: Some(p.channels),
        codec: Some(p.codec.clone()),
    })
}

fn is_audio(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        AUDIO_EXTENSIONS
            .iter()
            .any(|a| e.eq_ignore_ascii_case(std::ffi::OsStr::new(a)))
    })
}

/// Collects files into batches and keeps the tally.
struct Recorder<'a> {
    library: &'a LibraryService,
    pass: Option<ScanPass<'a>>,
    batch: Vec<Seen>,
    since: Instant,
    report: ScanReport,
    files: u64,
    progress: &'a dyn Fn(u64),
}

impl<'a> Recorder<'a> {
    fn new(
        library: &'a LibraryService,
        folder: Option<String>,
        pass: Option<ScanPass<'a>>,
        progress: &'a dyn Fn(u64),
    ) -> Self {
        Self {
            library,
            pass,
            batch: Vec::with_capacity(BATCH),
            since: Instant::now(),
            report: ScanReport {
                folder,
                outcome: ScanOutcome::Complete,
                added: 0,
                updated: 0,
                unchanged: 0,
                moved: 0,
                missing: 0,
                skipped: 0,
                skipped_files: Vec::new(),
            },
            files: 0,
            progress,
        }
    }

    fn file(&mut self, path: &Path) -> Result<()> {
        self.files += 1;
        let seen = stamp(path).and_then(|(size, modified)| {
            Ok(
                match self
                    .library
                    .catalog()
                    .unchanged_track(path, size, modified)?
                {
                    Some(id) => Seen::Unchanged(id),
                    None => Seen::File(Box::new(inspect(path)?)),
                },
            )
        });
        match seen {
            Ok(seen) => self.batch.push(seen),
            Err(RuntimeError::Catalog(e)) => return Err(e.into()),
            Err(e) => self.skip(path, &e),
        }
        if self.batch.len() >= BATCH || self.since.elapsed() >= BATCH_AGE {
            self.flush()?;
        }
        Ok(())
    }

    fn skip(&mut self, path: &Path, why: &RuntimeError) {
        self.report.skipped += 1;
        if self.report.skipped_files.len() < MAX_NAMED_SKIPS {
            self.report.skipped_files.push(SkippedFile {
                file_name: name_of(path),
                message: why.to_string(),
            });
        }
    }

    fn flush(&mut self) -> Result<()> {
        let done = self.library.catalog().register(&self.batch, self.pass)?;
        self.report.added += done.added;
        self.report.updated += done.updated;
        self.report.unchanged += done.unchanged;
        self.batch.clear();
        self.since = Instant::now();
        (self.progress)(self.files);
        Ok(())
    }
}

/// Add individually chosen files.
pub(crate) fn scan_files(
    library: &LibraryService,
    paths: &[PathBuf],
    cancelled: &AtomicBool,
    progress: &dyn Fn(u64),
) -> Result<ScanReport> {
    let mut rec = Recorder::new(library, None, None, progress);
    for path in paths {
        if cancelled.load(Ordering::Relaxed) {
            rec.report.outcome = ScanOutcome::Cancelled;
            break;
        }
        match path.canonicalize() {
            Ok(path) => rec.file(&path)?,
            Err(e) => rec.skip(path, &e.into()),
        }
    }
    rec.flush()?;
    Ok(rec.report)
}

/// Walk a folder and record its audio files. Links are not followed, so a
/// scan cannot leave the folder or loop. Files known from an earlier scan are
/// marked missing only when the whole folder was read and they are confirmed
/// gone; an unplugged drive changes nothing. A cancelled scan stays pending.
pub(crate) fn scan_folder(
    library: &LibraryService,
    source: &Source,
    cancelled: &AtomicBool,
    progress: &dyn Fn(u64),
) -> Result<ScanReport> {
    let generation = library.catalog().begin_scan(&source.id)?;
    let pass = ScanPass {
        source_id: &source.id,
        generation,
    };
    let mut rec = Recorder::new(library, Some(name_of(&source.path)), Some(pass), progress);
    let mut folders = vec![(source.path.clone(), 0)];
    'walk: while let Some((folder, depth)) = folders.pop() {
        let Ok(entries) =
            fs::read_dir(&folder).and_then(Iterator::collect::<std::io::Result<Vec<_>>>)
        else {
            rec.report.outcome = if depth == 0 {
                ScanOutcome::Unavailable
            } else {
                ScanOutcome::Incomplete
            };
            continue;
        };
        let mut paths: Vec<_> = entries
            .into_iter()
            .filter_map(|e| Some((e.path(), e.file_type().ok()?)))
            .collect();
        paths.sort_by(|a, b| a.0.cmp(&b.0));
        let mut inner = Vec::new();
        for (path, kind) in paths {
            if cancelled.load(Ordering::Relaxed) {
                rec.report.outcome = ScanOutcome::Cancelled;
                break 'walk;
            }
            if kind.is_dir() {
                if depth < MAX_DEPTH {
                    inner.push((path, depth + 1));
                } else {
                    rec.report.outcome = ScanOutcome::Incomplete;
                }
            } else if kind.is_file() && is_audio(&path) {
                rec.file(&path)?;
            }
        }
        folders.extend(inner.into_iter().rev());
    }
    rec.flush()?;
    if rec.report.outcome == ScanOutcome::Cancelled {
        // Whether it should run again is the caller's to say.
        return Ok(rec.report);
    }
    let mut missing = Vec::new();
    if rec.report.outcome == ScanOutcome::Complete {
        for (id, path) in library.catalog().unseen(pass)? {
            if matches!(path.try_exists(), Ok(false)) {
                missing.push(id);
            }
        }
    }
    rec.report.moved = library.catalog().finish_scan(&source.id, &missing)?;
    rec.report.missing = missing.len() as u64 - rec.report.moved;
    Ok(rec.report)
}
