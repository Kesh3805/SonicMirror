// The interface's view of native playback. The native actor owns the clock;
// this module mirrors its last state and only interpolates the position
// between updates while audio is actually running (SAD §49).
import { useEffect, useState, useSyncExternalStore } from "react";
import { ipc, isApplicationError, isNativeRuntime, onPlaybackState } from "../../ipc/client";
import type { Band, PairOptions, Passage, PlaybackControl, PlaybackState } from "../../ipc/types";

export const IDLE: PlaybackState = {
  revision: 0,
  status: "idle",
  track: null,
  pair: null,
  positionMs: 0,
  durationMs: null,
  passage: null,
  looping: false,
  volume: 1,
  band: "full",
  underruns: 0,
  error: null,
};

interface Snapshot {
  state: PlaybackState;
  /** `performance.now()` when `state` arrived. */
  at: number;
}

let snapshot: Snapshot = { state: IDLE, at: 0 };
let connected = false;
const listeners = new Set<() => void>();

/** Adopt a state from the native side. Exported for tests. */
export function accept(state: PlaybackState) {
  snapshot = { state, at: performance.now() };
  for (const l of listeners) l();
}

function connect() {
  if (connected || !isNativeRuntime()) return;
  connected = true;
  onPlaybackState(accept)
    .then(() => ipc.getPlaybackState())
    .then((s) => {
      // An event may have overtaken the answer.
      if (s.revision >= snapshot.state.revision) accept(s);
    })
    .catch(() => {
      connected = false;
    });
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  connect();
  return () => {
    listeners.delete(listener);
  };
}

const read = () => snapshot;

export function usePlayback(): PlaybackState {
  return useSyncExternalStore(subscribe, read).state;
}

/** The state at this moment, for use after waiting for something. */
export const playbackNow = (): PlaybackState => snapshot.state;

/** Position `elapsed` ms after `s` was reported. */
export function positionAfter(s: PlaybackState, elapsed: number): number {
  if (s.status !== "playing") return s.positionMs;
  const start = s.passage?.startMs ?? 0;
  const end = s.passage?.endMs ?? s.durationMs ?? Infinity;
  const at = s.positionMs + Math.max(0, elapsed);
  if (at < end) return at;
  return s.looping && end > start ? start + ((at - start) % (end - start)) : end;
}

/** The position now, redrawn every frame while playing. */
export function usePosition(): number {
  const { state, at } = useSyncExternalStore(subscribe, read);
  const [now, setNow] = useState(at);
  const running = state.status === "playing";
  useEffect(() => {
    if (!running) return;
    let frame = requestAnimationFrame(function tick() {
      setNow(performance.now());
      frame = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(frame);
  }, [running]);
  return positionAfter(state, now - at);
}

function failed(error: unknown) {
  accept({
    ...snapshot.state,
    status: "error",
    error: isApplicationError(error)
      ? error
      : { code: "application.ipc", message: "Playback did not respond.", recoverable: true },
  });
}

function control(c: PlaybackControl) {
  ipc.controlPlayback(c).catch(failed);
}

/** B's position when A is at 0, for the pair that was last started here. */
let pairOffset = 0;
export const pairOffsetMs = () => pairOffset;

export interface PlayOptions {
  positionMs?: number;
  passage?: Passage;
  looping?: boolean;
}

/** The volume to return to after muting. */
let audible = 1;

export const player = {
  /** Play a track, replacing whatever is playing. */
  play(trackId: string, options: PlayOptions = {}) {
    ipc.loadPlayback(trackId, options).catch(failed);
  },
  /** Play two tracks on one timeline. */
  playPair(a: string, b: string, options: PairOptions = {}) {
    pairOffset = options.offsetMs ?? 0;
    ipc.loadPair(a, b, options).catch(failed);
  },
  /** Hear the other recording of the pair, at the same position. */
  switchSide: () => control({ type: "switch" }),
  reveal: () => control({ type: "reveal" }),
  toggle: () => control({ type: "toggle" }),
  stop: () => control({ type: "stop" }),
  seek(positionMs: number) {
    // Shown at once; the native answer replaces it a moment later.
    accept({ ...snapshot.state, positionMs });
    control({ type: "seek", positionMs });
  },
  clearPassage: () => control({ type: "setPassage", passage: null }),
  setLooping: (looping: boolean) => control({ type: "setLooping", looping }),
  setBand: (band: Band) => control({ type: "setBand", band }),
  /** Silence, and back to the volume from before. */
  toggleMute() {
    const { volume } = snapshot.state;
    if (volume > 0) audible = volume;
    player.setVolume(volume > 0 ? 0 : audible);
  },
  setVolume(volume: number) {
    accept({ ...snapshot.state, volume, positionMs: positionNow() });
    control({ type: "setVolume", volume });
  },
};

export function positionNow(): number {
  return positionAfter(snapshot.state, performance.now() - snapshot.at);
}

/**
 * Where the recording being heard is, in its own time. A pair runs on the
 * timeline of A, so an aligned B is somewhere else.
 */
export const heardNow = (): number =>
  positionNow() + (snapshot.state.pair?.side === "b" ? pairOffset : 0);
