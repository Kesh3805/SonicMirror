import { queryOptions } from "@tanstack/react-query";
import { ipc } from "../../ipc/client";
import type { Passage } from "../../ipc/types";

const COLUMNS = 1024;
const BANDS = 128;

/** The fine spectrogram, shared by every place that shows a track large. */
export const spectrogramQuery = (trackId: string) =>
  queryOptions({
    queryKey: ["spectrogram", trackId, COLUMNS, BANDS],
    queryFn: () => ipc.getSpectrogram(trackId, COLUMNS, BANDS),
  });

const WAVEFORM_BUCKETS = 1600;

export const waveformQuery = (trackId: string) =>
  queryOptions({
    queryKey: ["waveform", trackId, WAVEFORM_BUCKETS],
    queryFn: () => ipc.getWaveform(trackId, WAVEFORM_BUCKETS),
  });

/** The separated parts. Decodes the whole file, so it is asked for, and kept. */
export const decompositionQuery = (trackId: string) =>
  queryOptions({
    queryKey: ["decomposition", trackId, WAVEFORM_BUCKETS, COLUMNS, BANDS],
    queryFn: () => ipc.decompose(trackId, WAVEFORM_BUCKETS, COLUMNS, BANDS),
    staleTime: Infinity,
  });

const LANE_COLUMNS = 800;
const MAP_SIZE = 256;

export const lanesQuery = (trackId: string) =>
  queryOptions({
    queryKey: ["lanes", trackId, LANE_COLUMNS],
    queryFn: () => ipc.getLanes(trackId, LANE_COLUMNS),
  });

export const similarityMapQuery = (trackId: string) =>
  queryOptions({
    queryKey: ["similarity-map", trackId, MAP_SIZE],
    queryFn: () => ipc.getSimilarityMap(trackId, MAP_SIZE),
  });

export const rhythmQuery = (trackId: string, passage: Passage | null, oneCycle: boolean) =>
  queryOptions({
    queryKey: ["rhythm", trackId, passage?.startMs, passage?.endMs, oneCycle],
    queryFn: () => ipc.getRhythm(trackId, passage, oneCycle),
  });
