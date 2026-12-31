import { act, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { PlaybackControl, PlaybackState } from "../../ipc/types";
import { accept, heardNow, IDLE, player, positionAfter } from "./playback";
import { PlayButton } from "./PlayButton";
import { PlaybackStrip } from "./PlaybackStrip";

const load = vi.fn<(id: string, options: object) => Promise<null>>();
const control = vi.fn<(c: PlaybackControl) => Promise<null>>();

vi.mock("../../ipc/client", async (original) => ({
  ...(await original<typeof import("../../ipc/client")>()),
  isNativeRuntime: () => true,
  onPlaybackState: () => Promise.resolve(() => undefined),
  ipc: {
    loadPair: () => Promise.resolve(null),
    loadPlayback: (id: string, options: object) => load(id, options),
    controlPlayback: (c: PlaybackControl) => control(c),
    getPlaybackState: () => new Promise(() => undefined),
  },
}));

const loaded: PlaybackState = {
  ...IDLE,
  revision: 3,
  status: "paused",
  track: { id: "a", title: "Drone Study", artist: null },
  positionMs: 61_000,
  durationMs: 250_000,
};

const show = (ui: React.ReactNode) => render(<MemoryRouter>{ui}</MemoryRouter>);

beforeEach(() => {
  load.mockReset().mockResolvedValue(null);
  control.mockReset().mockResolvedValue(null);
  act(() => accept(IDLE));
});

describe("positionAfter", () => {
  const playing: PlaybackState = { ...loaded, status: "playing" };

  it("moves only while playing", () => {
    expect(positionAfter(playing, 250)).toBe(61_250);
    for (const status of ["paused", "loading", "ended", "error"] as const) {
      expect(positionAfter({ ...playing, status }, 250)).toBe(61_000);
    }
  });

  it("stops at the end, and wraps when looping", () => {
    const passage = { startMs: 60_000, endMs: 62_000 };
    expect(positionAfter({ ...playing, passage }, 5_000)).toBe(62_000);
    expect(positionAfter({ ...playing, passage, looping: true }, 1_500)).toBe(60_500);
    expect(positionAfter({ ...playing, positionMs: 249_900 }, 5_000)).toBe(250_000);
  });
});

describe("PlaybackStrip", () => {
  it("has no controls until something is loaded, and ignores Space", () => {
    show(<PlaybackStrip />);
    expect(screen.getByText("Nothing playing")).toBeInTheDocument();
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
    fireEvent.keyDown(document.body, { code: "Space" });
    expect(control).not.toHaveBeenCalled();
  });

  it("shows the track, its time and its transport", () => {
    act(() => accept(loaded));
    show(<PlaybackStrip />);
    expect(screen.getByRole("link", { name: "Drone Study" })).toHaveAttribute("href", "/tracks/a");
    expect(screen.getByRole("slider", { name: "Position" })).toHaveAttribute(
      "aria-valuetext",
      "1:01 of 4:10",
    );
    expect(screen.queryByRole("button", { name: "Clear passage" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Play" }));
    expect(control).toHaveBeenLastCalledWith({ type: "toggle" });
    fireEvent.change(screen.getByRole("slider", { name: "Position" }), {
      target: { value: "120000" },
    });
    expect(control).toHaveBeenLastCalledWith({ type: "seek", positionMs: 120_000 });
    expect(screen.getByText("2:00")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Loop track" }));
    expect(control).toHaveBeenLastCalledWith({ type: "setLooping", looping: true });
  });

  it("uses Space to switch a pair, and names nothing while it is blind", () => {
    const pair = { side: "b", matched: true, blind: false, first: null, trackIds: ["x", "a"] };
    act(() => accept({ ...loaded, pair } as PlaybackState));
    const { container } = show(<PlaybackStrip />);
    expect(screen.getByRole("link", { name: "B: Drone Study" })).toBeInTheDocument();
    expect(screen.getByText("Loudness matched")).toBeInTheDocument();
    fireEvent.keyDown(document.body, { code: "Space" });
    expect(control).toHaveBeenLastCalledWith({ type: "switch" });

    const blind = { ...pair, side: "first", blind: true, trackIds: null };
    act(() => accept({ ...loaded, track: null, pair: blind } as PlaybackState));
    expect(container).toHaveTextContent("Blind comparison");
    expect(container).not.toHaveTextContent("Drone");
    expect(screen.queryByRole("link")).not.toBeInTheDocument();
  });

  it("keeps a badge up while one band is heard, and 0 returns to the full range", () => {
    act(() => accept(loaded));
    show(<PlaybackStrip />);
    fireEvent.keyDown(document.body, { key: "0" });
    expect(control).not.toHaveBeenCalled();
    fireEvent.change(screen.getByRole("combobox", { name: "Frequency band heard" }), {
      target: { value: "low" },
    });
    expect(control).toHaveBeenLastCalledWith({ type: "setBand", band: "low" });

    // The badge stays even when nothing is loaded: the next track is filtered too.
    act(() => accept({ ...IDLE, revision: 9, band: "low" }));
    expect(screen.getByRole("button", { name: /Hearing Low only/ })).toBeInTheDocument();
    fireEvent.keyDown(document.body, { key: "0" });
    expect(control).toHaveBeenLastCalledWith({ type: "setBand", band: "full" });
  });

  it("mutes and returns to the volume from before", () => {
    show(<PlaybackStrip />);
    act(() => accept({ ...loaded, volume: 0.4 }));
    const mute = screen.getByRole("button", { name: "Mute" });
    expect(mute).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(mute);
    expect(control).toHaveBeenLastCalledWith({ type: "setVolume", volume: 0 });
    expect(mute).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(mute);
    expect(control).toHaveBeenLastCalledWith({ type: "setVolume", volume: 0.4 });
  });

  it("says that a file is still being opened", () => {
    show(<PlaybackStrip />);
    act(() => accept({ ...loaded, status: "loading" }));
    expect(screen.getByText("Opening…")).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Opening Drone Study");
  });

  it("names and clears a passage", () => {
    act(() =>
      accept({ ...loaded, passage: { startMs: 60_000, endMs: 62_500 }, looping: true }),
    );
    show(<PlaybackStrip />);
    expect(screen.getByText("1:00.0–1:02.5")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Loop passage" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    fireEvent.click(screen.getByRole("button", { name: "Clear passage" }));
    expect(control).toHaveBeenLastCalledWith({ type: "setPassage", passage: null });
  });

  it("toggles on Space, except where Space already means something", () => {
    act(() => accept(loaded));
    show(
      <>
        <input aria-label="Search" />
        <p>Prose</p>
        <PlaybackStrip />
      </>,
    );
    fireEvent.keyDown(screen.getByText("Prose"), { code: "Space" });
    expect(control).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(screen.getByRole("textbox"), { code: "Space" });
    fireEvent.keyDown(screen.getByRole("button", { name: "Stop" }), { code: "Space" });
    fireEvent.keyDown(screen.getByText("Prose"), { code: "Space", repeat: true });
    expect(control).toHaveBeenCalledTimes(1);
  });

  it("ignores Space while a modal is open, wherever focus is", () => {
    act(() => accept(loaded));
    show(
      <>
        <div role="dialog" aria-modal="true" aria-label="Rename" />
        <PlaybackStrip />
      </>,
    );
    fireEvent.keyDown(document.body, { code: "Space" });
    expect(control).not.toHaveBeenCalled();
  });

  it("announces changes of state and reports errors", () => {
    show(<PlaybackStrip />);
    act(() => accept({ ...loaded, status: "playing" }));
    expect(screen.getByRole("status")).toHaveTextContent("Playing Drone Study");
    act(() =>
      accept({
        ...loaded,
        status: "error",
        error: { code: "playback.device_lost", message: "Output gone.", recoverable: true },
      }),
    );
    expect(screen.getByRole("alert")).toHaveTextContent("Output gone.");
    expect(screen.getByRole("button", { name: "Play" })).toBeEnabled();
  });

  it("says so when a command cannot be delivered", async () => {
    load.mockRejectedValue({ code: "catalog.not_found", message: "Not found.", recoverable: false });
    show(
      <>
        <PlayButton trackId="a" title="Drone Study" />
        <PlaybackStrip />
      </>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Play Drone Study" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Not found.");
  });
});

describe("PlayButton", () => {
  it("loads its track, then pauses it, and leaves other tracks' buttons alone", () => {
    show(
      <>
        <PlayButton trackId="a" title="Drone Study" variant="icon" />
        <PlayButton trackId="b" title="Bell Study" variant="icon" />
      </>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Play Drone Study" }));
    expect(load).toHaveBeenCalledWith("a", {});
    act(() => accept({ ...loaded, status: "playing" }));
    fireEvent.click(screen.getByRole("button", { name: "Pause Drone Study" }));
    expect(control).toHaveBeenCalledWith({ type: "toggle" });
    expect(screen.getByRole("button", { name: "Play Bell Study" })).toBeInTheDocument();
  });

  it("is off, with the reason, when the file cannot be played", () => {
    show(<PlayButton trackId="a" title="Drone Study" unavailable="File missing" />);
    const button = screen.getByRole("button", { name: "Play Drone Study" });
    expect(button).toBeDisabled();
    expect(button).toHaveAttribute("title", "File missing");
    act(() => accept({ ...loaded, status: "playing" }));
    expect(screen.getByRole("button", { name: "Pause Drone Study" })).toBeEnabled();
  });
});

describe("heardNow", () => {
  it("places an aligned B in its own time, and A on the timeline", () => {
    player.playPair("a", "b", { offsetMs: 250 });
    const pair = { side: "a", matched: false, blind: false, first: null, trackIds: ["a", "b"] };
    accept({ ...loaded, positionMs: 1_000, pair } as PlaybackState);
    expect(heardNow()).toBe(1_000);
    accept({ ...loaded, positionMs: 1_000, pair: { ...pair, side: "b" } } as PlaybackState);
    expect(heardNow()).toBe(1_250);
    accept({ ...loaded, positionMs: 1_000 });
    expect(heardNow()).toBe(1_000);
  });
});
