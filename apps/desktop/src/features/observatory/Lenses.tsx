import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";
import { ErrorNotice } from "../../components/ErrorNotice";
import { SkeletonRows } from "../../components/Skeleton";
import { ipc } from "../../ipc/client";
import type { TrackPreview, TrackRecord } from "../../ipc/types";
import { AVAILABILITY_LABEL } from "../../lib/availability";
import { formatCount, formatDuration } from "../../lib/format";
import { readiness } from "../../lib/readiness";
import { dominantGroup, formatDistance } from "../atlas/neighbours";
import { Disc } from "../../visualizations/disc/Disc";
import { trackLook } from "../playback/PlayableDisc";
import { MeasurementGrid } from "./MeasurementGrid";
import "./lenses.css";

const MATCHES = 5;

/** What this track can answer now, and why the rest is missing. */
export function Lenses({ track }: { track: TrackRecord }) {
  const r = readiness(track);
  const analyzed = track.measured;
  const rows: [string, boolean, string][] = [
    [
      "Playback",
      r.playbackReady,
      r.playbackReady ? "Ready" : (AVAILABILITY_LABEL[track.availability] ?? "Not available"),
    ],
    [
      "Texture",
      r.textureSearchable,
      track.textureCoverage === "full"
        ? "Whole track"
        : track.textureCoverage === "preview"
          ? "Preview, from a few excerpts"
          : analyzed
            ? "Not measurable"
            : "Not heard yet",
    ],
    [
      "Pulse",
      r.pulseAvailable,
      r.pulseAvailable ? "Tempo estimated" : analyzed ? "No steady pulse found" : "Not measured yet",
    ],
    [
      "Harmony",
      r.harmonyAvailable,
      r.harmonyAvailable ? "Pitches measured" : analyzed ? "No pitches measured" : "Not measured yet",
    ],
  ];
  return (
    <dl className="sm-lenses" aria-label="What this track can answer">
      {rows.map(([name, ready, text]) => (
        <div key={name} data-ready={ready}>
          <dt>{name}</dt>
          <dd>{text}</dd>
        </div>
      ))}
    </dl>
  );
}

/** Texture heard in a few excerpts, always shown with which ones they were. */
export function Preview({ preview }: { preview: TrackPreview }) {
  const heard = preview.windows.reduce((sum, w) => sum + w.endMs - w.startMs, 0);
  return (
    <section className="sm-preview" aria-labelledby="preview-heading">
      <h2 id="preview-heading" className="sm-section-title">
        Preview
      </h2>
      <p>
        Heard so far: <span>{formatCount(heard / 1000)}</span> seconds, at{" "}
        <span>
          {preview.windows
            .map((w) => `${formatDuration(w.startMs)}–${formatDuration(w.endMs)}`)
            .join(", ")}
        </span>
        . These values describe those excerpts, not the whole track. Loudness, dynamics and tempo
        need the full analysis.
      </p>
      <MeasurementGrid features={preview.features} />
    </section>
  );
}

/** Tracks that sound alike at any moment, among all heard so far. */
export function SimilarTexture({ track }: { track: TrackRecord }) {
  const search = useQuery({
    queryKey: ["texture", track.id, MATCHES],
    queryFn: () => ipc.textureSearch(track.id, MATCHES),
    enabled: track.textureCoverage !== "none",
  });
  if (track.textureCoverage === "none") return null;
  const data = search.data;
  return (
    <section className="sm-similar" aria-labelledby="similar-heading">
      <h2 id="similar-heading" className="sm-section-title">
        Similar texture
      </h2>
      {search.isError ? (
        <ErrorNotice error={search.error} onRetry={() => void search.refetch()} />
      ) : data === undefined ? (
        <SkeletonRows rows={MATCHES} rowHeight={44} />
      ) : data.matches.length === 0 ? (
        <p className="sm-similar-note">
          {data.compared < data.needed
            ? `Needs at least ${data.needed} other measured tracks to compare with; there ${data.compared === 1 ? "is" : "are"} ${data.compared}.`
            : "No other tracks to compare with."}
        </p>
      ) : (
        <>
          <ol>
            {data.matches.map((m) => {
              const group = dominantGroup(m.contributions);
              return (
                <li key={m.trackId}>
                  <Disc
                    trackId={m.trackId}
                    analyzed={m.coverage === "full"}
                    look={() => trackLook(m.trackId)}
                  />
                  <span className="sm-similar-distance" aria-label={`distance ${formatDistance(m.distance)}`}>
                    {formatDistance(m.distance)}
                  </span>
                  <Link to={`/tracks/${m.trackId}`}>
                    <span className="sm-similar-title">{m.title}</span>
                    <span className="sm-similar-meta">
                      {m.artist && `${m.artist}, `}
                      {group ? `differs most in ${group.label.toLowerCase()}` : "identical texture"}
                      {m.coverage === "preview" && ", preview"}
                    </span>
                  </Link>
                </li>
              );
            })}
          </ol>
          <p className="sm-similar-note">
            Compared with {formatCount(data.compared)} tracks by timbre, spectral balance and
            texture; dynamics are left out. Smaller is closer.
            {(data.coverage === "preview" || data.matches.some((m) => m.coverage === "preview")) &&
              " Distances to previewed tracks may change once they are analyzed in full."}
          </p>
        </>
      )}
    </section>
  );
}
