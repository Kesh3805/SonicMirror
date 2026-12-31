import type { TrackRecord } from "../../ipc/types";
import { Disc } from "../../visualizations/disc/Disc";
import { trackLook } from "../playback/PlayableDisc";

const MOST = 10;

/** A group at a glance: its first tracks, in order. The row says how many there are. */
export function DiscStrip({ tracks }: { tracks: TrackRecord[] }) {
  return (
    <span className="sm-disc-strip" aria-hidden="true">
      {tracks.slice(0, MOST).map((t) => (
        <Disc
          key={t.id}
          trackId={t.id}
          analyzed={t.analysisState === "ready"}
          look={() => trackLook(t.id)}
        />
      ))}
    </span>
  );
}
