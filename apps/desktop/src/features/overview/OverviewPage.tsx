import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";
import { EmptyState } from "../../components/EmptyState";
import { ErrorNotice } from "../../components/ErrorNotice";
import { Skeleton } from "../../components/Skeleton";
import { ipc, isNativeRuntime } from "../../ipc/client";
import type { TrackRecord } from "../../ipc/types";
import { formatCount, formatDate, formatTotalDuration } from "../../lib/format";
import { NO_ARTIST } from "../../lib/tags";
import { Disc } from "../../visualizations/disc/Disc";
import { DiscCard } from "../library/DiscCard";
import { ImportActions, ImportStatus } from "../library/importer";
import { spectrogramQuery } from "../observatory/queries";
import { trackLook } from "../playback/PlayableDisc";
import { usePlayback } from "../playback/playback";
import "./overview.css";

const RECENT = 8;

function distinct(values: (string | null)[]): number {
  return new Set(values.filter((v): v is string => Boolean(v))).size;
}

/** Collection figures, all from the same catalog query as the Library. */
function Counts({ tracks }: { tracks: TrackRecord[] }) {
  const known = tracks.filter((t) => t.durationMs !== null);
  const total = known.reduce((sum, t) => sum + (t.durationMs ?? 0), 0);
  const cells = [
    { label: "Tracks", value: formatCount(tracks.length) },
    { label: "Artists", value: formatCount(distinct(tracks.map((t) => t.artist))) },
    { label: "Albums", value: formatCount(distinct(tracks.map((t) => t.album))) },
    { label: "Total duration", value: known.length > 0 ? formatTotalDuration(total) : "—" },
  ];
  return (
    <section aria-label="Collection counts">
      <dl className="sm-counts">
        {cells.map((c) => (
          <div key={c.label} className="sm-count">
            <dt>{c.label}</dt>
            <dd>{c.value}</dd>
          </div>
        ))}
      </dl>
      {known.length < tracks.length && (
        <p className="sm-footnote">
          Duration unknown for {formatCount(tracks.length - known.length)}{" "}
          {tracks.length - known.length === 1 ? "track" : "tracks"}.
        </p>
      )}
      <p className="sm-footnote">Artists and albums count distinct values found in file tags.</p>
    </section>
  );
}

/** One track, very large: what is playing, or the newest one measured. */
function Lead({ tracks }: { tracks: TrackRecord[] }) {
  const playing = usePlayback().track?.id;
  const measured = tracks.filter((t) => t.analysisState === "ready");
  const newest = measured.reduce<TrackRecord | undefined>(
    (best, t) => (!best || t.createdAtMs > best.createdAtMs ? t : best),
    undefined,
  );
  const lead = measured.find((t) => t.id === playing) ?? newest;
  const fine = useQuery({
    ...spectrogramQuery(lead?.id ?? ""),
    enabled: lead !== undefined && isNativeRuntime(),
  });
  if (!lead) return null;
  return (
    <Link to={`/tracks/${lead.id}`} className="sm-lead">
      <Disc
        key={lead.id}
        trackId={lead.id}
        analyzed
        view={fine.data}
        look={() => trackLook(lead.id)}
      />
      <span className="sm-lead-text">
        <span className="sm-lead-note">{lead.id === playing ? "Playing now" : "Newest measured"}</span>
        <span className="sm-lead-title">{lead.title}</span>
        <span className="sm-lead-note">{lead.artist ?? NO_ARTIST}</span>
      </span>
    </Link>
  );
}

function Recent({ tracks }: { tracks: TrackRecord[] }) {
  const recent = [...tracks].sort((a, b) => b.createdAtMs - a.createdAtMs).slice(0, RECENT);
  return (
    <section className="sm-recent" aria-labelledby="recent-heading">
      <div className="sm-recent-head">
        <h2 id="recent-heading" className="sm-section-title">
          Recently added
        </h2>
        <Link to="/library/tracks" className="sm-button sm-button-secondary">
          Open library
        </Link>
      </div>
      <ol className="sm-cards">
        {recent.map((t) => (
          <DiscCard key={t.id} track={t} note={formatDate(t.createdAtMs)} />
        ))}
      </ol>
    </section>
  );
}

export function OverviewPage() {
  const tracks = useQuery({ queryKey: ["tracks"], queryFn: ipc.listTracks });
  const any = tracks.data !== undefined && tracks.data.length > 0;

  return (
    <div className="sm-page sm-overview">
      {any && <Lead tracks={tracks.data} />}
      <header className="sm-page-header">
        <h1 className="sm-page-title">Overview</h1>
        <ImportActions />
      </header>

      <ImportStatus />

      {/* Data wins over a failed background refresh; the error shows only when nothing is known. */}
      {tracks.data === undefined ? (
        tracks.isError ? (
          <ErrorNotice error={tracks.error} onRetry={() => void tracks.refetch()} />
        ) : (
          <Skeleton height={72} />
        )
      ) : !any ? (
        <EmptyState title="Nothing observed yet.">
          Import a folder of audio files. Every measurement is computed on this device; your files
          are never modified.
        </EmptyState>
      ) : (
        <>
          <Counts tracks={tracks.data} />
          <Recent tracks={tracks.data} />
        </>
      )}
    </div>
  );
}
