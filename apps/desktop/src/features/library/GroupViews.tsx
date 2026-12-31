import { useMemo } from "react";
import { Link, useSearchParams } from "react-router";
import { EmptyState } from "../../components/EmptyState";
import { TagValue } from "../../components/TagValue";
import type { TrackRecord } from "../../ipc/types";
import { formatCount, formatTotalDuration } from "../../lib/format";
import { type Album, groupAlbums, groupArtists, totalDuration } from "./groups";
import { DiscStrip } from "./DiscStrip";
import { TrackBrowser } from "./TrackBrowser";

const count = (n: number, one: string) => `${formatCount(n)} ${n === 1 ? one : `${one}s`}`;
const open = (view: string, key: string) => `/library/${view}?open=${encodeURIComponent(key)}`;

/** Tracks a view cannot place, so nothing silently disappears. */
function Untagged({ n, tag }: { n: number; tag: string }) {
  if (n === 0) return null;
  return (
    <p className="sm-group-note">
      {count(n, "track")} without {tag} tag {n === 1 ? "is" : "are"} listed only under{" "}
      <Link to="/library/tracks">Tracks</Link>.
    </p>
  );
}

function AlbumTable({ albums }: { albums: Album[] }) {
  return (
    <div className="sm-table-frame">
      <table className="sm-table">
        <caption className="sm-visually-hidden">{count(albums.length, "album")}</caption>
        <thead>
          <tr>
            <th scope="col">Album</th>
            <th scope="col" className="sm-group-artist">
              Artist
            </th>
            <th scope="col" className="sm-group-discs">
              <span className="sm-visually-hidden">Its tracks as discs</span>
            </th>
            <th scope="col" className="sm-col-num">
              Year
            </th>
            <th scope="col" className="sm-col-num">
              Tracks
            </th>
            <th scope="col" className="sm-group-total">
              Length
            </th>
          </tr>
        </thead>
        <tbody>
          {albums.map((a) => (
            <tr key={a.key} className="sm-group-row">
              <td>
                <Link to={open("albums", a.key)} className="sm-track-link sm-group-link" title={a.title}>
                  {a.title}
                </Link>
              </td>
              <td className="sm-muted sm-group-artist">
                <TagValue value={a.artist} />
              </td>
              <td className="sm-group-discs">
                <DiscStrip tracks={a.tracks} />
              </td>
              <td className="sm-col-num">{a.year ?? ""}</td>
              <td className="sm-col-num">{formatCount(a.tracks.length)}</td>
              <td className="sm-group-total">{formatTotalDuration(totalDuration(a.tracks))}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function GroupHead({ title, to, back, facts }: { title: string; to: string; back: string; facts: string[] }) {
  return (
    <div className="sm-group-head">
      <p>
        <Link to={to} className="sm-back">
          {back}
        </Link>
      </p>
      <h2 className="sm-group-title">{title}</h2>
      <p className="sm-count-line">{facts.join(", ")}</p>
    </div>
  );
}

/** A group whose tags changed since the link was made. */
function Gone({ what, to }: { what: string; to: string }) {
  return (
    <EmptyState
      title={`This ${what} is not in your library.`}
      size="section"
      action={
        <Link className="sm-button sm-button-secondary" to={to}>
          All {what}s
        </Link>
      }
    >
      The tags of its files may have changed.
    </EmptyState>
  );
}

export function AlbumsView({ tracks }: { tracks: TrackRecord[] }) {
  const albums = useMemo(() => groupAlbums(tracks), [tracks]);
  const key = useSearchParams()[0].get("open");
  if (key !== null) {
    const album = albums.find((a) => a.key === key);
    if (!album) return <Gone what="album" to="/library/albums" />;
    return (
      <>
        <GroupHead
          title={album.title}
          to="/library/albums"
          back="All albums"
          facts={[
            ...(album.artist ? [album.artist] : []),
            ...(album.year ? [String(album.year)] : []),
            count(album.tracks.length, "track"),
            formatTotalDuration(totalDuration(album.tracks)),
          ]}
        />
        <TrackBrowser tracks={album.tracks} ordered />
      </>
    );
  }
  const untagged = tracks.filter((t) => t.album === null).length;
  return (
    <>
      {albums.length > 0 ? (
        <AlbumTable albums={albums} />
      ) : (
        <EmptyState title="No album tags yet." size="section">
          Albums are grouped from the tags in your files.
        </EmptyState>
      )}
      <Untagged n={untagged} tag="an album" />
    </>
  );
}

export function ArtistsView({ tracks }: { tracks: TrackRecord[] }) {
  const artists = useMemo(() => groupArtists(tracks), [tracks]);
  const key = useSearchParams()[0].get("open");
  if (key !== null) {
    const artist = artists.find((a) => a.key === key);
    if (!artist) return <Gone what="artist" to="/library/artists" />;
    return (
      <>
        <GroupHead
          title={artist.name}
          to="/library/artists"
          back="All artists"
          facts={[
            count(artist.albums.length, "album"),
            count(artist.tracks.length, "track"),
            formatTotalDuration(totalDuration(artist.tracks)),
          ]}
        />
        <TrackBrowser tracks={artist.tracks} />
      </>
    );
  }
  const untagged = tracks.filter((t) => t.artist === null).length;
  if (artists.length === 0) {
    return (
      <>
        <EmptyState title="No artist tags yet." size="section">
          Artists are grouped from the tags in your files.
        </EmptyState>
        <Untagged n={untagged} tag="an artist" />
      </>
    );
  }
  return (
    <>
      <div className="sm-table-frame">
        <table className="sm-table">
          <caption className="sm-visually-hidden">{count(artists.length, "artist")}</caption>
          <thead>
            <tr>
              <th scope="col">Artist</th>
              <th scope="col" className="sm-group-discs">
                <span className="sm-visually-hidden">Their tracks as discs</span>
              </th>
              <th scope="col" className="sm-col-num">
                Albums
              </th>
              <th scope="col" className="sm-col-num">
                Tracks
              </th>
              <th scope="col" className="sm-group-total">
                Length
              </th>
            </tr>
          </thead>
          <tbody>
            {artists.map((a) => (
              <tr key={a.key} className="sm-group-row">
                <td>
                  <Link
                    to={open("artists", a.key)}
                    className="sm-track-link sm-group-link"
                    title={a.name}
                  >
                    {a.name}
                  </Link>
                </td>
                <td className="sm-group-discs">
                  <DiscStrip tracks={a.tracks} />
                </td>
                <td className="sm-col-num">{formatCount(a.albums.length)}</td>
                <td className="sm-col-num">{formatCount(a.tracks.length)}</td>
                <td className="sm-group-total">
                  {formatTotalDuration(totalDuration(a.tracks))}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <Untagged n={untagged} tag="an artist" />
    </>
  );
}
