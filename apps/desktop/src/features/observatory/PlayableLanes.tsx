import type { SpectrogramView, WaveformView } from "../../ipc/types";
import { SpectrogramLane } from "../../visualizations/spectrogram/SpectrogramLane";
import { WaveformCanvas } from "../../visualizations/waveform/WaveformCanvas";
import { isNativeRuntime } from "../../ipc/client";
import { player, usePlayback, usePosition } from "../playback/playback";

/** The signal lanes tied to playback. Kept apart from the page so the playhead
 *  can move every frame without re-rendering the measurements. */
function useLane(trackId: string, playable: boolean) {
  const state = usePlayback();
  const position = usePosition();
  const loaded = state.track?.id === trackId;
  return {
    positionMs: loaded ? position : undefined,
    passage: loaded ? state.passage : null,
    onPlayFrom: isNativeRuntime() && playable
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
  const lane = useLane(trackId, playable);
  return (
    <WaveformCanvas
      view={view}
      {...lane}
      onPassage={
        lane.onPlayFrom &&
        ((passage) =>
          player.play(trackId, { positionMs: passage.startMs, passage, looping: true }))
      }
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
