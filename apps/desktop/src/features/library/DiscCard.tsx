import type { ReactNode } from "react";
import { Link } from "react-router";
import type { TrackRecord } from "../../ipc/types";
import { ANALYSIS_LABEL, AVAILABILITY_LABEL } from "../../lib/availability";
import { NO_ARTIST } from "../../lib/tags";
import { PlayableDisc } from "../playback/PlayableDisc";
import "./cards.css";

/** What a track still lacks, in words, or null when there is nothing to say. */
export function statusOf(t: TrackRecord): string | null {
  return (
    AVAILABILITY_LABEL[t.availability] ??
    (t.textureCoverage === "preview" && t.analysisState === "queued"
      ? "Preview"
      : ANALYSIS_LABEL[t.analysisState])
  );
}

/** A track in a grid: its disc, its title, and one line about it. */
export function DiscCard({ track: t, note }: { track: TrackRecord; note?: ReactNode }) {
  const status = statusOf(t);
  return (
    <li className="sm-card">
      <PlayableDisc track={t} />
      <Link to={`/tracks/${t.id}`} className="sm-card-title" title={t.title}>
        {t.title}
      </Link>
      <span className="sm-card-note">
        {note ?? t.artist ?? NO_ARTIST}
        {status && <span className="sm-card-status">{status}</span>}
      </span>
    </li>
  );
}
