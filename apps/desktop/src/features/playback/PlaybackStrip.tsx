import { ArrowLeftRight, Pause, Play, Repeat, Square, Volume2, VolumeX, X } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { Link } from "react-router";
import type { Band, PlaybackState } from "../../ipc/types";
import { formatDuration } from "../../lib/format";
import { NO_ARTIST } from "../../lib/tags";
import { formatTimecode } from "../../visualizations/waveform/readout";
import { player, usePlayback, usePosition } from "./playback";
import "./playback.css";

/** Elements that already do something with Space. */
const USES_SPACE =
  "a, button, input, select, textarea, summary, dialog, [contenteditable], [role=dialog]";

/** Elements where a digit is typed or picks a value. */
const TAKES_TEXT =
  "input:not([type=range], [type=checkbox], [type=radio]), select, textarea, [contenteditable]";

/** What Space does from anywhere that does not need the key itself. */
function useSpace(enabled: boolean, action: () => void) {
  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.code !== "Space" || e.repeat || e.ctrlKey || e.altKey || e.metaKey) return;
      if (e.target instanceof Element && e.target.closest(USES_SPACE)) return;
      if (document.querySelector("[aria-modal=true]")) return;
      e.preventDefault();
      action();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [enabled, action]);
}

const BANDS: [Band, string][] = [
  ["full", "Full range"],
  ["low", "Low, below 150 Hz"],
  ["mid", "Mid, 150 Hz–4 kHz"],
  ["high", "High, above 4 kHz"],
];

const BAND_BADGE = { low: "Low only", mid: "Mid only", high: "High only" } as const;

/** `0` returns to the full range from anywhere but a text field. */
function useFullRangeKey(enabled: boolean) {
  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "0" || e.repeat || e.ctrlKey || e.altKey || e.metaKey) return;
      if (e.target instanceof Element && e.target.closest(TAKES_TEXT)) return;
      e.preventDefault();
      player.setBand("full");
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [enabled]);
}

/** Which part of the spectrum is heard. Never forgotten: a badge stays up. */
function BandMonitor({ band }: { band: Band }) {
  return (
    <div className="sm-player-band">
      {band === "full" ? (
        <label>
          <span className="sm-visually-hidden">Frequency band heard</span>
          <select
            className="sm-player-band-select"
            title="Frequency band heard"
            value={band}
            onChange={(e) => player.setBand(e.target.value as Band)}
          >
            {BANDS.map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </select>
        </label>
      ) : (
        <button
          type="button"
          className="sm-button sm-button-primary sm-player-band-badge"
          aria-label={`Hearing ${BAND_BADGE[band]}. Return to the full range`}
          title="Return to the full range (0)"
          onClick={() => player.setBand("full")}
        >
          {BAND_BADGE[band]}
          <X size={14} aria-hidden="true" />
        </button>
      )}
    </div>
  );
}

function Scrubber({ durationMs }: { durationMs: number | null }) {
  const position = usePosition();
  return (
    <>
      <span className="sm-player-time">{formatDuration(position)}</span>
      {durationMs !== null && (
        <>
          <input
            type="range"
            className="sm-range sm-player-seek"
            aria-label="Position"
            aria-valuetext={`${formatDuration(position)} of ${formatDuration(durationMs)}`}
            min={0}
            max={durationMs}
            step={durationMs > 60_000 ? 1000 : 100}
            value={position}
            style={{ "--sm-range": `${(position / durationMs) * 100}%` } as React.CSSProperties}
            onChange={(e) => player.seek(Number(e.target.value))}
          />
          <span className="sm-player-time">{formatDuration(durationMs)}</span>
        </>
      )}
    </>
  );
}

const SIDE_NAME = { a: "A", b: "B", first: "1", second: "2" } as const;

/** What assistive technology hears when playback changes; never the position. */
function announcement(s: PlaybackState): string {
  const side = s.pair ? `${SIDE_NAME[s.pair.side]} ` : "";
  const title = side + (s.track?.title ?? "");
  if (s.status === "loading") return `Opening ${title}`;
  if (s.status === "playing") return `Playing ${title}`;
  if (s.status === "paused") return `Paused ${title}`;
  if (s.status === "ended") return `Finished ${title}`;
  return "";
}

/**
 * The player in the dock. Empty until a track is chosen, then the transport
 * for it, with the track's own disc turning beside its title.
 */
export function PlaybackStrip({ art }: { art?: ReactNode }) {
  const state = usePlayback();
  const { track, pair, status, passage, looping, volume, error } = state;
  const loaded = track !== null || pair !== null;
  // With a pair loaded, comparing is what the key is for.
  useSpace(loaded, pair ? player.switchSide : player.toggle);

  useFullRangeKey(state.band !== "full");

  if (!loaded) {
    return (
      <footer className="sm-player" aria-label="Playback">
        {error ? (
          <p className="sm-player-error" role="alert">
            {error.message}
          </p>
        ) : (
          <p className="sm-player-empty">Nothing playing</p>
        )}
        {state.band !== "full" && <BandMonitor band={state.band} />}
      </footer>
    );
  }

  const running = status === "playing" || status === "loading";
  return (
    <footer className="sm-player" aria-label="Playback" data-loaded="">
      {art}
      <div className="sm-player-track">
        {track ? (
          <Link to={`/tracks/${track.id}`} className="sm-player-title" title={track.title}>
            {pair && `${SIDE_NAME[pair.side]}: `}
            {track.title}
          </Link>
        ) : (
          <span className="sm-player-title">Blind comparison</span>
        )}
        {error ? (
          <p className="sm-player-error" role="alert">
            {error.message}
          </p>
        ) : (
          <p className="sm-player-artist">
            {status === "loading"
              ? "Opening…"
              : pair
                ? pair.matched
                  ? "Loudness matched"
                  : "Loudness not matched"
                : (track?.artist ?? NO_ARTIST)}
          </p>
        )}
      </div>

      <div className="sm-player-transport">
        <button
          type="button"
          className="sm-button sm-button-primary sm-player-button"
          aria-label={running ? "Pause" : "Play"}
          title={(running ? "Pause" : "Play") + (pair ? "" : " (Space)")}
          onClick={player.toggle}
        >
          {running ? (
            <Pause size={18} fill="currentColor" aria-hidden="true" />
          ) : (
            <Play size={18} fill="currentColor" aria-hidden="true" />
          )}
        </button>
        <button
          type="button"
          className="sm-button sm-button-quiet sm-player-button"
          aria-label="Stop"
          title="Stop"
          onClick={player.stop}
        >
          <Square size={14} aria-hidden="true" />
        </button>
        <Scrubber durationMs={state.durationMs} />
        <button
          type="button"
          className="sm-button sm-button-quiet sm-player-button sm-player-loop"
          aria-label={passage ? "Loop passage" : "Loop track"}
          title={passage ? "Loop passage" : "Loop track"}
          aria-pressed={looping}
          onClick={() => player.setLooping(!looping)}
        >
          <Repeat size={16} aria-hidden="true" />
        </button>
      </div>

      <div className="sm-player-side">
        {pair && (
          <button
            type="button"
            className="sm-button sm-button-secondary sm-player-switch"
            aria-label={`Hearing ${SIDE_NAME[pair.side]}. Switch to the other recording`}
            title="Switch recording (Space)"
            onClick={player.switchSide}
          >
            {SIDE_NAME[pair.side]}
            <ArrowLeftRight size={14} aria-hidden="true" />
          </button>
        )}
        {passage && (
          <span className="sm-player-passage">
            {formatTimecode(passage.startMs)}–{formatTimecode(passage.endMs)}
            <button
              type="button"
              className="sm-text-button"
              aria-label="Clear passage"
              title="Clear passage and play the whole track"
              onClick={player.clearPassage}
            >
              <X size={14} aria-hidden="true" />
            </button>
          </span>
        )}
        <BandMonitor band={state.band} />
        <div className="sm-player-volume">
          <button
            type="button"
            className="sm-text-button sm-player-mute"
            aria-label="Mute"
            aria-pressed={volume === 0}
            title={volume === 0 ? "Unmute" : "Mute"}
            onClick={player.toggleMute}
          >
            {volume === 0 ? (
              <VolumeX size={16} aria-hidden="true" />
            ) : (
              <Volume2 size={16} aria-hidden="true" />
            )}
          </button>
          <input
            type="range"
            className="sm-range"
            aria-label="Volume"
            aria-valuetext={`${Math.round(volume * 100)}%`}
            min={0}
            max={1}
            step={0.01}
            value={volume}
            style={{ "--sm-range": `${volume * 100}%` } as React.CSSProperties}
            title="Volume"
            onChange={(e) => player.setVolume(Number(e.target.value))}
          />
        </div>
      </div>

      <span className="sm-visually-hidden" role="status" aria-label="Playback status">
        {announcement(state)}
      </span>
    </footer>
  );
}
