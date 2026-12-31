import { useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { ipc, isNativeRuntime } from "../../ipc/client";
import type { AtlasPoint, TrackRecord } from "../../ipc/types";
import { formatDate, formatDuration } from "../../lib/format";
import { PitchKey } from "../../visualizations/disc/PitchKey";
import { descriptor } from "../atlas/colorBy";
import { DiscCard } from "./DiscCard";
import { TracksTable } from "./TracksTable";

type View = "discs" | "list";

interface Order {
  key: string;
  label: string;
  /** Shown under each title, so an order can be checked by eye. */
  note?: (t: TrackRecord, p: AtlasPoint | undefined) => string;
  /** Null sorts last. */
  value: (t: TrackRecord, p: AtlasPoint | undefined) => number | string | null;
  measured?: true;
}

const brightness = descriptor("centroidHz");
const loudness = descriptor("integratedLufs");

const ORDERS: Order[] = [
  { key: "title", label: "Title", value: (t) => t.title },
  { key: "newest", label: "Newest", value: (t) => -t.createdAtMs, note: (t) => formatDate(t.createdAtMs) },
  { key: "length", label: "Length", value: (t) => t.durationMs, note: (t) => formatDuration(t.durationMs) },
  {
    key: "brightness",
    label: "Brightness",
    measured: true,
    value: (_, p) => p?.centroidHz ?? null,
    note: (_, p) => (p && p.centroidHz !== null ? brightness.format(p.centroidHz) : "Not on the map"),
  },
  {
    key: "loudness",
    label: "Loudness",
    measured: true,
    value: (_, p) => p?.integratedLufs ?? null,
    note: (_, p) => (p && p.integratedLufs !== null ? loudness.format(p.integratedLufs) : "Not on the map"),
  },
];

const byText = new Intl.Collator("en", { sensitivity: "base", numeric: true }).compare;

function sorted(tracks: TrackRecord[], order: Order, points: Map<string, AtlasPoint>) {
  return tracks
    .map((t) => ({ t, v: order.value(t, points.get(t.id)) }))
    .sort((a, b) => {
      if (a.v === null || b.v === null) {
        if (a.v !== b.v) return a.v === null ? 1 : -1;
      } else if (a.v !== b.v) {
        return typeof a.v === "string" ? byText(a.v, String(b.v)) : a.v - Number(b.v);
      }
      return byText(a.t.title, b.t.title);
    })
    .map(({ t }) => t);
}

// Kept while the app is open, so coming back finds the library as it was left.
let lastView: View = "discs";
let lastOrder = "title";

/** Fewer tracks get larger discs. */
const cardSize = (n: number) => (n <= 14 ? 200 : n <= 60 ? 112 : 96);

/**
 * Tracks as discs or as a list. Changing the order moves each disc to its new
 * place, so two orders can be compared by watching what travels.
 */
export function TrackBrowser({ tracks, ordered = false }: {
  tracks: TrackRecord[];
  /** The order given means something, as on an album; no other is offered. */
  ordered?: boolean;
}) {
  const [view, setView] = useState(lastView);
  const [orderKey, setOrderKey] = useState(lastOrder);
  // Brightness and loudness come with the map; no measurement is made here.
  const atlas = useQuery({
    queryKey: ["atlas"],
    queryFn: ipc.getAtlas,
    enabled: isNativeRuntime() && !ordered,
  });
  const points = useMemo(
    () => new Map((atlas.data?.points ?? []).map((p) => [p.trackId, p])),
    [atlas.data],
  );
  const orders = ORDERS.filter((o) => !o.measured || points.size > 0);
  const order = orders.find((o) => o.key === orderKey) ?? orders[0]!;
  const shown = ordered ? tracks : sorted(tracks, order, points);

  return (
    <>
      <div className="sm-browse">
        <fieldset className="sm-segmented" aria-label="Show tracks as">
          {(["discs", "list"] as const).map((v) => (
            <label key={v}>
              <input
                type="radio"
                name="library-view"
                checked={view === v}
                onChange={() => setView((lastView = v))}
              />
              {v === "discs" ? "Discs" : "List"}
            </label>
          ))}
        </fieldset>
        {!ordered && (
          <fieldset className="sm-segmented" aria-label="Order by">
            {orders.map((o) => (
              <label key={o.key}>
                <input
                  type="radio"
                  name="library-order"
                  checked={order === o}
                  onChange={() => setOrderKey((lastOrder = o.key))}
                />
                {o.label}
              </label>
            ))}
          </fieldset>
        )}
        {view === "discs" && <PitchKey />}
      </div>
      {view === "list" ? (
        <TracksTable tracks={shown} />
      ) : (
        <ul
          className="sm-cards"
          style={{ "--sm-card": `${cardSize(tracks.length)}px` } as React.CSSProperties}
        >
          {shown.map((t) => (
            <DiscCard key={t.id} track={t} note={ordered ? undefined : order.note?.(t, points.get(t.id))} />
          ))}
        </ul>
      )}
    </>
  );
}
