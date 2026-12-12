import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { PlayIcon } from "../../components/Icons";
import { Button } from "../../components/ui/button";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { chetLifecycleHeld, type ChetLifecycle } from "./chetLifecycle";
import type { ChetConversation } from "./useChetConversation";

type ChetLifecycleView = Pick<
  ChetConversation,
  "lifecycle" | "settledLifecycle" | "lifecycleAction" | "startChet" | "stopChet"
>;

/** Keep the last control disabled during a refresh. The menu or bottom bar supplies running actions. */
export function ChetLifecycleKey({
  chet,
  children,
  size = "sm",
  className,
}: {
  chet: ChetLifecycleView;
  children?: ReactNode;
  size?: "sm" | "default";
  className?: string;
}) {
  const { t } = useTranslation(["actors", "modals"]);
  const { lifecycle, lifecycleAction } = chet;
  const held = chetLifecycleHeld(lifecycle);
  const shown = held ? chet.settledLifecycle : lifecycle;
  const usable = !held && lifecycleAction === null;
  if (
    lifecycleAction === "start" ||
    (lifecycleAction === null && (shown === "stopped" || shown === "not_started"))
  ) {
    return (
      <Button
        type="button"
        variant="default"
        size={size}
        data-lcd-primary
        data-chet-start
        className={className}
        disabled={!usable}
        onClick={() => void chet.startChet()}
      >
        {lifecycleAction !== "start" && <PlayIcon size={16} aria-hidden="true" />}
        {lifecycleAction === "start" ? t("actors:launching") : t("actors:launch")}
      </Button>
    );
  }
  if (lifecycleAction !== "stop" && shown !== "stop_pending") {
    return shown === "running" ? (children ?? null) : null;
  }
  return (
    <Button
      type="button"
      variant="outline"
      size={size}
      data-lcd-key
      data-chet-stop
      className={className}
      disabled={!usable}
      onClick={() => void chet.stopChet()}
    >
      {lifecycleAction === "stop"
        ? t("modals:codexVoicePhase.stopping")
        : t("modals:chet.lifecycle.retryStop")}
    </Button>
  );
}

/** All views cancel the same work. Name the queue and keep this distinct from stopping Chet. */
export function ChetStopWorkButton({
  controller,
  className,
}: {
  controller: CodexVoiceSessionController;
  className?: string;
}) {
  const { t } = useTranslation("actors");
  return (
    <Button
      type="button"
      variant="ghost"
      size="sm"
      data-lcd-key
      className={className}
      onClick={() => void controller.cancelInvestigation()}
    >
      {t("actors:acpControls.cancel")}
    </Button>
  );
}

/** A stop's line: plain once Chet has stopped, a warning while the stop is not confirmed. */
export function ChetLifecycleNote({
  lifecycle,
  className,
  title,
  children,
}: {
  lifecycle: ChetLifecycle;
  className?: string;
  title?: string;
  children: ReactNode;
}) {
  const settled = lifecycle === "stopped";
  return (
    <span
      title={title}
      data-chet-lifecycle-note={lifecycle}
      data-status-tone={settled ? undefined : "warning"}
      className={`${className ?? ""} text-xs ${
        settled ? "text-[var(--color-text-secondary)]" : "text-amber-700 dark:text-amber-300"
      }`}
    >
      {children}
    </span>
  );
}
