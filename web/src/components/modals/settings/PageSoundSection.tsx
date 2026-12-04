import { useTranslation } from "react-i18next";
import { testPageSound, usePageSoundRuntime } from "../../../features/pageSound/controller";
import { pageSoundSupport } from "../../../features/pageSound/support";
import {
  setPageSoundLevel,
  usePageSoundPreference,
  type PageSoundLevel,
} from "../../../stores/pageSound";
import { secondaryButtonClass } from "./types";

const options: ReadonlyArray<{ value: PageSoundLevel; labelKey: string; descriptionKey?: string }> =
  [
    { value: "off", labelKey: "notifications.pageSound.off" },
    {
      value: "all",
      labelKey: "notifications.level.all.label",
      descriptionKey: "notifications.pageSound.allDescription",
    },
    {
      value: "requests_only",
      labelKey: "notifications.level.requestsOnly.label",
      descriptionKey: "notifications.pageSound.requestsOnlyDescription",
    },
  ];

/** Sound alerts: which messages to you play a sound on an open CCCC page of this browser. */
export function PageSoundSection() {
  const { t } = useTranslation("settings");
  const { level, storage } = usePageSoundPreference();
  const { needsTest } = usePageSoundRuntime();
  const support = pageSoundSupport();
  const unavailable = support !== "supported" || !storage;
  const status =
    support === "insecure"
      ? t("notifications.pageSound.insecure")
      : unavailable
        ? t("notifications.pageSound.unsupported")
        : level !== "off" && needsTest
          ? t("notifications.pageSound.needsTest")
          : null;

  return (
    <fieldset className="space-y-2 border-t border-[var(--glass-border-subtle)] pt-4">
      <legend className="text-sm font-medium">{t("notifications.pageSound.label")}</legend>
      <p className="text-xs leading-5 text-[var(--color-text-secondary)]">
        {t("notifications.pageSound.description")}
      </p>
      {options.map((option) => (
        <label
          key={option.value}
          className={`flex items-start gap-2 text-xs leading-5 ${
            unavailable ? "cursor-not-allowed opacity-50" : "cursor-pointer"
          }`}
        >
          <input
            type="radio"
            name="page-sound-level"
            value={option.value}
            checked={level === option.value}
            aria-disabled={unavailable || undefined}
            onChange={() => {
              if (!unavailable) setPageSoundLevel(option.value);
            }}
            className="mt-1 shrink-0"
          />
          <span className="min-w-0">
            <span className="block font-medium text-[var(--color-text-primary)]">
              {t(option.labelKey)}
            </span>
            {option.descriptionKey && (
              <span className="block text-[var(--color-text-muted)]">
                {t(option.descriptionKey)}
              </span>
            )}
          </span>
        </label>
      ))}
      <div className="flex flex-wrap items-center gap-2 pt-1">
        <button
          type="button"
          className={`${secondaryButtonClass()} ${unavailable ? "cursor-not-allowed opacity-50" : ""}`}
          aria-disabled={unavailable || undefined}
          onClick={() => {
            if (!unavailable) testPageSound();
          }}
        >
          {t("notifications.pageSound.test")}
        </button>
      </div>
      {status && (
        <p role="status" className="text-xs leading-5 text-[var(--color-text-primary)]">
          {status}
        </p>
      )}
      <p className="text-xs leading-5 text-[var(--color-text-muted)]">
        {t("notifications.pageSound.limits")}
      </p>
    </fieldset>
  );
}
