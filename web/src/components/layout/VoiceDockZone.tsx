import { useTranslation } from "react-i18next";
import type { CodexVoiceSessionController } from "../../features/codexVoice/useCodexVoiceSessionController";
import { useVoiceCallLabels } from "../../features/codexVoice/useVoiceCallLabels";
import { VoiceCallMark } from "../../features/codexVoice/voiceCallMark";
import { VoiceMuteKey } from "../../features/codexVoice/VoiceMuteKey";
import { voiceTargetParts, type VoiceCallState } from "../../features/codexVoice/voiceCallView";
import { classNames } from "../../utils/classNames";
import { framedTouchIconKey, framedTouchKeyGap } from "../ui/toolbarKey";
import { StopIcon } from "../Icons";
import { toolRowNarrow } from "./toolRowWidth";

const CARD_BORDER: Record<VoiceCallState, string> = {
  idle: "border-[var(--color-border-secondary)]",
  failed: "border-amber-600 dark:border-amber-400",
  connecting: "border-dashed border-[var(--color-border-secondary)]",
  listening: "border-emerald-700 dark:border-emerald-400",
  speaking: "border-emerald-700 dark:border-emerald-400",
  switching: "border-dashed border-amber-600 dark:border-amber-400",
  elsewhere: "border-dashed border-[var(--color-border-secondary)]",
  attention: "border-amber-600 dark:border-amber-400",
  stopping: "border-[var(--color-border-secondary)]",
};

/**
 * The realtime voice's half of the sidebar's tool row, the one desktop entry to the call. Idle,
 * it is a named key; in a call, a card with who the voice talks to, the Group, the microphone
 * key and an end key.
 * The key or the card opens the call panel; listening and speaking show in the mark, with the
 * words in the tooltip.
 */
export function VoiceDockZone({
  controller,
  variant = "row",
  onOpenPanel,
}: {
  controller: CodexVoiceSessionController;
  variant?: "row" | "collapsed";
  onOpenPanel: () => void;
}) {
  const { t } = useTranslation("chat");
  const { state, phaseLabel, stateLabel, targetLabel, openLabel, entryShortLabel, stopLabel } =
    useVoiceCallLabels(controller);
  const { name, group } = voiceTargetParts(controller.target);
  const engaged = controller.isEngaged;
  const tooltip = engaged ? [targetLabel, stateLabel].join(" · ") : openLabel;
  const endKey = (big: boolean) => (
    <button
      type="button"
      onClick={() => void controller.disconnect()}
      disabled={controller.phase === "stopping"}
      aria-label={stopLabel}
      title={stopLabel}
      data-voice-end-call
      className={classNames(
        "flex flex-none items-center justify-center border border-rose-600 text-rose-600 outline-none transition-colors hover:bg-rose-600/10 focus-visible:ring-2 focus-visible:ring-[var(--color-accent-primary)] disabled:opacity-50 dark:border-rose-400 dark:text-rose-400",
        big ? "h-11 w-11" : classNames("h-8 w-8", framedTouchIconKey),
      )}
    >
      <StopIcon size={big ? 16 : 14} aria-hidden="true" />
    </button>
  );
  // The call's state for screen readers, now that it no longer lives in Chet's console.
  const live = (
    <span className="sr-only" aria-live="polite" aria-atomic="true">
      {engaged ? stateLabel : ""}
    </span>
  );

  if (variant === "collapsed") {
    return (
      <div className="flex flex-col items-center gap-1.5" data-voice-dock-zone={state}>
        <button
          type="button"
          onClick={onOpenPanel}
          aria-label={openLabel}
          title={tooltip}
          data-voice-entry
          className={classNames(
            "flex h-11 w-11 items-center justify-center border outline-none transition-colors hover:bg-[var(--glass-tab-bg-hover)] focus-visible:ring-2 focus-visible:ring-[var(--color-accent-primary)]",
            engaged || state === "failed" ? "border-[1.5px]" : "",
            CARD_BORDER[state],
          )}
        >
          <VoiceCallMark state={state} size={18} silent={controller.playbackBlocked} />
        </button>
        {engaged ? <VoiceMuteKey controller={controller} big /> : null}
        {engaged ? endKey(true) : null}
        {live}
      </div>
    );
  }

  if (!engaged && state !== "failed") {
    return (
      <div className="flex min-w-0" data-voice-dock-zone="idle">
        <button
          type="button"
          onClick={onOpenPanel}
          aria-label={openLabel}
          title={openLabel}
          data-voice-entry
          // Idle, the voice is Chet's peer, not an action attached to it: the other half of the
          // row, with the same type, height and hover, no frame, and the same width rule for its
          // name (toolRowWidth.ts). The frame and colours come with a call, when there is state
          // to show.
          className={classNames(
            "flex h-10 min-w-0 flex-1 items-center justify-center gap-1.5 rounded-xl px-2 text-xs font-semibold text-[var(--color-text-primary)] outline-none transition-colors hover:bg-[var(--glass-tab-bg-hover)] focus-visible:ring-2 focus-visible:ring-[var(--color-accent-primary)]",
            toolRowNarrow.bigIcon,
          )}
        >
          {/* 18px as in the collapsed sidebar's key; a narrow row draws it at 24px. */}
          <VoiceCallMark state="idle" size={18} />
          <span className={classNames("whitespace-nowrap", toolRowNarrow.hide)}>
            {entryShortLabel}
          </span>
        </button>
      </div>
    );
  }

  return (
    <div
      data-voice-dock-zone={state}
      className={classNames(
        // On touch screens the end key's padded touch area must stop short of the sidebar's
        // resize handle, which reaches 8px into the row from the sidebar's edge.
        "flex min-h-11 min-w-0 flex-1 items-center gap-1.5 border-[1.5px] bg-[var(--color-bg-primary)] pl-2 pr-1 pointer-coarse:pr-3",
        framedTouchKeyGap,
        CARD_BORDER[state],
      )}
    >
      <button
        type="button"
        onClick={onOpenPanel}
        aria-label={openLabel}
        title={tooltip}
        data-voice-entry
        className="touch-shrink-key flex min-w-0 flex-1 items-center gap-1.5 self-stretch text-left outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-accent-primary)]"
      >
        {/* Beside the microphone key, a live call needs no mark: the green frame already says
            so, and the space goes to the name. Other states keep theirs. */}
        {controller.owned && (state === "listening" || state === "speaking") ? null : (
          <VoiceCallMark state={state} silent={controller.playbackBlocked} />
        )}
        {state === "failed" ? (
          <span className="min-w-0 leading-tight">
            <span className="block truncate text-xs font-semibold text-[var(--color-text-primary)]">
              {t("voiceCall.failed")}
            </span>
            <span className="block truncate text-[11px] text-amber-700 dark:text-amber-300">
              {t("voiceCall.failedOpen")}
            </span>
          </span>
        ) : (
          <span className="min-w-0 leading-tight">
            <span className="block truncate text-xs font-semibold text-[var(--color-text-primary)]">
              {name}
            </span>
            <span className="block truncate text-[11px] text-[var(--color-text-muted)]">
              {state === "connecting" || state === "stopping" ? phaseLabel : group || stateLabel}
            </span>
          </span>
        )}
      </button>
      {engaged ? <VoiceMuteKey controller={controller} /> : null}
      {engaged ? endKey(false) : null}
      {live}
    </div>
  );
}
