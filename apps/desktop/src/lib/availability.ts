import type { TrackRecord } from "../ipc/types";

/** Why a source file cannot be used; an available file needs no label. */
export const AVAILABILITY_LABEL: Record<TrackRecord["availability"], string | null> = {
  available: null,
  missing: "File missing",
  inaccessible: "Not accessible",
  unsupported: "Unsupported",
  corrupt: "Unreadable",
};

/** Where a track's measurements stand; a measured track needs no label. */
export const ANALYSIS_LABEL: Record<TrackRecord["analysisState"], string | null> = {
  none: null,
  queued: "Queued",
  running: "Analyzing",
  failed: "Analysis failed",
  cancelled: "Not analyzed",
  ready: null,
};
