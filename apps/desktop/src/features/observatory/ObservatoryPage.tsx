import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "react-router";
import { AddToCollection } from "../collections/AddToCollection";
import { EmptyState } from "../../components/EmptyState";
import { ErrorNotice } from "../../components/ErrorNotice";
import { Skeleton } from "../../components/Skeleton";
import { ipc } from "../../ipc/client";
import type { TrackRecord } from "../../ipc/types";
import { AVAILABILITY_LABEL } from "../../lib/availability";
import { THIN, formatChannels, formatCodec, formatDuration, formatSampleRate } from "../../lib/format";
import { PlayButton } from "../playback/PlayButton";
import { buildHeadline } from "./headline";
import { Lenses, Preview, SimilarTexture } from "./Lenses";
import { MeasurementGrid } from "./MeasurementGrid";
import { ProvenanceChain } from "./ProvenanceChain";
import { PlayableSpectrogram, PlayableWaveform } from "./PlayableLanes";
import "./observatory.css";

const WAVEFORM_BUCKETS = 1600;
const SPECTROGRAM_COLUMNS = 1024;
const SPECTROGRAM_BANDS = 128;

/** "TRACK · PCM · 44.1 kHz · Stereo · 0:30": null parts are omitted, not dashed. */
function kickerFor(t: TrackRecord): string {
  return [
    "TRACK",
    t.codec ? formatCodec(t.codec) : null,
    t.sampleRateHz ? formatSampleRate(t.sampleRateHz) : null,
    t.channelCount ? formatChannels(t.channelCount) : null,
    t.durationMs !== null ? formatDuration(t.durationMs) : null,
  ]
    .filter(Boolean)
    .join(" · ");
}

function Credits({ track }: { track: TrackRecord }) {
  if (!track.artist && !track.album) {
    return <p className="sm-obs-credits sm-muted">No artist or album in file tags</p>;
  }
  return (
    <p className="sm-obs-credits">
      {track.artist}
      {track.artist && track.album && <span className="sm-muted"> · </span>}
      {track.album && <span className="sm-muted">{track.album}</span>}
    </p>
  );
}

function HeaderSkeleton() {
  return (
    <div className="sm-obs-header" aria-busy="true">
      <Skeleton width={260} height={12} />
      <Skeleton width="60%" height={48} />
      <Skeleton width={220} height={16} />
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

/** Track Observatory (Redesign brief §4.4). */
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
    queryKey: ["spectrogram", trackId, SPECTROGRAM_COLUMNS, SPECTROGRAM_BANDS],
    queryFn: () => ipc.getSpectrogram(trackId, SPECTROGRAM_COLUMNS, SPECTROGRAM_BANDS),
    enabled: analysis.data != null,
  });

  if (track.isPending) {
    return (
      <div className="sm-page">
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
  const headline = analysis.data ? buildHeadline(analysis.data.features) : null;

  return (
    <div className="sm-page sm-obs">
      <header className="sm-obs-header">
        <p className="sm-kicker-data">{kickerFor(t)}</p>
        <h1 className="sm-obs-title">{t.title}</h1>
        <Credits track={t} />
        <div className="sm-obs-actions">
          <PlayButton trackId={t.id} title={t.title} unavailable={unavailable} />
          <Link className="sm-button sm-button-secondary" to={`/compare?a=${t.id}`}>
            Compare
          </Link>
          <AddToCollection trackId={t.id} title={t.title} />
        </div>
        {unavailable && (
          <p className="sm-page-subtitle">{unavailable}. This track cannot be played.</p>
        )}
      </header>

      <div className="sm-obs-lead">
        {headline && (
          <p className="sm-headline">
            {headline.map((part, i) =>
              "text" in part ? (
                <span key={i}>{part.text}</span>
              ) : (
                <span key={i} className="sm-data">
                  {part.value}
                  {THIN}
                  {part.unit}
                </span>
              ),
            )}
          </p>
        )}
        {analysis.isError ? (
          <ErrorNotice error={analysis.error} onRetry={() => void analysis.refetch()} />
        ) : (
          analysis.isSuccess && <ProvenanceChain analysis={analysis.data} />
        )}
        <Lenses track={t} />
      </div>

      {analysis.data === null && (
        <EmptyState
          title={preview.data ? "Not analyzed in full yet." : "Not analyzed yet."}
          size="section"
        >
          {NOT_ANALYZED[t.analysisState](t.analysisError)}
          {!preview.data && " Nothing here is estimated."}
        </EmptyState>
      )}
      {analysis.data === null && preview.data && <Preview preview={preview.data} />}

      {analysis.data && (
        <div className="sm-obs-body">
          <section className="sm-obs-lanes" aria-labelledby="signal-heading">
            <h2 id="signal-heading" className="sm-section-title">
              Signal
            </h2>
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

          <section className="sm-obs-measures" aria-label="Acoustic measurements">
            <MeasurementGrid features={analysis.data.features} />
          </section>
        </div>
      )}

      <SimilarTexture track={t} />
    </div>
  );
}
