import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { ErrorNotice } from "../../components/ErrorNotice";
import { ipc, isApplicationError, isNativeRuntime } from "../../ipc/client";
import type { Levels, Passage, SignalComparison } from "../../ipc/types";
import { AVAILABILITY_LABEL } from "../../lib/availability";
import { THIN, formatDuration, formatNumber } from "../../lib/format";
import { WaveformCanvas } from "../../visualizations/waveform/WaveformCanvas";
import { UNAVAILABLE_REASONS } from "../observatory/featureCatalog";
import { AlignSection, listeningOffset } from "./AlignSection";
import { playbackNow, player, positionNow, usePlayback, usePosition } from "../playback/playback";

const BUCKETS = 1600;

type Choice = "first" | "second" | "none";

const CHOICES: [Choice, string][] = [
  ["first", "I prefer 1"],
  ["second", "I prefer 2"],
  ["none", "No preference"],
];

/** Hear two recordings at the same position and, if wanted, the same loudness. */
export function ListenPanel({ a, b }: { a: string | null; b: string | null }) {
  const state = usePlayback();
  const { pair } = state;
  const client = useQueryClient();
  const [matching, setMatching] = useState(true);
  const [passage, setPassage] = useState<Passage | null>(null);
  const [choices, setChoices] = useState<Choice[]>([]);
  const [problem, setProblem] = useState<unknown>(null);
  // Measuring takes a moment; only the latest request may start playback.
  const request = useRef(0);

  // Kept here so that a blind trial does not lose it.
  const [found, setFound] = useState<SignalComparison | null>(null);
  const [aligning, setAligning] = useState(false);
  const [alignProblem, setAlignProblem] = useState<unknown>(null);
  const [drift, setDrift] = useState(false);
  const offset = listeningOffset(found);

  const levelsQuery = (p: Passage | null, at = offset) => ({
    queryKey: ["levels", a, b, p, at],
    queryFn: () => ipc.matchLevels(a!, b!, p, at),
    staleTime: Infinity,
  });
  const blind = pair?.blind ?? false;
  const ready = isNativeRuntime() && a !== null && b !== null;
  const levels = useQuery({ ...levelsQuery(passage), enabled: ready && !blind });
  const tracks = useQuery({ queryKey: ["tracks"], queryFn: ipc.listTracks });
  const missing = [a, b]
    .map((id) => tracks.data?.find((t) => t.id === id))
    .find((t) => t && t.availability !== "available");

  const mine = pair?.trackIds?.[0] === a && pair?.trackIds?.[1] === b;

  const play = async (
    options: {
      blind?: boolean;
      positionMs?: number;
      passage?: Passage | null;
      second?: boolean;
    } = {},
    match = matching,
    at = offset,
  ) => {
    if (a === null || b === null) return;
    const id = ++request.current;
    const over = options.passage === undefined ? passage : options.passage;
    setPassage(over);
    setProblem(null);
    try {
      const levels = match ? await client.fetchQuery(levelsQuery(over, at)) : null;
      if (id !== request.current) return;
      player.playPair(a, b, {
        positionMs: options.positionMs ?? over?.startMs ?? 0,
        second: options.second ?? (mine && pair?.side === "b"),
        blind: options.blind ?? false,
        offsetMs: at,
        ...(levels?.matched && { gainsDb: levels.matched.gainsDb }),
        ...(over && { passage: over, looping: true }),
      });
    } catch (e) {
      if (id === request.current) setProblem(e);
    }
  };

  const align = async () => {
    if (a === null || b === null) return;
    setAligning(true);
    setAlignProblem(null);
    try {
      const next = await ipc.align(a, b, passage, drift);
      setFound(next);
      const at = listeningOffset(next);
      // Seconds have passed: go by what is playing now, and leave a blind
      // trial alone.
      const now = playbackNow();
      const same = now.pair?.trackIds?.[0] === a && now.pair.trackIds[1] === b;
      if (!same || now.pair?.blind || at === offset) return;
      if (now.status === "playing") {
        void play({ positionMs: positionNow(), second: now.pair?.side === "b" }, matching, at);
      } else if (now.status !== "idle") {
        // Paused at the old position; the next start uses the new one.
        player.stop();
      }
    } catch (e) {
      setAlignProblem(e);
    } finally {
      setAligning(false);
    }
  };

  const choose = (choice: Choice) => {
    setChoices((c) => [...c, choice]);
    player.reveal();
  };

  if (blind) {
    return (
      <section className="sm-listen" aria-labelledby="listen-title">
        <h2 id="listen-title" className="sm-compare-section-title">
          Blind comparison
        </h2>
        <p className="sm-compare-note">
          The two recordings are called 1 and 2 in random order. Switch as often as you like, then
          choose; the answer is shown after that.
        </p>
        <Switch labels={["1", "2"]} second={pair?.side === "second"} />
        <div className="sm-compare-side-actions">
          {CHOICES.map(([choice, label]) => (
            <button
              key={choice}
              type="button"
              className="sm-button sm-button-secondary"
              onClick={() => choose(choice)}
            >
              {label}
            </button>
          ))}
        </div>
        {!pair?.matched && (
          <p className="sm-compare-note">
            Loudness is not matched: the louder recording usually sounds better.
          </p>
        )}
      </section>
    );
  }

  const last = choices.at(-1);
  const listening = mine && state.status !== "idle";
  return (
    <>
    <section className="sm-listen" aria-labelledby="listen-title">
      <h2 id="listen-title" className="sm-compare-section-title">
        Listen
      </h2>
      {mine && pair?.first && last && <Revealed first={pair.first} choice={last} />}
      {choices.length > 1 && (
        <p className="sm-compare-note">
          {choices.length} blind trials of this pair since it was opened here.
        </p>
      )}

      <div className="sm-listen-controls">
        {listening ? (
          <Switch labels={["A", "B"]} second={pair?.side === "b"} />
        ) : (
          <button
            type="button"
            className="sm-button sm-button-primary"
            disabled={!ready || missing !== undefined}
            title={missing && (AVAILABILITY_LABEL[missing.availability] ?? undefined)}
            onClick={() => void play()}
          >
            Listen to A and B
          </button>
        )}
        <button
          type="button"
          className="sm-button sm-button-secondary"
          disabled={!ready || missing !== undefined}
          onClick={() => void play({ blind: true })}
        >
          Compare blind
        </button>
        <label className="sm-listen-match">
          <input
            type="checkbox"
            checked={matching}
            onChange={(e) => {
              setMatching(e.target.checked);
              if (listening) void play({ positionMs: positionNow() }, e.target.checked);
            }}
          />
          Match loudness
        </label>
      </div>

      <ReferenceLane
        trackId={a!}
        passage={passage}
        listening={listening}
        onPlayFrom={
          ready && !missing
            ? (positionMs) => void play({ positionMs, passage: null })
            : undefined
        }
        onPassage={ready && !missing ? (p) => void play({ passage: p }) : undefined}
      />

      {problem !== null && isApplicationError(problem) && <ErrorNotice error={problem} />}
      {levels.isError ? (
        <ErrorNotice error={levels.error} onRetry={() => void levels.refetch()} />
      ) : levels.data ? (
        <>
          <table className="sm-compare-table">
            <caption className="sm-listen-caption">
              Levels over{" "}
              {passage
                ? `${formatDuration(passage.startMs)}–${formatDuration(passage.endMs)}`
                : "the stretch both recordings have"}
            </caption>
            <thead>
              <tr>
                <th scope="col">Level</th>
                <th scope="col" className="sm-compare-num">
                  A
                </th>
                <th scope="col" className="sm-compare-num">
                  B
                </th>
              </tr>
            </thead>
            <tbody>
              <LevelRows left={levels.data.left} right={levels.data.right} />
              <tr>
                <th scope="row">Gain when matched</th>
                {[0, 1].map((i) => (
                  <td key={i} className="sm-compare-num sm-data">
                    {level(levels.data.matched?.gainsDb[i] ?? null, "dB")}
                  </td>
                ))}
              </tr>
            </tbody>
          </table>
          <p className="sm-compare-note">
            {levels.data.matched
              ? "Matching turns the louder recording down by a fixed amount and changes nothing else."
              : `Cannot be matched: ${reasonFor(levels.data.left, levels.data.right)}`}
            {(levels.data.matched?.loweredDb ?? 0) >= 0.05 &&
              ` Both are a further ${formatNumber(levels.data.matched!.loweredDb, 1)}${THIN}dB lower, to keep peaks below −1${THIN}dBTP.`}
          </p>
        </>
      ) : (
        ready && <p className="sm-compare-note">Measuring loudness…</p>
      )}
    </section>
    <AlignSection
      found={found}
      busy={aligning}
      problem={alignProblem}
      drift={drift}
      passage={passage}
      disabled={!ready || missing !== undefined}
      onDrift={setDrift}
      onAlign={() => void align()}
    />
    </>
  );
}

function reasonFor(left: Levels, right: Levels): string {
  const reason = left.reason ?? right.reason ?? "";
  return UNAVAILABLE_REASONS[reason] ?? "one recording has no measurable loudness here.";
}

const level = (value: number | null, unit: string) =>
  value === null ? "—" : `${formatNumber(value, 1)}${THIN}${unit}`;

function LevelRows({ left, right }: { left: Levels; right: Levels }) {
  // Only differs for files that are not stereo.
  const native = [left, right].some((l) => l.channels !== 2);
  const rows: [string, (l: Levels) => string][] = [
    ["Loudness as played (stereo)", (l) => level(l.playedLufs, "LUFS")],
    ...(native
      ? ([
          [
            "Loudness of the file's channels",
            (l) => `${level(l.nativeLufs, "LUFS")} · ${l.channels}${THIN}ch`,
          ],
        ] satisfies [string, (l: Levels) => string][])
      : []),
    ["Sample peak", (l) => level(l.samplePeakDbfs, "dBFS")],
    ["True peak (4× oversampled)", (l) => level(l.truePeakDbtp, "dBTP")],
  ];
  return rows.map(([name, read]) => (
    <tr key={name}>
      <th scope="row">{name}</th>
      <td className="sm-compare-num sm-data">{read(left)}</td>
      <td className="sm-compare-num sm-data">{read(right)}</td>
    </tr>
  ));
}

function Switch({ labels, second }: { labels: [string, string]; second: boolean }) {
  return (
    <div className="sm-listen-switch" role="group" aria-label="Recording being heard">
      {labels.map((label, i) => {
        const on = second === (i === 1);
        return (
          <button
            key={label}
            type="button"
            className="sm-button sm-button-secondary"
            aria-pressed={on}
            onClick={() => {
              if (!on) player.switchSide();
            }}
          >
            {label}
          </button>
        );
      })}
      <span className="sm-compare-note">Space switches</span>
    </div>
  );
}

function Revealed({ first, choice }: { first: "a" | "b"; choice: Choice }) {
  const second = first === "a" ? "b" : "a";
  const chosen = choice === "none" ? null : choice === "first" ? first : second;
  return (
    <p role="status">
      1 was {first.toUpperCase()} and 2 was {second.toUpperCase()}.{" "}
      {chosen ? `You preferred ${chosen.toUpperCase()}.` : "You had no preference."}
    </p>
  );
}

/** A's waveform, which both recordings share as their timeline. */
function ReferenceLane({
  trackId,
  passage,
  listening,
  onPlayFrom,
  onPassage,
}: {
  trackId: string;
  passage: Passage | null;
  listening: boolean;
  onPlayFrom: ((ms: number) => void) | undefined;
  onPassage: ((passage: Passage) => void) | undefined;
}) {
  const position = usePosition();
  const waveform = useQuery({
    queryKey: ["waveform", trackId, BUCKETS],
    queryFn: () => ipc.getWaveform(trackId, BUCKETS),
    retry: false,
  });
  // Without an analysis there is no waveform; listening still works.
  if (!waveform.data) return null;
  return (
    <div>
      <p className="sm-compare-note">
        Timeline of A. Click to play from there, or drag across a passage to loop and match it.
      </p>
      <WaveformCanvas
        view={waveform.data}
        positionMs={listening ? position : undefined}
        passage={passage}
        onPlayFrom={onPlayFrom}
        onPassage={onPassage}
      />
    </div>
  );
}
