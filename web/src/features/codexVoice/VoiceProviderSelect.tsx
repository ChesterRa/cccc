import { useTranslation } from "react-i18next";
import { SelectMenu } from "../../components/ui/select-menu";
import type { VoiceProvider } from "../../services/api/codexVoice";
import { codexVoiceErrorText } from "./codexVoiceControllerText";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";

const PROVIDERS: VoiceProvider[] = ["codex", "grok"];

export function VoiceProviderSelect({
  controller,
  className,
}: {
  controller: CodexVoiceSessionController;
  className?: string;
}) {
  const { t } = useTranslation("modals");
  const value = controller.call?.provider || controller.preferences?.provider || "codex";
  // Mocked controllers in tests may omit the list.
  const unavailable = (provider: VoiceProvider) =>
    controller.providers?.find((entry) => entry.id === provider)?.unavailable_reason || "";
  // A provider the host cannot use is not offered; a saved choice of it stays visible as the
  // placeholder, and the note says why, until the user picks another one.
  const blocked = PROVIDERS.filter((provider) => unavailable(provider));
  return (
    <SelectMenu
      ariaLabel={t("codexVoiceProviderLabel")}
      className={className}
      contentClassName="min-w-52"
      align="start"
      value={value}
      disabled={controller.isEngaged}
      options={PROVIDERS.filter((provider) => !unavailable(provider)).map((provider) => ({
        value: provider,
        label: t(`codexVoiceProviders.${provider}`),
      }))}
      placeholder={
        unavailable(value)
          ? t("codexVoiceProviderUnavailable", { provider: t(`codexVoiceProviders.${value}`) })
          : undefined
      }
      note={
        blocked.length > 0
          ? blocked.map((provider) => codexVoiceErrorText(t, unavailable(provider))).join(" ")
          : undefined
      }
      onChange={(provider) => {
        if (provider !== "codex" && provider !== "grok") return;
        controller.updatePreferences({ provider });
        controller.clearError();
      }}
    />
  );
}
