// IPC data contracts mirroring the Rust DTOs (camelCase serde).
// TODO(E05): replace with generated bindings once the IPC spike lands.

export type FeatureStatus = "valid" | "unavailable" | "failed";

export interface AudioFeature {
  key: string;
  value: number | number[] | null;
  unit: string | null;
  status: FeatureStatus;
  algorithmVersion: string;
  confidence?: number;
  diagnosticCode?: string;
  /** What the value takes for granted, such as an assumed playback level. */
  conditions?: string;
}

export interface TrackRecord {
  id: string;
  title: string;
  artist: string | null;
  album: string | null;
  albumArtist: string | null;
  discNumber: number | null;
  trackNumber: number | null;
  genre: string | null;
  releaseYear: number | null;
  durationMs: number | null;
  sampleRateHz: number | null;
  channelCount: number | null;
  codec: string | null;
  availability: "available" | "missing" | "inaccessible" | "unsupported" | "corrupt";
  createdAtMs: number;
  analysisState: "none" | "queued" | "running" | "failed" | "cancelled" | "ready";
  /** Why the last analysis failed. */
  analysisError: string | null;
  /** How much of the track its texture was measured from. */
  textureCoverage: "none" | "preview" | "full";
  /** A steady pulse was found, so there is a tempo. */
  pulseAvailable: boolean;
  /** It has full measurements, even while newer ones are being made. */
  measured: boolean;
  /** Pitch classes were measured, so its harmony can be read. */
  harmonyAvailable: boolean;
}

/** The quick first pass: texture measured from a few excerpts only. */
export interface TrackPreview {
  version: string;
  windows: { startMs: number; endMs: number }[];
  features: AudioFeature[];
}

export interface TextureSearch {
  coverage: TrackRecord["textureCoverage"];
  /** Other tracks that could be compared; below `needed` there are no matches. */
  compared: number;
  needed: number;
  matches: {
    trackId: string;
    title: string;
    artist: string | null;
    distance: number;
    contributions: Record<string, number>;
    coverage: "preview" | "full";
  }[];
}

export interface StoredAnalysis {
  analysisId: string;
  engineVersion: string;
  featureSchemaVersion: string;
  status: "complete" | "partial" | "failed";
  completedAtMs: number;
  features: AudioFeature[];
}

export interface WaveformView {
  durationMs: number;
  bucketDurationMs: number;
  min: number[];
  max: number[];
}

export interface SpectrogramView {
  durationMs: number;
  maxHz: number;
  floorDb: number;
  stepDb: number;
  reference: string;
  columns: number;
  bands: number;
  cells: number[];
}

export interface PartView {
  waveform: WaveformView;
  spectrogram: SpectrogramView;
}

/** A key that pitches suggest: tonic 0 is C, 11 is B. */
export interface KeyView {
  tonic: number;
  minor: boolean;
}

/** What happens within a track; lanes have one value per column. */
export interface LanesView {
  durationMs: number;
  novelty: (number | null)[];
  harmonicChange: (number | null)[];
  /** Low, middle and high band; the strongest onset of all is 1. */
  onsets: number[][];
  sections: { startMs: number; endMs: number; key: KeyView | null }[];
  repeats: { lengthMs: number; startsMs: number[]; similarity: number }[];
  key: KeyView | null;
  structureVersion: string;
  tonalVersion: string;
}

export interface RhythmView {
  rhythm:
    | { kind: "cycle"; cycleMs: number; marked: boolean; accents: number[][] }
    | { kind: "pattern" }
    | { kind: "gesture"; eventsMs: number[]; waits: number[] }
    | { kind: "tooFewEvents" };
  recurrence: number;
  algorithmVersion: string;
}

/** Similarity of every two moments, row by row, from 0 to 255. */
export interface SimilarityMapView {
  durationMs: number;
  size: number;
  cells: number[];
}

/** A track split by median filtering: a derived estimate, not its stems. */
export interface DecompositionView {
  harmonic: PartView;
  percussive: PartView;
  residual: PartView;
  algorithmVersion: string;
}

export interface ApplicationError {
  code: string;
  message: string;
  recoverable: boolean;
}

export interface ScanReport {
  /** Folder name, or null for individually chosen files. */
  folder: string | null;
  outcome: "complete" | "incomplete" | "cancelled" | "unavailable" | "failed";
  added: number;
  updated: number;
  unchanged: number;
  /** Known tracks found under a new path. */
  moved: number;
  missing: number;
  skipped: number;
  /** The first few skipped files; `skipped` counts them all. */
  skippedFiles: { fileName: string; message: string }[];
}

/** Background import and analysis, from `library:activity`. */
export interface LibraryActivity {
  revision: number;
  scan: { folder: string | null; files: number } | null;
  lastScan: ScanReport | null;
  paused: boolean;
  /** `unscouted` counts queued tracks still waiting for the quick first pass. */
  jobs: { queued: number; unscouted: number; running: number; failed: number; cancelled: number };
}

export interface AppInfo {
  app: string;
  engine: string;
  featureSchema: string;
}

export interface AtlasPoint {
  trackId: string;
  title: string;
  artist: string | null;
  x: number;
  y: number;
  centroidHz: number | null;
  integratedLufs: number | null;
  tempoBpm: number | null;
  flatness: number | null;
}

export interface AtlasExclusion {
  trackId: string;
  title: string;
  reason: string;
}

export interface AtlasAxis {
  /** Fraction of variance along this axis, 0..1. */
  explained: number;
  /** Strongest dimensions with signed loadings. */
  top: [string, number][];
}

/** How the catalog has moved on since a saved map was made. */
export interface AtlasChanges {
  added: number;
  changed: number;
  removed: number;
}

export interface AtlasSnapshot {
  status: "ready" | "unavailable";
  reason: "too_few_tracks" | "insufficient_variance" | null;
  /** Saved snapshot id and time; null for a map that was not saved. */
  snapshotId: string | null;
  createdAtMs: number | null;
  /** Coordinates predate the current catalog or engine. */
  stale: boolean;
  changes: AtlasChanges;
  vectorVersion: string;
  projectionVersion: string;
  minTracks: number;
  total: number;
  points: AtlasPoint[];
  excluded: AtlasExclusion[];
  axes: AtlasAxis[];
}

export interface AtlasNeighbour {
  trackId: string;
  title: string;
  artist: string | null;
  distance: number;
  /** Share of squared distance per feature group, summing to 1. */
  contributions: Record<string, number>;
}

/** One side of a comparison (SAD §46). */
export interface ComparisonSide {
  trackId: string;
  title: string;
  artist: string | null;
  analyzed: boolean;
  engineVersion: string | null;
  featureSchemaVersion: string | null;
}

export type ComparisonStatus = FeatureStatus | "missing";

export interface ComparisonMeasurement {
  featureKey: string;
  unit: string | null;
  leftValue: number | number[] | null;
  rightValue: number | number[] | null;
  /** `right − left`; null when either side is invalid or they are not comparable. */
  difference: number | number[] | null;
  leftStatus: ComparisonStatus;
  rightStatus: ComparisonStatus;
  leftDiagnostic: string | null;
  rightDiagnostic: string | null;
  incompatible: string | null;
}

export interface SimilarityContext {
  vectorVersion: string;
  normalization: string;
  referenceTracks: number;
}

export interface TrackComparison {
  left: ComparisonSide;
  right: ComparisonSide;
  measurements: ComparisonMeasurement[];
  distance: number | null;
  contributions: Record<string, number>;
  modelContext: SimilarityContext | null;
  limitations: string[];
}

/** A logical collection (SAD §53). Membership only; files are never touched. */
export interface CollectionSummary {
  id: string;
  name: string;
  trackCount: number;
  createdAtMs: number;
  updatedAtMs: number;
}

export interface MembershipChange {
  /** Tracks whose membership changed. */
  changed: number;
  /** Tracks already in (on add) or not in (on remove) the collection. */
  unchanged: number;
}

export type PlaybackStatus = "idle" | "loading" | "playing" | "paused" | "ended" | "error";

/** A stretch of a track, in milliseconds. */
export interface Passage {
  startMs: number;
  endMs: number;
}

/** The recording of a pair being heard: by name, or in a blind pair by number. */
export type PairSide = "a" | "b" | "first" | "second";

export interface PlaybackPair {
  side: PairSide;
  matched: boolean;
  blind: boolean;
  /** Which recording was the first one, once revealed. */
  first: "a" | "b" | null;
  /** A and B; null while blind. */
  trackIds: [string, string] | null;
}

/** Levels of one recording over the stretch that is compared. */
export interface Levels {
  channels: number;
  sampleRateHz: number;
  /** Loudness of the stereo signal that is played. */
  playedLufs: number | null;
  /** Loudness of the file's own channels. */
  nativeLufs: number | null;
  reason: string | null;
  samplePeakDbfs: number | null;
  truePeakDbtp: number | null;
}

export interface LevelMatch {
  left: Levels;
  right: Levels;
  matched: { targetLufs: number; gainsDb: [number, number]; loweredDb: number } | null;
}

/** Why two recordings are not treated as aligned. */
export type AlignmentWithheld = "too_short" | "unrelated" | "ambiguous" | "drift" | "unsteady";

export interface SignalAlignment {
  algorithmVersion: string;
  sampleRateHz: number;
  withheld: AlignmentWithheld | null;
  /** B's position when A is at 0. */
  offsetMs: number;
  gainDb: number;
  inverted: boolean;
  /** Speed difference that was corrected. */
  driftPpm: number;
  measuredDriftPpm: number | null;
  lagSpreadSamples: number | null;
  ambiguity: number;
  examined: Passage;
  validated: Passage[];
  validatedMs: number;
  blocks: {
    startMs: number;
    heldOut: boolean;
    audible: boolean;
    correlation: number;
    lagErrorSamples: number;
    residualDb: number | null;
    holds: boolean;
  }[];
}

/** `columns × bands` cells, column-major, band 0 lowest. */
export interface SignalDifference {
  columns: number;
  bands: number;
  maxHz: number;
  durationMs: number;
  stepDb: number;
  /** B − A in steps; −128 where nothing was compared. */
  level: number[];
  /** `floorDb + v × stepDb`; 0 where nothing was compared. */
  residual: number[];
  floorDb: number;
  residualDb: number;
}

export interface SignalComparison {
  alignment: SignalAlignment;
  difference: SignalDifference | null;
}

export interface PairOptions {
  gainsDb?: [number, number];
  /** B's position when A is at 0. */
  offsetMs?: number;
  blind?: boolean;
  /** Start with B. */
  second?: boolean;
  positionMs?: number;
  passage?: Passage;
  looping?: boolean;
}

/** `low` is below 150 Hz, `high` above 4 kHz. */
export type Band = "full" | "low" | "mid" | "high";

/** Native playback state; `revision` moves on every change but the position. */
export interface PlaybackState {
  revision: number;
  status: PlaybackStatus;
  /** The recording being heard; null in a blind pair. */
  track: { id: string; title: string; artist: string | null } | null;
  /** Two recordings on one timeline, if a pair is loaded. */
  pair: PlaybackPair | null;
  positionMs: number;
  durationMs: number | null;
  passage: Passage | null;
  looping: boolean;
  /** Slider position, 0 to 1. */
  volume: number;
  /** The frequency band that is heard. */
  band: Band;
  underruns: number;
  error: ApplicationError | null;
}

export type PlaybackControl =
  | { type: "play" }
  | { type: "pause" }
  | { type: "toggle" }
  | { type: "stop" }
  | { type: "seek"; positionMs: number }
  | { type: "setPassage"; passage: Passage | null }
  | { type: "setLooping"; looping: boolean }
  | { type: "setVolume"; volume: number }
  | { type: "setBand"; band: Band }
  | { type: "switch" }
  | { type: "reveal" };
