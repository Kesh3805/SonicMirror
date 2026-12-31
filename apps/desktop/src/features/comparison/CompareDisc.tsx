import { useQuery } from "@tanstack/react-query";
import { ipc } from "../../ipc/client";
import { formatDuration } from "../../lib/format";
import { Disc } from "../../visualizations/disc/Disc";
import type { Look } from "../../visualizations/disc/stage";
import { formatDistance } from "../atlas/neighbours";
import { pairOffsetMs, playbackNow, positionNow } from "../playback/playback";

const useTrack = (id: string | null) =>
  useQuery({
    queryKey: ["track", id],
    queryFn: () => ipc.getTrack(id!),
    enabled: id !== null,
  }).data;

/**
 * Two tracks as the halves of one disc: A on the left, B on the right, both
 * running from the top down on one time scale, so the same height is the same
 * moment. While the pair plays, the half being heard stands out.
 */
export function CompareDisc({
  a,
  b,
  distance,
}: {
  a: string | null;
  b: string | null;
  distance: number | null;
}) {
  const left = useTrack(a);
  const right = useTrack(b);
  const axisMs = Math.max(left?.durationMs ?? 0, right?.durationMs ?? 0);

  const look = (half: -1 | 1): Look => {
    const s = playbackNow();
    const pair = s.pair;
    const mine = pair?.trackIds?.[0] === a && pair?.trackIds?.[1] === b;
    if (!mine || axisMs === 0) return { half, axisMs };
    return {
      half,
      axisMs,
      playedMs: positionNow() + (half === 1 ? pairOffsetMs() : 0),
      live: s.status === "playing",
      alpha: (pair?.side === "a") === (half === -1) ? 1 : 0.35,
    };
  };

  return (
    <div className="sm-compare-disc" aria-hidden="true">
      {a !== null && a !== b && (
        <Disc key={`a${a}`} trackId={a} analyzed={left?.analysisState === "ready"} look={() => look(-1)} />
      )}
      {b !== null && a !== b && (
        <Disc key={`b${b}`} trackId={b} analyzed={right?.analysisState === "ready"} look={() => look(1)} />
      )}
      {(a === null || b === null || a === b) && <span className="sm-disc" data-state="none" />}
      <span className="sm-compare-axis" data-end="start">
        0:00
      </span>
      {axisMs > 0 && (
        <span className="sm-compare-axis" data-end="end">
          {formatDuration(axisMs)}
        </span>
      )}
      {distance !== null && (
        <span className="sm-compare-hub">
          <strong>{formatDistance(distance)}</strong>
          distance
        </span>
      )}
    </div>
  );
}
