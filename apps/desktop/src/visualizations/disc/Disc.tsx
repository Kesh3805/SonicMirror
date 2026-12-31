import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { SpectrogramView } from "../../ipc/types";
import { StageContext, discQuery, pageStage, useStage } from "./discs";
import { toField } from "./field";
import { type Look, Stage } from "./stage";
import "./disc.css";

/** The canvas that every disc on the pages is drawn on, behind the content. */
export function DiscStage() {
  const ref = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => pageStage.attach(ref.current!), []);
  return <canvas ref={ref} className="sm-stage" aria-hidden="true" />;
}

/** A small stage of its own, for a disc on a surface that covers the page. */
export function OwnStage({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [stage] = useState(() => new Stage());
  useLayoutEffect(() => stage.attach(ref.current!), [stage]);
  return (
    <StageContext value={stage}>
      <span className="sm-own-stage" aria-hidden="true">
        <canvas ref={ref} />
        {children}
      </span>
    </StageContext>
  );
}

interface DiscProps {
  trackId: string;
  /** Measured in full, so there is a spectrogram to draw. */
  analyzed: boolean;
  /** A finer spectrogram the page has already loaded. */
  view?: SpectrogramView | undefined;
  /** Read every frame; must be stable or cheap to replace. */
  look?: () => Look;
  className?: string;
}

const PLAIN: Look = {};

/**
 * A track as a disc, drawn from its own spectrogram. Without an analysis the
 * box keeps a dotted outline: nothing is drawn that was not measured. The
 * picture is decoration here; pages say in words what it stands for.
 */
export function Disc({ trackId, analyzed, view, look, className }: DiscProps) {
  const ref = useRef<HTMLSpanElement>(null);
  const stage = useStage();
  const [near, setNear] = useState(false);
  const field = useQuery({ ...discQuery(trackId), enabled: analyzed && near });
  const fine = useMemo(() => view && toField(view), [view]);

  useEffect(() => {
    const el = ref.current;
    if (!el || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(
      ([entry]) => setNear(entry?.isIntersecting ?? false),
      { rootMargin: "240px" },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (field.data) stage.put(trackId, "low", field.data);
  }, [stage, trackId, field.data, near]);
  useEffect(() => {
    if (fine) stage.put(trackId, "high", fine);
  }, [stage, trackId, fine]);

  const latest = useRef(look);
  useLayoutEffect(() => {
    latest.current = look;
    stage.wake(100);
  });
  const drawn = analyzed && near;
  useLayoutEffect(() => {
    if (!drawn || !ref.current) return;
    return stage.add(ref.current, trackId, () => latest.current?.() ?? PLAIN);
  }, [stage, trackId, drawn]);

  const state = !analyzed ? "none" : field.data || fine ? "ready" : "loading";
  return (
    <span
      ref={ref}
      className={className ? `sm-disc ${className}` : "sm-disc"}
      data-state={state}
      aria-hidden="true"
    />
  );
}
