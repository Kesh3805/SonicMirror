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
