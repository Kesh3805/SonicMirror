import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import type { TrackRecord } from "../../ipc/types";
import { AlbumsView, ArtistsView } from "./GroupViews";

const track = (id: string, over: Partial<TrackRecord>) =>
  ({
    id,
    title: `Track ${id}`,
    artist: "A",
    album: "First",
    albumArtist: null,
    discNumber: null,
    trackNumber: null,
    releaseYear: 1999,
    durationMs: 60_000,
    codec: "flac",
    availability: "available",
    analysisState: "ready",
    ...over,
  }) as TrackRecord;

const tracks = [track("1", {}), track("2", { album: "Second" }), track("3", { album: null })];
const show = (view: React.ReactNode, at = "/library/albums") =>
  render(
    <QueryClientProvider client={new QueryClient()}>
      <MemoryRouter initialEntries={[at]}>{view}</MemoryRouter>
    </QueryClientProvider>,
  );

describe("AlbumsView", () => {
  it("lists albums, opens one, and accounts for untagged tracks", () => {
    show(<AlbumsView tracks={tracks} />);
    expect(screen.getByText(/1 track without an album tag is listed only under/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("link", { name: "Second" }));
    expect(screen.getByRole("heading", { name: "Second" })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Track 2" })).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Track 1" })).not.toBeInTheDocument();
  });

  it("explains a link to an album that is gone", () => {
    show(<AlbumsView tracks={tracks} />, "/library/albums?open=nope");
    expect(screen.getByText("This album is not in your library.")).toBeInTheDocument();
  });
});

describe("ArtistsView", () => {
  it("opens an artist with all their tracks", () => {
    show(<ArtistsView tracks={tracks} />, "/library/artists");
    fireEvent.click(screen.getByRole("link", { name: "A" }));
    expect(screen.getAllByRole("link", { name: /^Track \d$/ })).toHaveLength(3);
  });
});
