import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import type { LanesView, RhythmView } from "../../ipc/types";
import { accept, IDLE } from "../playback/playback";
import { areaPath } from "../../visualizations/structure/AreaLane";
import { OverTime } from "./OverTime";
import { RhythmReading, describe as describeRhythm } from "./RhythmReading";

const load = vi.fn<(id: string, options: object) => Promise<null>>();
const lanes = vi.fn<() => Promise<unknown>>();
const map = vi.fn<() => Promise<unknown>>();
const rhythm = vi.fn<(id: string, passage: object | null, oneCycle: boolean) => Promise<unknown>>();

vi.mock("../../ipc/client", async (original) => ({
  ...(await original<typeof import("../../ipc/client")>()),
  isNativeRuntime: () => true,
  onPlaybackState: () => Promise.resolve(() => undefined),
  ipc: {
    loadPlayback: (id: string, options: object) => load(id, options),
    getPlaybackState: () => new Promise(() => undefined),
    getLanes: () => lanes(),
    getSimilarityMap: () => map(),
    getRhythm: (id: string, passage: object | null, one: boolean) => rhythm(id, passage, one),
  },
}));

const view: LanesView = {
  durationMs: 60_000,
  novelty: [null, 0.2, 0.9, null],
  harmonicChange: [0.1, 0.2, 0.1, 0.1],
  onsets: [[1], [0.5], [0]],
  sections: [
    { startMs: 0, endMs: 20_000, key: { tonic: 9, minor: true } },
    { startMs: 20_000, endMs: 60_000, key: null },
  ],
  repeats: [{ lengthMs: 10_000, startsMs: [0, 40_000], similarity: 0.9 }],
  key: { tonic: 0, minor: false },
  structureVersion: "",
  tonalVersion: "",
};

const reading = (r: RhythmView["rhythm"]): RhythmView => ({
  rhythm: r,
  recurrence: 1,
  algorithmVersion: "",
});

function show(child: React.ReactNode) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(<QueryClientProvider client={client}>{child}</QueryClientProvider>);
}

beforeEach(() => {
  load.mockReset().mockResolvedValue(null);
  lanes.mockReset().mockResolvedValue(view);
  map.mockReset().mockResolvedValue({ durationMs: 60_000, size: 1, cells: [255] });
  rhythm.mockReset().mockResolvedValue(reading({ kind: "tooFewEvents" }));
  act(() => accept(IDLE));
});

it("says what changes and loops a section or a return", async () => {
  show(<OverTime trackId="a" playable />);
  expect(await screen.findByText(/clearly changes once. Its pitches suggest C major/)).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Section 1, 0:00 to 0:20, suggests A minor" }));
  expect(load).toHaveBeenLastCalledWith("a", {
    positionMs: 0,
    passage: { startMs: 0, endMs: 20_000 },
    looping: true,
  });
  fireEvent.click(screen.getByRole("button", { name: "Heard again, time 2, 0:40 to 0:50" }));
  expect(load).toHaveBeenLastCalledWith(
    "a",
    expect.objectContaining({ passage: { startMs: 40_000, endMs: 50_000 } }),
  );
});

it("does not claim a key, a change or a return where there is none", async () => {
  lanes.mockResolvedValue({ ...view, key: null, repeats: [], sections: view.sections.slice(1) });
  show(<OverTime trackId="a" playable={false} />);
  expect(await screen.findByText(/does not clearly change. Its pitches do not suggest one key/)).toBeVisible();
  expect(screen.getByText(/Nothing of eight seconds or more returns/)).toBeVisible();
  expect(screen.getByRole("button", { name: /Section 1/ })).toBeDisabled();
});

it("compares every moment only when asked", async () => {
  show(<OverTime trackId="a" playable />);
  const ask = await screen.findByRole("button", { name: "Compare every moment" });
  expect(map).not.toHaveBeenCalled();
  fireEvent.click(ask);
  expect(await screen.findByRole("img", { name: /Similarity of every two moments/ })).toBeVisible();
});

it("explains why a track measured earlier has no lanes yet", async () => {
  lanes.mockRejectedValue({ code: "analysis.not_analyzed", message: "" });
  show(<OverTime trackId="a" playable />);
  expect(await screen.findByText(/once it has been analyzed again/)).toBeVisible();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

it("reads the looped passage, and takes it as one cycle when told to", async () => {
  show(<RhythmReading trackId="a" durationMs={60_000} tempoBpm={null} />);
  expect(await screen.findByText("No stable pulse detected here.")).toBeVisible();
  expect(rhythm).toHaveBeenCalledWith("a", null, false);
  expect(screen.queryByRole("radio")).not.toBeInTheDocument();

  const passage = { startMs: 1000, endMs: 3000 };
  const track = { id: "a", title: "A", artist: null };
  act(() => accept({ ...IDLE, revision: 9, status: "playing", track, passage }));
  rhythm.mockResolvedValue(
    reading({ kind: "cycle", cycleMs: 2000, marked: true, accents: [[1], [0], [0]] }),
  );
  fireEvent.click(screen.getByRole("radio", { name: "Passage as one cycle" }));
  expect(await screen.findByText("Your cycle lasts 2.00 s.")).toBeVisible();
  expect(rhythm).toHaveBeenLastCalledWith("a", passage, true);
});

it("does not call a steady beat a metre", () => {
  const cycle = (cycleMs: number) =>
    describeRhythm(reading({ kind: "cycle", cycleMs, marked: false, accents: [] }), 120)[0];
  expect(cycle(500)).toBe("Every beat is alike, 0.50 s apart.");
  expect(cycle(3500)).toBe("A cycle of 3.50 s keeps returning.");
});

it("breaks a lane where nothing was measured", () => {
  expect(areaPath([null, 1, 0.5, null, 2], 1)).toBe("M1 1V0.000H2V0.500H3V1ZM4 1V0.000H5V1Z");
  expect(areaPath([null], 1)).toBe("");
});
