import { PRISM_CSS, TOP_HZ, hzToAxis } from "./prism";
import "./disc.css";

const TICKS: [number, string][] = [
  [0, "low"],
  [500, "500 Hz"],
  [2_000, "2 kHz"],
  [5_000, "5 kHz"],
  [TOP_HZ, "11 kHz"],
];

/** The key to every colour in the app: hue is pitch. */
export function PitchKey() {
  return (
    <figure className="sm-key" role="img" aria-label="Colour key: from pink for the lowest sound, through orange, yellow, green and blue, to violet for sound at 11 kHz.">
      <div className="sm-key-bar" style={{ background: PRISM_CSS }} />
      <div className="sm-key-ticks">
        {TICKS.map(([hz, label]) => (
          <span key={hz} style={{ left: `${hzToAxis(hz) * 100}%` }}>
            {label}
          </span>
        ))}
      </div>
    </figure>
  );
}
