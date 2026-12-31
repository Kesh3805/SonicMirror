import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { SignalAlignment, SignalComparison } from "../../ipc/types";
import { cellDb } from "../../visualizations/difference/DifferenceView";
import { AlignSection, listeningOffset } from "./AlignSection";

const block = { startMs: 0, audible: true, correlation: 1, lagErrorSamples: 0, residualDb: -60 };

const comparison = (over: Partial<SignalAlignment>): SignalComparison => ({
  alignment: {
    algorithmVersion: "alignment/1.0.0",
    sampleRateHz: 44_100,
    withheld: null,
    offsetMs: 512.25,
    gainDb: -3,
    inverted: false,
    driftPpm: 0,
    measuredDriftPpm: 0.1,
    lagSpreadSamples: 0.01,
    ambiguity: 0.3,
    examined: { startMs: 0, endMs: 24_000 },
    validated: [{ startMs: 0, endMs: 18_000 }],
    validatedMs: 18_000,
    blocks: [
      { ...block, heldOut: false, holds: true },
      { ...block, heldOut: true, holds: true },
      { ...block, heldOut: true, holds: false },
    ],
    ...over,
  },
  difference: over.withheld
    ? null
    : {
        columns: 1,
        bands: 2,
        maxHz: 22_050,
        durationMs: 24_000,
        stepDb: 0.5,
        level: [-128, 6],
        residual: [0, 100],
        floorDb: -127.5,
        residualDb: -42,
      },
});

const show = (found: SignalComparison | null, onAlign = vi.fn()) =>
  render(
    <AlignSection
      found={found}
      busy={false}
      problem={null}
      drift={false}
      passage={null}
      disabled={false}
      onDrift={vi.fn()}
      onAlign={onAlign}
    />,
  );

describe("AlignSection", () => {
  it("states how much of the stretch the residual covers", () => {
    show(comparison({}));
    expect(screen.getByRole("status")).toHaveTextContent(/Residual available for 18.0 of 24.0.s\./);
    expect(screen.getByText("1 of 2")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Subtraction residual" }));
    expect(screen.getByRole("img", { name: /^Subtraction residual/ })).toBeInTheDocument();
  });

  it("withholds subtraction from two performances and says why", () => {
    show(comparison({ withheld: "unsteady", validated: [], validatedMs: 0 }));
    expect(screen.getByRole("status")).toHaveTextContent(/Residual withheld.*two performances/);
    expect(screen.queryByRole("img")).not.toBeInTheDocument();
    expect(screen.queryByText(/^(Gain|Polarity|Speed)/)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Subtraction residual" })).not.toBeInTheDocument();
  });

  it("offers the position for listening only when it means something", () => {
    expect(listeningOffset(null)).toBe(0);
    expect(listeningOffset(comparison({}))).toBe(512.25);
    expect(listeningOffset(comparison({ withheld: "unsteady" }))).toBe(512.25);
    expect(listeningOffset(comparison({ withheld: "unrelated" }))).toBe(0);
    expect(listeningOffset(comparison({ withheld: "ambiguous" }))).toBe(0);
  });

  it("tells a cell that was not compared from one without a difference", () => {
    const view = { ...comparison({}).difference!, level: [-128, 0], residual: [0, 255] };
    expect(cellDb(view, "level", 0)).toBeNull();
    expect(cellDb(view, "level", 1)).toBe(0);
    expect(cellDb(view, "residual", 0)).toBeNull();
    expect(cellDb(view, "residual", 1)).toBe(0);
  });
});
