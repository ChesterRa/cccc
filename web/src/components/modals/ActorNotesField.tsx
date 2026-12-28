import { type ReactNode, type Ref, useId } from "react";
import { useTranslation } from "react-i18next";

import { hasSectionBreak } from "../../utils/helpMarkdown";
import { RolePresetPicker } from "../RolePresetPicker";
import { Textarea } from "../ui/textarea";

interface ActorNotesFieldProps {
  value: string;
  onChange: (value: string) => void;
  /** Blocks typing, for example while the saved notes are still loading. */
  disabled?: boolean;
  /** Blocks filling in a preset; defaults to `disabled`. */
  presetDisabled?: boolean;
  /** Where the dialog puts the focus when it was opened for these notes. */
  focusRef?: Ref<HTMLDivElement>;
  /** Loading or error state shown under the text area. */
  children?: ReactNode;
}

/** The Agent's notes, with built-in presets one choice away in the label row. */
export function ActorNotesField({
  value,
  onChange,
  disabled = false,
  presetDisabled = disabled,
  focusRef,
  children,
}: ActorNotesFieldProps) {
  const { t } = useTranslation("actors");
  const fieldId = useId();
  return (
    <div
      ref={focusRef}
      role="group"
      tabIndex={-1}
      aria-label={t("actorNotes")}
      className="flex min-w-0 flex-1 scroll-mt-4 flex-col gap-2 outline-none"
    >
      <RolePresetPicker
        label={
          <label
            htmlFor={fieldId}
            className="block text-xs font-medium text-[var(--color-text-muted)]"
          >
            {t("actorNotes")}
          </label>
        }
        draftValue={value}
        onChangeDraft={onChange}
        disabled={presetDisabled}
      />
      <p className="text-xs text-[var(--color-text-muted)]">{t("actorNotesScope")}</p>
      <Textarea
        id={fieldId}
        className="min-h-[120px] flex-auto"
        value={value}
        onChange={(event) => onChange(event.target.value)}
        placeholder={t("actorNotesPlaceholder")}
        spellCheck={false}
        disabled={disabled}
      />
      {hasSectionBreak(value) ? (
        <div role="alert" className="text-xs text-rose-600 dark:text-rose-400">
          {t("actorNotesSectionBreak")}
        </div>
      ) : null}
      {children}
    </div>
  );
}
