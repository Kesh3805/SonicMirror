// Albums and artists, grouped from file tags alone. Nothing is looked up or
// guessed: a track without the tag stays out of the group and is counted.
import type { TrackRecord } from "../../ipc/types";

export interface Album {
  /** Stable while the tags are; used in the address. */
  key: string;
  title: string;
  /** From the album-artist tag, or the track artist where there is none. */
  artist: string | null;
  year: number | null;
  /** In disc and track order; unnumbered tracks last, by title. */
  tracks: TrackRecord[];
}

export interface Artist {
  key: string;
  name: string;
  albums: Album[];
  tracks: TrackRecord[];
}

const fold = (s: string) => s.normalize("NFC").toLowerCase();
const byText = new Intl.Collator("en", { sensitivity: "base", numeric: true }).compare;

/** The commonest value, the earliest one on a tie. */
function commonest<T>(values: T[]): T | undefined {
  const counts = new Map<T, number>();
  for (const v of values) counts.set(v, (counts.get(v) ?? 0) + 1);
  let best: T | undefined;
  for (const [v, n] of counts) if (best === undefined || n > (counts.get(best) ?? 0)) best = v;
  return best;
}

function groupBy(tracks: TrackRecord[], keyOf: (t: TrackRecord) => string | null) {
  const groups = new Map<string, TrackRecord[]>();
  for (const t of tracks) {
    const key = keyOf(t);
    if (key === null) continue;
    const group = groups.get(key);
    if (group) group.push(t);
    else groups.set(key, [t]);
  }
  return groups;
}

const place = (n: number | null) => n ?? Infinity;
const compare = (a: number, b: number) => (a === b ? 0 : a < b ? -1 : 1);

export const albumArtist = (t: TrackRecord) => t.albumArtist ?? t.artist;

export function groupAlbums(tracks: TrackRecord[]): Album[] {
  const groups = groupBy(tracks, (t) =>
    t.album === null ? null : JSON.stringify([fold(t.album), fold(albumArtist(t) ?? "")]),
  );
  return [...groups]
    .map(([key, members]) => ({
      key,
      title: commonest(members.map((t) => t.album ?? "")) ?? "",
      artist: commonest(members.map(albumArtist)) ?? null,
      year: commonest(members.flatMap((t) => (t.releaseYear === null ? [] : [t.releaseYear]))) ?? null,
      tracks: [...members].sort(
        (a, b) =>
          compare(a.discNumber ?? 1, b.discNumber ?? 1) ||
          compare(place(a.trackNumber), place(b.trackNumber)) ||
          byText(a.title, b.title),
      ),
    }))
    .sort((a, b) => byText(a.title, b.title) || byText(a.artist ?? "", b.artist ?? ""));
}

/** One entry per track-artist tag, exactly as written: "A feat. B" is its own. */
export function groupArtists(tracks: TrackRecord[]): Artist[] {
  const groups = groupBy(tracks, (t) => (t.artist === null ? null : fold(t.artist)));
  return [...groups]
    .map(([key, members]) => ({
      key,
      name: commonest(members.map((t) => t.artist ?? "")) ?? "",
      albums: groupAlbums(members),
      tracks: [...members].sort((a, b) => byText(a.title, b.title)),
    }))
    .sort((a, b) => byText(a.name, b.name));
}

export const totalDuration = (tracks: TrackRecord[]) =>
  tracks.reduce((sum, t) => sum + (t.durationMs ?? 0), 0);
