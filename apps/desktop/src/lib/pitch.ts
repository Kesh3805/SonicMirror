import type { KeyView } from "../ipc/types";

/** The twelve pitch classes from C up, by their most usual names. */
export const PITCH_CLASSES = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];

export const keyName = (key: KeyView) =>
  `${PITCH_CLASSES[key.tonic]} ${key.minor ? "minor" : "major"}`;
