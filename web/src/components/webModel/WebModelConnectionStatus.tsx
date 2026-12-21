import { useTranslation } from "react-i18next";
import type { WebModelBrowserSession, WebModelPairing } from "../../services/api";
import { webModelConnectionState } from "./webModelConnectionState";

export function WebModelManagedConnection({ compact = false }: { compact?: boolean }) {
  const { t } = useTranslation("settings");
  return (
    <section
      className={compact ? "min-w-0 space-y-2 p-3 text-sm" : "min-w-0 space-y-2 text-sm"}
      aria-label={t("webModelActor.title")}
    >
      <h3 className="font-semibold">{t("webModelActor.title")}</h3>
      <p role="status" className="text-[var(--color-text-secondary)]">
        {t("webModelActor.adminManaged")}
      </p>
    </section>
  );
}

// An unchecked page can also have ready=false. Only describe explicit inspection results.
function waitingCheck(pairing?: WebModelPairing, session?: WebModelBrowserSession | null) {
  if (
    pairing?.state !== "waiting_to_connect" ||
    pairing.url ||
    !pairing.actor_enabled ||
    !session?.active ||
    session.ready !== false
  )
    return null;
  switch (session.state) {
    case "verification_required":
      return "webModelShared.verification";
    case "sign_in_required":
      return "webModelActor.states.login_required";
    case "inspection_failed":
      return "webModelActor.states.inspection_failed";
    case "page_not_ready":
      return "webModelActor.states.page_not_ready";
    default:
      return null;
  }
}

export function WebModelConnectionStatus({
  pairing,
  session,
}: {
  pairing?: WebModelPairing;
  session?: WebModelBrowserSession | null;
}) {
  const { t, i18n } = useTranslation("settings");
  const { displayState, failed, bound, connecting } = webModelConnectionState(pairing, session);
  const checked = session?.checked_at ? new Date(session.checked_at) : null;
  const time =
    checked && Number.isFinite(checked.getTime()) ? checked.toLocaleString(i18n.language) : "";
  const result = time && waitingCheck(pairing, session);
  return (
    <div
      className="min-w-0 space-y-1 text-sm"
      role="status"
      title={time && !result ? t("webModelActor.checkedAt", { time }) : undefined}
    >
      <span
        className={failed ? "text-amber-700 dark:text-amber-300" : undefined}
        data-status-tone={failed ? "warning" : undefined}
      >
        {result
          ? t("webModelActor.waitingWithCheck", { result: t(result), time })
          : t(`webModelActor.states.${displayState}`, {
              defaultValue: t("webModelActor.states.loading"),
            })}
      </span>
      {failed && pairing?.error_code && (
        <p
          role="alert"
          className="break-words text-amber-700 dark:text-amber-300"
          data-status-tone="warning"
        >
          {t(`webModelActor.errors.${pairing.error_code}`, {
            defaultValue: t("webModelActor.errors.pairing_failed"),
          })}
        </p>
      )}
      {bound && (failed || connecting) && (
        <p className="text-[var(--color-text-secondary)]">{t("webModelActor.bindingRetained")}</p>
      )}
    </div>
  );
}
