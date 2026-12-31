import { useEffect, useRef, useState } from "react";
import type { SpectrogramView } from "../../ipc/types";
import { formatDuration, formatFrequency, formatNumber } from "../../lib/format";
import { useThemeKey } from "../useThemeKey";
import { formatTimecode } from "../waveform/readout";
import { niceTimeTicks } from "../waveform/ticks";
import { hzToAxis, prismAt } from "../disc/prism";
import { DB_DOMAIN, cellToDb, dbToT, parseHex, tint } from "./ramp";
import "./spectrogram.css";

const PLOT_HEIGHT = 220;

function frequencyTicks(maxHz: number): number[] {
  const step = maxHz > 16_000 ? 5_000 : maxHz > 8_000 ? 2_000 : 1_000;
  const ticks: number[] = [];
  for (let f = 0; f <= maxHz; f += step) ticks.push(f);
  return ticks;
}

/** The legend's grid: level across, pitch upwards. */
const LEGEND = { width: 120, height: 28 };

interface Readout {
  x: number;
  side: "left" | "right";
  text: string;
}

/**
 * Spectrogram lane: linear frequency from 0 Hz to the analysis Nyquist, time
 * aligned with the waveform. Hue is pitch, as everywhere; the level, on a fixed
 * −80…0 dB domain, is how strongly that hue covers the ground. The legend shows
 * both, and the readout gives the stored cell under the pointer.
 */
export function SpectrogramLane({
  view,
  trackDurationMs,
  positionMs,
  onPlayFrom,
}: {
  view: SpectrogramView;
  /** The track's duration, so this lane shares the waveform's time axis. */
  trackDurationMs: number;
  /** Playhead position, when this track is loaded. */
  positionMs?: number | undefined;
  onPlayFrom?: ((ms: number) => void) | undefined;
}) {
  // Analysis frames end a partial window before the track does; the image is
  // placed on the track's time axis rather than stretched to fill it.
  const axisMs = Math.max(trackDurationMs, view.durationMs, 1);
  const imageWidth = `${(view.durationMs / axisMs) * 100}%`;
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const legendRef = useRef<HTMLCanvasElement>(null);
  const [readout, setReadout] = useState<Readout | null>(null);
  const theme = useThemeKey();

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || view.columns === 0 || view.bands === 0) return;
    const ground = parseHex(getComputedStyle(canvas).getPropertyValue("--sm-paper"));

    canvas.width = view.columns;
    canvas.height = view.bands;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const image = ctx.createImageData(view.columns, view.bands);
    for (let b = 0; b < view.bands; b++) {
      const hue = prismAt(hzToAxis(((b + 0.5) / view.bands) * view.maxHz));
      const lut = Array.from({ length: 256 }, (_, v) =>
        tint(ground, hue, dbToT(cellToDb(v, view.floorDb, view.stepDb))),
      );
      for (let c = 0; c < view.columns; c++) {
        // Band 0 is the lowest frequency and is drawn at the bottom.
        const o = ((view.bands - 1 - b) * view.columns + c) * 4;
        image.data.set(lut[view.cells[c * view.bands + b] ?? 0]!, o);
        image.data[o + 3] = 255;
      }
    }
    ctx.putImageData(image, 0, 0);

    const legend = legendRef.current;
    const lctx = legend?.getContext("2d");
    if (legend && lctx) {
      const { width, height } = Object.assign(legend, LEGEND);
      const patch = lctx.createImageData(width, height);
      for (let y = 0; y < height; y++) {
        const hue = prismAt(hzToAxis((1 - (y + 0.5) / height) * view.maxHz));
        for (let x = 0; x < width; x++) {
          patch.data.set([...tint(ground, hue, x / (width - 1)), 255], (y * width + x) * 4);
        }
      }
      lctx.putImageData(patch, 0, 0);
    }
  }, [view, theme]);

  const ticks = niceTimeTicks(axisMs);
  const freqTicks = frequencyTicks(view.maxHz);

  return (
    <figure className="sm-lanes sm-spectrogram">
      <div className="sm-lane">
        <div className="sm-lane-gutter" aria-hidden="true">
          <span className="sm-lane-label">Pitch</span>
          {freqTicks.map((f) => (
            <span
              key={f}
              className="sm-lane-tick sm-freq-tick"
              style={{ bottom: `${(f / view.maxHz) * 100}%` }}
            >
              {f === 0 ? "0" : `${formatNumber(f / 1000, 0)}k`}
            </span>
          ))}
        </div>
        <div
          className="sm-lane-plot"
          style={{ height: PLOT_HEIGHT }}
          onPointerMove={(e) => {
            const rect = e.currentTarget.getBoundingClientRect();
            const x = e.clientX - rect.left;
            const y = e.clientY - rect.top;
            const timeMs = (x / rect.width) * axisMs;
            if (timeMs > view.durationMs) {
              setReadout(null);
              return;
            }
            const c = Math.min(
              view.columns - 1,
              Math.max(0, Math.floor((timeMs / view.durationMs) * view.columns)),
            );
            const b = Math.min(
              view.bands - 1,
              Math.max(0, Math.floor(((rect.height - y) / rect.height) * view.bands)),
            );
            const cell = view.cells[c * view.bands + b] ?? 0;
            const db = cellToDb(cell, view.floorDb, view.stepDb);
            const lo = (b / view.bands) * view.maxHz;
            const hi = ((b + 1) / view.bands) * view.maxHz;
            const f0 = formatFrequency(lo);
            const f1 = formatFrequency(hi);
            const level = cell === 0 ? `at most ${formatNumber(db, 1)}` : formatNumber(db, 1);
            setReadout({
              x,
              side: x > rect.width / 2 ? "left" : "right",
              text: `${formatTimecode(timeMs)}, ${f0.value}–${f1.value} ${f1.unit}, ${level} dB`,
            });
          }}
          onPointerLeave={() => setReadout(null)}
          onClick={(e) => {
            const rect = e.currentTarget.getBoundingClientRect();
            if (rect.width > 0) onPlayFrom?.(((e.clientX - rect.left) / rect.width) * axisMs);
          }}
        >
          <canvas
            ref={canvasRef}
            className="sm-spectrogram-image"
            style={{ width: imageWidth }}
            role="img"
            aria-label={`Spectrogram, ${formatDuration(view.durationMs)} long, 0 to ${formatFrequency(view.maxHz).value} ${formatFrequency(view.maxHz).unit}, colour from ${DB_DOMAIN[0]} to ${DB_DOMAIN[1]} dB ${view.reference}.`}
          />
          {positionMs !== undefined && (
            <span
              className="sm-playhead"
              style={{ left: `${Math.min(1, positionMs / axisMs) * 100}%` }}
              aria-hidden="true"
            />
          )}
          {readout && <span className="sm-crosshair" style={{ left: readout.x }} aria-hidden="true" />}
        </div>
      </div>

      <div className="sm-lane-axis" aria-hidden="true">
        <div className="sm-lane-axis-ticks">
          {ticks.map((t) => (
            <span key={t} className="sm-lane-axis-tick" style={{ left: `${(t / axisMs) * 100}%` }}>
              {formatDuration(t)}
            </span>
          ))}
          {readout && (
            <span
              className="sm-readout"
              data-side={readout.side}
              style={{ left: readout.x }}
            >
              {readout.text}
            </span>
          )}
        </div>
      </div>

      <div className="sm-colour-ruler">
        <span>−80 dB or less</span>
        <canvas ref={legendRef} className="sm-colour-ruler-strip" aria-hidden="true" />
        <span>0 dB or more</span>
      </div>

      <figcaption className="sm-lanes-caption">
        Spectrogram, {view.columns} × {view.bands} cells (loudest per block), linear
        frequency, {view.reference}.
      </figcaption>
    </figure>
  );
}
