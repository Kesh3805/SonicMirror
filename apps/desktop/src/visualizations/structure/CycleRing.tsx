import { bandColor, BANDS } from "./bands";

const SIZE = 280;
/** Where each band's ring stands, from low inside to high outside. */
const INNER = [34, 68, 102];
const REACH = 30;

/**
 * One cycle as a disc: time runs clockwise from the top, low sound inside and
 * high sound outside, and each spoke is as long as the accent there is strong.
 */
export function CycleRing({ accents, label }: { accents: number[][]; label: string }) {
  const c = SIZE / 2;
  return (
    <svg className="sm-cycle" viewBox={`0 0 ${SIZE} ${SIZE}`} role="img" aria-label={label}>
      {accents.map((ring, band) => {
        const inner = INNER[band]!;
        return (
          <g key={BANDS[band]!.name} stroke={bandColor(band)}>
            <circle cx={c} cy={c} r={inner} className="sm-cycle-base" />
            {ring.map((accent, i) => {
              const angle = (i / ring.length) * 2 * Math.PI - Math.PI / 2;
              const [x, y] = [Math.cos(angle), Math.sin(angle)];
              const outer = inner + accent * REACH;
              return (
                <line
                  key={i}
                  x1={c + x * inner}
                  y1={c + y * inner}
                  x2={c + x * outer}
                  y2={c + y * outer}
                  strokeWidth={(1.4 * Math.PI * inner) / ring.length}
                />
              );
            })}
          </g>
        );
      })}
      <path className="sm-cycle-start" d={`M${c} 2V10`} />
    </svg>
  );
}
