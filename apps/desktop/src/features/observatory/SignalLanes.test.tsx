import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { SignalLanes } from "./SignalLanes";

const decompose = vi.fn<(id: string) => Promise<unknown>>();

const waveform = { durationMs: 1000, bucketDurationMs: 100, min: [-0.5], max: [0.5] };
const spectrogram = {
  durationMs: 1000,
  maxHz: 11_025,
  floorDb: -127.5,
  stepDb: 0.5,
  reference: "",
  columns: 1,
  bands: 1,
  cells: [0],
};

vi.mock("../../ipc/client", async (original) => ({
  ...(await original<typeof import("../../ipc/client")>()),
  ipc: {
    getWaveform: () => Promise.resolve(waveform),
    getSpectrogram: () => Promise.resolve(spectrogram),
    decompose: (id: string) => decompose(id),
    getPlaybackState: () => new Promise(() => undefined),
  },
}));

function show() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <SignalLanes trackId="t1" playable />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  const part = { waveform, spectrogram };
  decompose.mockReset().mockResolvedValue({ harmonic: part, percussive: part, residual: part });
});

it("separates only when asked, once for all parts, and says it is an estimate", async () => {
  show();
  expect(screen.getByRole("radio", { name: "Whole" })).toBeChecked();
  expect(decompose).not.toHaveBeenCalled();
  expect(screen.queryByText(/not a stem/)).not.toBeInTheDocument();

  fireEvent.click(screen.getByRole("radio", { name: "Percussive" }));
  expect(await screen.findByText(/an estimate, not a stem/)).toHaveTextContent(/What is struck/);
  fireEvent.click(screen.getByRole("radio", { name: "Residual" }));
  expect(await screen.findByText(/clearly neither/)).toBeInTheDocument();
  expect(decompose).toHaveBeenCalledTimes(1);
});

it("shows one notice when the file cannot be read", async () => {
  decompose.mockRejectedValue({ code: "media.open", message: "The file is gone." });
  show();
  fireEvent.click(screen.getByRole("radio", { name: "Harmonic" }));
  expect(await screen.findAllByRole("alert")).toHaveLength(1);
});
