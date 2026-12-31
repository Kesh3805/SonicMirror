import type { SpectrogramView, WaveformView } from "../../ipc/types";
import { SpectrogramLane } from "../../visualizations/spectrogram/SpectrogramLane";
import { WaveformCanvas } from "../../visualizations/waveform/WaveformCanvas";
import { isNativeRuntime } from "../../ipc/client";
import { player, usePlayback, usePosition } from "../playback/playback";

/** The signal lanes tied to playback. Kept apart from the page so the playhead
 *  can move every frame without re-rendering the measurements. */
export function useLane(trackId: string, playable: boolean) {
  const state = usePlayback();
  const position = usePosition();
  const loaded = state.track?.id === trackId;
  const allowed = isNativeRuntime() && playable;
  return {
    positionMs: loaded ? position : undefined,
    passage: loaded ? state.passage : null,
    onLoop: allowed
      ? (startMs: number, endMs: number) =>
          player.play(trackId, { positionMs: startMs, passage: { startMs, endMs }, looping: true })
      : undefined,
    onPlayFrom: allowed
      ? (positionMs: number) =>
          player.play(trackId, {
            positionMs,
            // Leaves a passage, but keeps a whole-track loop.
            looping: loaded && state.looping && !state.passage,
          })
      : undefined,
  };
}

export function PlayableWaveform({
  trackId,
  view,
  playable = true,
}: {
  trackId: string;
  view: WaveformView;
  /** False when the source file is gone; the measurements still show. */
  playable?: boolean;
}) {
  const { onLoop, ...lane } = useLane(trackId, playable);
  return (
    <WaveformCanvas
      view={view}
      {...lane}
      onPassage={onLoop && (({ startMs, endMs }) => onLoop(startMs, endMs))}
    />
  );
}

export function PlayableSpectrogram({
  trackId,
  view,
  trackDurationMs,
  playable = true,
}: {
  trackId: string;
  view: SpectrogramView;
  trackDurationMs: number;
  playable?: boolean;
}) {
  const { positionMs, onPlayFrom } = useLane(trackId, playable);
  return (
    <SpectrogramLane
      view={view}
      trackDurationMs={trackDurationMs}
      positionMs={positionMs}
      onPlayFrom={onPlayFrom}
    />
  );
}
