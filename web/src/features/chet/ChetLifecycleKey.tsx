import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { PlayIcon, StopIcon } from "../../components/Icons";
import { Button } from "../../components/ui/button";
import { classNames } from "../../utils/classNames";
import { chetLifecycleHeld, type ChetLifecycle } from "./chetLifecycle";
import type { ChetConversation } from "./useChetConversation";

type ChetLifecycleView = Pick<
  ChetConversation,
  "lifecycle" | "settledLifecycle" | "lifecycleAction" | "startChet" | "stopChet"
>;

/**
 * Chet's start or stop key, the same keys a member has. It offers finishing a stop wherever it
 * shows; `offerStart` (on by default) adds starting a Chet that is stopped or not started, and
 * `offerStop` stopping a running one. While the lifecycle is held, the last keys stay but cannot
 * be used.
 */
export function ChetLifecycleKey({
  chet,
  offerStart = true,
  offerStop = false,
  className,
}: {
  chet: ChetLifecycleView;
  offerStart?: boolean;
  offerStop?: boolean;
  className?: string;
}) {
  const { t } = useTranslation(["actors", "modals"]);
  const { lifecycle, lifecycleAction } = chet;
  const held = chetLifecycleHeld(lifecycle);
  const shown = held ? chet.settledLifecycle : lifecycle;
  const usable = !held && lifecycleAction === null;
  if (
    offerStart &&
    (lifecycleAction === "start" ||
      (lifecycleAction === null && (shown === "stopped" || shown === "not_started")))
  ) {
    return (
      <Button
        type="button"
        variant="default"
        size="sm"
        data-lcd-primary
        data-chet-start
        className={className}
        disabled={!usable}
        onClick={() => void chet.startChet()}
      >
        <PlayIcon size={16} aria-hidden="true" />
        {lifecycleAction === "start" ? t("actors:launching") : t("actors:launch")}
      </Button>
    );
  }
  if (
    lifecycleAction !== "stop" &&
    shown !== "stop_pending" &&
    !(offerStop && shown === "running")
  ) {
    return null;
  }
  return (
    <Button
      type="button"
      variant="outline"
      size="sm"
      data-lcd-key
      data-chet-stop
      className={classNames("max-sm:min-h-11 max-sm:min-w-11", className)}
      disabled={!usable}
      aria-label={t("modals:chet.lifecycle.stop")}
      title={t("modals:chet.lifecycle.stop")}
      onClick={() => void chet.stopChet()}
    >
      <StopIcon size={16} aria-hidden="true" />
      <span className="hidden sm:inline">{t("actors:quit")}</span>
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
