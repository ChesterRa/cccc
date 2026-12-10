import { useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  SettingsCard,
  SettingsNotice,
  SettingsPage,
  SettingsRow,
  SettingsSwitch,
} from "./SettingsKit";
import { CodexVoiceAnalystSettingsFields } from "../../../features/codexVoice/CodexVoiceAnalystSettings";
import type { useCodexVoiceAnalystSettings } from "../../../features/codexVoice/useCodexVoiceAnalystSettings";
import type { CodexVoiceSessionController } from "../../../features/codexVoice/useCodexVoiceSessionController";
import { useUnattendedStore } from "../../../stores/useUnattendedStore";

/**
 * Chet, the global assistant: its runtime and unattended mode. Realtime calls can talk to Chet
 * or to any listed member; their service, speaking voice and announcements are in Voice.
 */
export function ChetSettingsTab({
  form,
  controller,
  isActive,
  onBeforeLeaveChange,
}: {
  form: ReturnType<typeof useCodexVoiceAnalystSettings>;
  controller: CodexVoiceSessionController;
  isActive: boolean;
  onBeforeLeaveChange: (guard: () => boolean) => void;
}) {
  const { t } = useTranslation(["settings", "modals"]);
  const unattendedLabelId = useId();
  const unattended = useUnattendedStore((state) => state.unattended);
  const unattendedSaving = useUnattendedStore((state) => state.saving);
  const unattendedError = useUnattendedStore((state) => state.error);
  const refreshUnattended = useUnattendedStore((state) => state.refresh);
  const setUnattended = useUnattendedStore((state) => state.setEnabled);
  const [profileEditing, setProfileEditing] = useState(false);
  const [leaveError, setLeaveError] = useState("");
  useEffect(() => {
    if (isActive) void refreshUnattended();
  }, [isActive, refreshUnattended]);
  // The draft lives with the app shell, so leaving loses nothing and asks nothing; only a save
  // or Profile edit in progress holds the page.
  const beforeLeave = useCallback(() => {
    if (form.saving || form.profileSaving || profileEditing) {
      setLeaveError(t("voiceSettings.waitForSave"));
      return false;
    }
    setLeaveError("");
    return true;
  }, [form.saving, form.profileSaving, profileEditing, t]);
  useEffect(() => {
    onBeforeLeaveChange(beforeLeave);
    return () => onBeforeLeaveChange(() => true);
  }, [onBeforeLeaveChange, beforeLeave]);

  return (
    <div data-chet-settings>
      <SettingsPage title="Chet" description={t("chetSettings.description")}>
        {leaveError ? <SettingsNotice tone="warning">{leaveError}</SettingsNotice> : null}
        {/* The runtime form brings its own heading. */}
        <CodexVoiceAnalystSettingsFields
          form={form}
          controller={controller}
          onProfileEditingChange={setProfileEditing}
        />
        <SettingsCard>
          <SettingsRow
            label={t("modals:chet.unattended")}
            labelId={unattendedLabelId}
            help={
              unattendedError
                ? t("modals:chet.unattendedFailed", { error: unattendedError })
                : t("modals:chet.unattendedHint")
            }
          >
            <SettingsSwitch
              checked={Boolean(unattended?.enabled)}
              labelledBy={unattendedLabelId}
              disabled={!unattended}
              busy={unattendedSaving}
              onChange={(checked) => void setUnattended(checked)}
            />
          </SettingsRow>
        </SettingsCard>
      </SettingsPage>
    </div>
  );
}
