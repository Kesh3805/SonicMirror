import { useQueryClient } from "@tanstack/react-query";
import { type PointerEvent, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { AtlasPoint } from "../../ipc/types";
import { discQuery, useStage } from "../../visualizations/disc/discs";
import type { Placed } from "../../visualizations/disc/stage";
import { parseHex, rampColor, type Rgb } from "../../visualizations/spectrogram/ramp";
import { useThemeKey } from "../../visualizations/useThemeKey";
import { type Descriptor, type Domain, positionIn } from "./colorBy";
import {
  type Point,
  type Size,
  type Viewport,
  HIT_RADIUS,
  RESET,
  ZOOM_STEP,
  fit,
  hitTest,
  pointsInRect,
  rectFrom,
  toScreen,
  zoomAt,
} from "./viewport";

interface AtlasCanvasProps {
  /** Every placed point; the view is fitted to all of them so filtering never refits. */
  points: readonly AtlasPoint[];
  /** Ids that pass the current filter; others are neither drawn nor hit. */
  visible: ReadonlySet<string>;
  descriptor: Descriptor;
  domain: Domain | null;
  selected: ReadonlySet<string>;
  /** Click: replace the selection, or toggle one id with Ctrl/⌘. `null` clears. */
  onPick: (trackId: string | null, toggle: boolean) => void;
  /** Region drag finished: these ids, added to the selection when `add`. */
  onRegion: (trackIds: string[], add: boolean) => void;
  regionMode: boolean;
  onRegionMode: (on: boolean) => void;
  viewport: Viewport;
  onViewport: (v: Viewport) => void;
  onSize: (size: Size) => void;
}

const PAN_STEP = 40;
/** Pointer travel below which a press counts as a click, not a drag. */
const CLICK_SLOP = 3;

function token(el: Element, name: string): string {
  return getComputedStyle(el).getPropertyValue(name).trim();
}

const css = ([r, g, b]: Rgb, alpha = 1) => `rgb(${r} ${g} ${b} / ${alpha})`;

/** Smaller than this, a disc says less than a dot. */
const SMALLEST_DISC = 14;
const LARGEST_DISC = 120;

/**
 * Disc size at 1×: a share of the room each track would have if they were
 * spread evenly. Tracks that crowd overlap here and come apart when zoomed.
 */
const discSize = (count: number, { width, height }: Size) =>
  Math.min(84, 0.4 * Math.sqrt((width * height) / Math.max(1, count)));

/**
 * The Atlas map: unitless PC1/PC2 coordinates with no decorative geography.
 * Each track is its disc, exactly at its coordinates, overlapping where tracks
 * do. Colouring by a measurement fades the discs and fills their hubs from the
 * sequential ramp; tracks without that measurement get a hollow hub. A track
 * whose disc is not drawn is a dot. Neighbours are never read from positions.
 */
export function AtlasCanvas({
  points,
  descriptor,
  visible,
  domain,
  selected,
  onPick,
  onRegion,
  regionMode,
  onRegionMode,
  viewport,
  onViewport,
  onSize,
}: AtlasCanvasProps) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState<Size>({ width: 0, height: 0 });
  const [hover, setHover] = useState<number>(-1);
  const drag = useRef<{ x: number; y: number; panX: number; panY: number; moved: boolean } | null>(
    null,
  );
  const [region, setRegion] = useState<{ a: Point; b: Point; add: boolean } | null>(null);
  const theme = useThemeKey();

  const fitted = useMemo(() => fit(points, size), [points, size]);
  const screen = useMemo(
    () => points.map((p) => toScreen(p, fitted, viewport, size)),
    [points, fitted, viewport, size],
  );
  // Hit testing only considers points that are drawn.
  const shown = useMemo(
    () => points.flatMap((p, i) => (visible.has(p.trackId) ? [i] : [])),
    [points, visible],
  );
  const shownScreen = useMemo(() => shown.map((i) => screen[i]!), [shown, screen]);
  const shownIds = useMemo(() => shown.map((i) => points[i]!.trackId), [shown, points]);
  const disc = Math.min(LARGEST_DISC, discSize(points.length, size) * viewport.zoom ** 0.5);
  const coloured = descriptor.key !== "uniform" && domain !== null;

  // Pictures for the discs in view, asked for as they come into view.
  const stage = useStage();
  const client = useQueryClient();
  const [loaded, setLoaded] = useState<ReadonlySet<string>>(() => new Set());
  useEffect(() => {
    if (disc < SMALLEST_DISC || size.width === 0) return;
    let gone = false;
    shownScreen.forEach((s, j) => {
      const id = shownIds[j]!;
      const outside =
        s.x < -disc || s.y < -disc || s.x > size.width + disc || s.y > size.height + disc;
      if (outside || loaded.has(id)) return;
      client.ensureQueryData(discQuery(id)).then(
        (field) => {
          stage.put(id, "low", field);
          if (!gone) setLoaded((l) => (l.has(id) ? l : new Set(l).add(id)));
        },
        () => undefined, // It stays a dot.
      );
    });
    return () => {
      gone = true;
    };
  }, [client, stage, shownScreen, shownIds, disc, size, loaded]);

  const placed = useMemo<Placed[]>(() => {
    if (disc < SMALLEST_DISC) return [];
    const all = shown.flatMap((i, j) => {
      const trackId = shownIds[j]!;
      if (!loaded.has(trackId)) return [];
      const picked = selected.has(trackId);
      const quiet = coloured ? 0.3 : selected.size > 0 && !picked ? 0.45 : 1;
      const { x, y } = shownScreen[j]!;
      return [{ trackId, x, y, size: i === hover ? disc * 1.25 : disc, alpha: i === hover ? 1 : quiet, top: picked || i === hover }];
    });
    return all.sort((a, b) => Number(a.top) - Number(b.top));
  }, [shown, shownIds, shownScreen, loaded, disc, coloured, selected, hover]);
  const latest = useRef(placed);
  useLayoutEffect(() => {
    latest.current = placed;
    stage.wake(100);
  }, [placed, stage]);
  useLayoutEffect(() => stage.addGroup(wrapRef.current!, () => latest.current), [stage]);

  const hit = (at: Point) => {
    const j = hitTest(shownScreen, shownIds, at, Math.max(HIT_RADIUS, disc / 2));
    return j >= 0 ? shown[j]! : -1;
  };

  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const observer = new ResizeObserver(([entry]) => {
      if (!entry) return;
      const next = {
        width: Math.floor(entry.contentRect.width),
        height: Math.floor(entry.contentRect.height),
      };
      setSize(next);
      onSize(next);
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [onSize]);

  // Wheel zoom needs a non-passive listener to keep the page from scrolling.
  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const rect = el.getBoundingClientRect();
      const notches = Math.max(-5, Math.min(5, -e.deltaY / 100));
      onViewport(
        zoomAt(
          viewport,
          ZOOM_STEP ** notches,
          { x: e.clientX - rect.left, y: e.clientY - rect.top },
          size,
        ),
      );
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [viewport, onViewport, size]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || size.width === 0 || size.height === 0) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    canvas.width = size.width * dpr;
    canvas.height = size.height * dpr;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, size.width, size.height);

    const neutral = token(canvas, "--sm-point");
    const outline = token(canvas, "--sm-point-outline");
    const accent = token(canvas, "--sm-point-selected");
    const paper = token(canvas, "--sm-paper");
    const muted = token(canvas, "--sm-muted");
    const stops = [0, 1, 2, 3, 4].map((i) => parseHex(token(canvas, `--sm-seq-${i}`)));
    const drawn = new Set(placed.map((p) => p.trackId));

    const circle = (i: number, r: number) => {
      const s = screen[i]!;
      ctx.beginPath();
      ctx.arc(s.x, s.y, r, 0, Math.PI * 2);
    };

    for (const i of shown) {
      const id = points[i]!.trackId;
      const value = coloured ? descriptor.read(points[i]!) : null;
      if (coloured) {
        circle(i, 6);
        ctx.fillStyle = value === null ? paper : css(rampColor(positionIn(value, domain), stops));
        ctx.fill();
        ctx.strokeStyle = outline;
        ctx.lineWidth = 1.5;
        ctx.stroke();
      } else if (!drawn.has(id)) {
        circle(i, 4);
        ctx.fillStyle = neutral;
        ctx.fill();
      }
      const picked = selected.has(id);
      if (picked || i === hover) {
        const r = drawn.has(id) ? (disc * (i === hover ? 1.25 : 1)) / 2 + 5 : 10;
        circle(i, r);
        ctx.strokeStyle = accent;
        ctx.lineWidth = picked ? 3 : 1.5;
        ctx.stroke();
      }
    }

    // Names where there is room; the ones left out are a hover away.
    if (disc >= 34) {
      ctx.font = `600 13px ${getComputedStyle(canvas).fontFamily}`;
      ctx.textAlign = "center";
      ctx.textBaseline = "top";
      ctx.lineJoin = "round";
      const taken: { l: number; r: number; t: number }[] = [];
      const order = [...shown].sort(
        (a, b) => Number(selected.has(points[b]!.trackId)) - Number(selected.has(points[a]!.trackId)),
      );
      for (const i of order) {
        const { title, trackId } = points[i]!;
        const half = ctx.measureText(title).width / 2;
        const { y } = screen[i]!;
        // Beside the edge a name moves inwards rather than being cut.
        const x = Math.max(half + 4, Math.min(size.width - half - 4, screen[i]!.x));
        if (Math.abs(x - screen[i]!.x) > disc) continue;
        const spot = { l: x - half - 4, r: x + half + 4, t: y + disc / 2 + 4 };
        const crowded =
          taken.some((o) => spot.l < o.r && spot.r > o.l && Math.abs(spot.t - o.t) < 16) ||
          shownScreen.some(
            (q) => q.y > y + 1 && Math.abs(q.x - x) < half + disc * 0.4 &&
              Math.abs(q.y - spot.t - 8) < disc * 0.4 + 8,
          );
        if (crowded || spot.t < 0 || spot.t + 16 > size.height) continue;
        taken.push(spot);
        ctx.strokeStyle = paper;
        ctx.lineWidth = 4;
        ctx.strokeText(title, x, spot.t);
        ctx.fillStyle = selected.size > 0 && !selected.has(trackId) ? muted : outline;
        ctx.fillText(title, x, spot.t);
      }
    }
  }, [points, shown, screen, shownScreen, size, descriptor, domain, coloured, selected, hover, theme, placed, disc]);

  const local = (e: PointerEvent) => {
    const rect = e.currentTarget.getBoundingClientRect();
    return { x: e.clientX - rect.left, y: e.clientY - rect.top };
  };

  const hovered = hover >= 0 && !region ? points[hover] : undefined;
  const box = region ? rectFrom(region.a, region.b) : null;
  const hoveredValue = hovered ? descriptor.read(hovered) : null;
  const tip = hover >= 0 ? screen[hover] : undefined;

  return (
    <div
      ref={wrapRef}
      className="sm-atlas-canvas"
      tabIndex={0}
      role="application"
      aria-roledescription="map"
      aria-label="Sonic Atlas map. Arrow keys pan, plus and minus zoom, Home resets the view. Use the track list to reach every track."
      data-mode={regionMode ? "region" : undefined}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        const at = local(e);
        if (regionMode) {
          setHover(-1);
          setRegion({ a: at, b: at, add: e.ctrlKey || e.metaKey || e.shiftKey });
          return;
        }
        drag.current = { ...at, panX: viewport.panX, panY: viewport.panY, moved: false };
      }}
      onPointerMove={(e) => {
        const at = local(e);
        if (region) {
          setRegion({ ...region, b: at });
          return;
        }
        const d = drag.current;
        if (d) {
          const dx = at.x - d.x;
          const dy = at.y - d.y;
          if (d.moved || Math.hypot(dx, dy) > CLICK_SLOP) {
            d.moved = true;
            setHover(-1);
            onViewport({ ...viewport, panX: d.panX + dx, panY: d.panY + dy });
            return;
          }
        }
        setHover(hit(at));
      }}
      onPointerUp={(e) => {
        if (region) {
          const inside = pointsInRect(shownScreen, region.a, local(e)).map((j) => shownIds[j]!);
          setRegion(null);
          onRegion(inside, region.add);
          return;
        }
        const d = drag.current;
        drag.current = null;
        if (!d || d.moved) return;
        const i = hit(local(e));
        onPick(i >= 0 ? points[i]!.trackId : null, e.ctrlKey || e.metaKey);
      }}
      onPointerCancel={() => {
        drag.current = null;
        setRegion(null);
      }}
      onPointerLeave={() => {
        if (!drag.current) setHover(-1);
      }}
      onKeyDown={(e) => {
        const centre = { x: size.width / 2, y: size.height / 2 };
        const pan = (dx: number, dy: number) =>
          onViewport({ ...viewport, panX: viewport.panX + dx, panY: viewport.panY + dy });
        const actions: Record<string, () => void> = {
          ArrowLeft: () => pan(PAN_STEP, 0),
          ArrowRight: () => pan(-PAN_STEP, 0),
          ArrowUp: () => pan(0, PAN_STEP),
          ArrowDown: () => pan(0, -PAN_STEP),
          "+": () => onViewport(zoomAt(viewport, ZOOM_STEP ** 3, centre, size)),
          "=": () => onViewport(zoomAt(viewport, ZOOM_STEP ** 3, centre, size)),
          "-": () => onViewport(zoomAt(viewport, ZOOM_STEP ** -3, centre, size)),
          Home: () => onViewport(RESET),
          Escape: () => {
            if (region) setRegion(null);
            else if (regionMode) onRegionMode(false);
            else onPick(null, false);
          },
        };
        const action = actions[e.key];
        if (!action) return;
        e.preventDefault();
        action();
      }}
    >
      <canvas ref={canvasRef} aria-hidden="true" />
      {box && (
        <div
          className="sm-atlas-region"
          style={{
            left: box.left,
            top: box.top,
            width: box.right - box.left,
            height: box.bottom - box.top,
          }}
          aria-hidden="true"
        />
      )}
      {hovered && tip && (
        <div
          className="sm-atlas-tip"
          data-side={tip.x > size.width / 2 ? "left" : "right"}
          style={{ left: tip.x + (tip.x > size.width / 2 ? -1 : 1) * (disc * 0.6), top: tip.y }}
          aria-hidden="true"
        >
          <span className="sm-atlas-tip-title">{hovered.title}</span>
          {hovered.artist && <span className="sm-atlas-tip-artist">{hovered.artist}</span>}
          {descriptor.key !== "uniform" && (
            <span className="sm-atlas-tip-value">
              {hoveredValue === null ? "not measured" : descriptor.format(hoveredValue)}
            </span>
          )}
        </div>
      )}
    </div>
  );
}
