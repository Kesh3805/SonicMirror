import { ErrorNotice } from "../../components/ErrorNotice";
import type { AlignmentWithheld, Passage, SignalAlignment, SignalComparison } from "../../ipc/types";
import { THIN, formatDuration, formatNumber } from "../../lib/format";
import { DifferenceView } from "../../visualizations/difference/DifferenceView";

/** Why subtraction is withheld, and what can still be done. */
const WITHHELD: Record<AlignmentWithheld, string> = {
  too_short:
    "Too little sound to align and check the result. At least six seconds with signal are needed.",
  unrelated: "No position makes these recordings match. They are probably different recordings.",
  ambiguous:
    "Several positions match equally well, as in music that repeats exactly. Choose a passage that does not repeat.",
  drift:
    "One recording runs at a slightly different speed. Allow a constant speed difference to align them.",
  unsteady:
    "The timing between the recordings wanders, as between two performances. They cannot be subtracted.",
};

/** The withheld alignments whose position is still a useful starting point. */
const APPROXIMATE: (AlignmentWithheld | null)[] = [null, "drift", "unsteady"];

/** B's position when A is at 0, if it is good enough to listen with. */
export function listeningOffset(found: SignalComparison | null): number {
  return found && APPROXIMATE.includes(found.alignment.withheld) ? found.alignment.offsetMs : 0;
}

const seconds = (ms: number) => formatNumber(ms / 1000, 1);

export function coverage({ examined, validatedMs }: SignalAlignment): string {
  const total = seconds(examined.endMs - examined.startMs);
  return `Residual available for ${seconds(validatedMs)} of ${total}${THIN}s`;
}

/** Line B up with A, say how well it worked, and show what differs. */
export function AlignSection({
  found,
  busy,
  problem,
  drift,
  passage,
  disabled,
  onDrift,
  onAlign,
}: {
  found: SignalComparison | null;
  busy: boolean;
  problem: unknown;
  drift: boolean;
  passage: Passage | null;
  disabled: boolean;
  onDrift: (allow: boolean) => void;
  onAlign: () => void;
}) {
  const a = found?.alignment;
  return (
    <section className="sm-listen" aria-labelledby="align-title">
      <h2 id="align-title" className="sm-compare-section-title">
        Align and subtract
      </h2>
      <p className="sm-compare-note">
        For two versions of the same recording, such as a remaster. One delay, one gain and
        polarity are fitted on every other second, then tested on the seconds in between.
      </p>
      <div className="sm-listen-controls">
        <button
          type="button"
          className="sm-button sm-button-secondary"
          disabled={disabled || busy}
          onClick={onAlign}
        >
          {busy ? "Aligning…" : passage ? "Align B to A over the passage" : "Align B to A"}
        </button>
        <label className="sm-listen-match">
          <input type="checkbox" checked={drift} onChange={(e) => onDrift(e.target.checked)} />
          Allow a constant speed difference
        </label>
      </div>
      {problem != null && <ErrorNotice error={problem} />}
      {a && (
        <>
          <p role="status">
            {a.withheld ? `Residual withheld. ${WITHHELD[a.withheld]}` : `${coverage(a)}.`}
          </p>
          {APPROXIMATE.includes(a.withheld) && (a.withheld || a.driftPpm !== 0) && (
            <p className="sm-compare-note">
              Listening starts both at their best common position; they can drift apart from there.
            </p>
          )}
          <Diagnostics a={a} residualDb={found.difference?.residualDb ?? null} />
          {found.difference && (
            <DifferenceView
              view={found.difference}
              startMs={a.examined.startMs}
              endMs={a.examined.endMs}
            />
          )}
        </>
      )}
    </section>
  );
}

function Diagnostics({ a, residualDb }: { a: SignalAlignment; residualDb: number | null }) {
  const held = a.blocks.filter((b) => b.heldOut && b.audible);
  const signed = (value: number, digits: number) =>
    `${value > 0 ? "+" : ""}${formatNumber(value, digits)}`;
  const rows: [string, string][] = [
    ["Examined", `${formatDuration(a.examined.startMs)}–${formatDuration(a.examined.endMs)} of A`],
  ];
  if (a.blocks.length > 0) {
    if (APPROXIMATE.includes(a.withheld)) {
      rows.push(["Position of B relative to A", `${signed(a.offsetMs, 3)}${THIN}ms`]);
    }
    // The gain and polarity of a rejected fit describe nothing.
    if (!a.withheld) {
      rows.push(
        ["Gain of B relative to A", `${signed(a.gainDb, 2)}${THIN}dB`],
        ["Polarity", a.inverted ? "inverted" : "same"],
      );
    }
    rows.push([
      "Seconds that hold, of those not fitted",
      `${held.filter((b) => b.holds).length} of ${held.length}`,
    ]);
  }
  if (a.lagSpreadSamples !== null) {
    rows.push(["Spread of the delay there", `${formatNumber(a.lagSpreadSamples, 3)}${THIN}samples`]);
  }
  if (a.measuredDriftPpm !== null && (!a.withheld || a.withheld === "drift")) {
    rows.push([
      a.driftPpm === 0 ? "Speed difference (not corrected)" : "Speed difference (corrected)",
      `${signed(a.driftPpm === 0 ? a.measuredDriftPpm : a.driftPpm, 1)}${THIN}ppm`,
    ]);
  }
  if (a.ambiguity > 0) {
    rows.push(["Next best position, relative to this one", formatNumber(a.ambiguity, 2)]);
  }
  if (residualDb !== null) {
    rows.push(["Residual relative to A", `${formatNumber(residualDb, 1)}${THIN}dB`]);
  }
  return (
    <table className="sm-compare-table">
      <caption className="sm-listen-caption">Evidence for the alignment</caption>
      <tbody>
        {rows.map(([name, value]) => (
          <tr key={name}>
            <th scope="row">{name}</th>
            <td className="sm-compare-num sm-data">{value}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
