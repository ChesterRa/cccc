import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { ActorSecretManager } from "./ActorSecretManager";
import type { ActorSecretChanges } from "./actorSecretManagerModel";
import {
  RuntimeCommandControl,
  RuntimeConfigurationModePicker,
  RuntimeProfilePicker,
  OpenCodeManagedModelHint,
} from "./RuntimeProfileControls";
import { SelectCombobox } from "../SelectCombobox";
import { useGroupStore } from "../../stores";
import { groupUndetected } from "./runtimeSelectorModel";
import { inputClass } from "./settings/types";
import { SettingsCard, SettingsNotice, SettingsRow } from "./settings/SettingsKit";
import { isRetiredRuntime, RUNTIME_INFO, type ActorProfile } from "../../types";
import { runtimeSetupHintKey } from "../../utils/runtimeModes";
import { ANTIGRAVITY_ACP_LOGIN } from "../../utils/commandError";
import { CommandWords } from "../CommandWords";
import {
  structuredVoiceRuntimes,
  structuredVoiceRuntimeLabel,
  type StructuredVoiceRole,
} from "../../features/voice/voiceRuntimeOptions";

export type StructuredRuntimeForm = {
  mode: "custom" | "profile";
  settings: { runtime: string; command: string; profile_id: string };
  compatibleProfiles: ActorProfile[];
  profileIdentity: string;
  loading: boolean;
  editingDisabled: boolean;
  changeMode: (mode: "custom" | "profile") => void;
  selectProfile: (identity: string) => void;
  setRuntime: (runtime: string) => void;
  defaultCommand: string;
  useDefaultCommand: boolean;
  setCommand: (command: string) => void;
  setUseDefaultCommand: (useDefault: boolean) => void;
  environmentKeys: string[];
  environmentChanges: ActorSecretChanges;
  environmentRefreshing: boolean;
  settingsLoadFailed: boolean;
  refreshEnvironment: () => Promise<unknown>;
  setEnvironmentChanges: (changes: ActorSecretChanges) => void;
};

export function StructuredRuntimeSettingsFields({
  form,
  role,
  runtimeHint,
  commandHint,
  commandNote,
  allowUnconfigured = false,
  availableRuntimes = structuredVoiceRuntimes,
}: {
  form: StructuredRuntimeForm;
  role: StructuredVoiceRole;
  runtimeHint: string;
  commandHint: string;
  /** What this role does not take from the command, own or from a Profile. */
  commandNote?: string | null;
  allowUnconfigured?: boolean;
  availableRuntimes?: readonly string[];
}) {
  const { t } = useTranslation("modals");
  const { t: tActors } = useTranslation("actors");
  const setupHintKey = runtimeSetupHintKey(form.settings.runtime);
  const runtimes = useGroupStore((state) => state.runtimes);
  const detection = useGroupStore((state) => state.runtimeDetectionStatus);
  const refreshRuntimes = useGroupStore((state) => state.refreshRuntimes);
  // Look again each time the settings open: the reader may have just installed one.
  useEffect(() => {
    void refreshRuntimes();
  }, [refreshRuntimes]);
  // A retired saved value stays visible, cannot be chosen again, and says what to do.
  const retired = isRetiredRuntime(form.settings.runtime);
  const note = commandNote ? (
    <p className="mt-2 text-[10px] leading-4 text-[var(--color-text-muted)]">{commandNote}</p>
  ) : null;
  return (
    <SettingsCard title={tActors("sectionRuntime")} description={runtimeHint}>
      <div className="py-3.5">
        <RuntimeConfigurationModePicker
          value={form.mode}
          disabled={form.editingDisabled}
          onChange={form.changeMode}
        />
      </div>
      {form.mode === "profile" ? (
        <div className="py-3.5">
          <RuntimeProfilePicker
            value={form.profileIdentity}
            profiles={form.compatibleProfiles}
            busy={form.loading}
            disabled={form.editingDisabled}
            emptyHint={t("codexVoiceAnalystCompatibleProfilesEmpty")}
            detailsLabel={t("codexVoiceAnalystProfileDetails")}
            structuredRole={role}
            onChange={form.selectProfile}
          />
          {note}
        </div>
      ) : (
        <>
          <SettingsRow
            label={tActors("runtime")}
            help={t("codexVoiceAnalystSupportedRuntimesHint")}
          >
            <div className="w-full min-w-0">
              <SelectCombobox
                className={inputClass()}
                ariaLabel={tActors("runtime")}
                value={form.settings.runtime}
                disabled={form.editingDisabled}
                onChange={form.setRuntime}
                items={[
                  ...(retired
                    ? [
                        {
                          value: form.settings.runtime,
                          label:
                            RUNTIME_INFO[form.settings.runtime]?.label || form.settings.runtime,
                          description: tActors("runtimeDetection.retiredOption"),
                          disabled: true,
                        },
                      ]
                    : []),
                  ...(allowUnconfigured ? [{ value: "", label: tActors("selectRuntime") }] : []),
                  ...groupUndetected(
                    availableRuntimes.map((runtime) => ({
                      value: runtime,
                      label: structuredVoiceRuntimeLabel(runtime, role),
                    })),
                    runtimes,
                    detection,
                    tActors("runtimeSwitch.notDetected"),
                  ),
                ]}
              />
              {retired ? (
                <SettingsNotice tone="warning" role="status" className="mt-2">
                  {tActors("runtimeDetection.retired")}
                </SettingsNotice>
              ) : null}
              <OpenCodeManagedModelHint runtime={form.settings.runtime} structuredRole={role} />
              {setupHintKey && (
                <p className="mt-2 text-xs leading-5 text-[var(--color-text-muted)]">
                  {tActors(setupHintKey)}
                </p>
              )}
              {form.settings.runtime === "antigravity" && (
                <p className="mt-2 text-xs leading-5 text-[var(--color-text-muted)]">
                  {tActors("antigravityMode.hint")}
                  <br />
                  <code>
                    <CommandWords command={ANTIGRAVITY_ACP_LOGIN} />
                  </code>
                </p>
              )}
            </div>
          </SettingsRow>
          {form.settings.runtime && (
            <div className="py-3.5">
              <RuntimeCommandControl
                runtime={form.settings.runtime}
                command={form.settings.command}
                defaultCommand={form.defaultCommand}
                useDefaultCommand={form.useDefaultCommand}
                disabled={form.editingDisabled}
                description={commandHint}
                onCommandChange={form.setCommand}
                onUseDefaultCommandChange={form.setUseDefaultCommand}
              />
              {note}
            </div>
          )}
        </>
      )}
      {form.mode === "custom" && (
        <details className="py-3.5">
          <summary className="cursor-pointer select-none text-sm font-semibold">
            {tActors("sectionAdvanced")}
          </summary>
          <div className="mt-4">
            <p className="mb-2 text-xs text-[var(--color-text-secondary)]">
              {tActors("secretsSection")}
            </p>
            <ActorSecretManager
              keys={form.environmentKeys}
              masks={{}}
              changes={form.environmentChanges}
              loading={form.environmentRefreshing}
              keysLoadFailed={form.settingsLoadFailed}
              disabled={form.editingDisabled}
              onRefresh={() => void form.refreshEnvironment()}
              onChangesChange={form.setEnvironmentChanges}
            />
          </div>
        </details>
      )}
    </SettingsCard>
  );
}
