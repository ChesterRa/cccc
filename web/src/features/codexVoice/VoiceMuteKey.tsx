import { useTranslation } from "react-i18next";
import { MicrophoneIcon, MicrophoneOffIcon } from "../../components/Icons";
import { framedTouchIconKey } from "../../components/ui/toolbarKey";
import { classNames } from "../../utils/classNames";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";

/**
 * The call's microphone key beside its end key, in the call panel, on the sidebar card, the
 * collapsed sidebar and the phone's call bar. Only the page holding the call's microphone shows
 * it. Muted, the key turns amber: a muted microphone is the usual reason the voice does not answer.
 */
export function VoiceMuteKey({
  controller,
  big = false,
}: {
  controller: CodexVoiceSessionController;
  big?: boolean;
}) {
  const { t } = useTranslation("modals");
  if (!controller.isEngaged || !controller.owned) return null;
  const muted = controller.microphoneMuted;
  const label = muted ? t("codexVoiceUnmute") : t("codexVoiceMute");
  const Icon = muted ? MicrophoneOffIcon : MicrophoneIcon;
  return (
    <button
      type="button"
      onClick={controller.toggleMicrophone}
      disabled={controller.isStarting || controller.phase === "stopping"}
      aria-label={label}
      aria-pressed={muted}
      title={label}
      data-voice-mute={muted ? "muted" : "live"}
      className={classNames(
        "flex flex-none items-center justify-center border outline-none transition-colors focus-visible:ring-2 focus-visible:ring-[var(--color-accent-primary)] disabled:opacity-50",
        muted
          ? "border-amber-600 bg-amber-600/10 text-amber-800 dark:border-amber-400 dark:text-amber-300"
          : "border-[var(--color-border-secondary)] text-[var(--color-text-primary)] hover:bg-[var(--glass-tab-bg-hover)]",
        big ? "h-11 w-11" : classNames("h-8 w-8", framedTouchIconKey),
      )}
    >
      <Icon size={big ? 16 : 14} aria-hidden="true" />
    </button>
  );
}
