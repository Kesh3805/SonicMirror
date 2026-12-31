// The one rule of colour in SonicMirror: hue is pitch. The same six stops run
// from the lowest to the highest frequency the engine analyzes, in the discs,
// the spectrogram lane and the key, so a colour always means the same thing.

export type Rgb = [number, number, number];

/** The top of the axis: the highest frequency the engine analyzes. */
export const TOP_HZ = 11_025;

/** Evenly spaced along the display axis, low sound to high sound. */
export const PRISM: Rgb[] = [
  [255, 33, 107],
  [255, 107, 15],
  [255, 204, 26],
  [15, 204, 148],
  [20, 107, 255],
  [128, 31, 242],
];

/**
 * Where a frequency sits on the display axis, 0 to 1. A square root gives low
 * sound, where most of the energy is, more room than a linear axis would.
 */
export const hzToAxis = (hz: number) => Math.sqrt(Math.max(0, Math.min(1, hz / TOP_HZ)));
export const axisToHz = (y: number) => y * y * TOP_HZ;

/** The colour of a place on the display axis. */
export function prismAt(y: number): Rgb {
  const x = Math.max(0, Math.min(1, y)) * (PRISM.length - 1);
  const i = Math.min(Math.floor(x), PRISM.length - 2);
  const a = PRISM[i]!;
  const b = PRISM[i + 1]!;
  return a.map((v, k) => Math.round(v + (b[k]! - v) * (x - i))) as Rgb;
}

/** The axis as a CSS gradient, for keys. */
export const PRISM_CSS = `linear-gradient(to right, ${PRISM.map((c) => `rgb(${c.join(" ")})`).join(", ")})`;
