import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import type { Actor } from "../../types";
import * as api from "../../services/api";
import type { WebModelBrowserSession, WebModelPairing } from "../../services/api";
import { classNames } from "../../utils/classNames";
import { formatTime } from "../../utils/time";
import { matchesWebModelActorSelection } from "../../utils/webModelSelection";
import { useModalStore } from "../../stores";
import { RefreshIcon, SettingsIcon } from "../Icons";
import { ProjectedBrowserSurfacePanel } from "../browser/ProjectedBrowserSurfacePanel";
import { SettingsNotice } from "../modals/settings/SettingsKit";
import { WebModelConnectionStatus, WebModelManagedConnection } from "./WebModelConnectionStatus";
import { Button } from "../ui/button";

interface WebModelRuntimePanelProps {
  groupId: string;
  actor: Actor;
  isRunning: boolean;
  isDark: boolean;
  isVisible: boolean;
  readOnly?: boolean;
  canAccessConnection?: boolean;
  compact?: boolean;
  onOpenSharedSettings?: () => void;
}

function iconButtonClass(primary = false): string {
  return classNames(
    "inline-flex h-10 w-10 items-center justify-center rounded-xl border text-sm transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[rgb(143,163,187)]/35 disabled:cursor-not-allowed disabled:opacity-50",
    primary
      ? "border-[rgb(35,36,37)] bg-[rgb(35,36,37)] text-white hover:bg-black dark:border-white dark:bg-white dark:text-[rgb(35,36,37)] dark:hover:bg-white/92"
      : "border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]",
  );
}

export function WebModelRuntimePanel(props: WebModelRuntimePanelProps) {
  // A compact tile has no surrounding padding, unlike the expanded view's dialog.
  if (props.readOnly || props.canAccessConnection === false)
    return <WebModelManagedConnection compact={props.compact} />;
  // A runtime change owns a different browser and must retire pending UI requests.
  return (
    <RuntimePanel key={`${props.groupId}/${props.actor.id}/${props.actor.runtime}`} {...props} />
  );
}

function RuntimePanel({
  groupId,
  actor,
  isRunning,
  isDark,
  isVisible,
  readOnly,
  compact = false,
  onOpenSharedSettings,
}: WebModelRuntimePanelProps) {
  const { t, i18n } = useTranslation("chat");
  const openActorEditor = useModalStore((state) => state.openActorEditor);
  const [pairing, setPairing] = useState<WebModelPairing>();
  const [session, setSession] = useState<WebModelBrowserSession | null>(null);
  const [error, setError] = useState("");
  const [busyAction, setBusyAction] = useState("");
  const [surfaceRestartNonce, setSurfaceRestartNonce] = useState(0);
  // Odd revisions reserve status for an explicit inspection. Cached polling
  // must not overwrite that result with a read started before the check.
  const statusRevisionRef = useRef(0);
  const currentSelectionRef = useRef({ groupId, actorId: String(actor.id || "").trim() });
  const actorId = String(actor.id || "").trim();
  currentSelectionRef.current = { groupId, actorId };
  const queuedCount = Math.max(0, Number(actor.web_model_queued_count || 0));
  const canControlSurface = Boolean(isVisible && isRunning && !readOnly && groupId && actorId);

  useEffect(() => {
    if (!isVisible || !groupId || !actorId) {
      setSession(null);
      setPairing(undefined);
      setError("");
      return;
    }
    let cancelled = false;
    setSession(null);
    setPairing(undefined);
    setError("");
    setBusyAction("load");
    let loading = false;
    const load = (initial: boolean) => {
      if (loading || statusRevisionRef.current % 2 !== 0) return;
      const revision = statusRevisionRef.current;
      loading = true;
      void api
        .fetchWebModelBrowserSession(groupId, actorId, { inspect: false })
        .then((resp) => {
          if (cancelled || statusRevisionRef.current !== revision) return;
          if (!resp.ok) {
            setError(resp.error?.message || t("webModelDelivery.statusFailed"));
            return;
          }
          setSession(resp.result.browser_session || {});
          setPairing(resp.result.pairing);
          setError("");
        })
        .catch(() => {
          if (!cancelled && statusRevisionRef.current === revision)
            setError(t("webModelDelivery.statusFailed"));
        })
        .finally(() => {
          loading = false;
          if (!cancelled && initial) setBusyAction("");
        });
    };
    load(true);
    const interval = window.setInterval(() => load(false), 2_000);
    return () => {
      window.clearInterval(interval);
      cancelled = true;
    };
  }, [actorId, groupId, isVisible, t]);

  const reloadChatGptPage = async () => {
    if (!groupId || !actorId) return;
    if (!canControlSurface) {
      const message = readOnly
        ? t("webModelDelivery.browserReadOnly")
        : t("webModelDelivery.actorStoppedSurface");
      setError(message);
      return;
    }
    setBusyAction("reload");
    setError("");
    try {
      const resp = await api.reloadWebModelBrowserSession(groupId, actorId);
      if (!matchesWebModelActorSelection(currentSelectionRef.current, groupId, actorId)) return;
      if (!resp.ok) {
        setError(resp.error?.message || t("webModelDelivery.reloadFailed"));
        return;
      }
      setSession(resp.result.browser_session || {});
      setPairing(resp.result.pairing);
      setSurfaceRestartNonce((value) => value + 1);
    } catch {
      if (matchesWebModelActorSelection(currentSelectionRef.current, groupId, actorId))
        setError(t("webModelDelivery.reloadFailed"));
    } finally {
      if (matchesWebModelActorSelection(currentSelectionRef.current, groupId, actorId))
        setBusyAction("");
    }
  };

  const openSettings = () => {
    openActorEditor(actor, "chatgpt");
  };

  const checkPage = async () => {
    if (readOnly || busyAction || !session?.active) return;
    statusRevisionRef.current += 1;
    setBusyAction("check");
    try {
      const response = await api.fetchWebModelBrowserSession(groupId, actorId, { inspect: true });
      if (!matchesWebModelActorSelection(currentSelectionRef.current, groupId, actorId)) return;
      if (!response.ok) throw new Error(response.error.message);
      setSession(response.result.browser_session);
      setPairing(response.result.pairing);
      setError("");
    } catch {
      if (matchesWebModelActorSelection(currentSelectionRef.current, groupId, actorId))
        setError(t("webModelDelivery.statusFailed"));
    } finally {
      statusRevisionRef.current += 1;
      if (matchesWebModelActorSelection(currentSelectionRef.current, groupId, actorId))
        setBusyAction("");
    }
  };

  const loadBrowserSurfaceSession = useCallback(async () => {
    const revision = statusRevisionRef.current;
    const resp = await api.fetchWebModelBrowserSurfaceSession(groupId, actorId, { inspect: false });
    if (
      !matchesWebModelActorSelection(currentSelectionRef.current, groupId, actorId) ||
      revision % 2 !== 0 ||
      statusRevisionRef.current !== revision
    )
      return resp;
    if (resp.ok) {
      setSession(resp.result.browser_session || {});
      setPairing(resp.result.pairing);
      setError("");
    } else {
      setError(resp.error?.message || t("webModelDelivery.statusFailed"));
    }
    return resp;
  }, [actorId, groupId, t]);

  const startBrowserSurfaceSession = useCallback(
    async ({ width, height }: { width: number; height: number }) => {
      if (!canControlSurface) {
        const message = readOnly
          ? t("webModelDelivery.browserReadOnly")
          : t("webModelDelivery.actorStoppedSurface");
        setError(message);
        return {
          ok: false as const,
          error: { code: "browser_surface_unavailable", message, details: {} },
        };
      }
      const resp = await api.openWebModelBrowserSurfaceSession({
        groupId,
        actorId,
        width,
        height,
        inspect: true,
      });
      if (!matchesWebModelActorSelection(currentSelectionRef.current, groupId, actorId))
        return resp;
      if (resp.ok) {
        setSession(resp.result.browser_session || {});
        setPairing(resp.result.pairing);
        setError("");
      } else {
        setError(resp.error?.message || t("webModelDelivery.statusFailed"));
      }
      return resp;
    },
    [actorId, canControlSurface, groupId, readOnly, t],
  );

  const deliveryState =
    session?.health_snapshot?.delivery?.state || session?.last_delivery_status || "";
  const browserNeedsAttention = session?.ready === false || session?.active === false;
  const connectionNeedsSetup =
    pairing && !["bound", "waiting", "awaiting_confirmation"].includes(pairing.state);
  const deliveryNeedsAttention = ["ambiguous", "blocked", "failed"].includes(deliveryState);
  const activity = deliveryNeedsAttention
    ? t(`webModelDelivery.activity.${deliveryState}`)
    : queuedCount > 0
      ? t("webModelDelivery.activity.queued", { count: queuedCount })
      : ["pending", "pending_bind", "submitting"].includes(deliveryState)
        ? t("webModelDelivery.activity.submitting")
        : session?.last_delivery_at
          ? t("webModelDelivery.activity.last", {
              time: formatTime(session.last_delivery_at, i18n?.language),
            })
          : "";
  const surfaceDisabledMessage = !isVisible
    ? ""
    : readOnly
      ? t("webModelDelivery.browserReadOnly")
      : !isRunning
        ? t("webModelDelivery.actorStoppedSurface")
        : "";
  return (
    <section
      className={classNames(
        "@container/web-model flex min-h-0 min-w-0 flex-1 flex-col",
        compact ? "gap-0" : "gap-3",
        isDark ? "text-slate-100" : "text-[rgb(35,36,37)]",
      )}
      aria-label="ChatGPT Web Model runtime"
      data-web-model-panel
    >
      <div
        className={classNames(
          compact
            ? "shrink-0 border-b border-[var(--glass-border-subtle)] px-2 py-1"
            : "shrink-0 rounded-2xl border px-2 py-2 shadow-[0_14px_42px_-38px_rgba(15,23,42,0.65)]",
          isDark ? "border-white/10 bg-white/[0.035]" : "border-black/[0.07] bg-white/[0.78]",
        )}
        data-web-model-bar
      >
        <div
          className={
            compact
              ? "flex min-w-0 flex-wrap items-center justify-between gap-1"
              : "flex min-w-0 flex-col gap-2 @min-[880px]/web-model:flex-row @min-[880px]/web-model:items-center @min-[880px]/web-model:justify-between"
          }
        >
          <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-1 px-1">
            <WebModelConnectionStatus pairing={pairing} session={session} />
            {!readOnly && browserNeedsAttention && onOpenSharedSettings && (
              <Button type="button" variant="outline" size="sm" onClick={onOpenSharedSettings}>
                {t("settings:webModelActor.sharedLogin")}
              </Button>
            )}
            {!readOnly && session?.active && (
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={Boolean(busyAction)}
                onClick={() => void checkPage()}
              >
                {t("settings:webModelActor.checkPage")}
              </Button>
            )}
            {!readOnly && !compact && connectionNeedsSetup && (
              <Button type="button" variant="outline" size="sm" onClick={openSettings}>
                {t("settings:webModelActor.configureConnection")}
              </Button>
            )}
            {activity && (
              <span
                className={classNames(
                  "text-xs",
                  deliveryNeedsAttention
                    ? "text-amber-700 dark:text-amber-300"
                    : "text-[var(--color-text-secondary)]",
                )}
                data-status-tone={deliveryNeedsAttention ? "warning" : undefined}
              >
                {activity}
              </span>
            )}
          </div>
          <div className="flex min-w-0 shrink-0 flex-wrap items-center gap-1.5 @min-[880px]/web-model:justify-end">
            {compact && !readOnly ? (
              <button
                type="button"
                className={iconButtonClass()}
                onClick={openSettings}
                aria-label={t("settings:webModelActor.title")}
                title={t("settings:webModelActor.title")}
                data-lcd-key
              >
                <SettingsIcon size={17} aria-hidden="true" />
              </button>
            ) : null}
            <button
              type="button"
              onClick={reloadChatGptPage}
              disabled={Boolean(busyAction) || !canControlSurface}
              className={iconButtonClass(false)}
              title={t("webModelDelivery.refreshPage")}
              aria-label={t("webModelDelivery.refreshPage")}
              data-lcd-key
            >
              <RefreshIcon size={17} aria-hidden="true" />
            </button>
          </div>
        </div>
      </div>

      {canControlSurface ? (
        <div className="min-h-0 flex-1 overflow-hidden">
          <ProjectedBrowserSurfacePanel
            key={`web-model-runtime-surface:${groupId}:${actorId}:${surfaceRestartNonce}`}
            sessionIdentity={`${groupId}/${actorId}/${actor.runtime}`}
            reuseActiveSession={false}
            isDark={isDark}
            refreshNonce={0}
            defaultViewerMode="page"
            chromeMode="embedded"
            viewportClassName="h-full min-h-0"
            loadSession={loadBrowserSurfaceSession}
            startSession={startBrowserSurfaceSession}
            webSocketUrl={api.getWebModelBrowserSurfaceWebSocketUrl(groupId, actorId)}
            fallbackUrl="https://chatgpt.com/"
          />
        </div>
      ) : surfaceDisabledMessage ? (
        <div
          className={classNames(
            "flex flex-1 items-center justify-center px-3 py-3 text-center text-xs leading-5 text-[var(--color-text-tertiary)]",
            compact
              ? "min-h-0"
              : "min-h-[240px] rounded-[18px] border border-dashed border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)]",
          )}
        >
          {surfaceDisabledMessage}
        </div>
      ) : null}

      {error ? (
        <div
          role="alert"
          className={classNames(
            "shrink-0",
            compact && "border-t border-[var(--glass-border-subtle)] px-3 py-2",
          )}
        >
          <SettingsNotice tone="error" role={null} className="break-words">
            {error}
          </SettingsNotice>
        </div>
      ) : null}
    </section>
  );
}
