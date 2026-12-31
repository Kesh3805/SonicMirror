import { useMemo, useRef, useState } from "react";
import type { SpectrogramView, TrackRecord } from "../../ipc/types";
import { isNativeRuntime } from "../../ipc/client";
import { AVAILABILITY_LABEL } from "../../lib/availability";
import { formatDuration, formatFrequency, formatNumber } from "../../lib/format";
import { Disc } from "../../visualizations/disc/Disc";
import { axisToHz } from "../../visualizations/disc/prism";
import { cellToDb } from "../../visualizations/spectrogram/ramp";
import { formatTimecode } from "../../visualizations/waveform/readout";
import { PlayButton } from "../playback/PlayButton";
import { trackLook } from "../playback/PlayableDisc";
import { heardNow, player, positionNow, usePlayback, usePosition } from "../playback/playback";

/** Radius of the empty hub, as in the shader. */
const HUB = 0.2;
const DRAG_SLOP = 4;
const TURN = Math.PI * 2;

/** A pointer on the disc, in turns clockwise from twelve and in radii. */
function polar(e: React.PointerEvent<HTMLElement>) {
  const box = e.currentTarget.getBoundingClientRect();
  const x = (e.clientX - box.left) / box.width - 0.5;
  const y = (e.clientY - box.top) / box.height - 0.5;
  return { angle: Math.atan2(x, -y) / TURN, radius: Math.hypot(x, y) * 2 };
}

const wrap = (turns: number) => turns - Math.floor(turns);

/** What was measured at a place on the disc, or null where nothing was. */
export function levelAt(view: SpectrogramView, timeMs: number, radius: number): string | null {
  const y = (radius - HUB) / (1 - HUB);
  if (y < 0 || y >= 1 || timeMs >= view.durationMs) return null;
  const hz = axisToHz(y);
  const band = Math.floor((hz / view.maxHz) * view.bands);
  if (band >= view.bands) return null;
  const column = Math.min(view.columns - 1, Math.floor((timeMs / view.durationMs) * view.columns));
  const cell = view.cells[column * view.bands + band] ?? 0;
  const f = formatFrequency(hz);
  const db = formatNumber(cellToDb(cell, view.floorDb, view.stepDb), 1);
  return `${formatTimecode(timeMs)}, ${f.value} ${f.unit}, ${cell === 0 ? "at most " : ""}${db} dB`;
}

function Clock({ durationMs, loaded }: { durationMs: number | null; loaded: boolean }) {
  const position = usePosition();
  return (
    <p className="sm-clock">
      <span className="sm-clock-now">{formatDuration(loaded ? position : 0)}</span>
      {durationMs !== null && <span className="sm-muted">{formatDuration(durationMs)}</span>}
    </p>
  );
}

/**
 * The track as an instrument. One turn is the whole track; the needle at three
 * o'clock marks the moment being heard. Turn the disc to move through time,
 * press a place on it to play from there, and point at it to read what was
 * measured.
 */
export function TrackDisc({
  track,
  analyzed,
  view,
}: {
  track: TrackRecord;
  analyzed: boolean;
  view: SpectrogramView | undefined;
}) {
  const state = usePlayback();
  const loaded = state.track?.id === track.id;
  const durationMs = track.durationMs ?? (loaded ? state.durationMs : null);
  const unavailable = AVAILABILITY_LABEL[track.availability];
  const playable = isNativeRuntime() && unavailable === null && durationMs !== null;
  const [readout, setReadout] = useState<string | null>(null);
  const drag = useRef<{ angle: number; at: number; travel: number; x: number; y: number } | null>(null);
  const look = useMemo(
    () => () => ({ ...trackLook(track.id), axisMs: durationMs, turning: true }),
    [track.id, durationMs],
  );

  const heard = () => (loaded ? heardNow() : 0);
  /** The moment under a pointer, now that the disc has turned. */
  const timeAt = (angle: number) =>
    durationMs === null ? 0 : wrap(angle - 0.25 + heard() / durationMs) * durationMs;
  const seek = (ms: number) => {
    if (!loaded || durationMs === null) return;
    // Seeking is on the timeline of the pair, when one is playing.
    const shift = heardNow() - positionNow();
    player.seek(Math.max(0, Math.min(durationMs, ms) - shift));
  };

  return (
    <div className="sm-turntable">
      <div
        className="sm-turntable-disc"
        data-playable={playable || undefined}
        role="slider"
        tabIndex={0}
        aria-label="Position in the track"
        aria-disabled={!loaded}
        aria-valuemin={0}
        aria-valuemax={durationMs ?? 0}
        aria-valuenow={Math.round(loaded ? state.positionMs : 0)}
        aria-valuetext={
          loaded ? `${formatDuration(state.positionMs)} of ${formatDuration(durationMs)}` : "Not playing"
        }
        onKeyDown={(e) => {
          const step: Record<string, number> = {
            ArrowRight: 5_000, ArrowUp: 5_000, ArrowLeft: -5_000, ArrowDown: -5_000,
            PageUp: 30_000, PageDown: -30_000, Home: -Infinity, End: Infinity,
          };
          const by = step[e.key];
          if (by === undefined || !loaded) return;
          e.preventDefault();
          seek(heard() + by);
        }}
        onPointerDown={(e) => {
          if (e.button !== 0 || !playable) return;
          e.currentTarget.setPointerCapture?.(e.pointerId);
          drag.current = {
            angle: polar(e).angle, at: heard(), travel: 0, x: e.clientX, y: e.clientY,
          };
        }}
        onPointerMove={(e) => {
          const { angle, radius } = polar(e);
          const d = drag.current;
          if (!d) {
            setReadout(view ? levelAt(view, timeAt(angle), radius) : null);
            return;
          }
          // The short way round, so passing twelve o'clock does not jump.
          const by = wrap(angle - d.angle + 0.5) - 0.5;
          d.angle = angle;
          d.travel += by;
          if (loaded && durationMs !== null && Math.hypot(e.clientX - d.x, e.clientY - d.y) >= DRAG_SLOP) {
            setReadout(null);
            seek(d.at - d.travel * durationMs);
          }
        }}
        onPointerUp={(e) => {
          const d = drag.current;
          drag.current = null;
          if (!d || Math.hypot(e.clientX - d.x, e.clientY - d.y) >= DRAG_SLOP) return;
          const { angle, radius } = polar(e);
          if (radius < HUB || radius > 1) return;
          player.play(track.id, {
            positionMs: timeAt(angle),
            // Leaves a passage, but keeps a whole-track loop.
            looping: loaded && state.looping && !state.passage,
          });
        }}
        onPointerCancel={() => (drag.current = null)}
        onPointerLeave={() => setReadout(null)}
      >
        <Disc trackId={track.id} analyzed={analyzed} view={view} look={look} />
        <span className="sm-needle" aria-hidden="true" />
      </div>
      <div className="sm-turntable-play">
        <PlayButton trackId={track.id} title={track.title} variant="needle" unavailable={unavailable} />
        <div>
          <Clock durationMs={durationMs} loaded={loaded} />
          <p className="sm-turntable-readout" aria-hidden="true">
            {readout ??
              (!view
                ? ""
                : playable
                  ? "Press the disc to play from there, or turn it."
                  : "Point at the disc to read it.")}
          </p>
        </div>
      </div>
    </div>
  );
}
