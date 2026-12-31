// What a track can and cannot answer yet, lens by lens, instead of one status
// that hides which part is missing.
import type { TrackRecord } from "../ipc/types";

export interface Readiness {
  playbackReady: boolean;
  textureSearchable: boolean;
  pulseAvailable: boolean;
  /** No engine version measures harmony yet, so this is false for every track. */
  harmonyAvailable: boolean;
}

export function readiness(t: TrackRecord): Readiness {
  return {
    playbackReady: t.availability === "available",
    textureSearchable: t.textureCoverage !== "none",
    pulseAvailable: t.pulseAvailable,
    harmonyAvailable: false,
  };
}
