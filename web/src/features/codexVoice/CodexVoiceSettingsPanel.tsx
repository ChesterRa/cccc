import { useEffect, useRef, useState, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import { CodexVoiceAnalystSettingsFields } from "./CodexVoiceAnalystSettings";
import { CodexVoiceAudioSettings } from "./CodexVoiceAudioSettings";
import { CodexVoicePreferenceFields } from "./CodexVoicePreferenceFields";
import { useVoicePreferences } from "./useVoicePreferences";
import { UnderlineTabs } from "../../components/ui/underline-tabs";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";

type SettingsSection = "audio" | "notifications" | "analyst";
type Props = {
  active: boolean;
  analystRequest?: number;
  initialFocusRef?: RefObject<HTMLElement | null>;
  controller: CodexVoiceSessionController;
  analystSettings: import("./useCodexVoiceShell").CodexVoiceShellState["analystSettings"];
  onAnalystSettingsActive: (active: boolean) => void;
  onProfileEditingChange?: (editing: boolean) => void;
};
const SETTINGS_SECTIONS: SettingsSection[] = ["audio", "notifications", "analyst"];

// The shared editor uses the existing call controller. Analyst drafts live
// above the settings surface and survive closing or changing settings tabs.
export function CodexVoiceSettingsPanel({
  active,
  analystRequest = 0,
  initialFocusRef,
  controller,
  analystSettings,
  onAnalystSettingsActive,
  onProfileEditingChange,
}: Props) {
  const { t } = useTranslation("modals");
  const [section, setSection] = useState<SettingsSection>("audio");
  const preferences = useVoicePreferences(active);
  const consumedAnalystRequest = useRef(0);
  useEffect(() => {
    if (!active || !analystRequest || consumedAnalystRequest.current === analystRequest) return;
    consumedAnalystRequest.current = analystRequest;
    setSection("analyst");
    const frame = requestAnimationFrame(() => {
      const tab = document.getElementById("codex-voice-settings-tab-analyst");
      if (tab instanceof HTMLElement && initialFocusRef) initialFocusRef.current = tab;
      tab?.scrollIntoView({ block: "nearest" });
      tab?.focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(frame);
  }, [active, analystRequest, initialFocusRef]);
  useEffect(() => {
    onAnalystSettingsActive(active && section === "analyst");
    return () => onAnalystSettingsActive(false);
  }, [active, section, onAnalystSettingsActive]);
  return (
    <section className="@container/voice-settings min-w-0" data-codex-voice-settings-panel="true">
      <UnderlineTabs
        ariaLabel={t("codexVoiceSettings")}
        idBase="codex-voice-settings"
        tabs={SETTINGS_SECTIONS.map((candidate) => ({
          id: candidate,
          panelId: `codex-voice-settings-${candidate}-panel`,
          label: t(
            candidate === "audio"
              ? "codexVoiceSettingsVoiceAudio"
              : candidate === "notifications"
                ? "voicePreferences.notifications"
                : "chet.runtime",
          ),
        }))}
        activeId={section}
        onChange={(id) => setSection(id as SettingsSection)}
      />
      <div className="min-w-0 pt-5">
        <div
          id="codex-voice-settings-audio-panel"
          role="tabpanel"
          className="min-w-0 space-y-5"
          aria-labelledby="codex-voice-settings-tab-audio"
          hidden={section !== "audio"}
        >
          <CodexVoiceAudioSettings controller={controller} />
          <CodexVoicePreferenceFields preferences={preferences} section="audio" />
        </div>
        <div
          id="codex-voice-settings-notifications-panel"
          role="tabpanel"
          className="min-w-0"
          aria-labelledby="codex-voice-settings-tab-notifications"
          hidden={section !== "notifications"}
        >
          <CodexVoicePreferenceFields preferences={preferences} section="notifications" />
        </div>
        <div
          id="codex-voice-settings-analyst-panel"
          role="tabpanel"
          className="min-w-0"
          aria-labelledby="codex-voice-settings-tab-analyst"
          hidden={section !== "analyst"}
        >
          <CodexVoiceAnalystSettingsFields
            form={analystSettings}
            controller={controller}
            onProfileEditingChange={onProfileEditingChange}
          />
        </div>
      </div>
    </section>
  );
}
