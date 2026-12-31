import { hzToAxis, prismAt } from "../disc/prism";

/** The bands onsets are measured in, each with a pitch from its middle. */
export const BANDS = [
  { name: "Low", range: "below 150 Hz", hz: 80 },
  { name: "Middle", range: "150 Hz to 4 kHz", hz: 1_200 },
  { name: "High", range: "above 4 kHz", hz: 7_000 },
];

export const bandColor = (band: number) =>
  `rgb(${prismAt(hzToAxis(BANDS[band]!.hz)).join(" ")})`;
