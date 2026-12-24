import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Actor, LocalSessionRecovery } from "../../types";
import {
  fetchLocalSessionRecovery,
  refreshLocalSessionRecovery,
} from "../../services/api/localSessions";
import { Button } from "../../components/ui/button";
import { useGroupStore } from "../../stores/useGroupStore";
import { copyTextToClipboard } from "../../utils/copy";

const codexRecoveryHints: Partial<Record<LocalSessionRecovery["recovery"]["state"], string>> = {
  disconnected: "disconnectedCodex",
  host_exited: "hostExitedCodex",
  session_ended: "sessionEndedCodex",
};

export function NativeSessionPanel({
  actor,
  compact = false,
  groupId,
  statusText,
  isVisible,
  canAccessRecovery,
}: {
  actor: Actor;
  compact?: boolean;
  groupId: string;
  statusText: string;
  isVisible: boolean;
  canAccessRecovery: boolean;
}) {
  const { t } = useTranslation("actors");
  return (
    <div
      className={`flex h-full min-h-0 min-w-0 flex-1 flex-col overflow-y-auto text-sm text-[var(--color-text-secondary)] ${compact ? "gap-2 p-2" : "gap-3 p-4"}`}
    >
      <p role="status" className="font-medium text-[var(--color-text-primary)]">
        {statusText}
      </p>
      <p>
        {t(
          actor.runtime === "codex" && actor.external_session_kind === "local"
            ? "nativeSession.codexHint"
            : "nativeSession.hint",
        )}
      </p>
      {isVisible && canAccessRecovery && groupId && actor.external_session_id ? (
        <RecoveryGuidance
          // Private data lives only for this visible, authorized binding.
          key={JSON.stringify([
            groupId,
            actor.id,
            actor.generation,
            actor.external_session_id,
            actor.runtime,
          ])}
          actor={actor}
          compact={compact}
          groupId={groupId}
        />
      ) : null}
    </div>
  );
}

function RecoveryGuidance({
  actor,
  compact,
  groupId,
}: {
  actor: Actor;
  compact: boolean;
  groupId: string;
}) {
  const { t } = useTranslation("actors");
  const groupState = useGroupStore((state) =>
    state.groupDoc?.group_id === groupId ? state.groupDoc.state : undefined,
  );
  const groupRunning = useGroupStore((state) =>
    state.groupDoc?.group_id === groupId ? state.groupDoc.running : undefined,
  );
  const [projection, setProjection] = useState<LocalSessionRecovery | null>(null);
  const [readFailed, setReadFailed] = useState(false);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [refreshOutcome, setRefreshOutcome] = useState<
    "connected" | "unavailable" | "failed" | null
  >(null);
  // Belongs to one completed check only: any later read, failure or rebinding clears it.
  const [threadNotLoaded, setThreadNotLoaded] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [copyResult, setCopyResult] = useState<{
    field: "cwd" | "command";
    value: string;
    success: boolean;
  } | null>(null);
  const active = useRef(true);
  const requestSeq = useRef(0);
  const refreshInFlight = useRef(false);
  const expansionChosen = useRef(false);
  // A check that finds the thread unloaded marks a receiving member unable to receive. The read
  // that brings that change keeps the reason; any other read drops it.
  const keepReasonOnStop = useRef(false);
  const lastRunning = useRef(actor.running);

  useEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
      requestSeq.current += 1;
    };
  }, []);

  const load = useCallback(
    async (refresh = false, stoppedReceiving = false) => {
      // A runtime update caused by qualification must not supersede its result.
      if (refreshInFlight.current) return;
      const request = ++requestSeq.current;
      if (refresh) {
        refreshInFlight.current = true;
        setRefreshing(true);
        setRefreshOutcome(null);
      } else setLoading(true);
      setReadFailed(false);
      setCopyResult(null);
      const keepReason = !refresh && stoppedReceiving && keepReasonOnStop.current;
      keepReasonOnStop.current = false;
      if (!keepReason) setThreadNotLoaded(false);
      let confirmedRefresh = false;
      try {
        const response = await (refresh
          ? refreshLocalSessionRecovery(groupId, actor.id)
          : fetchLocalSessionRecovery(groupId, actor.id));
        if (!active.current || request !== requestSeq.current) return;
        const qualificationUnavailable =
          refresh && response.ok && response.result.refresh_status === "unavailable";
        if (
          !response.ok ||
          response.result.group_id !== groupId ||
          response.result.actor_id !== actor.id ||
          // The same URL can now refer to a removed/rejoined Actor's new source.
          response.result.source_id !== actor.external_session_id
        ) {
          throw new Error("Recovery binding could not be confirmed");
        }
        setProjection(response.result);
        const disconnected = response.result.recovery.state === "disconnected";
        if (refresh) {
          const notLoaded =
            response.result.refresh_status === "checked" &&
            response.result.receive_state === "thread_not_loaded" &&
            disconnected;
          setThreadNotLoaded(notLoaded);
          keepReasonOnStop.current = notLoaded;
        } else if (keepReason) setThreadNotLoaded(disconnected);
        confirmedRefresh = refresh;
        const connected = response.result.recovery.state === "connected";
        if (!expansionChosen.current) setExpanded(!connected || qualificationUnavailable);
        const outcome = connected
          ? "connected"
          : response.result.recovery.state === "disconnected"
            ? "unavailable"
            : null;
        setRefreshOutcome((previous) =>
          qualificationUnavailable ? "failed" : refresh || previous === outcome ? outcome : null,
        );
      } catch {
        if (active.current && request === requestSeq.current) {
          setProjection(null);
          setCopyResult(null);
          setRefreshOutcome(refresh ? "failed" : null);
          setThreadNotLoaded(false);
          keepReasonOnStop.current = false;
          if (!refresh) setReadFailed(true);
        }
      } finally {
        if (refresh) {
          refreshInFlight.current = false;
          if (active.current) setRefreshing(false);
        }
        if (active.current && request === requestSeq.current) setLoading(false);
      }
      // The status above comes from the Actor list, which the check may
      // have changed; read it once rather than guessing the new state.
      if (confirmedRefresh && active.current) {
        void useGroupStore.getState().refreshActors(groupId);
      }
    },
    [groupId, actor.id, actor.external_session_id],
  );

  useEffect(() => {
    const stoppedReceiving = lastRunning.current === true && actor.running === false;
    lastRunning.current = actor.running;
    void load(false, stoppedReceiving);
  }, [load, actor.running, actor.enabled, groupState, groupRunning]);

  const copy = async (field: "cwd" | "command", value: string) => {
    const success = await copyTextToClipboard(value);
    if (active.current) setCopyResult({ field, value, success });
  };
  const recovery = projection?.recovery;
  const device = actor.external_session_kind === "device" || projection?.remote === true;
  const localCodex =
    actor.runtime === "codex" &&
    !device &&
    (actor.external_session_kind === "local" || projection !== null);
  const shell = recovery ? { posix: "Bash/zsh", powershell: "PowerShell" }[recovery.shell] : "";
  const hint = recovery
    ? device && recovery.state === "disconnected"
      ? "deviceDisconnected"
      : localCodex && threadNotLoaded
        ? "threadNotLoadedCodex"
        : (localCodex && codexRecoveryHints[recovery.state]) || recovery.state
    : undefined;
  const busy = loading || refreshing;
  const hintShown =
    hint && (!refreshOutcome || (localCodex && refreshOutcome !== "connected")) ? hint : null;
  // A connected local session needs no action, so its reload advice stays in the recovery fold.
  const hintFolded = hintShown === "connected" && !device;

  return (
    <section
      aria-label={t("nativeSession.recovery.title")}
      aria-busy={busy}
      className={`min-w-0 border-t border-[var(--glass-border-subtle)] ${compact ? "space-y-2 pt-2" : "space-y-4 pt-4"}`}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        {recovery ? (
          <p role="status">
            {t("nativeSession.recovery.stateLabel")}
            {": "}
            <span className="font-medium text-[var(--color-text-primary)]">
              {t(`nativeSession.recovery.states.${recovery.state}`)}
            </span>
          </p>
        ) : loading ? (
          <p role="status">{t("common:loading")}</p>
        ) : null}
        <Button
          type="button"
          variant="outline"
          disabled={busy}
          onClick={() => void load(localCodex)}
        >
          {t("nativeSession.recovery.refresh")}
        </Button>
      </div>
      {localCodex ? <p className="text-xs">{t("nativeSession.recovery.refreshHint")}</p> : null}
      {readFailed ? <p role="alert">{t("nativeSession.recovery.loadFailed")}</p> : null}
      {refreshing ? <p role="status">{t("nativeSession.recovery.refreshingConnection")}</p> : null}
      {refreshOutcome ? (
        <p role={refreshOutcome === "failed" ? "alert" : "status"}>
          {t(
            refreshOutcome === "connected"
              ? "nativeSession.recovery.refreshConnected"
              : refreshOutcome === "unavailable"
                ? localCodex
                  ? "nativeSession.recovery.refreshUnavailableCodex"
                  : "nativeSession.recovery.refreshUnavailable"
                : "nativeSession.recovery.refreshFailed",
          )}
        </p>
      ) : null}
      {hintShown && !hintFolded ? <p>{t(`nativeSession.recovery.hints.${hintShown}`)}</p> : null}
      {localCodex && recovery?.state === "disconnected" ? (
        <details data-codex-receive-faq>
          <summary className="cursor-pointer font-medium text-[var(--color-text-primary)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2">
            {t("nativeSession.recovery.codexFaq.title")}
          </summary>
          <p className="mt-2 whitespace-pre-line text-xs">
            {t("nativeSession.recovery.codexFaq.body")}
          </p>
        </details>
      ) : null}
      {actor.enabled === false || groupState === "paused" || groupState === "stopped" ? (
        <p className="text-xs">{t("nativeSession.recovery.admissionHint")}</p>
      ) : null}
      {!device && recovery ? (
        <details
          open={expanded}
          onToggle={(event) => {
            const open = event.currentTarget.open;
            if (open === expanded) return;
            expansionChosen.current = true;
            setExpanded(open);
          }}
        >
          <summary className="cursor-pointer font-medium text-[var(--color-text-primary)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2">
            {t("nativeSession.recovery.title")}
          </summary>
          <div className="mt-3 min-w-0 space-y-4">
            {hintFolded ? <p>{t("nativeSession.recovery.hints.connected")}</p> : null}
            <div className="space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <h4 className="font-medium text-[var(--color-text-primary)]">
                  {t("nativeSession.recovery.cwdLabel")}
                </h4>
                {recovery.cwd ? (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => void copy("cwd", recovery.cwd!)}
                  >
                    {t("nativeSession.recovery.copyDirectory")}
                  </Button>
                ) : null}
              </div>
              {recovery.cwd ? (
                <code className="block whitespace-pre-wrap break-all text-xs">{recovery.cwd}</code>
              ) : (
                <p>{t("nativeSession.recovery.cwdUnknown")}</p>
              )}
              {copyResult?.field === "cwd" && copyResult.value === recovery.cwd ? (
                <p role={copyResult.success ? "status" : "alert"} className="text-xs">
                  {t(copyResult.success ? "common:copied" : "nativeSession.recovery.copyFailed")}
                </p>
              ) : null}
            </div>
            <div className="space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <h4 className="font-medium text-[var(--color-text-primary)]">
                  {t("nativeSession.recovery.commandLabel", { shell })}
                </h4>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => void copy("command", recovery.command)}
                >
                  {t("nativeSession.recovery.copyCommand")}
                </Button>
              </div>
              <p>{t("nativeSession.recovery.runWarning", { shell })}</p>
              <pre className="min-w-0 whitespace-pre-wrap break-all rounded-md border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] p-3 text-xs leading-relaxed text-[var(--color-text-primary)]">
                <code>{recovery.command}</code>
              </pre>
              {copyResult?.field === "command" && copyResult.value === recovery.command ? (
                <p role={copyResult.success ? "status" : "alert"} className="text-xs">
                  {t(copyResult.success ? "common:copied" : "nativeSession.recovery.copyFailed")}
                </p>
              ) : null}
            </div>
            {actor.runtime === "codex" ? (
              <p>{t("nativeSession.recovery.codexReconnect")}</p>
            ) : actor.runtime === "claude" ? (
              <p>{t("nativeSession.recovery.claudeReconnect")}</p>
            ) : actor.runtime === "pi" ? (
              <p>{t("nativeSession.recovery.piReconnect")}</p>
            ) : actor.runtime === "omp" ? (
              <p>{t("nativeSession.recovery.ompReconnect")}</p>
            ) : actor.runtime === "opencode" ? (
              <p>{t("nativeSession.recovery.opencodeReconnect")}</p>
            ) : null}
            <p className="text-xs break-all">
              {t("nativeSession.recovery.sourceLabel")}: {actor.external_session_id}
            </p>
          </div>
        </details>
      ) : null}
      <p className="text-xs">{t("nativeSession.recovery.freshnessHint")}</p>
    </section>
  );
}
