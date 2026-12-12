import { useTranslation } from "react-i18next";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import type { ChetConversation } from "./useChetConversation";

/**
 * Restarts Chet after the user agrees, and again before discarding work Chet has in hand. A
 * restart may open a new conversation when the saved settings name another Runtime.
 */
export function useChetRestart(
  controller: Pick<CodexVoiceSessionController, "analyst">,
  chet: Pick<ChetConversation, "restartChet">,
) {
  const { t } = useTranslation("modals");
  return () => {
    if (!window.confirm(t("chet.restartConfirm"))) return;
    const discardConfirmation = t("codexVoiceAnalystSettingsDiscardConfirm");
    const busy = controller.analyst?.phase === "working";
    if (busy && !window.confirm(discardConfirmation)) return;
    void chet.restartChet(busy, () => window.confirm(discardConfirmation));
  };
}
