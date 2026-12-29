import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { StructuredRuntimeSettingsFields } from "../../components/modals/StructuredRuntimeSettingsFields";
import { SettingsSaveBar } from "../../components/modals/settings/SettingsKit";
import { Button } from "../../components/ui/button";
import { setsCodexLimits } from "../../utils/commandLimit";
import { VoiceRuntimeProfileActions } from "../voice/VoiceRuntimeProfileActions";
import { useCodexVoiceAnalystSettings } from "./useCodexVoiceAnalystSettings";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";

export function CodexVoiceAnalystSettings({
  active,
  controller,
}: {
  active: boolean;
  controller: CodexVoiceSessionController;
}) {
  const form = useCodexVoiceAnalystSettings(active, controller);
  return <CodexVoiceAnalystSettingsFields form={form} controller={controller} />;
}

export function CodexVoiceAnalystSettingsFields({
  controller,
  form,
  onProfileEditingChange,
}: {
  form: ReturnType<typeof useCodexVoiceAnalystSettings>;
  controller: CodexVoiceSessionController;
  onProfileEditingChange?: (editing: boolean) => void;
}) {
  const { t } = useTranslation("modals");
  const launched = form.mode === "profile" ? form.selectedProfile : form.settings;
  // A refused save explains itself under the fields; bring it above the sticky save bar.
  const errorRef = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    if (form.error) errorRef.current?.scrollIntoView?.({ block: "nearest" });
  }, [form.error]);

  return (
    <section
      className="min-w-0 space-y-5"
      aria-busy={form.loading || form.saving || form.profileSaving}
    >
      <StructuredRuntimeSettingsFields
        form={form}
        role="chet"
        runtimeHint={t("codexVoiceAnalystRuntimeHint")}
        commandHint={t("codexVoiceAnalystCommandHint")}
        commandNote={
          launched?.runtime === "codex" && setsCodexLimits(launched.command)
            ? t("codexVoiceAnalystCodexLimits")
            : null
        }
      />

      <div className="min-w-0 border-t border-[var(--glass-border-subtle)] pt-4 text-xs leading-5 break-words">
        {form.hasChanges ? (
          <p className="mb-1 font-medium text-[var(--color-text-primary)]">
            {t("codexVoiceUnsavedChanges")}
          </p>
        ) : null}
        {form.error ? (
          <p ref={errorRef} className="scroll-mb-20 whitespace-pre-line text-rose-500" role="alert">
            {form.error}
          </p>
        ) : form.callActive ? (
          <p className="text-amber-700 dark:text-amber-300">
            {t("codexVoiceAnalystSettingsCallActive")}
          </p>
        ) : form.analystBusy ? (
          <p className="text-amber-700 dark:text-amber-300">
            {t("codexVoiceAnalystSettingsWorkActive")}
          </p>
        ) : form.saved ? (
          <p className="text-emerald-600 dark:text-emerald-400" role="status">
            {form.saved}
          </p>
        ) : (
          <p className="text-[var(--color-text-muted)]">
            {t("codexVoiceAnalystSettingsApplyHint")}
          </p>
        )}
      </div>
      {/* A direct child of the whole form, so it stays in view however long the form is. */}
      <SettingsSaveBar
        label={
          controller.analyst
            ? t("codexVoiceAnalystSettingsApplyRestart")
            : t("codexVoiceAnalystSettingsSave")
        }
        busy={form.saving}
        disabled={form.saveDisabled}
        onSave={() => void form.save()}
        actions={
          <>
            {form.hasChanges ? (
              <Button
                type="button"
                variant="secondary"
                disabled={form.editingDisabled}
                onClick={form.discard}
              >
                {t("codexVoiceDiscardChanges")}
              </Button>
            ) : null}
            <VoiceRuntimeProfileActions
              form={form}
              name="Chet"
              onEditingChange={onProfileEditingChange}
            />
          </>
        }
      />
    </section>
  );
}
