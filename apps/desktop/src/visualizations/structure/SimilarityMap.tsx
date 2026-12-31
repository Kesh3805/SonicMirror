import { useEffect, useRef } from "react";
import type { SimilarityMapView } from "../../ipc/types";
import { formatDuration } from "../../lib/format";
import { parseHex } from "../spectrogram/ramp";
import { useThemeKey } from "../useThemeKey";

/** How alike every two moments are: darker is more alike, time runs both ways. */
export function SimilarityMap({
  view,
  onPlayFrom,
}: {
  view: SimilarityMapView;
  onPlayFrom?: ((ms: number) => void) | undefined;
}) {
  const ref = useRef<HTMLCanvasElement>(null);
  const theme = useThemeKey();
  useEffect(() => {
    const canvas = ref.current;
    if (!canvas || view.size === 0) return;
    const style = getComputedStyle(canvas);
    const paper = parseHex(style.getPropertyValue("--sm-paper"));
    const ink = parseHex(style.getPropertyValue("--sm-ink"));
    canvas.width = view.size;
    canvas.height = view.size;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const image = ctx.createImageData(view.size, view.size);
    view.cells.forEach((cell, i) => {
      const t = cell / 255;
      // The first moment is at the bottom left, so both axes run forwards.
      const row = view.size - 1 - Math.floor(i / view.size);
      const at = (row * view.size + (i % view.size)) * 4;
      image.data.set([...paper.map((p, k) => p + (ink[k]! - p) * t), 255], at);
    });
    ctx.putImageData(image, 0, 0);
  }, [view, theme]);

  return (
    <figure className="sm-map">
      <canvas
        ref={ref}
        role="img"
        aria-label={`Similarity of every two moments of ${formatDuration(view.durationMs)}. Lines beside the diagonal are repeats.`}
        data-playable={onPlayFrom ? true : undefined}
        onClick={
          onPlayFrom &&
          ((e) => {
            const rect = e.currentTarget.getBoundingClientRect();
            onPlayFrom(((e.clientX - rect.left) / rect.width) * view.durationMs);
          })
        }
      />
      <figcaption className="sm-muted">
        Time runs right and up. Black is most alike. A line beside the diagonal is a stretch that
        returns; a block is a stretch that stays the same.
      </figcaption>
    </figure>
  );
}
