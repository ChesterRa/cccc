import { useId } from "react";
import { useTranslation, Trans } from "react-i18next";

import { SegmentedChoice } from "../../ui/segmented-choice";
import { SettingsCard, SettingsPage, SettingsRow, SettingsSaveBar } from "./SettingsKit";

interface MessagingTabProps {
  isDark: boolean;
  busy: boolean;
  /** The choice differs from the saved Group settings. */
  dirty: boolean;
  defaultSendTo: "foreman" | "broadcast";
  setDefaultSendTo: (v: "foreman" | "broadcast") => void;
  onSave: () => void;
}

export function MessagingTab(props: MessagingTabProps) {
  const { busy, dirty, defaultSendTo, setDefaultSendTo, onSave } = props;
  const { t } = useTranslation("settings");
  const labelId = useId();

  return (
    <SettingsPage
      title={t("messaging.title")}
      description={t("messaging.description")}
      footer={
        <SettingsSaveBar
          label={t("messaging.saveMessaging")}
          busy={busy}
          disabled={!dirty}
          onSave={onSave}
        />
      }
    >
      <SettingsCard>
        <SettingsRow
          label={t("messaging.defaultRecipient")}
          help={
            <>
              <Trans
                i18nKey="messaging.defaultRecipientDescription"
                ns="settings"
                components={[<span key="recipient" className="font-mono" />]}
              />{" "}
              {t("messaging.tip")}
            </>
          }
          labelId={labelId}
        >
          <SegmentedChoice<"foreman" | "broadcast">
            kind="value"
            labelledBy={labelId}
            fill={false}
            value={defaultSendTo}
            onChange={setDefaultSendTo}
            options={[
              { value: "foreman", label: t("messaging.foremanOnly") },
              { value: "broadcast", label: t("messaging.broadcastAll") },
            ]}
          />
        </SettingsRow>
      </SettingsCard>
    </SettingsPage>
  );
}
