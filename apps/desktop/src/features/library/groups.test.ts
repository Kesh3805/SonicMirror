import type { TrackRecord } from "../../ipc/types";
import { groupAlbums, groupArtists } from "./groups";

let n = 0;
const track = (over: Partial<TrackRecord>) =>
  ({
    id: String(++n),
    title: `T${n}`,
    artist: null,
    album: null,
    albumArtist: null,
    discNumber: null,
    trackNumber: null,
    releaseYear: null,
    durationMs: 1000,
    ...over,
  }) as TrackRecord;

describe("groupAlbums", () => {
  it("orders by disc and track, with unnumbered tracks last", () => {
    const album = { album: "Suite", artist: "A" };
    const [suite] = groupAlbums([
      track({ ...album, title: "extra" }),
      track({ ...album, title: "d2t1", discNumber: 2, trackNumber: 1 }),
      track({ ...album, title: "t10", trackNumber: 10 }),
      track({ ...album, title: "t2", discNumber: 1, trackNumber: 2 }),
    ]);
    expect(suite?.tracks.map((t) => t.title)).toEqual(["t2", "t10", "extra", "d2t1"]);
  });

  it("keeps a compilation together but same-named albums apart", () => {
    const albums = groupAlbums([
      track({ album: "Hits", artist: "A", albumArtist: "Various Artists" }),
      track({ album: "hits", artist: "B", albumArtist: "Various Artists" }),
      track({ album: "Hits", artist: "Q" }),
    ]);
    expect(albums.map((a) => [a.artist, a.tracks.length])).toEqual([
      ["Q", 1],
      ["Various Artists", 2],
    ]);
  });

  it("leaves out tracks without an album tag", () => {
    expect(groupAlbums([track({ artist: "A" })])).toEqual([]);
  });
});

describe("groupArtists", () => {
  it("ignores case, shows the commonest spelling and counts albums", () => {
    const artists = groupArtists([
      track({ artist: "Björk", album: "One" }),
      track({ artist: "BJÖRK", album: "Two" }),
      track({ artist: "Björk", album: "One" }),
      track({}),
    ]);
    expect(artists).toHaveLength(1);
    expect(artists[0]).toMatchObject({ name: "Björk" });
    expect(artists[0]?.albums).toHaveLength(2);
    expect(artists[0]?.tracks).toHaveLength(3);
  });
});
