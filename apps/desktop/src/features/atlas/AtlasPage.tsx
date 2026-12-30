import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Minus,
  Plus,
  RotateCcw,
  SlidersHorizontal,
  SquareDashedMousePointer,
} from "lucide-react";
import { useCallback, useMemo, useState } from "react";
import { EmptyState } from "../../components/EmptyState";
import { ErrorNotice } from "../../components/ErrorNotice";
import { Skeleton } from "../../components/Skeleton";
import { TagValue } from "../../components/TagValue";
import { ipc } from "../../ipc/client";
import type { AtlasPoint, AtlasSnapshot } from "../../ipc/types";
import { formatCount, formatDate } from "../../lib/format";
import { ImportButton, ImportStatus, useImportMusic } from "../library/importer";
import { AtlasCanvas } from "./AtlasCanvas";
import { AtlasFilters } from "./AtlasFilters";
import { AtlasInspector } from "./AtlasInspector";
import { AtlasLegend } from "./AtlasLegend";
import { AtlasSelection } from "./AtlasSelection";
import { type ColorKey, DESCRIPTORS, type Descriptor, descriptor, domainOf } from "./colorBy";
import {
  type AtlasFilter,
  NO_FILTER,
  activeCount,
  unmeasuredHidden,
  visibleIds,
} from "./filters";
import { changeSummary } from "./stale";
import { RESET, type Size, type Viewport, ZOOM_STEP, zoomAt } from "./viewport";
import "./atlas.css";

/**
 * Sonic Atlas (PDS §9). Positions are principal components of measurements
 * made on this device; when a map cannot be computed the page says why and
 * draws nothing. No fake map, no sample dots, no empty axes.
 */
export function AtlasPage() {
  const tracks = useQuery({ queryKey: ["tracks"], queryFn: ipc.listTracks });
  const atlas = useQuery({ queryKey: ["atlas"], queryFn: ipc.getAtlas });
  const importer = useImportMusic();
  const queryClient = useQueryClient();
  const refresh = useMutation({
    mutationFn: ipc.refreshAtlas,
    onSuccess: (map) => {
      queryClient.setQueryData(["atlas"], map);
      void queryClient.invalidateQueries({ queryKey: ["atlas-neighbours"] });
    },
  });
  const refreshMap = () => refresh.mutate();

  return (
    <div className="sm-page sm-atlas-page">
      <header className="sm-page-head">
        <div className="sm-page-header">
          <p className="sm-kicker">Sonic Atlas</p>
          <h1 className="sm-page-title">Atlas</h1>
          <p className="sm-page-subtitle">
            A two-dimensional projection of measured features. Nearby tracks measured similarly.
          </p>
        </div>
        {atlas.data?.status === "ready" && (
          <button
            type="button"
            className="sm-button sm-button-secondary"
            onClick={refreshMap}
            disabled={refresh.isPending}
          >
            {refresh.isPending ? "Refreshing…" : "Refresh map"}
          </button>
        )}
      </header>

      <ImportStatus importer={importer} />
      {importer.isError && <ErrorNotice error={importer.error} />}
      {refresh.isError && <ErrorNotice error={refresh.error} onRetry={refreshMap} />}

      {atlas.isError ? (
        <ErrorNotice error={atlas.error} onRetry={() => void atlas.refetch()} />
      ) : atlas.isPending || tracks.isPending ? (
        <Skeleton height={420} />
      ) : atlas.data.status === "ready" ? (
        <AtlasWorkspace
          key={atlas.data.snapshotId ?? "live"}
          snapshot={atlas.data}
          onRefresh={refreshMap}
          refreshing={refresh.isPending}
        />
      ) : (
        <Unavailable
          snapshot={atlas.data}
          trackCount={tracks.data?.length}
          action={<ImportButton importer={importer} />}
        />
      )}
    </div>
  );
}

function Unavailable({
  snapshot,
  trackCount,
  action,
}: {
  snapshot: AtlasSnapshot;
  trackCount: number | undefined;
  action: React.ReactNode;
}) {
  const placed = snapshot.total - snapshot.excluded.length;
  if (trackCount === 0 || snapshot.total === 0) {
    return (
      <EmptyState title="Import music to build your Atlas." action={action}>
        Positions come from principal components of the measurements made on this device. No
        genres, tags or guesses are used.
      </EmptyState>
    );
  }
  if (snapshot.reason === "insufficient_variance") {
    return (
      <EmptyState title="These tracks measure too alike to map." action={action}>
        Every analyzed track has nearly the same measurements, so no direction separates them.
        Import music that differs in timbre, brightness or dynamics.
        <span className="sm-empty-fact sm-data">
          eligible tracks: {formatCount(placed)} of {formatCount(snapshot.total)}
        </span>
      </EmptyState>
    );
  }
  return (
    <>
      <EmptyState
        title={`The map needs at least ${snapshot.minTracks === 3 ? "three" : formatCount(snapshot.minTracks)} analyzed tracks.`}
        action={action}
      >
        Positions come from principal components of the measurements made on this device. No
        genres, tags or guesses are used.
        <span className="sm-empty-fact sm-data">
          eligible tracks: {formatCount(placed)} of {formatCount(snapshot.total)}
        </span>
      </EmptyState>
      <Exclusions snapshot={snapshot} />
    </>
  );
}

function Exclusions({ snapshot }: { snapshot: AtlasSnapshot }) {
  if (snapshot.excluded.length === 0) return null;
  const n = snapshot.excluded.length;
  return (
    <details className="sm-atlas-excluded">
      <summary>
        <span className="sm-data">{formatCount(n)}</span> {n === 1 ? "track is" : "tracks are"} not
        on the map
      </summary>
      <ul>
        {snapshot.excluded.map((e) => (
          <li key={e.trackId}>
            {e.title} <span className="sm-data sm-atlas-reason">{e.reason}</span>
          </li>
        ))}
      </ul>
    </details>
  );
}

type View = "map" | "list";

const tracksWord = (n: number) => (n === 1 ? "track" : "tracks");

function StaleBanner({
  snapshot,
  onRefresh,
  refreshing,
}: {
  snapshot: AtlasSnapshot;
  onRefresh: () => void;
  refreshing: boolean;
}) {
  return (
    <div className="sm-atlas-stale" role="status" aria-label="Map is out of date">
      <div className="sm-atlas-stale-body">
        <p className="sm-atlas-stale-title">New or changed analysis available</p>
        <p>
          {changeSummary(snapshot.changes)} Positions stay where they were until you refresh;
          reanalyzed and new tracks are left off this map rather than placed from different
          measurements.
        </p>
      </div>
      <button
        type="button"
        className="sm-button sm-button-primary"
        onClick={onRefresh}
        disabled={refreshing}
      >
        {refreshing ? "Refreshing…" : "Refresh map"}
      </button>
    </div>
  );
}

function AtlasWorkspace({
  snapshot,
  onRefresh,
  refreshing,
}: {
  snapshot: AtlasSnapshot;
  onRefresh: () => void;
  refreshing: boolean;
}) {
  const [colorKey, setColorKey] = useState<ColorKey>("uniform");
  const [selected, setSelected] = useState<ReadonlySet<string>>(() => new Set());
  const [viewport, setViewport] = useState<Viewport>(RESET);
  const [size, setSize] = useState<Size>({ width: 0, height: 0 });
  const [view, setView] = useState<View>("map");
  const [filter, setFilterState] = useState<AtlasFilter>(NO_FILTER);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [regionMode, setRegionMode] = useState(false);
  const [status, setStatus] = useState("");
  const onSize = useCallback((s: Size) => setSize(s), []);

  const points = snapshot.points;
  const d = descriptor(colorKey);
  // The colour domain stays fixed to the whole snapshot while filtering.
  const domain = useMemo(() => domainOf(points, d), [points, d]);
  const visible = useMemo(() => visibleIds(points, filter), [points, filter]);
  const shownPoints = useMemo(
    () => points.filter((p) => visible.has(p.trackId)),
    [points, visible],
  );
  const picked = points.filter((p) => selected.has(p.trackId));
  const filtered = activeCount(filter) > 0;
  const unmeasured = filtered ? unmeasuredHidden(points, filter) : 0;
  const available = DESCRIPTORS.filter(
    (x) => x.key === "uniform" || points.some((p) => x.read(p) !== null),
  );
  const zoomBy = (steps: number) =>
    setViewport((v) =>
      zoomAt(v, ZOOM_STEP ** steps, { x: size.width / 2, y: size.height / 2 }, size),
    );

  const select = (ids: Iterable<string>) => {
    const next = new Set(ids);
    setSelected(next);
    if (next.size > 1) setStatus(`${formatCount(next.size)} tracks selected`);
  };

  /** Filters never move points; selections the filter hides are dropped with a notice. */
  const setFilter = (next: AtlasFilter) => {
    setFilterState(next);
    const keep = visibleIds(points, next);
    const kept = [...selected].filter((id) => keep.has(id));
    const dropped = selected.size - kept.length;
    if (dropped > 0) {
      setSelected(new Set(kept));
      setStatus(
        `${formatCount(dropped)} selected ${tracksWord(dropped)} hidden by the filter ${dropped === 1 ? "was" : "were"} deselected`,
      );
    }
  };

  const pick = (id: string | null, toggle: boolean) => {
    if (id === null) return select([]);
    if (!toggle) return select([id]);
    const next = new Set(selected);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    select(next);
  };

  const onMap = useMemo(() => new Set(points.map((p) => p.trackId)), [points]);

  return (
    <>
      {snapshot.stale && (
        <StaleBanner snapshot={snapshot} onRefresh={onRefresh} refreshing={refreshing} />
      )}
      <p className="sm-atlas-coverage">
        <span className="sm-atlas-fact">
          <span className="sm-data">{formatCount(points.length)}</span> of{" "}
          <span className="sm-data">{formatCount(snapshot.total)}</span> tracks placed
        </span>
        {filtered && (
          <span className="sm-atlas-fact">
            <span className="sm-data">{formatCount(visible.size)}</span> shown by filters
            {unmeasured > 0 && (
              <>
                {" "}
                (<span className="sm-data">{formatCount(unmeasured)}</span> hidden for a missing
                measurement)
              </>
            )}
          </span>
        )}
        {snapshot.createdAtMs !== null && (
          <span className="sm-atlas-fact">
            mapped{" "}
            <time className="sm-data" dateTime={new Date(snapshot.createdAtMs).toISOString()}>
              {formatDate(snapshot.createdAtMs, { time: true })}
            </time>
          </span>
        )}
        <span className="sm-atlas-fact sm-data">{snapshot.vectorVersion}</span>
        <span className="sm-atlas-fact sm-data">{snapshot.projectionVersion}</span>
      </p>
      <Exclusions snapshot={snapshot} />

      <div className="sm-atlas-toolbar" role="toolbar" aria-label="Atlas view">
        <label className="sm-atlas-field">
          <span className="sm-atlas-label">Colour by</span>
          <select
            className="sm-select"
            value={colorKey}
            onChange={(e) => setColorKey(e.target.value as ColorKey)}
          >
            {available.map((x) => (
              <option key={x.key} value={x.key}>
                {x.label}
              </option>
            ))}
          </select>
        </label>
        <div className="sm-atlas-filters-anchor">
          <button
            type="button"
            className="sm-button sm-button-secondary"
            aria-expanded={filtersOpen}
            aria-haspopup="dialog"
            onClick={() => setFiltersOpen((o) => !o)}
          >
            <SlidersHorizontal size={16} aria-hidden="true" />
            Filters
            {filtered && (
              <span className="sm-data sm-atlas-badge" aria-label="active filters">
                {activeCount(filter)}
              </span>
            )}
          </button>
          {filtersOpen && (
            <AtlasFilters
              points={points}
              filter={filter}
              onChange={setFilter}
              onClose={() => setFiltersOpen(false)}
            />
          )}
        </div>
        <fieldset className="sm-segmented" aria-label="Presentation">
          {(["map", "list"] as const).map((v) => (
            <label key={v}>
              <input
                type="radio"
                name="atlas-view"
                value={v}
                checked={view === v}
                onChange={() => {
                  setView(v);
                  setRegionMode(false);
                }}
              />
              {v === "map" ? "Map" : "Track list"}
            </label>
          ))}
        </fieldset>
        {view === "map" && (
          <div className="sm-atlas-zoom">
            <button
              type="button"
              className="sm-button sm-button-quiet"
              aria-pressed={regionMode}
              title="Drag a rectangle to select tracks. Hold Ctrl to add. Escape cancels."
              onClick={() => setRegionMode((m) => !m)}
            >
              <SquareDashedMousePointer size={16} aria-hidden="true" />
              Select region
            </button>
            <button
              type="button"
              className="sm-button sm-button-quiet"
              aria-label="Zoom out"
              onClick={() => zoomBy(-3)}
            >
              <Minus size={16} aria-hidden="true" />
            </button>
            <span className="sm-data sm-atlas-zoom-level" aria-live="polite">
              {viewport.zoom.toFixed(1)}×
            </span>
            <button
              type="button"
              className="sm-button sm-button-quiet"
              aria-label="Zoom in"
              onClick={() => zoomBy(3)}
            >
              <Plus size={16} aria-hidden="true" />
            </button>
            <button
              type="button"
              className="sm-button sm-button-quiet"
              onClick={() => setViewport(RESET)}
            >
              <RotateCcw size={16} aria-hidden="true" />
              Reset view
            </button>
          </div>
        )}
      </div>

      <p className="sm-atlas-status" role="status" aria-label="Atlas status">
        {status}
      </p>

      <div className="sm-atlas-body" data-inspector={picked.length > 0 ? "" : undefined}>
        {view === "map" ? (
          <AtlasCanvas
            points={points}
            visible={visible}
            descriptor={d}
            domain={domain}
            selected={selected}
            onPick={pick}
            onRegion={(ids, add) => select(add ? [...selected, ...ids] : ids)}
            regionMode={regionMode}
            onRegionMode={setRegionMode}
            viewport={viewport}
            onViewport={setViewport}
            onSize={onSize}
          />
        ) : (
          <TrackList points={shownPoints} descriptor={d} selected={selected} onPick={pick} />
        )}
        {visible.size === 0 && (
          <div className="sm-atlas-nomatch">
            <p>No tracks match these filters.</p>
            <button
              type="button"
              className="sm-button sm-button-secondary"
              onClick={() => setFilter(NO_FILTER)}
            >
              Clear filters
            </button>
          </div>
        )}
        {picked.length === 1 ? (
          <AtlasInspector
            key={picked[0]!.trackId}
            point={picked[0]!}
            descriptor={d}
            onMap={onMap}
            onSelect={(id) => select([id])}
            onClose={() => select([])}
          />
        ) : picked.length > 1 ? (
          <AtlasSelection
            points={picked}
            descriptor={d}
            onFocus={(id) => select([id])}
            onClose={() => select([])}
          />
        ) : null}
      </div>

      <AtlasLegend descriptor={d} domain={domain} placed={points.length} axes={snapshot.axes} />
    </>
  );
}

function TrackList({
  points,
  descriptor: d,
  selected,
  onPick,
}: {
  points: AtlasPoint[];
  descriptor: Descriptor;
  selected: ReadonlySet<string>;
  onPick: (id: string, toggle: boolean) => void;
}) {
  const sorted = [...points].sort(
    (a, b) => a.title.localeCompare(b.title) || a.trackId.localeCompare(b.trackId),
  );
  return (
    <div className="sm-atlas-list">
      <table className="sm-atlas-table">
        <thead>
          <tr>
            <th scope="col">Title</th>
            <th scope="col">Artist</th>
            {d.key !== "uniform" && <th scope="col">{d.label}</th>}
          </tr>
        </thead>
        <tbody>
          {sorted.map((p) => {
            const v = d.read(p);
            return (
              <tr key={p.trackId} aria-selected={selected.has(p.trackId)}>
                <td>
                  <button
                    type="button"
                    className="sm-atlas-row-button"
                    onClick={(e) => onPick(p.trackId, e.ctrlKey || e.metaKey)}
                  >
                    {p.title}
                  </button>
                </td>
                <td className="sm-atlas-artist">
                  <TagValue value={p.artist} />
                </td>
                {d.key !== "uniform" && (
                  <td className="sm-data">{v === null ? "—" : d.format(v)}</td>
                )}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
