import type { TrackRecord } from "../../ipc/types";
import { AVAILABILITY_LABEL } from "../../lib/availability";
import { Disc } from "../../visualizations/disc/Disc";
import type { Look } from "../../visualizations/disc/stage";
import { PlayButton } from "./PlayButton";
import { playbackNow, positionNow } from "./playback";

const PLAIN: Look = {};

/** A disc shows how much of its track has been heard while that track is loaded. */
export function trackLook(trackId: string): Look {
  const s = playbackNow();
  if (s.track?.id !== trackId) return PLAIN;
  return { playedMs: positionNow(), live: s.status === "playing" };
}

/** A track's disc with its play button in the middle. */
export function PlayableDisc({
  track,
}: {
  track: Pick<TrackRecord, "id" | "title" | "analysisState" | "availability">;
}) {
  return (
    <div className="sm-playable">
      <Disc
        trackId={track.id}
        analyzed={track.analysisState === "ready"}
        look={() => trackLook(track.id)}
      />
      <PlayButton
        trackId={track.id}
        title={track.title}
        variant="icon"
        unavailable={AVAILABILITY_LABEL[track.availability]}
      />
    </div>
  );
}
