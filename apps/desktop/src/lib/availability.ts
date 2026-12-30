import type { TrackRecord } from "../ipc/types";

/** Why a source file cannot be used; an available file needs no label. */
export const AVAILABILITY_LABEL: Record<TrackRecord["availability"], string | null> = {
  available: null,
  missing: "File missing",
  inaccessible: "Not accessible",
  unsupported: "Unsupported",
  corrupt: "Unreadable",
};
