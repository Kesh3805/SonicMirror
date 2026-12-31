//! Library service: import a local file, analyze it and serve the results.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use sonic_catalog::artifacts::{ArtifactKind, ArtifactStore};
use sonic_catalog::{
    Catalog, CatalogError, Claim, CollectionSummary, FileFacts, Finished, Job, MembershipChange,
    NewAnalysis, NewAtlasSnapshot, Outcome, Seen, StoredAnalysis, StoredScout, TrackRecord,
};
use sonic_core::analysis::{self, AnalysisError, ENGINE_VERSION, FEATURE_SCHEMA_VERSION};
use sonic_core::decomposition::{Part, decompose};
use sonic_core::domain::{ContentDigest, cache_key};
use sonic_core::dsp::hpss;
use sonic_core::dsp::spectral::SpectralConfig;
use sonic_core::dsp::spectrogram::{self, Spectrogram};
use sonic_core::dsp::streams::Streams;
use sonic_core::dsp::waveform::{BASE_BUCKET_MS, WaveformEnvelope};
use sonic_core::media::MediaError;

use sonic_core::scout::scout;
use sonic_core::similarity::vector::texture_vector;

use crate::scan::{inspect, open_stream, stamp};
use crate::texture::{self, TextureSearch};

/// Most buckets a single waveform request may return.
pub const MAX_WAVEFORM_BUCKETS: usize = 8192;
/// Bounds on a spectrogram request (columns × bands cells).
pub const MAX_SPECTROGRAM_COLUMNS: usize = 2048;
pub const MAX_SPECTROGRAM_BANDS: usize = 256;

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("the selected item is not a readable file")]
    NotAFile,
    #[error("the file could not be read")]
    Io(#[from] std::io::Error),
    #[error("the file changed while it was being read")]
    Changed,
    #[error("the file name cannot be stored")]
    UnsupportedName,
    #[error(transparent)]
    Analysis(#[from] AnalysisError),
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    #[error("this track has not been analyzed")]
    NotAnalyzed,
    #[error("what was measured from this track is missing or unreadable")]
    ArtifactUnavailable,
    #[error("this track is not on the Atlas")]
    NotOnMap,
    #[error("a track cannot be compared with itself")]
    SameTrack,
}

impl RuntimeError {
    /// Stable code for the IPC error contract.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotAFile => "library.not_a_file",
            Self::Io(_) => "library.io",
            Self::Changed => "library.changed",
            Self::UnsupportedName => "library.unsupported_name",
            Self::Analysis(e) => e.code(),
            Self::Catalog(e) => e.code(),
            Self::NotAnalyzed => "analysis.not_analyzed",
            Self::ArtifactUnavailable => "analysis.artifact_unavailable",
            Self::NotOnMap => "atlas.not_on_map",
            Self::SameTrack => "comparison.same_track",
        }
    }

    /// Whether retrying the same operation could succeed.
    pub fn recoverable(&self) -> bool {
        matches!(
            self,
            Self::Io(_)
                | Self::Changed
                | Self::ArtifactUnavailable
                | Self::Catalog(CatalogError::Database(_))
                | Self::Analysis(AnalysisError::Media(MediaError::Io(_)))
        )
    }
}

pub type Result<T> = std::result::Result<T, RuntimeError>;

/// Waveform buckets for a viewport, from real sample extrema.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveformView {
    pub duration_ms: u64,
    pub bucket_duration_ms: f64,
    pub min: Vec<f32>,
    pub max: Vec<f32>,
}

/// A bounded spectrogram image with its scale. `cells` holds `columns × bands`
/// quantized levels, column-major with band 0 lowest; level `v` is
/// `floor_db + v × step_db` dB relative to a full-scale sine in one bin.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpectrogramView {
    pub duration_ms: u64,
    pub max_hz: f64,
    pub floor_db: f64,
    pub step_db: f64,
    pub reference: &'static str,
    pub columns: usize,
    pub bands: usize,
    pub cells: Vec<u8>,
}

/// One part of a separated track.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartView {
    pub waveform: WaveformView,
    pub spectrogram: SpectrogramView,
}

/// A track split by median filtering: a derived estimate, not its stems.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecompositionView {
    pub harmonic: PartView,
    pub percussive: PartView,
    pub residual: PartView,
    pub algorithm_version: &'static str,
}

/// Coordinates catalog, artifacts and the analysis engine.
#[derive(Debug)]
pub struct LibraryService {
    catalog: Mutex<Catalog>,
    artifacts: ArtifactStore,
}

impl LibraryService {
    pub fn new(catalog: Catalog, artifacts: ArtifactStore) -> Self {
        Self {
            catalog: Mutex::new(catalog),
            artifacts,
        }
    }

    /// Open the catalog and artifact cache under an application data directory.
    ///
    /// # Errors
    ///
    /// Fails if the directory, database or cache cannot be created.
    pub fn open(data_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        let catalog = Catalog::open(&data_dir.join("catalog.sqlite"))?;
        let artifacts = ArtifactStore::open(data_dir.join("artifacts"))?;
        Ok(Self::new(catalog, artifacts))
    }

    pub(crate) fn catalog(&self) -> std::sync::MutexGuard<'_, Catalog> {
        // A panic while holding the lock cannot leave SQLite half-written
        // (every write is a transaction), so a poisoned lock is safe to reuse.
        self.catalog
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Import one local file and analyze it before returning. The file is only
    /// ever opened for reading. Returns the catalog track id.
    ///
    /// # Errors
    ///
    /// Fails if the path is not a readable file, the media cannot be decoded,
    /// analysis is cancelled, or the catalog cannot be written.
    pub fn import_and_analyze(&self, path: &Path, cancelled: &AtomicBool) -> Result<String> {
        let path = path.canonicalize().map_err(|_| RuntimeError::NotAFile)?;
        let id = self.register(&path)?;
        let claim = self.catalog().claim_job_for(&id)?;
        if let Claim::Job(job) = claim
            && let Err(e) = self.run_job(&job, cancelled)
        {
            let outcome = Outcome::Failed {
                code: e.code(),
                message: &e.to_string(),
            };
            self.catalog().end_job(&id, outcome)?;
            return Err(e);
        }
        // The file may turn out to be a known track that was moved.
        Ok(self.catalog().track_id_at(&path)?.unwrap_or(id))
    }

    /// Record one file as it is now and queue it if it needs measuring.
    pub(crate) fn register(&self, path: &Path) -> Result<String> {
        let file = Seen::File(Box::new(inspect(path)?));
        let mut done = self.catalog().register(&[file], None)?;
        Ok(done.track_ids.remove(0))
    }

    /// Measure the file of a claimed job and attach the result, reusing an
    /// earlier measurement of identical bytes. Returns false if a newer version
    /// of the file was catalogued meanwhile and the job was queued again.
    pub(crate) fn run_job(&self, job: &Job, cancelled: &AtomicBool) -> Result<bool> {
        let before = stamp(&job.path)?;
        if before != (job.size_bytes, job.modified_at_ms) {
            self.register(&job.path)?;
            return Err(RuntimeError::Changed);
        }
        let reader = Cancellable {
            inner: File::open(&job.path)?,
            cancelled,
        };
        let content_hash = match ContentDigest::of_reader(reader) {
            Err(_) if cancelled.load(Ordering::Relaxed) => {
                return Err(AnalysisError::Cancelled.into());
            }
            other => other?,
        };
        let config_json = canonical_config();
        let key = cache_key(
            &content_hash,
            ENGINE_VERSION,
            FEATURE_SCHEMA_VERSION,
            &config_json,
        );
        if let Some((analysis_id, duration_ms)) = self.measured_before(&key)? {
            let facts = FileFacts {
                content_hash,
                duration_ms,
            };
            let reused = Finished::Reused {
                analysis_id: &analysis_id,
            };
            return Ok(self.catalog().complete_job(job, &facts, &reused)?);
        }

        let output = analysis::analyze(&mut open_stream(&job.path)?, cancelled)?;
        let waveform = output.waveform.to_bytes();
        let spectrogram = output.spectrogram.to_bytes();
        let streams = output.streams.to_bytes();
        let artifacts = [
            self.artifacts
                .write(ArtifactKind::Waveform, &key, &waveform)?,
            self.artifacts
                .write(ArtifactKind::Spectrogram, &key, &spectrogram)?,
            self.artifacts
                .write(ArtifactKind::Streams, &key, &streams)?,
        ];
        // The digest and the measurements must describe the same bytes.
        if stamp(&job.path)? != before {
            return Err(RuntimeError::Changed);
        }
        let new = NewAnalysis {
            cache_key: &key,
            content_hash: &content_hash,
            engine_version: output.engine_version,
            feature_schema_version: output.feature_schema_version,
            configuration_json: &config_json,
            features: &output.features,
            artifacts: &artifacts,
        };
        let facts = FileFacts {
            content_hash: content_hash.clone(),
            duration_ms: output.waveform.duration_ms(),
        };
        Ok(self
            .catalog()
            .complete_job(job, &facts, &Finished::New(&new))?)
    }

    /// Sample the file of a waiting job so it can be searched by texture before
    /// its turn comes. Whatever goes wrong here is left for the full analysis
    /// to report.
    pub(crate) fn run_scout(&self, job: &Job, cancelled: &AtomicBool) -> Result<()> {
        if stamp(&job.path)? != (job.size_bytes, job.modified_at_ms) {
            return Err(RuntimeError::Changed);
        }
        if let Some(heard) = scout(&mut open_stream(&job.path)?, cancelled)? {
            let searchable = texture_vector(&heard.features).is_ok();
            self.catalog().save_scout(job, &heard, searchable)?;
        }
        Ok(())
    }

    /// An earlier run for this cache key whose artifacts are all still there,
    /// and the duration it measured.
    fn measured_before(&self, key: &str) -> Result<Option<(String, u64)>> {
        let (id, paths) = {
            let catalog = self.catalog();
            let Some(id) = catalog.analysis_id_for_cache_key(key)? else {
                return Ok(None);
            };
            let paths = catalog.artifact_paths(&id)?;
            (id, paths)
        };
        if !paths.iter().all(|p| self.artifacts.exists(p)) {
            return Ok(None);
        }
        let duration = paths
            .iter()
            .filter_map(|p| self.artifacts.read(p).ok())
            .find_map(|bytes| WaveformEnvelope::from_bytes(&bytes).ok())
            .map(|envelope| envelope.duration_ms());
        Ok(duration.map(|d| (id, d)))
    }

    /// # Errors
    ///
    /// Fails on a catalog error.
    pub fn tracks(&self) -> Result<Vec<TrackRecord>> {
        Ok(self.catalog().tracks()?)
    }

    /// # Errors
    ///
    /// Fails if the track does not exist.
    pub fn track(&self, id: &str) -> Result<TrackRecord> {
        Ok(self.catalog().track(id)?)
    }

    /// # Errors
    ///
    /// Fails on a catalog error.
    pub fn analysis(&self, track_id: &str) -> Result<Option<StoredAnalysis>> {
        Ok(self.catalog().analysis_for_track(track_id)?)
    }

    /// What the quick first pass heard, for a track not analyzed yet.
    ///
    /// # Errors
    ///
    /// Fails on a catalog error.
    pub fn preview(&self, track_id: &str) -> Result<Option<StoredScout>> {
        Ok(self.catalog().scout_for_track(track_id)?)
    }

    /// The `k` tracks closest in texture, among all heard so far.
    ///
    /// # Errors
    ///
    /// Fails if the track does not exist.
    pub fn texture_search(&self, track_id: &str, k: usize) -> Result<TextureSearch> {
        let (track, rows) = {
            let catalog = self.catalog();
            (catalog.track(track_id)?, catalog.texture_rows()?)
        };
        Ok(texture::search(&track, &rows, k.min(MAX_NEIGHBOURS)))
    }

    /// Envelope buckets for the whole track at roughly `target_buckets`
    /// resolution (never coarser than requested).
    ///
    /// # Errors
    ///
    /// Fails if the track is not analyzed or its artifact cannot be read.
    pub fn waveform(&self, track_id: &str, target_buckets: usize) -> Result<WaveformView> {
        let path = self
            .analysis(track_id)?
            .and_then(|a| a.waveform_path)
            .ok_or(RuntimeError::NotAnalyzed)?;
        let bytes = self
            .artifacts
            .read(&path)
            .map_err(|_| RuntimeError::ArtifactUnavailable)?;
        let envelope =
            WaveformEnvelope::from_bytes(&bytes).map_err(|_| RuntimeError::ArtifactUnavailable)?;
        Ok(view(
            &envelope,
            target_buckets.clamp(1, MAX_WAVEFORM_BUCKETS),
        ))
    }
}

impl LibraryService {
    /// The spectrogram downsampled to at most `columns × bands` cells, keeping
    /// the loudest cell of each block.
    ///
    /// # Errors
    ///
    /// Fails if the track is not analyzed or its artifact cannot be read.
    pub fn spectrogram(
        &self,
        track_id: &str,
        columns: usize,
        bands: usize,
    ) -> Result<SpectrogramView> {
        let path = self
            .analysis(track_id)?
            .and_then(|a| a.spectrogram_path)
            .ok_or(RuntimeError::NotAnalyzed)?;
        let bytes = self
            .artifacts
            .read(&path)
            .map_err(|_| RuntimeError::ArtifactUnavailable)?;
        let full =
            Spectrogram::from_bytes(&bytes).map_err(|_| RuntimeError::ArtifactUnavailable)?;
        Ok(spectrogram_view(&full, columns, bands))
    }

    /// The stored streams of a track, which everything in [`crate::lanes`] is
    /// computed from.
    pub(crate) fn streams(&self, track_id: &str) -> Result<Streams> {
        let path = self
            .analysis(track_id)?
            .and_then(|a| a.streams_path)
            .ok_or(RuntimeError::NotAnalyzed)?;
        let bytes = self
            .artifacts
            .read(&path)
            .map_err(|_| RuntimeError::ArtifactUnavailable)?;
        Streams::from_bytes(&bytes).map_err(|_| RuntimeError::ArtifactUnavailable)
    }

    /// Split a track into its harmonic, percussive and residual parts. This
    /// decodes the whole file again; nothing is stored.
    ///
    /// # Errors
    ///
    /// Fails if the track does not exist, its file cannot be decoded, or
    /// `cancelled` becomes true.
    pub fn decompose(
        &self,
        track_id: &str,
        buckets: usize,
        columns: usize,
        bands: usize,
        cancelled: &AtomicBool,
    ) -> Result<DecompositionView> {
        let track = self.track(track_id)?;
        let parts = decompose(&mut open_stream(&track.path)?, cancelled)?;
        let part = |p: &Part| PartView {
            waveform: view(&p.waveform, buckets.clamp(1, MAX_WAVEFORM_BUCKETS)),
            spectrogram: spectrogram_view(&p.spectrogram, columns, bands),
        };
        Ok(DecompositionView {
            harmonic: part(&parts.harmonic),
            percussive: part(&parts.percussive),
            residual: part(&parts.residual),
            algorithm_version: hpss::ALGORITHM_VERSION,
        })
    }
}

fn spectrogram_view(full: &Spectrogram, columns: usize, bands: usize) -> SpectrogramView {
    let s = full.downsample(
        columns.clamp(1, MAX_SPECTROGRAM_COLUMNS),
        bands.clamp(1, MAX_SPECTROGRAM_BANDS),
    );
    SpectrogramView {
        duration_ms: s.duration_ms(),
        max_hz: s.max_hz(),
        floor_db: spectrogram::FLOOR_DB,
        step_db: 0.5,
        reference: "dB re full-scale sine (per bin)",
        columns: s.columns(),
        bands: usize::from(s.bands),
        cells: s.cells,
    }
}

/// Most neighbours a single request may return.
pub const MAX_NEIGHBOURS: usize = 50;

/// Tracks with their features, and the analysis attached to each analyzed track.
type CatalogInput = (
    Vec<(TrackRecord, Option<Vec<sonic_core::domain::AudioFeature>>)>,
    BTreeMap<String, String>,
);

impl LibraryService {
    fn catalog_input(&self) -> Result<CatalogInput> {
        let catalog = self.catalog();
        let mut ids = BTreeMap::new();
        let entries = catalog
            .tracks()?
            .into_iter()
            .map(|t| {
                let analysis = catalog.analysis_for_track(&t.id)?;
                let features = analysis.map(|a| {
                    ids.insert(t.id.clone(), a.analysis_id);
                    a.features
                });
                Ok((t, features))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((entries, ids))
    }

    fn catalog_features(
        &self,
    ) -> Result<Vec<(TrackRecord, Option<Vec<sonic_core::domain::AudioFeature>>)>> {
        Ok(self.catalog_input()?.0)
    }

    /// The saved Sonic Atlas, read against the current catalog. The first
    /// call computes and saves one; afterwards coordinates only change on
    /// [`Self::refresh_atlas`], and the map reports when it is stale.
    ///
    /// # Errors
    ///
    /// Fails on a catalog error.
    pub fn atlas(&self) -> Result<crate::atlas::AtlasSnapshot> {
        let (entries, ids) = self.catalog_input()?;
        let digest = digest_of(&entries, &ids);
        let saved = self.catalog().latest_atlas_snapshot()?;
        if let Some(map) = saved
            .as_ref()
            .and_then(|s| crate::atlas::from_saved(s, &entries, &ids, &digest))
        {
            return Ok(map);
        }
        self.generate_atlas(&entries, &ids, &digest)
    }

    /// Recompute the projection from current measurements and save it.
    /// When the catalog cannot be mapped, nothing is saved and the reason is
    /// returned.
    ///
    /// # Errors
    ///
    /// Fails on a catalog error.
    pub fn refresh_atlas(&self) -> Result<crate::atlas::AtlasSnapshot> {
        let (entries, ids) = self.catalog_input()?;
        let digest = digest_of(&entries, &ids);
        self.generate_atlas(&entries, &ids, &digest)
    }

    fn generate_atlas(
        &self,
        entries: &[(TrackRecord, Option<Vec<sonic_core::domain::AudioFeature>>)],
        ids: &BTreeMap<String, String>,
        digest: &str,
    ) -> Result<crate::atlas::AtlasSnapshot> {
        let map = crate::atlas::snapshot(entries);
        if map.status != "ready" {
            return Ok(map);
        }
        let points = crate::atlas::snapshot_points(&map, ids);
        let model = crate::atlas::model_json(&map);
        let mut catalog = self.catalog();
        catalog.save_atlas_snapshot(&NewAtlasSnapshot {
            feature_schema_version: &map.vector_version,
            algorithm_version: &map.projection_version,
            input_digest: digest,
            model_json: &model,
            excluded_count: map.excluded.len(),
            points: &points,
        })?;
        let saved = catalog
            .latest_atlas_snapshot()?
            .ok_or(CatalogError::NotFound)?;
        drop(catalog);
        Ok(crate::atlas::from_saved(&saved, entries, ids, digest).unwrap_or(map))
    }

    /// Compare two tracks: raw measurements, `B − A` differences and the
    /// original-space distance by feature group.
    ///
    /// # Errors
    ///
    /// Fails if the ids are equal, either track does not exist, or on a
    /// catalog error.
    pub fn compare(
        &self,
        left_id: &str,
        right_id: &str,
    ) -> Result<crate::comparison::TrackComparison> {
        if left_id == right_id {
            return Err(RuntimeError::SameTrack);
        }
        let (left, left_analysis, right, right_analysis) = {
            let catalog = self.catalog();
            (
                catalog.track(left_id)?,
                catalog.analysis_for_track(left_id)?,
                catalog.track(right_id)?,
                catalog.analysis_for_track(right_id)?,
            )
        };
        let space = self.catalog_features()?;
        Ok(crate::comparison::compare(
            (&left, left_analysis.as_ref()),
            (&right, right_analysis.as_ref()),
            &space,
        ))
    }

    /// All collections with their sizes.
    ///
    /// # Errors
    ///
    /// Fails on a catalog error.
    pub fn collections(&self) -> Result<Vec<CollectionSummary>> {
        Ok(self.catalog().collections()?)
    }

    /// # Errors
    ///
    /// Fails for an unknown id or on a catalog error.
    pub fn collection(&self, id: &str) -> Result<CollectionSummary> {
        Ok(self.catalog().collection(id)?)
    }

    /// Member tracks, by title.
    ///
    /// # Errors
    ///
    /// Fails for an unknown id or on a catalog error.
    pub fn collection_tracks(&self, id: &str) -> Result<Vec<TrackRecord>> {
        Ok(self.catalog().collection_tracks(id)?)
    }

    /// # Errors
    ///
    /// Fails on an invalid name, an unknown track or a catalog error.
    pub fn create_collection(&self, name: &str, track_ids: &[String]) -> Result<CollectionSummary> {
        Ok(self.catalog().create_collection(name, track_ids)?)
    }

    /// # Errors
    ///
    /// Fails on an invalid name, an unknown id or a catalog error.
    pub fn rename_collection(&self, id: &str, name: &str) -> Result<CollectionSummary> {
        Ok(self.catalog().rename_collection(id, name)?)
    }

    /// Delete the collection only; its tracks and files are untouched.
    ///
    /// # Errors
    ///
    /// Fails for an unknown id or on a catalog error.
    pub fn delete_collection(&self, id: &str) -> Result<()> {
        Ok(self.catalog().delete_collection(id)?)
    }

    /// # Errors
    ///
    /// Fails for an unknown collection or track, or on a catalog error.
    pub fn add_to_collection(&self, id: &str, track_ids: &[String]) -> Result<MembershipChange> {
        Ok(self.catalog().add_to_collection(id, track_ids)?)
    }

    /// # Errors
    ///
    /// Fails for an unknown collection or on a catalog error.
    pub fn remove_from_collection(
        &self,
        id: &str,
        track_ids: &[String],
    ) -> Result<MembershipChange> {
        Ok(self.catalog().remove_from_collection(id, track_ids)?)
    }

    /// Nearest tracks to `track_id` in the original feature space.
    ///
    /// # Errors
    ///
    /// Fails on a catalog error, or if the track is not on the map.
    pub fn atlas_neighbours(
        &self,
        track_id: &str,
        k: usize,
    ) -> Result<Vec<crate::atlas::AtlasNeighbour>> {
        crate::atlas::neighbours(
            &self.catalog_features()?,
            track_id,
            k.clamp(1, MAX_NEIGHBOURS),
        )
        .ok_or(RuntimeError::NotOnMap)
    }
}

/// Stops a long read once cancelled.
struct Cancellable<'a, R> {
    inner: R,
    cancelled: &'a AtomicBool,
}

impl<R: Read> Read for Cancellable<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("cancelled"));
        }
        self.inner.read(buf)
    }
}

fn view(envelope: &WaveformEnvelope, target: usize) -> WaveformView {
    let level = envelope.level_for(target);
    let buckets = &envelope.levels[level];
    let scale = 1u64 << level;
    #[allow(clippy::cast_precision_loss)]
    let bucket_duration_ms = (u64::from(BASE_BUCKET_MS) * scale) as f64;
    WaveformView {
        duration_ms: envelope.duration_ms(),
        bucket_duration_ms,
        min: buckets.iter().map(|b| b.min).collect(),
        max: buckets.iter().map(|b| b.max).collect(),
    }
}

/// Canonical JSON of every analysis setting that affects results.
fn canonical_config() -> String {
    use sonic_core::dsp::{
        contrast, hpss, loudness, mfcc, roughness, streams, tempo, tonal, truepeak, zwicker,
    };
    let s = SpectralConfig::default();
    format!(
        concat!(
            "{{\"contrast\":{{\"floorDb\":{},\"neighbourhood\":{},\"version\":\"{}\"}},",
            "\"hpss\":{{\"frequencyBins\":{},\"margin\":{},\"timeFrames\":{},\"version\":\"{}\"}},",
            "\"listening\":{{\"conditions\":\"{}\"}},",
            "\"loudness\":{{\"version\":\"{}\"}},",
            "\"mfcc\":{{\"bands\":{},\"coefficients\":{},\"minHz\":{},\"version\":\"{}\"}},",
            "\"roughness\":{{\"frame\":{},\"hop\":{},\"version\":\"{}\"}},",
            "\"spectral\":{{\"frameSize\":{},\"hopSize\":{},\"rolloffFraction\":{},\"sampleRate\":{}}},",
            "\"spectrogram\":{{\"bands\":{},\"version\":\"{}\"}},",
            "\"streams\":{{\"rate\":{},\"version\":\"{}\"}},",
            "\"tempo\":{{\"maxBpm\":{},\"minBpm\":{},\"minConfidence\":{},\"version\":\"{}\"}},",
            "\"tonal\":{{\"version\":\"{}\"}},",
            "\"truePeak\":{{\"version\":\"{}\"}},",
            "\"waveform\":{{\"baseBucketMs\":{}}},",
            "\"zwicker\":{{\"version\":\"{}\"}}}}"
        ),
        contrast::FLOOR_DB,
        contrast::NEIGHBOURHOOD,
        contrast::ALGORITHM_VERSION,
        hpss::FREQUENCY_BINS,
        hpss::MARGIN,
        hpss::TIME_FRAMES,
        hpss::ALGORITHM_VERSION,
        zwicker::CONDITIONS,
        loudness::ALGORITHM_VERSION,
        mfcc::BANDS,
        mfcc::COEFFICIENTS,
        mfcc::MIN_HZ,
        mfcc::ALGORITHM_VERSION,
        roughness::FRAME,
        roughness::HOP,
        roughness::ALGORITHM_VERSION,
        s.frame_size,
        s.hop_size,
        s.rolloff_fraction,
        s.sample_rate,
        spectrogram::BANDS,
        spectrogram::ALGORITHM_VERSION,
        streams::RATE,
        streams::ALGORITHM_VERSION,
        tempo::MAX_BPM,
        tempo::MIN_BPM,
        tempo::MIN_CONFIDENCE,
        tempo::ALGORITHM_VERSION,
        tonal::ALGORITHM_VERSION,
        truepeak::ALGORITHM_VERSION,
        BASE_BUCKET_MS,
        zwicker::ALGORITHM_VERSION
    )
}

fn digest_of(
    entries: &[(TrackRecord, Option<Vec<sonic_core::domain::AudioFeature>>)],
    ids: &BTreeMap<String, String>,
) -> String {
    let track_ids: Vec<&str> = entries.iter().map(|(t, _)| t.id.as_str()).collect();
    crate::atlas::input_digest(ids, &track_ids)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_configuration_is_json_with_every_analyzer() {
        let config: serde_json::Value = serde_json::from_str(&canonical_config()).unwrap();
        assert_eq!(config.as_object().unwrap().len(), 14);
        assert_eq!(config["zwicker"]["version"], "zwicker/1.0.0");
        assert_eq!(config["roughness"]["hop"], 8192);
    }

    use std::path::PathBuf;

    use super::*;
    use sonic_core::dsp::synth;
    use sonic_core::media::wav;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sonicmirror-runtime-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn import_analyze_and_read_back() {
        let dir = temp_dir("slice");
        let audio = dir.join("Sine Study.wav");
        let original = wav::encode_pcm16(&synth::sine(22_050, 2.0, 440.0, 0.5), 1, 22_050);
        std::fs::write(&audio, &original).unwrap();

        let service = LibraryService::open(&dir.join("data")).unwrap();
        let id = service
            .import_and_analyze(&audio, &AtomicBool::new(false))
            .unwrap();

        let track = service.track(&id).unwrap();
        assert_eq!(track.title, "Sine Study");
        assert_eq!(track.duration_ms, Some(2000));

        let analysis = service.analysis(&id).unwrap().unwrap();
        assert!(
            analysis
                .features
                .iter()
                .any(|f| f.key == "spectral_centroid_mean")
        );

        let sg = service.spectrogram(&id, 64, 32).unwrap();
        let split = service
            .decompose(&id, 100, 64, 32, &AtomicBool::new(false))
            .unwrap();
        assert_eq!(split.harmonic.spectrogram.columns, sg.columns);
        assert_eq!(split.harmonic.waveform.duration_ms, 2000);
        let highest = |p: &PartView| p.waveform.max.iter().fold(0.0f32, |m, x| m.max(*x));
        assert!(highest(&split.harmonic) > 0.45, "a held tone");
        // Its start and end are sudden, so a little of it is not harmonic.
        assert!(split.percussive.waveform.max[50].abs() < 0.02);
        assert_eq!((sg.columns, sg.bands), (64, 32));
        assert_eq!(sg.cells.len(), 64 * 32);
        assert!(sg.duration_ms.abs_diff(2000) < 120);

        let wf = service.waveform(&id, 100).unwrap();
        assert!(wf.min.len() >= 100 && wf.min.len() == wf.max.len());
        assert!(wf.max.iter().any(|m| (m - 0.5).abs() < 0.01));

        // Re-import is idempotent, and the source file is untouched.
        let again = service
            .import_and_analyze(&audio, &AtomicBool::new(false))
            .unwrap();
        assert_eq!(id, again);
        assert_eq!(service.tracks().unwrap().len(), 1);
        assert_eq!(std::fs::read(&audio).unwrap(), original);

        drop(service);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_atlas_is_saved_once_and_only_moves_on_refresh() {
        let dir = temp_dir("atlas");
        let service = LibraryService::open(&dir.join("data")).unwrap();
        let none = AtomicBool::new(false);
        let import = |name: &str, samples: Vec<f32>| {
            let path = dir.join(format!("{name}.wav"));
            std::fs::write(&path, wav::encode_pcm16(&samples, 1, 22_050)).unwrap();
            service.import_and_analyze(&path, &none).unwrap()
        };

        assert_eq!(service.atlas().unwrap().status, "unavailable");
        import("Low", synth::sine(22_050, 8.0, 220.0, 0.5));
        import("Noise", synth::white_noise(22_050, 8.0, 0.3, 7));
        import("Clicks", synth::click_track(22_050, 8.0, 120.0, 0.8));

        let first = service.atlas().unwrap();
        assert_eq!(
            first.status, "ready",
            "{:?} {:?}",
            first.reason, first.excluded
        );
        assert!(!first.stale);
        let id = first.snapshot_id.clone().unwrap();
        assert_eq!(service.atlas().unwrap(), first);

        import("Sweep", synth::chirp(22_050, 8.0, 200.0, 4000.0, 0.5));
        let stale = service.atlas().unwrap();
        assert!(stale.stale);
        assert_eq!(stale.snapshot_id.as_deref(), Some(id.as_str()));
        assert_eq!(stale.changes.added, 1);
        assert_eq!(stale.points, first.points);

        let fresh = service.refresh_atlas().unwrap();
        assert!(!fresh.stale);
        assert_ne!(fresh.snapshot_id.as_deref(), Some(id.as_str()));
        assert_eq!(fresh.points.len(), 4);

        drop(service);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn canonical_config_is_stable_json() {
        let a = canonical_config();
        assert_eq!(a, canonical_config());
        let parsed: serde_json::Value = serde_json::from_str(&a).unwrap();
        assert_eq!(parsed["tempo"]["minBpm"], 40.0);
        assert_eq!(parsed["spectral"]["sampleRate"], 22_050);
        assert_eq!(parsed["mfcc"]["coefficients"], 13);
    }

    #[test]
    fn rejects_directories_and_missing_files() {
        let dir = temp_dir("reject");
        let service = LibraryService::open(&dir.join("data")).unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(
            service
                .import_and_analyze(&dir, &cancel)
                .unwrap_err()
                .code(),
            "library.not_a_file"
        );
        assert_eq!(
            service
                .import_and_analyze(&dir.join("missing.wav"), &cancel)
                .unwrap_err()
                .code(),
            "library.not_a_file"
        );
        drop(service);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_file_reports_structured_error() {
        let dir = temp_dir("corrupt");
        let bad = dir.join("broken.mp3");
        std::fs::write(&bad, b"this is not audio".repeat(100)).unwrap();
        let service = LibraryService::open(&dir.join("data")).unwrap();
        let err = service
            .import_and_analyze(&bad, &AtomicBool::new(false))
            .unwrap_err();
        assert!(err.code().starts_with("media."), "{}", err.code());
        assert_eq!(service.tracks().unwrap().len(), 0);
        drop(service);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
