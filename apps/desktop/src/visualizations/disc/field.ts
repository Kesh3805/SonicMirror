// A spectrogram turned into what a disc draws: energy over time and the
// display axis of `prism.ts`. Cells are only pooled by their loudest value,
// never smoothed, normalized or filled in.
import type { SpectrogramView } from "../../ipc/types";
import { axisToHz } from "./prism";

export interface Field {
  columns: number;
  rows: number;
  /** `rows × columns` bytes, row 0 the lowest sound. */
  energy: Uint8Array<ArrayBuffer>;
  durationMs: number;
}

export const ROWS = 64;
/** Levels drawn from nothing to full, in dB of the artifact's reference. */
export const DISC_DB: [number, number] = [-90, -10];

export function toField(view: SpectrogramView): Field {
  const { columns, bands, cells } = view;
  const energy = new Uint8Array(ROWS * columns);
  const [lo, hi] = DISC_DB;
  for (let r = 0; r < ROWS; r++) {
    const from = Math.floor((axisToHz(r / ROWS) / view.maxHz) * bands);
    // Above what was analyzed there is nothing to show.
    if (from >= bands) continue;
    const to = Math.min(bands, Math.max(from + 1, Math.ceil((axisToHz((r + 1) / ROWS) / view.maxHz) * bands)));
    for (let c = 0; c < columns; c++) {
      let loudest = 0;
      for (let b = from; b < to; b++) loudest = Math.max(loudest, cells[c * bands + b] ?? 0);
      const db = view.floorDb + loudest * view.stepDb;
      energy[r * columns + c] = Math.round(Math.max(0, Math.min(1, (db - lo) / (hi - lo))) * 255);
    }
  }
  return { columns, rows: ROWS, energy, durationMs: view.durationMs };
}
