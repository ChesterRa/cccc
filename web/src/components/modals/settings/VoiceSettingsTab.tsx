import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import { SettingsPage } from "./SettingsKit";
import { VoiceAudioSettings } from "../../../features/voice/VoiceAudioSettings";
import { useVoiceAudioDevices } from "../../../features/voice/useVoiceAudioDevices";
import { CodexVoiceSettingsPanel } from "../../../features/codexVoice/CodexVoiceSettingsPanel";
import type { CodexVoiceShellState } from "../../../features/codexVoice/useCodexVoiceShell";
import { VoiceSecretarySettings } from "./VoiceSecretarySettings";
import { useVoiceSecretarySettings } from "./useVoiceSecretarySettings";
import { Button } from "../../ui/button";
import { UnderlineTabs } from "../../ui/underline-tabs";

export function VoiceSettingsTab({
  isActive,
  onBeforeLeaveChange,
  voice,
  section = "secretary",
  onSectionChange,
  audioRequest = 0,
  featureRequest = 0,
  analystRequest = 0,
  initialFocusRef,
}: {
  voice: CodexVoiceShellState;
  section?: "secretary" | "realtime";
  onSectionChange: (section: "secretary" | "realtime") => void;
  isDark: boolean;
  audioRequest?: number;
  featureRequest?: number;
  analystRequest?: number;
  initialFocusRef?: RefObject<HTMLElement | null>;
  isActive: boolean;
  onBeforeLeaveChange: (guard: () => boolean) => void;
}) {
  const { t } = useTranslation("settings");
  const form = useVoiceSecretarySettings(isActive);
  const devices = useVoiceAudioDevices(isActive);
  const featureTabs = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!isActive || !featureRequest || audioRequest || analystRequest) return;
    featureTabs.current?.scrollIntoView({ block: "start" });
    const selected =
      featureTabs.current?.querySelector<HTMLButtonElement>('[aria-selected="true"]');
    if (selected && initialFocusRef) initialFocusRef.current = selected;
    selected?.focus({ preventScroll: true });
  }, [isActive, featureRequest, audioRequest, analystRequest, section, initialFocusRef]);
  const [profileEditing, setProfileEditing] = useState(false);
  const [asrEditing, setAsrEditing] = useState({ dirty: false, busy: false });
  const [modelsBusy, setModelsBusy] = useState(false);
  const [leaveError, setLeaveError] = useState("");
  const updateAsrEditing = useCallback(
    (dirty: boolean, busy: boolean) => setAsrEditing({ dirty, busy }),
    [],
  );
  const beforeLeave = useCallback(() => {
    if (
      form.saving ||
      form.preferencesSaving ||
      form.profileSaving ||
      asrEditing.busy ||
      modelsBusy ||
      voice.analystSettings.saving ||
      voice.analystSettings.profileSaving ||
      profileEditing
    ) {
      setLeaveError(t("voiceSettings.waitForSave"));
      return false;
    }
    return (
      !(form.hasChanges || asrEditing.dirty) || window.confirm(t("voiceSettings.discardChanges"))
    );
  }, [
    form.saving,
    form.preferencesSaving,
    form.profileSaving,
    form.hasChanges,
    asrEditing,
    modelsBusy,
    voice.analystSettings.saving,
    voice.analystSettings.profileSaving,
    profileEditing,
    t,
  ]);
  useEffect(() => {
    onBeforeLeaveChange(beforeLeave);
    return () => onBeforeLeaveChange(() => true);
  }, [onBeforeLeaveChange, beforeLeave]);
  return (
    <div data-voice-settings>
      <SettingsPage
        title={t("voiceSettings.title")}
        description={t("voiceSettings.scopeHint")}
        actions={
          <Button
            variant="secondary"
            size="sm"
            onClick={() => {
              void devices.refresh();
              if (section === "secretary" && !form.editingDisabled) void form.load();
            }}
          >
            {t("voiceSettings.refresh")}
          </Button>
        }
      >
        <VoiceAudioSettings
          active={isActive}
          devices={devices}
          focusRequest={audioRequest}
          initialFocusRef={initialFocusRef}
        />
        <div ref={featureTabs}>
          <UnderlineTabs
            ariaLabel={t("voiceSettings.title")}
            idBase="voice-settings"
            tabs={(["secretary", "realtime"] as const).map((part) => ({
              id: part,
              label: t(`voiceSettings.${part}`),
              panelId: `voice-settings-${part}-panel`,
            }))}
            activeId={section}
            onChange={(id) => onSectionChange(id as "secretary" | "realtime")}
          />
        </div>
        <VoiceSecretarySettings
          active={isActive && section === "secretary"}
          visible={section === "secretary"}
          form={form}
          leaveError={leaveError}
          onProfileEditingChange={setProfileEditing}
          onAsrEditingChange={updateAsrEditing}
          onModelsBusyChange={setModelsBusy}
        />
        <section
          id="voice-settings-realtime-panel"
          role="tabpanel"
          hidden={section !== "realtime"}
          aria-labelledby="voice-settings-tab-realtime"
        >
          <p className="mb-3 text-xs leading-5 text-[var(--color-text-muted)]">
            {t("voiceSettings.realtimeHint")}
          </p>
          <CodexVoiceSettingsPanel
            active={isActive && section === "realtime"}
            analystRequest={analystRequest}
            initialFocusRef={initialFocusRef}
            controller={voice.controller}
            analystSettings={voice.analystSettings}
            onAnalystSettingsActive={voice.setAnalystSettingsActive}
            onProfileEditingChange={setProfileEditing}
          />
        </section>
      </SettingsPage>
    </div>
  );
}
