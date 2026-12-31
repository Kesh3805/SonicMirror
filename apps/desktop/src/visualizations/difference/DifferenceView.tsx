import { useEffect, useRef, useState } from "react";
import type { SignalDifference } from "../../ipc/types";
import { THIN, formatDuration, formatFrequency, formatNumber } from "../../lib/format";
import { cellToDb, dbToT, parseHex, rampColor, type Rgb } from "../spectrogram/ramp";
import { useThemeKey } from "../useThemeKey";
import { formatTimecode } from "../waveform/readout";
import { niceTimeTicks } from "../waveform/ticks";
import "../spectrogram/spectrogram.css";
import "./difference.css";

/** Fixed for every pair, so that two comparisons can be read side by side. */
const LEVEL_DOMAIN: [number, number] = [-18, 18];
const RESIDUAL_DOMAIN: [number, number] = [-80, 0];
/** The engine's mark for a cell that was not compared. */
const NOT_COMPARED = -128;
const PLOT_HEIGHT = 160;
const STOPS = [0, 1, 2, 3, 4];

type Mode = "level" | "residual";

/** The dB value of a cell, or null where nothing was compared. */
export function cellDb(view: SignalDifference, mode: Mode, index: number): number | null {
  if (mode === "level") {
    const cell = view.level[index] ?? NOT_COMPARED;
    return cell === NOT_COMPARED ? null : cell * view.stepDb;
  }
  const cell = view.residual[index] ?? 0;
  return cell === 0 ? null : cellToDb(cell, view.floorDb, view.stepDb);
}

function stopsOf(el: Element, mode: Mode): Rgb[] {
  const style = getComputedStyle(el);
  const name = mode === "level" ? "div" : "seq";
  return STOPS.map((i) => parseHex(style.getPropertyValue(`--sm-${name}-${i}`)));
}

/**
 * Where two aligned recordings differ: the level difference B − A, or what is
 * left after subtracting one from the other. Hatched areas were not compared.
 */
export function DifferenceView({
  view,
  startMs,
  endMs,
}: {
  view: SignalDifference;
  startMs: number;
  endMs: number;
}) {
  const [mode, setMode] = useState<Mode>("level");
  const [readout, setReadout] = useState<string | null>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const theme = useThemeKey();
  const spanMs = Math.max(1, endMs - startMs);
  const domain = mode === "level" ? LEVEL_DOMAIN : RESIDUAL_DOMAIN;

  useEffect(() => {
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx || view.columns === 0) return;
    const stops = stopsOf(canvas, mode);
    canvas.width = view.columns;
    canvas.height = view.bands;
    const image = ctx.createImageData(view.columns, view.bands);
    for (let c = 0; c < view.columns; c++) {
      for (let b = 0; b < view.bands; b++) {
        const db = cellDb(view, mode, c * view.bands + b);
        if (db === null) continue;
        const [r, g, bl] = rampColor(dbToT(db, domain), stops);
        const o = ((view.bands - 1 - b) * view.columns + c) * 4;
        image.data[o] = r;
        image.data[o + 1] = g;
        image.data[o + 2] = bl;
        image.data[o + 3] = 255;
      }
    }
    ctx.putImageData(image, 0, 0);
  }, [view, mode, domain, theme]);

  const top = formatFrequency(view.maxHz);
  return (
    <figure className="sm-lanes sm-spectrogram sm-difference">
      <div className="sm-listen-switch" role="group" aria-label="What is shown">
        {(
          [
            ["level", "Level difference"],
            ["residual", "Subtraction residual"],
          ] satisfies [Mode, string][]
        ).map(([value, label]) => (
          <button
            key={value}
            type="button"
            className="sm-button sm-button-secondary"
            aria-pressed={mode === value}
            onClick={() => setMode(value)}
          >
            {label}
          </button>
        ))}
      </div>
      <div className="sm-lane">
        <div className="sm-lane-gutter" aria-hidden="true">
          <span className="sm-lane-label">Freq</span>
          <span className="sm-lane-tick sm-freq-tick" style={{ bottom: 0 }}>
            0
          </span>
          <span className="sm-lane-tick sm-freq-tick" style={{ bottom: "50%" }}>
            {formatNumber(view.maxHz / 2000, 0)}k
          </span>
        </div>
        <div
          className="sm-lane-plot sm-difference-plot"
          style={{ height: PLOT_HEIGHT }}
          onPointerMove={(e) => {
            const rect = e.currentTarget.getBoundingClientRect();
            const x = (e.clientX - rect.left) / rect.width;
            const y = 1 - (e.clientY - rect.top) / rect.height;
            const column = Math.floor(((x * spanMs) / view.durationMs) * view.columns);
            const band = Math.min(view.bands - 1, Math.max(0, Math.floor(y * view.bands)));
            const db =
              column >= 0 && column < view.columns
                ? cellDb(view, mode, column * view.bands + band)
                : null;
            const f = formatFrequency(((band + 0.5) / view.bands) * view.maxHz);
            const sign = mode === "level" && db !== null && db > 0 ? "+" : "";
            const value =
              db === null ? "not compared" : `${sign}${formatNumber(db, 1)}${THIN}dB`;
            setReadout(
              `${formatTimecode(startMs + x * spanMs)} · ${f.value}${THIN}${f.unit} · ${value}`,
            );
          }}
          onPointerLeave={() => setReadout(null)}
        >
          <canvas
            ref={canvasRef}
            className="sm-spectrogram-image"
            style={{ width: `${(view.durationMs / spanMs) * 100}%` }}
            role="img"
            aria-label={`${mode === "level" ? "Level difference B minus A" : "Subtraction residual"} over time and frequency, 0 to ${top.value} ${top.unit}, colour from ${domain[0]} to ${domain[1]} dB.`}
          />
        </div>
      </div>
      <div className="sm-lane-axis" aria-hidden="true">
        <div className="sm-lane-axis-ticks">
          {niceTimeTicks(spanMs).map((t) => (
            <span key={t} className="sm-lane-axis-tick" style={{ left: `${(t / spanMs) * 100}%` }}>
              {formatDuration(startMs + t)}
            </span>
          ))}
        </div>
      </div>
      <div className="sm-colour-ruler">
        <span className="sm-data">
          {mode === "level" ? `A louder ≥${THIN}18` : `≤${THIN}−80`}
        </span>
        <span className="sm-difference-ruler" data-mode={mode} aria-hidden="true" />
        <span className="sm-data">
          {mode === "level" ? `B louder ≥${THIN}18${THIN}dB` : `≥${THIN}0${THIN}dB`}
        </span>
        {readout && <span className="sm-data">{readout}</span>}
      </div>
      <figcaption className="sm-lanes-caption">
        {mode === "level"
          ? "Level of B minus level of A, after taking out their constant gain. "
          : "What remains after subtracting A from B, in dB re full-scale sine. "}
        Compared in mono. Hatched areas were not compared.
      </figcaption>
    </figure>
  );
}
