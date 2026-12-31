import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SpectrogramView, TrackRecord } from "../../ipc/types";
import { accept, IDLE } from "../playback/playback";
import { TrackDisc, levelAt } from "./TrackDisc";

const load = vi.fn<(id: string, options: object) => Promise<null>>();
const control = vi.fn<(c: object) => Promise<null>>();

vi.mock("../../ipc/client", async (original) => ({
  ...(await original<typeof import("../../ipc/client")>()),
  isNativeRuntime: () => true,
  onPlaybackState: () => Promise.resolve(() => undefined),
  ipc: {
    loadPlayback: (id: string, options: object) => load(id, options),
    controlPlayback: (c: object) => control(c),
    getPlaybackState: () => new Promise(() => undefined),
  },
}));

const track = {
  id: "a", title: "A", durationMs: 100_000, availability: "available", analysisState: "ready",
} as TrackRecord;
const paused = {
  ...IDLE, status: "paused" as const, durationMs: 100_000,
  track: { id: "a", title: "A", artist: null },
};

function show(over: Partial<TrackRecord> = {}) {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <TrackDisc track={{ ...track, ...over }} analyzed view={undefined} />
    </QueryClientProvider>,
  );
  return screen.getByRole("slider", { name: "Position in the track" });
}

beforeEach(() => {
  load.mockReset().mockResolvedValue(null);
  control.mockReset().mockResolvedValue(null);
  act(() => accept(IDLE));
  // A disc of radius 100 centred on (100, 100).
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 200, 200),
  );
});

describe("TrackDisc", () => {
  it("plays from the pressed place, a quarter turn past the needle", () => {
    const disc = show();
    fireEvent.pointerDown(disc, { clientX: 100, clientY: 160, button: 0 });
    fireEvent.pointerUp(disc, { clientX: 100, clientY: 160 });
    expect(load).toHaveBeenCalledExactlyOnceWith("a", { positionMs: 25_000, looping: false });
  });

  it("ignores the hub, and files that cannot be played", () => {
    const disc = show();
    fireEvent.pointerDown(disc, { clientX: 105, clientY: 100, button: 0 });
    fireEvent.pointerUp(disc, { clientX: 105, clientY: 100 });
    expect(load).not.toHaveBeenCalled();
  });

  it("does not play a missing file", () => {
    const disc = show({ availability: "missing" });
    fireEvent.pointerDown(disc, { clientX: 100, clientY: 160, button: 0 });
    fireEvent.pointerUp(disc, { clientX: 100, clientY: 160 });
    expect(load).not.toHaveBeenCalled();
  });

  it("moves through time when turned, and stops at the start", () => {
    const disc = show();
    act(() => accept({ ...paused, positionMs: 50_000 }));
    // A quarter turn clockwise winds back a quarter of the track.
    fireEvent.pointerDown(disc, { clientX: 100, clientY: 40, button: 0 });
    fireEvent.pointerMove(disc, { clientX: 160, clientY: 100 });
    expect(control).toHaveBeenLastCalledWith({ type: "seek", positionMs: 25_000 });
    fireEvent.pointerMove(disc, { clientX: 100, clientY: 160 });
    fireEvent.pointerMove(disc, { clientX: 40, clientY: 100 });
    expect(control).toHaveBeenLastCalledWith({ type: "seek", positionMs: 0 });
    fireEvent.pointerUp(disc, { clientX: 40, clientY: 100 });
    expect(load).not.toHaveBeenCalled();
  });

  it("moves with the keyboard only while its track is loaded", () => {
    const disc = show();
    fireEvent.keyDown(disc, { key: "ArrowRight" });
    expect(control).not.toHaveBeenCalled();
    act(() => accept({ ...paused, positionMs: 50_000 }));
    fireEvent.keyDown(disc, { key: "ArrowRight" });
    expect(control).toHaveBeenLastCalledWith({ type: "seek", positionMs: 55_000 });
    fireEvent.keyDown(disc, { key: "End" });
    expect(control).toHaveBeenLastCalledWith({ type: "seek", positionMs: 100_000 });
  });
});

describe("levelAt", () => {
  const view = {
    durationMs: 1000, maxHz: 11_025, floorDb: -127.5, stepDb: 0.5, columns: 2, bands: 2,
    cells: [0, 0, 235, 0], reference: "",
  } as SpectrogramView;

  it("reads the stored cell, and nothing in the hub or past the end", () => {
    expect(levelAt(view, 700, 0.5)).toMatch(/−10\.0 dB$/);
    expect(levelAt(view, 100, 0.5)).toMatch(/at most −127\.5 dB$/);
    expect(levelAt(view, 700, 0.1)).toBeNull();
    expect(levelAt(view, 1000, 0.5)).toBeNull();
  });
});
