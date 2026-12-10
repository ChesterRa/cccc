import { useTranslation } from "react-i18next";

/**
 * Chet's own readiness: its runtime. The realtime voice's connection and login are the call's
 * business and show in the call panel, so a call problem never reads as Chet being unavailable.
 */
export function ChetReadinessRows({ analystProblem }: { analystProblem: string }) {
  const { t } = useTranslation("modals");
  return (
    <dl className="min-w-0 flex-1 basis-full space-y-1 leading-6 sm:basis-0">
      <div className="relative block min-w-0 sm:flex sm:gap-2">
        <dt className="mr-2 inline font-semibold text-[var(--color-text-primary)] sm:mr-0 sm:block sm:flex-none">
          {t("chet.runtime")}
        </dt>
        <dd
          className={`inline min-w-0 break-words sm:block ${
            analystProblem ? "text-[var(--color-text-primary)]" : "text-[var(--color-text-muted)]"
          }`}
        >
          {analystProblem ? (
            <span
              aria-hidden="true"
              data-status-dot="attention"
              className="mr-2 inline-block h-1.5 w-1.5 align-middle"
            />
          ) : null}
          {analystProblem || t("codexVoiceReadinessOk")}
        </dd>
      </div>
    </dl>
  );
}
