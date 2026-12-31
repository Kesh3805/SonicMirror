interface AreaLaneProps {
  /** One value per column, from 0 up; `null` where nothing was measured. */
  values: (number | null)[];
  /** The value that reaches the top; higher ones are cut there. */
  max: number;
  height: number;
  label: string;
  color?: string;
}

/** The outline of a lane, broken where nothing was measured. */
export function areaPath(values: (number | null)[], max: number): string {
  let path = "";
  let open = false;
  values.forEach((v, x) => {
    if (v === null) {
      if (open) path += `V1Z`;
      open = false;
      return;
    }
    const y = (1 - Math.min(1, Math.max(0, v / max))).toFixed(3);
    path += open ? `V${y}H${x + 1}` : `M${x} 1V${y}H${x + 1}`;
    open = true;
  });
  return open ? `${path}V1Z` : path;
}

/** One quantity over the whole track, as steps: nothing is interpolated. */
export function AreaLane({ values, max, height, label, color }: AreaLaneProps) {
  return (
    <svg
      className="sm-area"
      viewBox={`0 0 ${Math.max(1, values.length)} 1`}
      preserveAspectRatio="none"
      style={{ height }}
      role="img"
      aria-label={label}
    >
      <path d={areaPath(values, max)} fill={color ?? "var(--sm-ink)"} />
    </svg>
  );
}
