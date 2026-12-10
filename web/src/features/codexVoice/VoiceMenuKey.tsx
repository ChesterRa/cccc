import { useTranslation } from "react-i18next";
import { AlertIcon, VoiceWaveformIcon } from "../../components/Icons";
import { IconButton } from "../../components/ui/icon-button";
import { classNames } from "../../utils/classNames";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";
import { useVoiceCallLabels } from "./useVoiceCallLabels";

/**
 * The phone's one entry to the realtime voice, beside the menu key on every page. It opens the
 * call panel in any state; during a call it turns green, and the status bar below the header
 * names who the call is with.
 */
export function VoiceMenuKey({
  controller,
  onOpenPanel,
}: {
  controller: CodexVoiceSessionController;
  onOpenPanel: () => void;
}) {
  const { t } = useTranslation("chat");
  const { state, openLabel } = useVoiceCallLabels(controller);
  const needsLook = state === "failed" || state === "attention";
  return (
    <IconButton
      type="button"
      variant="ghost"
      className={classNames(
        "h-[44px] w-[44px] shrink-0 text-[var(--color-text-secondary)] md:hidden",
        controller.isEngaged &&
          state !== "elsewhere" &&
          state !== "attention" &&
          "text-emerald-700 dark:text-emerald-400",
        needsLook && "text-amber-700 dark:text-amber-300",
      )}
      onClick={onOpenPanel}
      label={openLabel || t("voiceCall.entry")}
      data-engaged={controller.isEngaged || undefined}
      data-voice-header-key
    >
      {needsLook ? <AlertIcon size={18} /> : <VoiceWaveformIcon size={18} />}
    </IconButton>
  );
}
