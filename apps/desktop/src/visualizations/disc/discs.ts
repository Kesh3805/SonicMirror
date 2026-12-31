// Loading what discs are drawn from: few requests at a time, and only for
// tracks that are on screen.
import { queryOptions } from "@tanstack/react-query";
import { createContext, use } from "react";
import { ipc } from "../../ipc/client";
import type { SpectrogramView } from "../../ipc/types";
import { toField } from "./field";
import { Stage } from "./stage";

const COLUMNS = 192;
const BANDS = 128;
const AT_ONCE = 4;

let running = 0;
const waiting: (() => void)[] = [];

async function inTurn<T>(work: () => Promise<T>): Promise<T> {
  if (running >= AT_ONCE) await new Promise<void>((go) => waiting.push(go));
  running++;
  try {
    return await work();
  } finally {
    running--;
    waiting.shift()?.();
  }
}

async function load(trackId: string) {
  const view: SpectrogramView = await ipc.getSpectrogram(trackId, COLUMNS, BANDS);
  return toField(view);
}

/** Under the "spectrogram" key, so it is reloaded after a new analysis. */
export const discQuery = (trackId: string) =>
  queryOptions({
    queryKey: ["spectrogram", trackId, "disc"],
    queryFn: () => inTurn(() => load(trackId)),
    staleTime: Infinity,
    retry: false,
  });

/** The stage behind the pages. */
export const pageStage = new Stage();
export const StageContext = createContext(pageStage);
export const useStage = () => use(StageContext);
