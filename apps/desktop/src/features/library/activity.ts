// The interface's view of background import and analysis. The native side owns
// the work and its queue; this module mirrors the last report.
import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useEffect, useSyncExternalStore } from "react";
import { ipc, isNativeRuntime, onLibraryActivity } from "../../ipc/client";
import type { LibraryActivity } from "../../ipc/types";
import { collectionKeys } from "../collections/names";

export const QUIET: LibraryActivity = {
  revision: 0,
  scan: null,
  lastScan: null,
  paused: false,
  jobs: { queued: 0, unscouted: 0, running: 0, failed: 0, cancelled: 0 },
};

/** Shortest time between two reloads of the lists while work is under way. */
const RELOAD_MS = 2000;

let current = QUIET;
let connected = false;
const listeners = new Set<() => void>();

/** Adopt a report, unless a newer one arrived first. Exported for tests. */
export function acceptActivity(next: LibraryActivity) {
  if (next.revision < current.revision) return;
  current = next;
  for (const l of listeners) l();
}

/** Forget everything. For tests. */
export function resetActivity() {
  current = QUIET;
  for (const l of listeners) l();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  if (!connected && isNativeRuntime()) {
    connected = true;
    onLibraryActivity(acceptActivity)
      .then(ipc.getLibraryActivity)
      .then(acceptActivity)
      .catch(() => {
        connected = false;
      });
  }
  return () => {
    listeners.delete(listener);
  };
}

const read = () => current;

export function useLibraryActivity(): LibraryActivity {
  return useSyncExternalStore(subscribe, read);
}

/** Tracks still to be measured. */
export function remaining(a: LibraryActivity): number {
  return a.jobs.queued + a.jobs.running;
}

/** Something will change without the user doing anything. */
export function isWorking(a: LibraryActivity): boolean {
  return a.scan !== null || a.jobs.running > 0 || (!a.paused && a.jobs.queued > 0);
}

const LISTS = [["tracks"], ["track"], ["analysis"], ["preview"], collectionKeys.all];
/** Costly to compute, so only brought up to date once the work ends. */
const DERIVED = [["texture"], ["atlas"], ["atlas-neighbours"], ["waveform"], ["spectrogram"], ["comparison"]];

function reload(client: QueryClient, keys: readonly (readonly string[])[]) {
  for (const queryKey of keys) void client.invalidateQueries({ queryKey });
}

/** Keep loaded data in step with background work. Mounted once, in the shell. */
export function useLibrarySync() {
  const client = useQueryClient();
  useEffect(() => {
    let seen = read();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const unsubscribe = subscribe(() => {
      const next = read();
      const changed =
        JSON.stringify([next.scan, next.jobs, next.lastScan]) !==
        JSON.stringify([seen.scan, seen.jobs, seen.lastScan]);
      const ended = isWorking(seen) && !isWorking(next);
      seen = next;
      if (ended) {
        clearTimeout(timer);
        timer = undefined;
        reload(client, [...LISTS, ...DERIVED]);
      } else if (changed && timer === undefined) {
        timer = setTimeout(() => {
          timer = undefined;
          reload(client, LISTS);
        }, RELOAD_MS);
      }
    });
    return () => {
      clearTimeout(timer);
      unsubscribe();
    };
  }, [client]);
}
