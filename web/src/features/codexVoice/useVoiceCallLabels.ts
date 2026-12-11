import { useTranslation } from "react-i18next";
import { codexVoiceCallStatus } from "./codexVoiceControllerText";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";
import { voiceCallState } from "./voiceCallView";
import { voiceTargetLabel } from "./voiceTargetText";

/** The words every voice entry shares: its state, how to open the call, and how to end it. */
export function useVoiceCallLabels(controller: CodexVoiceSessionController) {
  const { t } = useTranslation(["chat", "modals"]);
  const state = voiceCallState(controller);
  const phaseLabel = t(`modals:${codexVoiceCallStatus(controller).labelKey}`);
  const targetLabel = voiceTargetLabel(t, controller.target);
  const stateLabel =
    state === "elsewhere"
      ? t("modals:codexVoiceActiveElsewhere")
      : state === "attention"
        ? t("modals:codexVoicePhase.failed")
        : state === "switching" && controller.switching
          ? t("chat:voiceTarget.switching", {
              target: voiceTargetLabel(t, controller.switching.target),
            })
          : phaseLabel;
  const openLabel = controller.isEngaged
    ? t("chat:voiceCall.cardLabel", { target: targetLabel, state: stateLabel })
    : state === "failed"
      ? t("chat:voiceCall.failedLabel")
      : t("chat:voiceCall.entry");
  return {
    state,
    phaseLabel,
    stateLabel,
    targetLabel,
    openLabel,
    entryLabel: t("chat:voiceCall.entry"),
    /** The sidebar key's own word; its tooltip and accessible name keep `entryLabel`. */
    entryShortLabel: t("chat:voiceCall.entryShort"),
    stopLabel: t("chat:voiceCall.endCall"),
  };
}
