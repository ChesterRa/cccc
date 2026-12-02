import { useTranslation } from "react-i18next";
import { modeChoiceProps } from "../../components/modals/modeChoice";
import type { RuntimeCategory } from "./runtimeCategory";

export function RuntimeCategoryPicker({
  value,
  current,
  canSwitch,
  choices = ["managed", "native", "web"],
  disabled,
  disabledReasons,
  onChange,
}: {
  value: RuntimeCategory;
  current: RuntimeCategory;
  canSwitch: boolean;
  choices?: readonly RuntimeCategory[];
  disabled?: boolean;
  disabledReasons?: Partial<Record<RuntimeCategory, string | undefined>>;
  onChange: (value: RuntimeCategory) => void;
}) {
  const { t } = useTranslation("actors");
  const unavailable = (choice: RuntimeCategory) =>
    !canSwitch && choice !== current && (choice === "native" || current === "native");
  return (
    <div data-actor-choice-panel>
      <div className="mb-2 text-xs font-medium text-[var(--color-text-muted)]">
        {t("runtimeSwitch.category")}
      </div>
      <div
        className={`grid gap-1.5 ${choices.length === 2 ? "grid-cols-2" : "grid-cols-3"}`}
        data-actor-choice-row
        role="group"
        aria-label={t("runtimeSwitch.category")}
      >
        {choices.map((choice) => {
          const reason = disabledReasons?.[choice];
          return (
            <button
              key={choice}
              type="button"
              {...modeChoiceProps(value === choice)}
              data-runtime-category={choice}
              disabled={disabled || unavailable(choice) || Boolean(reason)}
              title={reason || (unavailable(choice) ? t("runtimeSwitch.notAdmin") : undefined)}
              onClick={() => onChange(choice)}
            >
              <span>{t(`runtimeSwitch.${choice}`)}</span>
            </button>
          );
        })}
      </div>
      {!canSwitch ? (
        <p className="mt-2 text-xs text-[var(--color-text-muted)]">{t("runtimeSwitch.notAdmin")}</p>
      ) : null}
    </div>
  );
}
