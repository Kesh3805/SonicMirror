import { Pause, Play } from "lucide-react";
import { isNativeRuntime } from "../../ipc/client";
import { player, usePlayback } from "./playback";
import "./playback.css";

/**
 * Play, or pause, one track. As an icon it names the track for assistive
 * technology; with text it reads "Play" / "Pause".
 */
export function PlayButton({
  trackId,
  title,
  variant = "text",
  unavailable = null,
}: {
  trackId: string;
  title: string;
  variant?: "text" | "icon";
  /** Why the file cannot be played, if it cannot. */
  unavailable?: string | null | undefined;
}) {
  const state = usePlayback();
  const loaded = state.track?.id === trackId;
  const running = loaded && (state.status === "playing" || state.status === "loading");
  const Icon = running ? Pause : Play;
  const label = running ? "Pause" : "Play";
  return (
    <button
      type="button"
      className={
        variant === "icon"
          ? "sm-button sm-button-quiet sm-play-icon"
          : "sm-button sm-button-secondary"
      }
      data-running={running || undefined}
      aria-label={`${label} ${title}`}
      // A loaded track keeps its control, so it can still be paused.
      disabled={!isNativeRuntime() || (Boolean(unavailable) && !loaded)}
      title={unavailable ?? undefined}
      onClick={() => (loaded ? player.toggle() : player.play(trackId))}
    >
      <Icon size={variant === "icon" ? 14 : 16} aria-hidden="true" />
      {variant === "text" && label}
    </button>
  );
}
