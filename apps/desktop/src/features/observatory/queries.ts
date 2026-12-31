import { queryOptions } from "@tanstack/react-query";
import { ipc } from "../../ipc/client";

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
