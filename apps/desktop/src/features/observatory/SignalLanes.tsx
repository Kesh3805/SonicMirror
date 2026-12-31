import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { ErrorNotice } from "../../components/ErrorNotice";
import { Skeleton } from "../../components/Skeleton";
import { PitchKey } from "../../visualizations/disc/PitchKey";
import { PlayableSpectrogram, PlayableWaveform } from "./PlayableLanes";
import { decompositionQuery, spectrogramQuery, waveformQuery } from "./queries";

const PARTS = [
  ["whole", "Whole"],
  ["harmonic", "Harmonic"],
  ["percussive", "Percussive"],
  ["residual", "Residual"],
] as const;

type PartKey = (typeof PARTS)[number][0];

const MEANING: Record<Exclude<PartKey, "whole">, string> = {
  harmonic: "What is held: steady pitches over time.",
  percussive: "What is struck: short sounds across many pitches.",
  residual: "What is clearly neither, such as noise.",
};

/** The waveform and spectrogram, of the recording or of one separated part. */
export function SignalLanes({ trackId, playable }: { trackId: string; playable: boolean }) {
  const [part, setPart] = useState<PartKey>("whole");
  const separated = part !== "whole";
  const waveform = useQuery(waveformQuery(trackId));
  const spectrogram = useQuery(spectrogramQuery(trackId));
  const parts = useQuery({ ...decompositionQuery(trackId), enabled: separated });

  const lanes = separated
    ? {
        waveform: { ...parts, data: parts.data?.[part].waveform },
        spectrogram: { ...parts, data: parts.data?.[part].spectrogram },
      }
    : { waveform, spectrogram };
  const durationMs = waveform.data?.durationMs ?? lanes.spectrogram.data?.durationMs ?? 0;

  return (
    <section className="sm-obs-lanes" aria-labelledby="signal-heading">
      <div className="sm-obs-lanes-head">
        <h2 id="signal-heading" className="sm-section-title">
          Signal
        </h2>
        <fieldset className="sm-segmented" aria-label="Part of the signal shown">
          {PARTS.map(([key, label]) => (
            <label key={key}>
              <input
                type="radio"
                name="signal-part"
                checked={part === key}
                onChange={() => setPart(key)}
              />
              {label}
            </label>
          ))}
        </fieldset>
        <PitchKey />
      </div>
      {separated && (
        <p className="sm-muted sm-obs-derived">
          {MEANING[part]} Derived by median filtering from a mono mix up to 11 kHz: an estimate, not
          a stem of the recording. Playback stays the whole recording.
        </p>
      )}
      {lanes.waveform.data ? (
        <PlayableWaveform trackId={trackId} view={lanes.waveform.data} playable={playable} />
      ) : lanes.waveform.isError ? (
        <ErrorNotice error={lanes.waveform.error} onRetry={() => void lanes.waveform.refetch()} />
      ) : (
        <Skeleton height={176} />
      )}
      {lanes.spectrogram.data ? (
        <PlayableSpectrogram
          trackId={trackId}
          view={lanes.spectrogram.data}
          playable={playable}
          trackDurationMs={durationMs}
        />
      ) : lanes.spectrogram.isError ? (
        // One failure of the separation is one notice, not two.
        !separated && (
          <ErrorNotice
            error={lanes.spectrogram.error}
            onRetry={() => void lanes.spectrogram.refetch()}
          />
        )
      ) : (
        <Skeleton height={232} />
      )}
    </section>
  );
}
