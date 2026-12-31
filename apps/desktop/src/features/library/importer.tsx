import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { ErrorNotice } from "../../components/ErrorNotice";
import { ipc, isNativeRuntime } from "../../ipc/client";
import type { LibraryActivity, ScanReport } from "../../ipc/types";
import { formatCount } from "../../lib/format";
import { isWorking, remaining, useLibraryActivity } from "./activity";
import "./importer.css";

function Count({ n, of }: { n: number; of: string }) {
  return (
    <>
      <span className="sm-strong">{formatCount(n)}</span> {n === 1 ? of : `${of}s`}
    </>
  );
}

/** The view's primary action, and the same for single files. */
export function ImportActions() {
  const folder = useMutation({ mutationFn: ipc.importFolder });
  const files = useMutation({ mutationFn: ipc.importFiles });
  const disabled = folder.isPending || files.isPending || !isNativeRuntime();
  const error = folder.error ?? files.error;
  return (
    <div className="sm-import-actions">
      <button
        type="button"
        className="sm-button sm-button-secondary"
        onClick={() => files.mutate()}
        disabled={disabled}
      >
        Import files
      </button>
      <button
        type="button"
        className="sm-button sm-button-primary"
        onClick={() => folder.mutate()}
        disabled={disabled}
      >
        Import folder
      </button>
      {error && <ErrorNotice error={error} />}
    </div>
  );
}

/** What happened, in words, for the last scan. */
export function describeScan(report: ScanReport): string {
  const name = report.folder ?? "Your files";
  if (report.outcome === "unavailable") {
    return `${name} could not be opened. Nothing in your library was changed.`;
  }
  if (report.outcome === "failed") return `${name} could not be imported.`;
  const parts = [
    report.added > 0 && `${formatCount(report.added)} added`,
    report.updated > 0 && `${formatCount(report.updated)} changed`,
    report.moved > 0 && `${formatCount(report.moved)} moved`,
    report.missing > 0 && `${formatCount(report.missing)} no longer there`,
    report.skipped > 0 && `${formatCount(report.skipped)} could not be read`,
  ].filter(Boolean);
  const found = parts.length > 0 ? parts.join(", ") : "nothing new";
  const cut = {
    complete: "",
    incomplete: " Some folders could not be read.",
    cancelled: " Stopped before the end.",
  }[report.outcome];
  return `${name}: ${found}.${cut}`;
}

/** The current phase without its counts, so it is announced once, not on every tick. */
function phase(a: LibraryActivity): string {
  if (a.scan) return "Looking for audio files.";
  if (remaining(a) > 0) return a.paused ? "Analysis paused." : "Analyzing tracks.";
  return a.lastScan ? describeScan(a.lastScan) : "";
}

/** Progress of background import and analysis, with its controls. */
export function ImportStatus() {
  const activity = useLibraryActivity();
  const [dismissed, setDismissed] = useState<string | null>(null);
  const pause = useMutation({ mutationFn: ipc.setAnalysisPaused });
  const cancel = useMutation({ mutationFn: ipc.cancelAnalysis });
  const retry = useMutation({ mutationFn: ipc.retryAnalysis });

  const { scan, lastScan, jobs, paused } = activity;
  const left = remaining(activity);
  const unmeasured = jobs.failed + jobs.cancelled;
  const outcome = JSON.stringify([lastScan, jobs.failed, jobs.cancelled]);
  const busy = scan !== null || left > 0;
  const visible = busy || ((lastScan !== null || unmeasured > 0) && dismissed !== outcome);
  const error = pause.error ?? cancel.error ?? retry.error;

  return (
    <>
      {/* Always mounted: a live region that appears with its text is often not announced. */}
      <p role="status" className="sm-visually-hidden">
        {phase(activity)}
      </p>
      {visible && (
        <section
          className="sm-import-panel"
          aria-label="Import and analysis"
          data-busy={isWorking(activity)}
        >
          <div className="sm-import-lines">
            {scan && (
              <p>
                Looking through {scan.folder ?? "your files"}:{" "}
                <Count n={scan.files} of="audio file" /> found
              </p>
            )}
            {jobs.unscouted > 0 && !paused && (
              <p>
                Quick first pass: <Count n={jobs.unscouted} of="track" /> to go
                <span className="sm-import-note">
                  {" "}
                  Each can be searched by texture once heard.
                </span>
              </p>
            )}
            {left > 0 && (
              <p>
                {paused ? "Analysis paused" : "Analyzing"}:{" "}
                <Count n={left} of="track" /> to go
                <span className="sm-import-note"> You can play them already.</span>
              </p>
            )}
            {!scan && lastScan && <p>{describeScan(lastScan)}</p>}
            {!scan && lastScan && lastScan.skippedFiles.length > 0 && (
              <details>
                <summary>Files that could not be read</summary>
                <ul>
                  {lastScan.skippedFiles.map((f, i) => (
                    <li key={i}>
                      <span className="sm-strong">{f.fileName}</span> — {f.message}
                    </li>
                  ))}
                  {lastScan.skipped > lastScan.skippedFiles.length && (
                    <li>and {formatCount(lastScan.skipped - lastScan.skippedFiles.length)} more</li>
                  )}
                </ul>
              </details>
            )}
            {unmeasured > 0 && (
              <p>
                <Count n={unmeasured} of="track" /> not analyzed
                {jobs.failed > 0 && jobs.cancelled > 0
                  ? ` (${formatCount(jobs.failed)} failed, ${formatCount(jobs.cancelled)} cancelled).`
                  : jobs.failed > 0
                    ? " because of an error. Open a track to see why."
                    : ": cancelled."}
              </p>
            )}
            {error && <ErrorNotice error={error} />}
          </div>
          <div className="sm-import-controls">
            {left > 0 && (
              <button
                type="button"
                className="sm-button sm-button-quiet"
                onClick={() => pause.mutate(!paused)}
                disabled={pause.isPending}
              >
                {paused ? "Resume" : "Pause"}
              </button>
            )}
            {busy && (
              <button
                type="button"
                className="sm-button sm-button-quiet"
                onClick={() => cancel.mutate()}
                disabled={cancel.isPending}
              >
                Cancel
              </button>
            )}
            {!busy && unmeasured > 0 && (
              <button
                type="button"
                className="sm-button sm-button-quiet"
                onClick={() => retry.mutate()}
                disabled={retry.isPending}
              >
                Try again
              </button>
            )}
            {!busy && (
              <button
                type="button"
                className="sm-button sm-button-quiet"
                onClick={() => setDismissed(outcome)}
              >
                Dismiss
              </button>
            )}
          </div>
        </section>
      )}
    </>
  );
}
