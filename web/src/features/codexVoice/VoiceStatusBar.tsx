import { StopIcon } from "../../components/Icons";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";
import { useVoiceCallLabels } from "./useVoiceCallLabels";
import { VoiceCallMark } from "./voiceCallMark";
import { VoiceMuteKey } from "./VoiceMuteKey";
import { voiceTargetParts } from "./voiceCallView";

/**
 * The phone's call bar under the header: who the call is with and the Group, the microphone key
 * and an end key.
 * The bar itself does nothing; the voice key beside the menu opens the call panel.
 */
export function VoiceStatusBar({ controller }: { controller: CodexVoiceSessionController }) {
  const { state, stateLabel, stopLabel, entryLabel } = useVoiceCallLabels(controller);
  const { name, group } = voiceTargetParts(controller.target);
  return (
    <div
      className="flex h-12 items-center gap-2 border-b border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] pl-3 pr-1"
      title={[entryLabel, stateLabel].filter(Boolean).join(" · ")}
      data-voice-status-bar={state}
    >
      <VoiceCallMark state={state} silent={controller.playbackBlocked} />
      <span className="min-w-0 max-w-[55%] flex-none truncate text-sm font-semibold text-[var(--color-text-primary)]">
        {name}
      </span>
      <span className="min-w-0 flex-1 truncate text-sm text-[var(--color-text-muted)]">
        {group ? `· ${group}` : ""}
      </span>
      <VoiceMuteKey controller={controller} big />
      <button
        type="button"
        onClick={() => void controller.disconnect()}
        disabled={controller.phase === "stopping"}
        aria-label={stopLabel}
        title={stopLabel}
        data-voice-end-call
        className="flex h-11 w-11 flex-none items-center justify-center border border-rose-600 text-rose-600 outline-none transition-colors hover:bg-rose-600/10 focus-visible:ring-2 focus-visible:ring-[var(--color-accent-primary)] disabled:opacity-50 dark:border-rose-400 dark:text-rose-400"
      >
        <StopIcon size={16} aria-hidden="true" />
      </button>
      <span className="sr-only" aria-live="polite" aria-atomic="true">
        {stateLabel}
      </span>
    </div>
  );
}
