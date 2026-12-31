import type { SpectrogramView } from "../../ipc/types";
import { ROWS, toField } from "./field";
import { PRISM, TOP_HZ, axisToHz, hzToAxis, prismAt } from "./prism";

const view = (over: Partial<SpectrogramView>): SpectrogramView => ({
  durationMs: 1000,
  maxHz: TOP_HZ,
  floorDb: -127.5,
  stepDb: 0.5,
  reference: "",
  columns: 1,
  bands: 4,
  cells: [0, 0, 0, 0],
  ...over,
});

describe("prism axis", () => {
  it("maps frequency to the axis and back, clamped to what is analyzed", () => {
    expect(hzToAxis(0)).toBe(0);
    expect(hzToAxis(TOP_HZ * 2)).toBe(1);
    expect(axisToHz(hzToAxis(440))).toBeCloseTo(440);
  });

  it("starts and ends on its end stops", () => {
    expect(prismAt(0)).toEqual(PRISM[0]);
    expect(prismAt(1)).toEqual(PRISM.at(-1));
  });
});

describe("toField", () => {
  it("puts a band's energy only on the rows that band covers", () => {
    // −10 dB in the second of four linear bands: a quarter to half of the range.
    const f = toField(view({ cells: [0, 235, 0, 0] }));
    const lit = [...f.energy].flatMap((v, r) => (v > 0 ? [(r + 0.5) / ROWS] : []));
    expect(Math.min(...lit)).toBeGreaterThan(Math.sqrt(0.25) - 2 / ROWS);
    expect(Math.max(...lit)).toBeLessThan(Math.sqrt(0.5) + 2 / ROWS);
    expect(Math.max(...f.energy)).toBe(255);
  });

  it("draws silence as nothing and clamps loud cells", () => {
    expect(Math.max(...toField(view({})).energy)).toBe(0);
    expect(Math.min(...toField(view({ cells: [255, 255, 255, 255] })).energy)).toBe(255);
  });

  it("leaves pitches above the analyzed range empty", () => {
    const f = toField(view({ maxHz: TOP_HZ / 4, cells: [255, 255, 255, 255] }));
    expect(f.energy[ROWS / 2 - 1]).toBe(255);
    expect(f.energy[ROWS / 2]).toBe(0);
  });
});
