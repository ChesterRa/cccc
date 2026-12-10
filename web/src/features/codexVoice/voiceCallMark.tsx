import { AlertIcon, VoiceWaveformIcon, WindowViewIcon } from "../../components/Icons";
import type { VoiceCallState } from "./voiceCallView";

/**
 * The call's state as one mark, shared by the sidebar card and the phone's status bar: a filled
 * green waveform while the call is live, a muted waveform while it connects or stops, another
 * tab's icon for a call held elsewhere, and an alert when it failed.
 */
export function VoiceCallMark({
  state,
  size = 16,
  silent = false,
}: {
  state: VoiceCallState;
  size?: number;
  /** Playback is blocked: the voice may be speaking, but nothing is heard, so nothing moves. */
  silent?: boolean;
}) {
  if (state === "failed" || state === "attention")
    return (
      <AlertIcon
        size={size}
        className="flex-none text-amber-700 dark:text-amber-300"
        aria-hidden="true"
      />
    );
  if (state === "elsewhere")
    return (
      <WindowViewIcon
        size={size}
        className="flex-none text-[var(--color-text-muted)]"
        aria-hidden="true"
      />
    );
  if (state === "listening" || state === "speaking" || state === "switching")
    return (
      <span
        aria-hidden="true"
        data-voice-call-mark={state}
        data-status-motion={state === "speaking" && !silent ? "working" : undefined}
        className={
          state === "switching"
            ? "flex h-5 w-5 flex-none items-center justify-center border border-dashed border-amber-600 text-amber-700 dark:border-amber-400 dark:text-amber-300"
            : "flex h-5 w-5 flex-none items-center justify-center bg-emerald-700 text-white dark:bg-emerald-500"
        }
      >
        <VoiceWaveformIcon size={13} />
      </span>
    );
  return (
    <VoiceWaveformIcon
      size={size}
      className={state === "idle" ? "flex-none" : "flex-none text-[var(--color-text-muted)]"}
      aria-hidden="true"
    />
  );
}

/**
 * The small green waveform on the member a call talks to and on its Group's row, so the
 * sidebar and the member bar agree with the call card about who is on the call.
 */
export function VoiceCallTargetBadge({
  label,
  small = false,
  className,
}: {
  label: string;
  /** The member tile's corner size, matching its mail and queue marks. */
  small?: boolean;
  /** Placement only. */
  className?: string;
}) {
  return (
    <span
      role="img"
      aria-label={label}
      title={label}
      data-voice-call-target
      className={[
        "flex flex-none items-center justify-center bg-emerald-700 text-white dark:bg-emerald-500",
        small ? "h-3 w-3" : "h-4 w-4",
        className,
      ]
        .filter(Boolean)
        .join(" ")}
    >
      <VoiceWaveformIcon size={small ? 9 : 11} aria-hidden="true" />
    </span>
  );
}
