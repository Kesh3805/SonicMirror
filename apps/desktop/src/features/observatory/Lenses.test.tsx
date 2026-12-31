import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { ipc } from "../../ipc/client";
import type { TextureSearch, TrackRecord } from "../../ipc/types";
import { Lenses, Preview, SimilarTexture } from "./Lenses";

vi.mock("../../ipc/client", async (original) => ({
  ...(await original<typeof import("../../ipc/client")>()),
  ipc: { textureSearch: vi.fn() },
}));

const track = (over: Partial<TrackRecord>) =>
  ({
    id: "a",
    title: "A",
    availability: "available",
    analysisState: "queued",
    textureCoverage: "none",
    pulseAvailable: false,
    measured: false,
    harmonyAvailable: false,
    ...over,
  }) as TrackRecord;

function similar(t: TrackRecord, search: TextureSearch) {
  vi.mocked(ipc.textureSearch).mockResolvedValue(search);
  render(
    <QueryClientProvider client={new QueryClient()}>
      <MemoryRouter>
        <SimilarTexture track={t} />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Lenses", () => {
  const value = (name: string) => screen.getByText(name).nextElementSibling?.textContent;

  it("reports each lens on its own", () => {
    render(<Lenses track={track({ textureCoverage: "preview" })} />);
    expect(value("Playback")).toBe("Ready");
    expect(value("Texture")).toBe("Preview, from a few excerpts");
    expect(value("Pulse")).toBe("Not measured yet");
  });

  it("tells a missing pulse from a missing measurement", () => {
    render(<Lenses track={track({ analysisState: "queued", measured: true, textureCoverage: "full" })} />);
    expect(value("Pulse")).toBe("No steady pulse found");
  });
});

describe("Preview", () => {
  it("names the excerpts it was measured from", () => {
    const windows = [
      { startMs: 7500, endMs: 12_500 },
      { startMs: 60_000, endMs: 65_000 },
    ];
    render(<Preview preview={{ version: "scout/1.0.0", windows, features: [] }} />);
    const region = screen.getByRole("region", { name: "Preview" });
    expect(region).toHaveTextContent("10 seconds, at 0:07–0:12, 1:00–1:05");
    expect(region).toHaveTextContent("not the whole track");
  });
});

describe("SimilarTexture", () => {
  const match = { artist: null, distance: 0.5, contributions: { Timbre: 1 } };

  it("marks matches that were only previewed", async () => {
    similar(track({ textureCoverage: "full", analysisState: "ready" }), {
      coverage: "full",
      compared: 8,
      needed: 2,
      matches: [
        { ...match, trackId: "b", title: "B", coverage: "full" },
        { ...match, trackId: "c", title: "C", coverage: "preview" },
      ],
    });
    const items = await screen.findAllByRole("listitem");
    expect(items[0]).not.toHaveTextContent("preview");
    expect(within(items[1]!).getByText(/, preview$/)).toBeInTheDocument();
    expect(screen.getByText(/may change once they are analyzed/)).toBeInTheDocument();
  });

  it("says why there is nothing to compare", async () => {
    similar(track({ textureCoverage: "preview" }), {
      coverage: "preview",
      compared: 1,
      needed: 2,
      matches: [],
    });
    expect(await screen.findByText(/Needs at least 2 other measured tracks/)).toBeInTheDocument();
  });
});
