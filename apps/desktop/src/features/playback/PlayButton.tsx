import { Pause, Play } from "lucide-react";
import { isNativeRuntime } from "../../ipc/client";
import { player, usePlayback } from "./playback";
import "./playback.css";

/**
 * Play, or pause, one track. As an icon it names the track for assistive
 * technology; with text it reads "Play" / "Pause"; at the needle it is large.
 */
export function PlayButton({
  trackId,
  title,
  variant = "text",
  unavailable = null,
}: {
  trackId: string;
  title: string;
  variant?: "text" | "icon" | "needle";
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
        {
          icon: "sm-button sm-play-icon",
          needle: "sm-button sm-button-primary sm-play-needle",
          text: "sm-button sm-button-secondary",
        }[variant]
      }
      data-running={running || undefined}
      aria-label={`${label} ${title}`}
      // A loaded track keeps its control, so it can still be paused.
      disabled={!isNativeRuntime() || (Boolean(unavailable) && !loaded)}
      title={unavailable ?? undefined}
      onClick={() => (loaded ? player.toggle() : player.play(trackId))}
    >
      <Icon
        size={variant === "needle" ? 26 : 16}
        fill={variant === "text" ? "none" : "currentColor"}
        aria-hidden="true"
      />
      {variant === "text" && label}
    </button>
  );
}
