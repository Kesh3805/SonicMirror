import { useQuery } from "@tanstack/react-query";
import { ArrowLeftRight, Library, Orbit, PanelsTopLeft, Settings } from "lucide-react";
import { Fragment, useEffect, useLayoutEffect, useRef } from "react";
import { Link, Outlet, useLocation } from "react-router";
import { collectionKeys } from "../features/collections/names";
import { remaining, useLibraryActivity, useLibrarySync } from "../features/library/activity";
import { LIBRARY_VIEWS } from "../features/library/views";
import { PlaybackStrip } from "../features/playback/PlaybackStrip";
import { positionNow, usePlayback } from "../features/playback/playback";
import { ipc } from "../ipc/client";
import { formatCount } from "../lib/format";
import { Disc, DiscStage, OwnStage } from "../visualizations/disc/Disc";
import "./shell.css";

const SECTIONS: Record<string, string> = {
  overview: "Overview",
  library: "Library",
  tracks: "Library",
  atlas: "Atlas",
  compare: "Compare",
  settings: "Settings",
};

/** The mark: a turn of dots growing louder. */
function Mark() {
  return (
    <svg className="sm-mark" width="20" height="20" viewBox="-10 -10 20 20" aria-hidden="true">
      {Array.from({ length: 10 }, (_, i) => {
        const a = (i / 10) * Math.PI * 2;
        return (
          <circle
            key={i}
            cx={Math.sin(a) * 7.4}
            cy={-Math.cos(a) * 7.4}
            r={0.6 + i * 0.19}
            fill="currentColor"
          />
        );
      })}
    </svg>
  );
}

interface Crumb {
  label: string;
  to: string;
}

function useBreadcrumb(pathname: string): Crumb[] {
  const [section = "", child, item] = pathname.split("/").filter(Boolean);
  const isTrack = section === "tracks" && Boolean(child);
  const isCollection = section === "library" && child === "collections" && Boolean(item);
  // Both read the query their page already uses; no extra request.
  const track = useQuery({
    queryKey: ["track", child],
    queryFn: () => ipc.getTrack(child ?? ""),
    enabled: isTrack,
  });
  const collection = useQuery({
    queryKey: collectionKeys.one(item ?? ""),
    queryFn: () => ipc.getCollection(item ?? ""),
    enabled: isCollection,
  });
  const label = SECTIONS[section];
  if (!label) return [];
  const base = { label, to: section === "tracks" ? "/library/tracks" : `/${section}` };
  if (isTrack) return [base, { label: track.data?.title ?? "Track", to: pathname }];
  const view = LIBRARY_VIEWS.find((v) => v.to === `/${section}/${child}`);
  if (!view) return [base];
  if (!isCollection) return [base, view];
  return [base, view, { label: collection.data?.name ?? "Collection", to: pathname }];
}

/** The real local track count, omitted until it is known. */
function LibraryStatus() {
  const tracks = useQuery({ queryKey: ["tracks"], queryFn: ipc.listTracks });
  const count = tracks.data?.length;
  const activity = useLibraryActivity();
  const left = remaining(activity);
  return (
    <p className="sm-local">
      {left > 0 && (
        <span>
          {formatCount(left)} {activity.paused ? "paused" : "to analyze"}
        </span>
      )}
      {count !== undefined && (
        <span>
          {formatCount(count)} {count === 1 ? "track" : "tracks"}
        </span>
      )}
      <span>On this device</span>
    </p>
  );
}

/** The playing track, turning in the dock as it is heard. */
function PlayingDisc() {
  const state = usePlayback();
  const tracks = useQuery({ queryKey: ["tracks"], queryFn: ipc.listTracks });
  const { track } = state;
  const analyzed = tracks.data?.find((t) => t.id === track?.id)?.analysisState === "ready";
  if (!track) return null;
  return (
    <OwnStage>
      <Disc
        key={track.id}
        trackId={track.id}
        analyzed={analyzed}
        look={() => ({
          playedMs: positionNow(),
          turning: true,
          live: state.status === "playing",
        })}
      />
    </OwnStage>
  );
}

const PLACES = [
  { to: "/overview", label: "Overview", Icon: PanelsTopLeft },
  { to: "/library", label: "Library", Icon: Library },
  { to: "/atlas", label: "Atlas", Icon: Orbit },
  { to: "/compare", label: "Compare", Icon: ArrowLeftRight },
  { to: "/settings", label: "Settings", Icon: Settings },
];

/** The shell: the stage behind, one scrolling page, and the dock above. */
export function AppShell() {
  useLibrarySync();
  const { pathname, search } = useLocation();
  const crumbs = useBreadcrumb(pathname);
  const current = crumbs.at(-1)?.label;
  const scroller = useRef<HTMLDivElement>(null);
  const place = crumbs[0]?.label;

  useEffect(() => {
    document.title = current ? `${current} · SonicMirror` : "SonicMirror";
  }, [current]);

  // Every place starts at its top.
  const open = new URLSearchParams(search).get("open");
  useLayoutEffect(() => {
    if (scroller.current) scroller.current.scrollTop = 0;
  }, [pathname, open]);

  return (
    <div className="sm-shell">
      <a className="sm-skip" href="#main">
        Skip to content
      </a>
      <DiscStage />
      <div className="sm-scroll" ref={scroller}>
        <header className="sm-topbar">
          <span className="sm-brand">
            <Mark />
            SonicMirror
          </span>
          <nav className="sm-breadcrumb" aria-label="Breadcrumb">
            {crumbs.map((c, i) => (
              <Fragment key={c.to}>
                {i > 0 && (
                  <span className="sm-breadcrumb-sep" aria-hidden="true">
                    /
                  </span>
                )}
                {i === crumbs.length - 1 ? (
                  <span aria-current="page">{c.label}</span>
                ) : (
                  <Link to={c.to}>{c.label}</Link>
                )}
              </Fragment>
            ))}
          </nav>
          <LibraryStatus />
        </header>

        <main className="sm-main" id="main" tabIndex={-1}>
          <Outlet />
        </main>
      </div>

      <div className="sm-dock">
        <nav className="sm-nav" aria-label="Primary">
          {PLACES.map(({ to, label, Icon }) => (
            <Link
              key={to}
              className="sm-nav-link"
              to={to}
              // Inside a place, but not at its own address: "true", not "page".
              aria-current={pathname === to ? "page" : place === label ? "true" : undefined}
            >
              <Icon className="sm-nav-icon" size={18} aria-hidden="true" />
              <span className="sm-nav-label">{label}</span>
            </Link>
          ))}
        </nav>
        <PlaybackStrip art={<PlayingDisc />} />
      </div>
    </div>
  );
}
