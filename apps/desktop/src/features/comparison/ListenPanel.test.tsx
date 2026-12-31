import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  LevelMatch,
  Levels,
  PlaybackControl,
  PlaybackPair,
  PlaybackState,
  SignalComparison,
} from "../../ipc/types";
import { accept, IDLE } from "../playback/playback";
import { ListenPanel } from "./ListenPanel";

const matchLevels = vi.fn<() => Promise<LevelMatch>>();
const align = vi.fn<() => Promise<SignalComparison>>();
const loadPair = vi.fn<(a: string, b: string, options: object) => Promise<null>>();
const control = vi.fn<(c: PlaybackControl) => Promise<null>>();

vi.mock("../../ipc/client", async (original) => ({
  ...(await original<typeof import("../../ipc/client")>()),
  isNativeRuntime: () => true,
  onPlaybackState: () => Promise.resolve(() => undefined),
  ipc: {
    matchLevels: () => matchLevels(),
    align: () => align(),
    loadPair: (a: string, b: string, options: object) => loadPair(a, b, options),
    controlPlayback: (c: PlaybackControl) => control(c),
    getPlaybackState: () => new Promise(() => undefined),
    listTracks: () => Promise.resolve([]),
    getWaveform: () => Promise.reject(new Error("not analyzed")),
  },
}));

const levels = (over: Partial<Levels>): Levels => ({
  channels: 2,
  sampleRateHz: 44_100,
  playedLufs: -14,
  nativeLufs: -14,
  reason: null,
  samplePeakDbfs: -1,
  truePeakDbtp: -0.4,
  ...over,
});

const found: LevelMatch = {
  left: levels({}),
  right: levels({ playedLufs: -10, nativeLufs: -13, channels: 1 }),
  matched: { targetLufs: -14.6, gainsDb: [-0.6, -4.6], loweredDb: 0.6 },
};

const pair = (over: Partial<PlaybackPair>): PlaybackState => ({
  ...IDLE,
  revision: 1,
  status: "playing",
  durationMs: 60_000,
  pair: { side: "a", matched: true, blind: false, first: null, trackIds: ["a", "b"], ...over },
});

const show = () =>
  render(
    <QueryClientProvider client={new QueryClient()}>
      <ListenPanel a="a" b="b" />
    </QueryClientProvider>,
  );

beforeEach(() => {
  matchLevels.mockReset().mockResolvedValue(found);
  loadPair.mockReset().mockResolvedValue(null);
  control.mockReset().mockResolvedValue(null);
  act(() => accept(IDLE));
});

describe("ListenPanel", () => {
  it("starts both recordings at their matched gains", async () => {
    show();
    fireEvent.click(screen.getByRole("button", { name: "Listen to A and B" }));
    await waitFor(() => expect(loadPair).toHaveBeenCalled());
    expect(loadPair).toHaveBeenCalledWith(
      "a",
      "b",
      expect.objectContaining({ gainsDb: [-0.6, -4.6], blind: false, positionMs: 0 }),
    );
  });

  it("tells sample from true peak, and played from native loudness", async () => {
    show();
    const row = async (name: RegExp) =>
      (await screen.findByRole("rowheader", { name })).closest("tr");
    expect(await row(/^Sample peak/)).toHaveTextContent("dBFS");
    expect(await row(/^True peak/)).toHaveTextContent("dBTP");
    expect(await row(/file's channels/)).toHaveTextContent(/−?-?13\.0.*LUFS · 1.*ch/);
    expect(screen.getByText(/to keep peaks below/)).toBeInTheDocument();
  });

  it("plays unmatched when asked to, or when there is nothing to match", async () => {
    matchLevels.mockResolvedValue({
      left: levels({ playedLufs: null, nativeLufs: null, reason: "below_absolute_gate" }),
      right: levels({}),
      matched: null,
    });
    show();
    expect(await screen.findByText(/Cannot be matched/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Listen to A and B" }));
    await waitFor(() => expect(loadPair).toHaveBeenCalled());
    expect(loadPair.mock.calls[0]![2]).not.toHaveProperty("gainsDb");
  });

  it("switches only to the recording that is not heard", () => {
    act(() => accept(pair({})));
    show();
    fireEvent.click(screen.getByRole("button", { name: "A" }));
    expect(control).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "B" }));
    expect(control).toHaveBeenCalledWith({ type: "switch" });
  });

  it("moves what is playing to the aligned position, but not a blind trial", async () => {
    const aligned: SignalComparison = {
      alignment: {
        algorithmVersion: "alignment/1.0.0",
        sampleRateHz: 44_100,
        withheld: null,
        offsetMs: 250,
        gainDb: 0,
        inverted: false,
        driftPpm: 0,
        measuredDriftPpm: null,
        lagSpreadSamples: null,
        ambiguity: 0,
        examined: { startMs: 0, endMs: 10_000 },
        validated: [],
        validatedMs: 0,
        blocks: [],
      },
      difference: null,
    };
    let finish: (found: SignalComparison) => void = () => undefined;
    align.mockImplementation(() => new Promise((resolve) => (finish = resolve)));
    act(() => accept(pair({ side: "b" })));
    show();
    fireEvent.click(screen.getByRole("button", { name: "Align B to A" }));
    act(() => finish(aligned));
    await waitFor(() => expect(loadPair).toHaveBeenCalledTimes(1));
    expect(loadPair.mock.calls[0]![2]).toMatchObject({ offsetMs: 250, second: true });

    fireEvent.click(screen.getByRole("button", { name: "Align B to A" }));
    act(() => accept(pair({ side: "first", blind: true, trackIds: null })));
    await act(async () => {
      finish({ ...aligned, alignment: { ...aligned.alignment, offsetMs: 300 } });
      await Promise.resolve();
    });
    expect(loadPair).toHaveBeenCalledTimes(1);
  });

  it("shows no level or name in a blind trial, then the answer", () => {
    act(() => accept(pair({ side: "second", blind: true, trackIds: null })));
    show();
    const region = screen.getByRole("region", { name: "Blind comparison" });
    expect(region).not.toHaveTextContent(/LUFS|dB|\bA\b|\bB\b/);
    expect(matchLevels).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "I prefer 2" }));
    expect(control).toHaveBeenCalledWith({ type: "reveal" });
    act(() => accept(pair({ side: "a", first: "b" })));
    expect(screen.getByRole("status")).toHaveTextContent(
      "1 was B and 2 was A. You preferred A.",
    );
  });
});
