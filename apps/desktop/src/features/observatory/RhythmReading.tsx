import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { ErrorNotice } from "../../components/ErrorNotice";
import { Skeleton } from "../../components/Skeleton";
import type { Passage, RhythmView } from "../../ipc/types";
import { formatDuration, formatNumber } from "../../lib/format";
import { CycleRing } from "../../visualizations/structure/CycleRing";
import { usePlayback } from "../playback/playback";
import { rhythmQuery } from "./queries";
import "./overTime.css";

const SCOPES = [
  ["track", "Whole track"],
  ["passage", "Passage"],
  ["cycle", "Passage as one cycle"],
] as const;

type Scope = (typeof SCOPES)[number][0];

/** What the reading claims, and what it leaves open. */
export function describe(view: RhythmView, tempoBpm: number | null): [string, string] {
  const r = view.rhythm;
  switch (r.kind) {
    case "cycle": {
      const seconds = `${formatNumber(r.cycleMs / 1000, 2)} s`;
      if (r.marked) {
        return [
          `Your cycle lasts ${seconds}.`,
          "Time runs clockwise from the top, where the passage starts.",
        ];
      }
      const beats = tempoBpm === null ? 0 : (r.cycleMs / 60_000) * tempoBpm;
      return Math.abs(beats - 1) < 0.03
        ? [
            `Every beat is alike, ${seconds} apart.`,
            "No cycle longer than the pulse was found, so no metre is claimed.",
          ]
        : [
            `A cycle of ${seconds} keeps returning.`,
            "Where it begins, and how it is counted, is for you to say.",
          ];
    }
    case "pattern":
      return [
        "A pattern repeats, but not at one steady length.",
        "It may drift in tempo or change along the way. A shorter passage may keep a cycle.",
      ];
    case "gesture":
      return [
        "These events do not settle into a cycle.",
        "Each stands where it is heard. No beat is laid over them.",
      ];
    case "tooFewEvents":
      return [
        "No stable pulse detected here.",
        "Too few sounds set in clearly enough. You can still loop any passage.",
      ];
  }
}

function Drawing({ view, passage }: { view: RhythmView; passage: Passage }) {
  const r = view.rhythm;
  if (r.kind === "cycle") {
    return (
      <CycleRing
        accents={r.accents}
        label="Accents around one cycle, clockwise: low sound inside, high sound outside"
      />
    );
  }
  if (r.kind !== "gesture") return null;
  const length = passage.endMs - passage.startMs;
  return (
    <div
      className="sm-events"
      role="img"
      aria-label={`${r.eventsMs.length} events between ${formatDuration(passage.startMs)} and ${formatDuration(passage.endMs)}`}
    >
      {r.eventsMs.map((ms) => (
        <span key={ms} style={{ left: `${((ms - passage.startMs) / length) * 100}%` }} />
      ))}
    </div>
  );
}

/** The rhythm of a track, or of the passage being looped. */
export function RhythmReading({
  trackId,
  durationMs,
  tempoBpm,
}: {
  trackId: string;
  durationMs: number;
  tempoBpm: number | null;
}) {
  const [chosen, setChosen] = useState<Scope>("track");
  const playback = usePlayback();
  const passage = playback.track?.id === trackId ? playback.passage : null;
  const scope = passage ? chosen : "track";
  const heard = scope === "track" ? null : passage;
  const reading = useQuery({
    ...rhythmQuery(trackId, heard, scope === "cycle"),
    placeholderData: keepPreviousData,
  });
  if (reading.error && (reading.error as { code?: string }).code === "analysis.not_analyzed") {
    return null;
  }
  const said = reading.data && describe(reading.data, scope === "track" ? tempoBpm : null);

  return (
    <section className="sm-obs-lanes" aria-labelledby="rhythm-heading">
      <div className="sm-obs-lanes-head">
        <h2 id="rhythm-heading" className="sm-section-title">
          Rhythm
        </h2>
        {passage && (
          <fieldset className="sm-segmented" aria-label="What the rhythm is read from">
            {SCOPES.map(([key, label]) => (
              <label key={key}>
                <input
                  type="radio"
                  name="rhythm-scope"
                  checked={scope === key}
                  onChange={() => setChosen(key)}
                />
                {label}
              </label>
            ))}
          </fieldset>
        )}
      </div>
      {reading.data && said ? (
        <div className="sm-rhythm" data-kind={reading.data.rhythm.kind}>
          <Drawing view={reading.data} passage={heard ?? { startMs: 0, endMs: durationMs }} />
          <div role="status">
            <p className="sm-time-summary">{said[0]}</p>
            <p className="sm-muted">{said[1]}</p>
            {!passage && (
              <p className="sm-muted">
                Loop a passage to read its rhythm on its own, or to mark it as one cycle.
              </p>
            )}
          </div>
        </div>
      ) : reading.isError ? (
        <ErrorNotice error={reading.error} onRetry={() => void reading.refetch()} />
      ) : (
        <Skeleton height={280} />
      )}
    </section>
  );
}
