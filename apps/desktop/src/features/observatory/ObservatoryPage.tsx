import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "react-router";
import { AddToCollection } from "../collections/AddToCollection";
import { EmptyState } from "../../components/EmptyState";
import { ErrorNotice } from "../../components/ErrorNotice";
import { Skeleton } from "../../components/Skeleton";
import { ipc } from "../../ipc/client";
import type { AudioFeature, TrackRecord } from "../../ipc/types";
import { AVAILABILITY_LABEL } from "../../lib/availability";
import { THIN, formatChannels, formatCodec, formatSampleRate } from "../../lib/format";
import { FEATURE_CATALOG } from "./featureCatalog";
import { Lenses, Preview, SimilarTexture } from "./Lenses";
import { MeasurementGrid, display, reasonFor } from "./MeasurementGrid";
import { ProvenanceChain } from "./ProvenanceChain";
import { PlayableSpectrogram, PlayableWaveform } from "./PlayableLanes";
import { TrackDisc } from "./TrackDisc";
import { spectrogramQuery } from "./queries";
import { PitchKey } from "../../visualizations/disc/PitchKey";
import "./observatory.css";

const WAVEFORM_BUCKETS = 1600;

/** Facts of the file; unknown ones are left out, not dashed. */
function fileFacts(t: TrackRecord): string {
  return [
    t.codec ? formatCodec(t.codec) : null,
    t.sampleRateHz ? formatSampleRate(t.sampleRateHz) : null,
    t.channelCount ? formatChannels(t.channelCount) : null,
  ]
    .filter(Boolean)
    .join(", ");
}

function Credits({ track }: { track: TrackRecord }) {
  if (!track.artist && !track.album) {
    return <p className="sm-obs-credits sm-muted">No artist or album in file tags</p>;
  }
  return (
    <div className="sm-obs-credits">
      {track.artist && <p>{track.artist}</p>}
      {track.album && <p className="sm-muted">{track.album}</p>}
    </div>
  );
}

const KEY_FACTS = [
  "integrated_loudness",
  "loudness_range",
  "tempo_bpm",
  "spectral_centroid_mean",
  "crest_factor_db",
  "sample_peak_dbfs",
];

/** Six measurements beside the disc; all of them, with methods, are below. */
function KeyFacts({ features }: { features: AudioFeature[] }) {
  return (
    <dl className="sm-key-facts">
      {KEY_FACTS.map((key) => {
        const feature = features.find((f) => f.key === key);
        const info = FEATURE_CATALOG[key];
        if (!feature || !info) return null;
        const { value, unit } = display(feature, info);
        return (
          <div key={key}>
            <dt>{info.label}</dt>
            {feature.status === "valid" ? (
              <dd className="sm-key-value">
                {value}
                <span>
                  {THIN}
                  {unit}
                </span>
              </dd>
            ) : (
              <dd className="sm-key-reason">{reasonFor(feature)}</dd>
            )}
          </div>
        );
      })}
    </dl>
  );
}

/** Longer titles are set smaller, so they stay beside the disc. */
const titleSize = (title: string) =>
  title.length <= 16 ? "large" : title.length <= 34 ? "medium" : "small";

function HeaderSkeleton() {
  return (
    <div className="sm-obs-hero" aria-busy="true">
      <div className="sm-turntable" />
      <div className="sm-obs-header">
        <Skeleton width="70%" height={56} />
        <Skeleton width={180} height={16} />
      </div>
    </div>
  );
}

/** Why a track has no measurements. */
const NOT_ANALYZED: Record<TrackRecord["analysisState"], (error: string | null) => string> = {
  queued: () => "This track is waiting to be analyzed. You can play it meanwhile.",
  running: () => "This track is being analyzed now.",
  failed: (error) => `Analysis failed: ${error ?? "the reason is unknown"}.`,
  cancelled: () => "Analysis of this track was cancelled. You can start it again from the library.",
  none: () => "This track is in the catalog, but no measurements exist.",
  ready: () => "Loading its measurements.",
};

/** One track: its disc and main facts first, then the signal and every measurement. */
export function ObservatoryPage() {
  const { trackId = "" } = useParams();
  const track = useQuery({ queryKey: ["track", trackId], queryFn: () => ipc.getTrack(trackId) });
  const analysis = useQuery({
    queryKey: ["analysis", trackId],
    queryFn: () => ipc.getAnalysis(trackId),
  });
  const preview = useQuery({
    queryKey: ["preview", trackId],
    queryFn: () => ipc.getPreview(trackId),
    enabled: analysis.data === null,
  });
  const waveform = useQuery({
    queryKey: ["waveform", trackId, WAVEFORM_BUCKETS],
    queryFn: () => ipc.getWaveform(trackId, WAVEFORM_BUCKETS),
    enabled: analysis.data != null,
  });
  const spectrogram = useQuery({
    ...spectrogramQuery(trackId),
    enabled: analysis.data != null,
  });

  if (track.isPending) {
    return (
      <div className="sm-page sm-obs">
        <HeaderSkeleton />
      </div>
    );
  }
  if (track.isError) {
    return (
      <div className="sm-page">
        <ErrorNotice error={track.error} onRetry={() => void track.refetch()} />
      </div>
    );
  }

  const t = track.data;
  const unavailable = AVAILABILITY_LABEL[t.availability];

  return (
    <div className="sm-page sm-obs">
      <div className="sm-obs-hero">
        <TrackDisc key={t.id} track={t} analyzed={analysis.data != null} view={spectrogram.data} />
        <header className="sm-obs-header">
          <h1 className="sm-obs-title" data-size={titleSize(t.title)}>
            {t.title}
          </h1>
          <Credits track={t} />
          <div className="sm-obs-actions">
            <Link className="sm-button sm-button-secondary" to={`/compare?a=${t.id}`}>
              Compare
            </Link>
            <AddToCollection trackId={t.id} title={t.title} />
          </div>
          {unavailable && <p className="sm-muted">{unavailable}. This track cannot be played.</p>}
        </header>
        <div className="sm-obs-facts">
          {analysis.isError ? (
            <ErrorNotice error={analysis.error} onRetry={() => void analysis.refetch()} />
          ) : analysis.data ? (
            <KeyFacts features={analysis.data.features} />
          ) : (
            analysis.data === null && (
              <EmptyState
                title={preview.data ? "Not analyzed in full yet." : "Not analyzed yet."}
                size="section"
              >
                {NOT_ANALYZED[t.analysisState](t.analysisError)}
                {!preview.data && " Nothing here is estimated."}
              </EmptyState>
            )
          )}
        </div>
      </div>

      {analysis.data === null && preview.data && <Preview preview={preview.data} />}

      {analysis.data && (
        <>
          <section className="sm-obs-lanes" aria-labelledby="signal-heading">
            <div className="sm-obs-lanes-head">
              <h2 id="signal-heading" className="sm-section-title">
                Signal
              </h2>
              <PitchKey />
            </div>
            {waveform.data ? (
              <PlayableWaveform
                trackId={t.id}
                view={waveform.data}
                playable={unavailable === null}
              />
            ) : waveform.isError ? (
              <ErrorNotice error={waveform.error} onRetry={() => void waveform.refetch()} />
            ) : (
              <Skeleton height={176} />
            )}
            {spectrogram.data ? (
              <PlayableSpectrogram
                trackId={t.id}
                view={spectrogram.data}
                playable={unavailable === null}
                trackDurationMs={waveform.data?.durationMs ?? spectrogram.data.durationMs}
              />
            ) : spectrogram.isError ? (
              <ErrorNotice error={spectrogram.error} onRetry={() => void spectrogram.refetch()} />
            ) : (
              <Skeleton height={232} />
            )}
          </section>

          <section aria-label="Acoustic measurements">
            <MeasurementGrid features={analysis.data.features} />
          </section>
        </>
      )}

      <SimilarTexture track={t} />

      <section className="sm-obs-source" aria-labelledby="source-heading">
        <h2 id="source-heading" className="sm-section-title">
          Where this comes from
        </h2>
        <Lenses track={t} />
        <p className="sm-muted">{fileFacts(t)}</p>
        {analysis.isSuccess && <ProvenanceChain analysis={analysis.data} />}
      </section>
    </div>
  );
}
