import { Link } from "react-router";
import { TagValue } from "../../components/TagValue";
import type { TrackRecord } from "../../ipc/types";
import { ANALYSIS_LABEL, AVAILABILITY_LABEL } from "../../lib/availability";
import { formatCodec, formatDuration } from "../../lib/format";
import { PlayButton } from "../playback/PlayButton";

/**
 * Dense catalog table (Redesign brief §4.3): 32px rows, caps headers, units
 * in headers rather than cells, and tag data in Geist versus decoded facts in
 * mono. Measurement columns arrive with a per-track summary IPC.
 */
export function TracksTable({ tracks }: { tracks: TrackRecord[] }) {
  return (
    <div className="sm-table-frame">
      <table className="sm-table">
        <caption className="sm-visually-hidden">{tracks.length} tracks</caption>
        <thead>
          <tr>
            <th scope="col" className="sm-col-play">
              <span className="sm-visually-hidden">Play</span>
            </th>
            <th scope="col">Title</th>
            <th scope="col" className="sm-col-artist">
              Artist
            </th>
            <th scope="col" className="sm-col-album">
              Album
            </th>
            <th scope="col" className="sm-col-num">
              Dur
            </th>
            <th scope="col" className="sm-col-codec">
              Codec
            </th>
            <th scope="col" className="sm-col-status">
              Status
            </th>
          </tr>
        </thead>
        <tbody>
          {tracks.map((t) => {
            const unavailable = AVAILABILITY_LABEL[t.availability];
            return (
              <tr key={t.id} data-availability={t.availability}>
                <td className="sm-col-play">
                  <PlayButton trackId={t.id} title={t.title} variant="icon" unavailable={unavailable} />
                </td>
                <td>
                  <Link to={`/tracks/${t.id}`} className="sm-track-link">
                    {t.title}
                  </Link>
                </td>
                <td className="sm-muted sm-col-artist">
                  <TagValue value={t.artist} />
                </td>
                <td className="sm-muted sm-col-album">
                  <TagValue value={t.album} />
                </td>
                <td className="sm-col-num sm-data">{formatDuration(t.durationMs)}</td>
                <td className="sm-col-codec sm-data">{formatCodec(t.codec)}</td>
                <td className="sm-col-status">
                  {unavailable ??
                    (t.textureCoverage === "preview" && t.analysisState === "queued"
                      ? "Preview"
                      : ANALYSIS_LABEL[t.analysisState])}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
