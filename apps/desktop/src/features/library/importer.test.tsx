import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { ipc } from "../../ipc/client";
import type { LibraryActivity, ScanReport } from "../../ipc/types";
import { acceptActivity, QUIET, resetActivity, useLibrarySync } from "./activity";
import { describeScan, ImportStatus } from "./importer";

vi.mock("../../ipc/client", async (original) => ({
  ...(await original<typeof import("../../ipc/client")>()),
  ipc: {
    setAnalysisPaused: vi.fn().mockResolvedValue(null),
    cancelAnalysis: vi.fn().mockResolvedValue(null),
    retryAnalysis: vi.fn().mockResolvedValue(null),
  },
}));

const report: ScanReport = {
  folder: "Music",
  outcome: "complete",
  added: 1204,
  updated: 0,
  unchanged: 3,
  moved: 0,
  missing: 0,
  skipped: 0,
  skippedFiles: [],
};

let revision = 0;
const tell = (over: Partial<LibraryActivity>) =>
  act(() => acceptActivity({ ...QUIET, revision: ++revision, ...over }));

function Synced() {
  useLibrarySync();
  return <ImportStatus />;
}

function renderStatus() {
  const client = new QueryClient();
  const reload = vi.spyOn(client, "invalidateQueries");
  render(
    <QueryClientProvider client={client}>
      <Synced />
    </QueryClientProvider>,
  );
  return () => reload.mock.calls.map(([f]) => f?.queryKey?.[0]);
}

const panel = () => screen.queryByRole("region", { name: "Import and analysis" });
const press = (name: string) => fireEvent.click(screen.getByRole("button", { name }));

beforeEach(() => {
  revision = 0;
  resetActivity();
});

describe("ImportStatus", () => {
  it("stays out of the way until something happens", () => {
    renderStatus();
    expect(panel()).not.toBeInTheDocument();
    expect(screen.getByRole("status")).toBeEmptyDOMElement();
  });

  it("shows progress but announces only the phase", () => {
    renderStatus();
    tell({ scan: { folder: "Music", files: 12 } });
    expect(panel()).toHaveTextContent("Looking through Music · 12 audio files found");
    expect(screen.getByRole("status")).toHaveTextContent(/^Looking for audio files\.$/);
    tell({ lastScan: report, jobs: { ...QUIET.jobs, queued: 4, running: 1 } });
    expect(panel()).toHaveTextContent("Analyzing · 5 tracks to go");
    expect(screen.getByRole("status")).toHaveTextContent(/^Analyzing tracks\.$/);
  });

  it("names the quick first pass while it runs", () => {
    renderStatus();
    tell({ jobs: { ...QUIET.jobs, queued: 40, unscouted: 12 } });
    expect(panel()).toHaveTextContent("Quick first pass · 12 tracks to go");
    expect(panel()).toHaveTextContent("Analyzing · 40 tracks to go");
  });

  it("pauses, resumes and cancels", async () => {
    renderStatus();
    tell({ jobs: { ...QUIET.jobs, queued: 2 } });
    press("Pause");
    await waitFor(() => expect(ipc.setAnalysisPaused).toHaveBeenCalledWith(true, expect.anything()));
    tell({ paused: true, jobs: { ...QUIET.jobs, queued: 2 } });
    expect(screen.getByRole("button", { name: "Resume" })).toBeInTheDocument();
    press("Cancel");
    await waitFor(() => expect(ipc.cancelAnalysis).toHaveBeenCalled());
  });

  it("names unreadable files, offers a retry, and can be dismissed", async () => {
    renderStatus();
    const skippedFiles = [{ fileName: "broken.mp3", message: "the format is not supported" }];
    const state = {
      lastScan: { ...report, skipped: 21, skippedFiles },
      jobs: { ...QUIET.jobs, failed: 1 },
    };
    tell(state);
    expect(panel()).toHaveTextContent("broken.mp3 — the format is not supported");
    expect(panel()).toHaveTextContent("and 20 more");
    press("Try again");
    await waitFor(() => expect(ipc.retryAnalysis).toHaveBeenCalled());
    press("Dismiss");
    expect(panel()).not.toBeInTheDocument();
    tell(state);
    expect(panel()).not.toBeInTheDocument();
    tell({ ...state, lastScan: { ...report, added: 2 } });
    expect(panel()).toBeInTheDocument();
  });

  it("ignores a report that arrives late", () => {
    renderStatus();
    tell({ jobs: { ...QUIET.jobs, queued: 2 } });
    act(() => acceptActivity({ ...QUIET, revision: 0 }));
    expect(panel()).toHaveTextContent("2 tracks to go");
  });
});

describe("useLibrarySync", () => {
  it("reloads lists at intervals and everything once the work ends", () => {
    vi.useFakeTimers();
    try {
      const reloaded = renderStatus();
      tell({ jobs: { ...QUIET.jobs, queued: 3 } });
      tell({ jobs: { ...QUIET.jobs, queued: 2 } });
      expect(reloaded()).toEqual([]);
      act(() => vi.advanceTimersByTime(2000));
      expect(reloaded()).toEqual(["tracks", "track", "analysis", "preview", "collections"]);
      tell({});
      expect(reloaded()).toContain("atlas");
      const count = reloaded().length;
      act(() => vi.advanceTimersByTime(10_000));
      expect(reloaded()).toHaveLength(count);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("describeScan", () => {
  it("says what changed and never guesses about an unreadable folder", () => {
    expect(describeScan({ ...report, added: 2, missing: 1 })).toBe(
      "Music: 2 added, 1 no longer there.",
    );
    expect(describeScan({ ...report, added: 0 })).toBe("Music: nothing new.");
    expect(describeScan({ ...report, outcome: "unavailable" })).toBe(
      "Music could not be opened. Nothing in your library was changed.",
    );
    expect(describeScan({ ...report, added: 0, outcome: "cancelled" })).toBe(
      "Music: nothing new. Stopped before the end.",
    );
  });
});
