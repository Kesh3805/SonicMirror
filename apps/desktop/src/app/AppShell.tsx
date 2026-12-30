import { useQuery } from "@tanstack/react-query";
import { ArrowLeftRight, Library, Orbit, PanelsTopLeft, Settings } from "lucide-react";
import { Fragment, useEffect } from "react";
import { Link, NavLink, Outlet, useLocation } from "react-router";
import { collectionKeys } from "../features/collections/names";
import { remaining, useLibraryActivity, useLibrarySync } from "../features/library/activity";
import { LIBRARY_VIEWS } from "../features/library/views";
import { PlaybackStrip } from "../features/playback/PlaybackStrip";
import { ipc } from "../ipc/client";
import { formatCount } from "../lib/format";
import "./shell.css";

const SECTIONS: Record<string, string> = {
  overview: "Overview",
  library: "Library",
  tracks: "Library",
  atlas: "Atlas",
  compare: "Compare",
  settings: "Settings",
};

/** The signature mark: a short tick standing on a baseline. */
function Mark() {
  return (
    <svg className="sm-mark" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
      <path d="M3.5 2v8.5M1 10.5h10" stroke="currentColor" strokeWidth="1" fill="none" />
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

/** Rail foot: the real local track count, omitted until it is known. */
function LibraryStatus() {
  const tracks = useQuery({ queryKey: ["tracks"], queryFn: ipc.listTracks });
  const count = tracks.data?.length;
  const activity = useLibraryActivity();
  const left = remaining(activity);
  return (
    <div className="sm-rail-foot sm-kicker-data">
      <span>LOCAL · this device</span>
      {count !== undefined && (
        <span>
          {formatCount(count)} {count === 1 ? "track" : "tracks"}
        </span>
      )}
      {left > 0 && (
        <span>
          {formatCount(left)} {activity.paused ? "paused" : "to analyze"}
        </span>
      )}
    </div>
  );
}

/** Shell grid: 44px top bar / content / 56px player; 224px rail + workspace. */
export function AppShell() {
  useLibrarySync();
  const { pathname } = useLocation();
  const inLibrary = pathname.startsWith("/library");
  const crumbs = useBreadcrumb(pathname);
  const current = crumbs.at(-1)?.label;

  useEffect(() => {
    document.title = current ? `${current} · SonicMirror` : "SonicMirror";
  }, [current]);

  return (
    <div className="sm-shell">
      <a className="sm-skip" href="#main">
        Skip to content
      </a>
      <header className="sm-topbar">
        <span className="sm-brand">
          <Mark />
          <span className="sm-brand-text">SonicMirror</span>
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
      </header>

      <div className="sm-middle">
        <nav className="sm-rail" aria-label="Primary">
          <NavLink className="sm-nav-link" to="/overview">
            <PanelsTopLeft size={16} aria-hidden="true" />
            <span className="sm-nav-label">Overview</span>
          </NavLink>
          <NavLink
            className={inLibrary ? "sm-nav-link sm-nav-ancestor" : "sm-nav-link"}
            to="/library"
            end
          >
            <Library size={16} aria-hidden="true" />
            <span className="sm-nav-label">Library</span>
          </NavLink>
          {inLibrary &&
            LIBRARY_VIEWS.map((view) => (
              <NavLink key={view.to} className="sm-nav-link sm-nav-sub" to={view.to}>
                {view.label}
              </NavLink>
            ))}
          <NavLink className="sm-nav-link" to="/atlas">
            <Orbit size={16} aria-hidden="true" />
            <span className="sm-nav-label">Atlas</span>
          </NavLink>
          <NavLink className="sm-nav-link" to="/compare">
            <ArrowLeftRight size={16} aria-hidden="true" />
            <span className="sm-nav-label">Compare</span>
          </NavLink>

          <span className="sm-rail-spacer" />

          <NavLink className="sm-nav-link" to="/settings">
            <Settings size={16} aria-hidden="true" />
            <span className="sm-nav-label">Settings</span>
          </NavLink>
          <LibraryStatus />
        </nav>

        <main className="sm-main" id="main" tabIndex={-1}>
          <Outlet />
        </main>
      </div>

      <PlaybackStrip />
    </div>
  );
}
