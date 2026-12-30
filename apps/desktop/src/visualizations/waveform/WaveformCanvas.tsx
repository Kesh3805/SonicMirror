import { useEffect, useRef, useState } from "react";
import { formatCount, formatDuration } from "../../lib/format";
import type { Passage, WaveformView } from "../../ipc/types";
import { useThemeKey } from "../useThemeKey";
import { columnExtrema, formatReadout, readoutAt, type Readout } from "./readout";
import { niceTimeTicks } from "./ticks";
import "./waveform.css";

interface WaveformCanvasProps {
  view: WaveformView;
  /** Playhead position in milliseconds, if a track is loaded. */
  positionMs?: number | undefined;
  /** The passage being played, if one is set. */
  passage?: Passage | null;
  /** Called with a time to play from (click, or Enter at the crosshair). */
  onPlayFrom?: ((ms: number) => void) | undefined;
  /** Called with a passage to loop (drag, or `[` and `]` at the crosshair). */
  onPassage?: ((passage: Passage) => void) | undefined;
}

const PLOT_HEIGHT = 128;
/** Pointer travel below which a press is a click, not a passage. */
const DRAG_SLOP = 4;

function readToken(el: Element, name: string): string {
  return getComputedStyle(el).getPropertyValue(name).trim();
}

/**
 * The waveform as an instrument lane (Redesign brief §4.4, PDS §14): a
 * labelled scale gutter, one min/max stroke per pixel column from real sample
 * extrema on a fixed −1..+1 scale, a shared time axis, a figure caption, and a
 * crosshair readout taken from the same buckets that are drawn. Nothing is
 * normalized, smoothed or interpolated.
 */
export function WaveformCanvas({
  view,
  positionMs,
  passage,
  onPlayFrom,
  onPassage,
}: WaveformCanvasProps) {
  const plotRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [width, setWidth] = useState(0);
  const [hover, setHover] = useState<{ x: number; readout: Readout; keyboard?: true } | null>(
    null,
  );
  /** Passage being drawn: where it began and where the pointer is, in ms. */
  const [draft, setDraft] = useState<{ from: number; to: number; startX: number } | null>(null);
  /** Passage start set from the keyboard. */
  const [mark, setMark] = useState<number | null>(null);
  const theme = useThemeKey();

  useEffect(() => {
    const el = plotRef.current;
    if (!el) return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry) setWidth(Math.floor(entry.contentRect.width));
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // Whole pixels, so the canvas is only redrawn when the playhead visibly moves.
  const playedX =
    positionMs === undefined ? -1 : Math.round((positionMs / view.durationMs) * width);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || width === 0) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    canvas.width = width * dpr;
    canvas.height = PLOT_HEIGHT * dpr;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, PLOT_HEIGHT);

    const gridColor = readToken(canvas, "--sm-rule-quiet");
    const baseline = readToken(canvas, "--sm-rule");
    const unplayed = readToken(canvas, "--sm-wave");
    const played = readToken(canvas, "--sm-wave-played");
    const cursor = readToken(canvas, "--sm-wave-cursor");
    const halo = readToken(canvas, "--sm-paper");
    const mid = PLOT_HEIGHT / 2;
    const half = PLOT_HEIGHT / 2 - 2;

    ctx.fillStyle = gridColor;
    for (const t of niceTimeTicks(view.durationMs)) {
      ctx.fillRect(Math.round((t / view.durationMs) * width), 0, 1, PLOT_HEIGHT);
    }
    ctx.fillStyle = baseline;
    ctx.fillRect(0, Math.round(mid), width, 1);

    for (let x = 0; x < width; x++) {
      const extrema = columnExtrema(view, x, width);
      if (!extrema) continue;
      ctx.fillStyle = x < playedX ? played : unplayed;
      const top = mid - Math.max(-1, Math.min(1, extrema.max)) * half;
      const bottom = mid - Math.max(-1, Math.min(1, extrema.min)) * half;
      ctx.fillRect(x, top, 1, Math.max(1, bottom - top));
    }

    // Playhead: 2px oxide with a 1px paper halo so it clears 3:1 over ink.
    if (playedX >= 0) {
      const px = playedX;
      ctx.fillStyle = halo;
      ctx.fillRect(px - 2, 0, 4, PLOT_HEIGHT);
      ctx.fillStyle = cursor;
      ctx.fillRect(px - 1, 0, 2, PLOT_HEIGHT);
    }
  }, [view, width, playedX, theme]);

  const ticks = niceTimeTicks(view.durationMs);
  const shown =
    draft && draft.from !== draft.to
      ? { startMs: Math.min(draft.from, draft.to), endMs: Math.max(draft.from, draft.to) }
      : passage;
  const percent = (ms: number) => `${(ms / view.durationMs) * 100}%`;
  const timeAt = (el: HTMLElement, clientX: number) => {
    const rect = el.getBoundingClientRect();
    const x = Math.max(0, Math.min(rect.width, clientX - rect.left));
    return rect.width > 0 ? (x / rect.width) * view.durationMs : 0;
  };
  const peak = Math.max(0, ...view.max.map(Math.abs), ...view.min.map(Math.abs));

  return (
    <figure className="sm-lanes">
      <div className="sm-lane">
        <div className="sm-lane-gutter" aria-hidden="true">
          <span className="sm-lane-label">Ampl</span>
          <span className="sm-lane-tick" data-at="top">
            +1
          </span>
          <span className="sm-lane-tick" data-at="mid">
            0
          </span>
          <span className="sm-lane-tick" data-at="bottom">
            −1
          </span>
        </div>
        <div
          className="sm-lane-plot"
          ref={plotRef}
          style={{ height: PLOT_HEIGHT }}
          tabIndex={0}
          role="group"
          aria-label={`Waveform readout. Use the arrow keys to move through time; Shift moves further.${
            onPlayFrom ? " Enter plays from there; [ and ] mark a passage to loop." : ""
          }`}
          onPointerDown={(e) => {
            if (!onPlayFrom || e.button !== 0) return;
            e.currentTarget.setPointerCapture?.(e.pointerId);
            const at = timeAt(e.currentTarget, e.clientX);
            setDraft({ from: at, to: at, startX: e.clientX });
          }}
          onPointerUp={(e) => {
            if (!draft) return;
            setDraft(null);
            const to = timeAt(e.currentTarget, e.clientX);
            if (Math.abs(e.clientX - draft.startX) < DRAG_SLOP) {
              onPlayFrom?.(draft.from);
            } else {
              onPassage?.({ startMs: Math.min(draft.from, to), endMs: Math.max(draft.from, to) });
            }
          }}
          onPointerCancel={() => setDraft(null)}
          onPointerMove={(e) => {
            const rect = e.currentTarget.getBoundingClientRect();
            const x = e.clientX - rect.left;
            const readout = readoutAt(view, x, rect.width);
            setHover(readout ? { x, readout } : null);
            if (draft && Math.abs(e.clientX - draft.startX) >= DRAG_SLOP) {
              setDraft({ ...draft, to: timeAt(e.currentTarget, e.clientX) });
            }
          }}
          onPointerLeave={() => setHover((h) => (h?.keyboard ? h : null))}
          onBlur={() => setHover(null)}
          onKeyDown={(e) => {
            if (width === 0) return;
            const step = (e.shiftKey ? 0.1 : 0.01) * width;
            const current = hover?.x ?? 0;
            const next =
              e.key === "ArrowRight"
                ? current + step
                : e.key === "ArrowLeft"
                  ? current - step
                  : e.key === "Home"
                    ? 0
                    : e.key === "End"
                      ? width - 1
                      : null;
            if (e.key === "Escape") {
              setHover(null);
              setDraft(null);
              setMark(null);
              return;
            }
            const at = hover?.readout.timeMs;
            if (at !== undefined && e.key === "Enter") {
              onPlayFrom?.(at);
              return;
            }
            if (at !== undefined && e.key === "[" && onPassage) {
              setMark(at);
              return;
            }
            if (at !== undefined && e.key === "]" && mark !== null && mark !== at) {
              onPassage?.({ startMs: Math.min(mark, at), endMs: Math.max(mark, at) });
              setMark(null);
              return;
            }
            if (next === null) return;
            e.preventDefault();
            const x = Math.max(0, Math.min(width - 1, next));
            const readout = readoutAt(view, x, width);
            setHover(readout ? { x, readout, keyboard: true } : null);
          }}
        >
          <canvas
            ref={canvasRef}
            role="img"
            aria-label={`Waveform, ${formatDuration(view.durationMs)} long, peak amplitude ${peak.toFixed(2)} of full scale.`}
          />
          {shown && (
            <span
              className="sm-passage"
              style={{
                left: percent(shown.startMs),
                width: percent(shown.endMs - shown.startMs),
              }}
              aria-hidden="true"
            />
          )}
          {mark !== null && (
            <span className="sm-passage" style={{ left: percent(mark) }} aria-hidden="true" />
          )}
          {hover && (
            <span className="sm-crosshair" style={{ left: hover.x }} aria-hidden="true" />
          )}
        </div>
      </div>

      <div className="sm-lane-axis" aria-hidden="true">
        <div className="sm-lane-axis-ticks">
          {ticks.map((t) => (
            <span
              key={t}
              className="sm-lane-axis-tick"
              style={{ left: `${(t / view.durationMs) * 100}%` }}
            >
              {formatDuration(t)}
            </span>
          ))}
          {hover && (
            <span
              className="sm-readout"
              data-side={hover.x > width / 2 ? "left" : "right"}
              style={{ left: hover.x }}
            >
              {formatReadout(hover.readout)}
            </span>
          )}
        </div>
      </div>

      <span className="sm-visually-hidden" role="status">
        {hover?.keyboard
          ? formatReadout(hover.readout) + (mark !== null ? " · passage start marked" : "")
          : ""}
      </span>

      <figcaption className="sm-lanes-caption">
        Fig. 1 — Sample extrema, {formatCount(view.min.length)} buckets of{" "}
        {view.bucketDurationMs}
        {" "}ms, fixed full scale; nothing normalized.
        {onPlayFrom && " Click to play from a point; drag to loop a passage."}
      </figcaption>
    </figure>
  );
}
