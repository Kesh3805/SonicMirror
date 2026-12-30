import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import type { WaveformView } from "../../ipc/types";
import { accept, IDLE } from "../playback/playback";
import { PlayableWaveform } from "./PlayableLanes";

const load = vi.fn<(id: string, options: object) => Promise<null>>();

vi.mock("../../ipc/client", async (original) => ({
  ...(await original<typeof import("../../ipc/client")>()),
  isNativeRuntime: () => true,
  onPlaybackState: () => Promise.resolve(() => undefined),
  ipc: {
    loadPlayback: (id: string, options: object) => load(id, options),
    getPlaybackState: () => new Promise(() => undefined),
  },
}));

const view = {
  durationMs: 10_000,
  bucketDurationMs: 100,
  min: Array.from({ length: 100 }, () => -0.5),
  max: Array.from({ length: 100 }, () => 0.5),
} as WaveformView;

beforeEach(() => {
  load.mockReset().mockResolvedValue(null);
  act(() => accept(IDLE));
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(private readonly notify: (e: { contentRect: { width: number } }[]) => void) {}
      observe() {
        this.notify([{ contentRect: { width: 1000 } }]);
      }
      disconnect() {}
    },
  );
  // The plot is 1000 px wide, so 1 px is 10 ms.
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 1000, 128),
  );
});

const plot = () => screen.getByRole("group", { name: /Waveform readout/ });

it("plays from a click", () => {
  render(<PlayableWaveform trackId="a" view={view} />);
  fireEvent.pointerDown(plot(), { clientX: 250, button: 0 });
  fireEvent.pointerUp(plot(), { clientX: 252 });
  expect(load).toHaveBeenCalledExactlyOnceWith("a", { positionMs: 2_500, looping: false });
});

it("loops a dragged passage, in either direction", () => {
  render(<PlayableWaveform trackId="a" view={view} />);
  fireEvent.pointerDown(plot(), { clientX: 600, button: 0 });
  fireEvent.pointerMove(plot(), { clientX: 400 });
  // Released past the left edge.
  fireEvent.pointerUp(plot(), { clientX: -40 });
  expect(load).toHaveBeenCalledExactlyOnceWith("a", {
    positionMs: 0,
    passage: { startMs: 0, endMs: 6_000 },
    looping: true,
  });
});

it("ignores other mouse buttons and cancelled drags", () => {
  render(<PlayableWaveform trackId="a" view={view} />);
  fireEvent.pointerDown(plot(), { clientX: 100, button: 2 });
  fireEvent.pointerUp(plot(), { clientX: 100, button: 2 });
  fireEvent.pointerDown(plot(), { clientX: 100, button: 0 });
  fireEvent.pointerCancel(plot());
  fireEvent.pointerUp(plot(), { clientX: 300 });
  expect(load).not.toHaveBeenCalled();
});

it("keeps a whole-track loop on click but drops a passage", () => {
  render(<PlayableWaveform trackId="a" view={view} />);
  const state = {
    ...IDLE,
    status: "paused" as const,
    track: { id: "a", title: "A", artist: null },
    durationMs: 10_000,
    looping: true,
  };
  act(() => accept(state));
  fireEvent.pointerDown(plot(), { clientX: 100, button: 0 });
  fireEvent.pointerUp(plot(), { clientX: 100 });
  expect(load).toHaveBeenLastCalledWith("a", { positionMs: 1_000, looping: true });
  act(() => accept({ ...state, passage: { startMs: 0, endMs: 500 } }));
  fireEvent.pointerDown(plot(), { clientX: 100, button: 0 });
  fireEvent.pointerUp(plot(), { clientX: 100 });
  expect(load).toHaveBeenLastCalledWith("a", { positionMs: 1_000, looping: false });
});

it("plays and marks a passage from the keyboard", () => {
  render(<PlayableWaveform trackId="a" view={view} />);
  const press = (key: string, shiftKey = false) => fireEvent.keyDown(plot(), { key, shiftKey });
  press("]"); // nothing under the crosshair yet
  press("ArrowRight", true);
  press("Enter");
  expect(load).toHaveBeenLastCalledWith("a", { positionMs: 1_000, looping: false });
  press("[");
  expect(screen.getByRole("status")).toHaveTextContent("passage start marked");
  press("ArrowRight", true);
  press("]");
  expect(load).toHaveBeenLastCalledWith("a", {
    positionMs: 1_000,
    passage: { startMs: 1_000, endMs: 2_000 },
    looping: true,
  });
  expect(load).toHaveBeenCalledTimes(2);
});
