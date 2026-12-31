import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { ErrorNotice } from "../../components/ErrorNotice";
import { Skeleton } from "../../components/Skeleton";
import type { LanesView } from "../../ipc/types";
import { formatDuration } from "../../lib/format";
import { keyName } from "../../lib/pitch";
import { AreaLane } from "../../visualizations/structure/AreaLane";
import { SimilarityMap } from "../../visualizations/structure/SimilarityMap";
import { BANDS, bandColor } from "../../visualizations/structure/bands";
import { niceTimeTicks } from "../../visualizations/waveform/ticks";
import { useLane } from "./PlayableLanes";
import { lanesQuery, similarityMapQuery } from "./queries";
import "./overTime.css";

/** The tonal centre rarely moves further than this within 0.2 s. */
const HARMONY_TOP = 0.6;

const isUnmeasured = (error: unknown) =>
  (error as { code?: string } | null)?.code === "analysis.not_analyzed";

/** What the lanes say, in words. */
function summary(view: LanesView): string {
  const changes = view.sections.length - 1;
  const change =
    changes < 1
      ? "The sound does not clearly change."
      : `The sound clearly changes ${changes === 1 ? "once" : `${changes} times`}.`;
  const key = view.harmonicChange.every((v) => v === null)
    ? "There are no pitches to follow."
    : view.key
      ? `Its pitches suggest ${keyName(view.key)}.`
      : "Its pitches do not suggest one key.";
  return `${change} ${key}`;
}

/** Moves every frame, so it is apart from the lanes it runs across. */
function Playhead({ trackId, durationMs }: { trackId: string; durationMs: number }) {
  const { positionMs } = useLane(trackId, true);
  if (positionMs === undefined) return null;
  const left = `${Math.min(100, (positionMs / durationMs) * 100)}%`;
  return <span className="sm-playhead" style={{ left }} aria-hidden="true" />;
}

interface StretchProps {
  startMs: number;
  endMs: number;
  durationMs: number;
  label: string;
  text?: string | undefined;
  onLoop: ((startMs: number, endMs: number) => void) | undefined;
}

/** A stretch of the track at its place in time; pressing it loops it. */
function StretchButton({ startMs, endMs, durationMs, label, text, onLoop }: StretchProps) {
  return (
    <button
      type="button"
      className="sm-stretch"
      style={{
        left: `${(startMs / durationMs) * 100}%`,
        width: `${((endMs - startMs) / durationMs) * 100}%`,
      }}
      aria-label={label}
      title={label}
      disabled={!onLoop}
      onClick={() => onLoop?.(startMs, endMs)}
    >
      <span>{text}</span>
    </button>
  );
}

function Lanes({
  view,
  trackId,
  onLoop,
}: {
  view: LanesView;
  trackId: string;
  onLoop: StretchProps["onLoop"];
}) {
  const { durationMs } = view;
  const span = (startMs: number, endMs: number) =>
    `${formatDuration(startMs)} to ${formatDuration(endMs)}`;
  return (
    <div className="sm-time">
      <div className="sm-time-row">
        <h3>Sections</h3>
        <div className="sm-stretches">
          {view.sections.map((s, i) => {
            const key = s.key ? keyName(s.key) : undefined;
            return (
              <StretchButton
                key={s.startMs}
                startMs={s.startMs}
                endMs={s.endMs}
                durationMs={durationMs}
                text={key}
                label={`Section ${i + 1}, ${span(s.startMs, s.endMs)}${key ? `, suggests ${key}` : ""}`}
                onLoop={onLoop}
              />
            );
          })}
        </div>
      </div>
      <div className="sm-time-row">
        <h3>Change</h3>
        <AreaLane values={view.novelty} max={1} height={56} label="How much the sound changes, over time" />
      </div>
      <div className="sm-time-row">
        <h3>Harmony</h3>
        <AreaLane
          values={view.harmonicChange}
          max={HARMONY_TOP}
          height={56}
          label="How fast the harmony moves, over time"
        />
      </div>
      {view.onsets.map((values, band) => (
        <div className="sm-time-row" key={BANDS[band]!.name}>
          <h3>{band === 0 ? "Onsets" : ""}</h3>
          <AreaLane
            values={values}
            max={1}
            height={26}
            color={bandColor(band)}
            label={`Onsets ${BANDS[band]!.range}, over time`}
          />
        </div>
      ))}
      {view.repeats.map((r, i) => (
        <div className="sm-time-row" key={r.startsMs[0]}>
          <h3>{i === 0 ? "Returns" : ""}</h3>
          <div className="sm-stretches">
            {r.startsMs.map((start, n) => (
              <StretchButton
                key={start}
                startMs={start}
                endMs={start + r.lengthMs}
                durationMs={durationMs}
                text={String(n + 1)}
                label={`${n === 0 ? "First heard" : `Heard again, time ${n + 1}`}, ${span(start, start + r.lengthMs)}`}
                onLoop={onLoop}
              />
            ))}
          </div>
        </div>
      ))}
      <div className="sm-time-over" aria-hidden="true">
        {view.sections.slice(1).map((s) => (
          <span
            key={s.startMs}
            className="sm-boundary"
            style={{ left: `${(s.startMs / durationMs) * 100}%` }}
          />
        ))}
        <Playhead trackId={trackId} durationMs={durationMs} />
      </div>
      <div className="sm-lane-axis-ticks" aria-hidden="true">
        {niceTimeTicks(durationMs).map((t) => (
          <span key={t} className="sm-lane-axis-tick" style={{ left: `${(t / durationMs) * 100}%` }}>
            {formatDuration(t)}
          </span>
        ))}
      </div>
    </div>
  );
}

/** What happens within a track: where it changes, what returns, how it moves. */
export function OverTime({ trackId, playable }: { trackId: string; playable: boolean }) {
  const [mapped, setMapped] = useState(false);
  const lanes = useQuery(lanesQuery(trackId));
  const map = useQuery({ ...similarityMapQuery(trackId), enabled: mapped });
  const { onPlayFrom, onLoop } = useLane(trackId, playable);

  return (
    <section className="sm-obs-lanes" aria-labelledby="time-heading">
      <h2 id="time-heading" className="sm-section-title">
        Over time
      </h2>
      {lanes.data ? (
        <>
          <p className="sm-time-summary">{summary(lanes.data)}</p>
          <Lanes view={lanes.data} trackId={trackId} onLoop={onLoop} />
          <p className="sm-muted sm-obs-derived">
            {lanes.data.repeats.length === 0
              ? "Nothing of eight seconds or more returns closely enough to show. "
              : ""}
            {onLoop &&
              (lanes.data.repeats.length > 0
                ? "Press a section or a return to loop it. "
                : "Press a section to loop it. ")}
            Change compares timbre, level and harmony over eight seconds to each side. Keys are a
            suggestion, given only where two published profiles agree.
          </p>
          {mapped ? (
            map.data ? (
              <SimilarityMap view={map.data} onPlayFrom={onPlayFrom} />
            ) : map.isError ? (
              <ErrorNotice error={map.error} onRetry={() => void map.refetch()} />
            ) : (
              <Skeleton width={420} height={420} />
            )
          ) : (
            <button
              type="button"
              className="sm-button sm-button-secondary sm-time-more"
              onClick={() => setMapped(true)}
            >
              Compare every moment
            </button>
          )}
        </>
      ) : isUnmeasured(lanes.error) ? (
        <p className="sm-muted">
          An earlier version measured this track. This appears once it has been analyzed again.
        </p>
      ) : lanes.isError ? (
        <ErrorNotice error={lanes.error} onRetry={() => void lanes.refetch()} />
      ) : (
        <Skeleton height={300} />
      )}
    </section>
  );
}
