import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppInfo,
  ApplicationError,
  AtlasNeighbour,
  AtlasSnapshot,
  CollectionSummary,
  DecompositionView,
  LanesView,
  LevelMatch,
  LibraryActivity,
  MembershipChange,
  PairOptions,
  Passage,
  PlaybackControl,
  PlaybackState,
  RhythmView,
  SignalComparison,
  SimilarityMapView,
  SpectrogramView,
  StoredAnalysis,
  TextureSearch,
  TrackComparison,
  TrackPreview,
  TrackRecord,
  WaveformView,
} from "./types";

/** Raised when the UI runs outside the Tauri shell (e.g. plain `vite dev`). */
export const NATIVE_UNAVAILABLE: ApplicationError = {
  code: "application.native_unavailable",
  message: "The native runtime is not available. Run the desktop app with `pnpm tauri dev`.",
  recoverable: false,
};

export function isNativeRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function isApplicationError(value: unknown): value is ApplicationError {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as ApplicationError).code === "string" &&
    typeof (value as ApplicationError).message === "string"
  );
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  // Production never falls back to mock data (PDS §17).
  if (!isNativeRuntime()) throw NATIVE_UNAVAILABLE;
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    if (isApplicationError(error)) throw error;
    throw {
      code: "application.ipc",
      message: "The request could not be completed.",
      recoverable: true,
    } satisfies ApplicationError;
  }
}

export const ipc = {
  appInfo: () => call<AppInfo>("app_info"),
  /** Both open a native dialog and resolve to false when it is dismissed. */
  importFolder: () => call<boolean>("library_import_folder"),
  importFiles: () => call<boolean>("library_import_files"),
  getLibraryActivity: () => call<LibraryActivity>("library_get_activity"),
  setAnalysisPaused: (paused: boolean) => call<null>("analysis_set_paused", { paused }),
  cancelAnalysis: () => call<null>("analysis_cancel"),
  retryAnalysis: () => call<null>("analysis_retry"),
  listTracks: () => call<TrackRecord[]>("library_list_tracks"),
  getTrack: (trackId: string) => call<TrackRecord>("library_get_track", { trackId }),
  getAnalysis: (trackId: string) =>
    call<StoredAnalysis | null>("analysis_get_features", { trackId }),
  getPreview: (trackId: string) =>
    call<TrackPreview | null>("analysis_get_preview", { trackId }),
  textureSearch: (trackId: string, k: number) =>
    call<TextureSearch>("texture_search", { trackId, k }),
  getWaveform: (trackId: string, targetBuckets: number) =>
    call<WaveformView>("analysis_get_waveform", { trackId, targetBuckets }),
  getSpectrogram: (trackId: string, columns: number, bands: number) =>
    call<SpectrogramView>("analysis_get_spectrogram", { trackId, columns, bands }),
  decompose: (trackId: string, buckets: number, columns: number, bands: number) =>
    call<DecompositionView>("analysis_decompose", { trackId, buckets, columns, bands }),
  getLanes: (trackId: string, columns: number) =>
    call<LanesView>("analysis_get_lanes", { trackId, columns }),
  getRhythm: (trackId: string, passage: Passage | null, oneCycle: boolean) =>
    call<RhythmView>("analysis_get_rhythm", { trackId, passage, oneCycle }),
  getSimilarityMap: (trackId: string, size: number) =>
    call<SimilarityMapView>("analysis_get_similarity_map", { trackId, size }),
  getAtlas: () => call<AtlasSnapshot>("atlas_get_snapshot"),
  refreshAtlas: () => call<AtlasSnapshot>("atlas_refresh"),
  listCollections: () => call<CollectionSummary[]>("collections_list"),
  getCollection: (collectionId: string) =>
    call<CollectionSummary>("collections_get", { collectionId }),
  collectionTracks: (collectionId: string) =>
    call<TrackRecord[]>("collections_get_tracks", { collectionId }),
  createCollection: (name: string, trackIds: string[] = []) =>
    call<CollectionSummary>("collections_create", { name, trackIds }),
  renameCollection: (collectionId: string, name: string) =>
    call<CollectionSummary>("collections_rename", { collectionId, name }),
  deleteCollection: (collectionId: string) =>
    call<null>("collections_delete", { collectionId }),
  addToCollection: (collectionId: string, trackIds: string[]) =>
    call<MembershipChange>("collections_add_tracks", { collectionId, trackIds }),
  removeFromCollection: (collectionId: string, trackIds: string[]) =>
    call<MembershipChange>("collections_remove_tracks", { collectionId, trackIds }),
  compare: (leftTrackId: string, rightTrackId: string) =>
    call<TrackComparison>("comparison_get", { leftTrackId, rightTrackId }),
  getNeighbours: (trackId: string, k: number) =>
    call<AtlasNeighbour[]>("atlas_get_neighbors", { trackId, k }),
  loadPlayback: (
    trackId: string,
    options: { positionMs?: number; passage?: Passage; looping?: boolean } = {},
  ) => call<null>("playback_load", { trackId, ...options }),
  matchLevels: (
    leftTrackId: string,
    rightTrackId: string,
    passage: Passage | null,
    offsetMs: number,
  ) =>
    call<LevelMatch>("comparison_match_levels", { leftTrackId, rightTrackId, passage, offsetMs }),
  align: (
    leftTrackId: string,
    rightTrackId: string,
    passage: Passage | null,
    allowDrift: boolean,
  ) =>
    call<SignalComparison>("comparison_align", { leftTrackId, rightTrackId, passage, allowDrift }),
  loadPair: (leftTrackId: string, rightTrackId: string, options: PairOptions) =>
    call<null>("playback_load_pair", { leftTrackId, rightTrackId, options }),
  controlPlayback: (control: PlaybackControl) => call<null>("playback_control", { control }),
  getPlaybackState: () => call<PlaybackState>("playback_get_state"),
};

/** Follow native playback state until the returned function is called. */
export function onPlaybackState(handler: (state: PlaybackState) => void): Promise<() => void> {
  return listen<PlaybackState>("playback:state", (event) => handler(event.payload));
}

/** Follow background import and analysis until the returned function is called. */
export function onLibraryActivity(
  handler: (activity: LibraryActivity) => void,
): Promise<() => void> {
  return listen<LibraryActivity>("library:activity", (event) => handler(event.payload));
}
