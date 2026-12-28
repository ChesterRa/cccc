import { useRef } from "react";
import { useTranslation } from "react-i18next";
import { SettingsNotice } from "../../components/modals/settings/SettingsKit";
import { Button } from "../../components/ui/button";
import type { ChetStartProblem } from "../../services/api/chet";
import type { ProcessRecoveryOwner } from "../../services/api/processRecovery";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { useVoiceViewedChetResults } from "../codexVoice/useVoiceViewedMessages";
import { isAcpAuthenticationCode } from "../../utils/runtimeConfirmationKeys";
import { formatMessageTimestamp } from "../../utils/time";
import { ChetComposer } from "./ChetComposer";
import { ChetLifecycleNote, ChetStopWorkButton } from "./ChetLifecycleKey";
import { chetLifecycleNoteKey, chetPause } from "./chetLifecycle";
import { ChetTimeline } from "./ChetTimelineView";
import { savedTurnsNotYetLoaded } from "./chetTimeline";
import type { ChetConversation, ChetLifecycleFailure } from "./useChetConversation";
import {
  chetHermesProblemText,
  chetProgramProblemText,
  chetStartFailureText,
} from "./chetStartProblemText";

/** Keep cancellation by the work, even when the Activity pane is out of sight. */
export function ChetConversationPane({
  controller,
  chet,
  isDark,
  visible,
  desktopActivity,
  activityError,
  onReviewRecovery,
  onOpenGroupMessage,
  onBringToTerminal,
}: {
  controller: CodexVoiceSessionController;
  chet: ChetConversation;
  isDark: boolean;
  visible: boolean;
  /** Narrow screens switch tabs instead. */
  desktopActivity?: "open" | "closed";
  activityError?: string;
  onReviewRecovery(owners: ProcessRecoveryOwner[]): void;
  /** Opens a message in its Group; without it, Group messages offer no way there. */
  onOpenGroupMessage?: (groupId: string, eventId: string) => void;
  /** Brings a command from an answer to a Group terminal; absent where none can open. */
  onBringToTerminal?: (command: string, groupId: string | null) => void;
}) {
  const { t } = useTranslation("modals");
  const paneRef = useRef<HTMLElement | null>(null);
  useVoiceViewedChetResults(paneRef, true);
  const hasUnknownSend = chet.items.some(
    (item) => item.kind === "request" && item.state === "send_unknown",
  );
  const startNotice = (problem: ChetStartProblem | null | undefined): string => {
    if (!problem) return "";
    if (isAcpAuthenticationCode(problem.code)) return t(`common:daemonErrors.${problem.code}`);
    switch (problem.code) {
      case "claude_workspace_untrusted":
        return t("chet.startUntrusted", { workspace: problem.workspace });
      case "hermes_mcp_entry_conflict":
      case "hermes_profile_unavailable":
      case "hermes_cli_missing":
      case "hermes_setup_required":
      case "hermes_gateway_unavailable":
      case "hermes_start_failed":
        return chetHermesProblemText(t, problem.code);
      case "command_not_found":
        // The readiness row above says the same, with the controls to fix it.
        return controller.readiness?.analyst_runtime_available === false
          ? ""
          : chetProgramProblemText(t, problem);
      case "claude_outdated":
        return chetProgramProblemText(t, problem);
      case "runtime_retired":
        return t(`common:daemonErrors.${problem.code}`);
      case "start_timeout":
        return t("chet.startTimeout");
      case "start_failed":
        return t("chet.startFailed");
    }
  };
  // Only when the earlier session refuses to resume and nothing holds Chet: no session, no call,
  // no lifecycle change under way. The host checks the token again.
  const freshStartToken =
    chet.status?.fresh_start_token &&
    !chet.status.generation &&
    !chet.status.owner_busy &&
    !chet.lifecycleAction &&
    !controller.call
      ? chet.status.fresh_start_token
      : null;
  const startNewSession = () => {
    if (!freshStartToken || !window.confirm(t("chet.newSessionStartConfirm"))) return;
    void chet.startNewChet(freshStartToken);
  };
  const backoff = chet.status?.backoff;
  const notices = [
    startNotice(chet.status?.start_problem),
    backoff
      ? t("chet.backoff", {
          count: backoff.waiting,
          time: formatMessageTimestamp(backoff.next_try_at),
        })
      : "",
    activityError,
    freshStartToken ? t("chet.resumeRefused") : "",
    chet.status?.history_write_failed ? t("chet.writeFailed") : "",
    chet.historyError ? t("chet.historyUnavailable", { error: chet.historyError }) : "",
    chet.statusError ? statusFailureText(t, chet.statusError) : "",
    chet.lifecycleError ? lifecycleFailureText(t, chet.lifecycleError) : "",
  ].filter(Boolean);
  const lifecycleNote = chetLifecycleNoteKey(chet.lifecycle);
  return (
    <section
      ref={paneRef}
      className={`${visible ? "flex" : "hidden"} min-h-0 min-w-0 flex-col`}
      id="codex-voice-conversation-pane"
      aria-label={t("chet.conversation")}
    >
      {/* Above the scrolling timeline, so a reader at its end still sees them. */}
      {notices.length ? (
        <div
          role="status"
          className="flex-none border-b border-[var(--glass-border-subtle)] px-4 py-2 sm:px-6"
        >
          <SettingsNotice
            tone="warning"
            action={
              freshStartToken ? (
                <Button type="button" variant="outline" size="sm" onClick={startNewSession}>
                  {t("chet.newSessionStart")}
                </Button>
              ) : undefined
            }
          >
            <div className="space-y-1 break-words">
              {notices.map((notice) => (
                <p key={notice} className="whitespace-pre-wrap">
                  {notice}
                </p>
              ))}
            </div>
          </SettingsNotice>
        </div>
      ) : null}
      <ChetTimeline
        items={chet.items}
        liveTurns={savedTurnsNotYetLoaded(chet.items, controller.conversation)}
        liveCallId={controller.call?.generation ?? null}
        loaded={chet.loaded}
        hasOlder={chet.hasOlder}
        loadingOlder={chet.loadingOlder}
        onLoadOlder={chet.loadOlder}
        isDark={isDark}
        onOpenGroupMessage={onOpenGroupMessage}
        onBringToTerminal={onBringToTerminal}
        notices={
          chet.skipped ? (
            <p className="text-xs text-[var(--color-text-muted)]">
              {t("chet.skipped", { count: chet.skipped })}
            </p>
          ) : null
        }
        actions={{
          problems: chet.problems,
          storageAvailable: chet.storageAvailable,
          sendAgainDisabled: hasUnknownSend,
          resentIds: chet.resentIds,
          onSendAgain: chet.sendAgain,
          onRetry: chet.retry,
          onPutBack: chet.putBack,
          onDismiss: chet.dismiss,
          onReviewRecovery,
        }}
      />
      {/* A stop that has not finished comes first: the old work may still run. */}
      {chetPause(chet.lifecycle) ? (
        !desktopActivity && (
          <div
            className="flex flex-none flex-wrap items-center gap-2 border-t border-[var(--glass-border-subtle)] px-4 py-1.5"
            data-chet-lifecycle={chet.lifecycle}
          >
            <ChetLifecycleNote lifecycle={chet.lifecycle} className="min-w-0 flex-1">
              {t(lifecycleNote)}
            </ChetLifecycleNote>
          </div>
        )
      ) : controller.analystWorking && desktopActivity !== "open" ? (
        <div
          className="flex flex-none flex-wrap items-center gap-2 border-t border-[var(--glass-border-subtle)] px-4 py-1.5 text-xs text-[var(--color-text-muted)]"
          data-chet-working
        >
          <span
            aria-hidden="true"
            data-status-dot="active"
            data-status-motion="working"
            className="h-2 w-2 flex-none rounded-full bg-emerald-400"
          />
          <span>{t("chet.assistantWorking")}</span>
          <ChetStopWorkButton controller={controller} className="ml-auto !min-h-8" />
        </div>
      ) : null}
      <ChetComposer
        draft={chet.draft}
        storageAvailable={chet.storageAvailable}
        problem={chet.composerProblem}
        duplicateRisk={chet.duplicateRisk}
        onText={chet.setText}
        onSend={chet.send}
        onDismissProblem={chet.clearComposerProblem}
        onReviewRecovery={onReviewRecovery}
        sendBlocked={
          chetPause(chet.lifecycle)
            ? t(lifecycleNote)
            : chet.status?.restart_required
              ? t("chet.restartRequired.composer")
              : ""
        }
      />
    </section>
  );
}

type Translate = (key: string, options?: Record<string, unknown>) => string;

function statusFailureText(t: Translate, failure: { code: string; message: string }): string {
  return failure.code === "chet_settings_unavailable"
    ? t("chet.lifecycle.settingsUnavailable")
    : t("chet.statusUnavailable", { error: failure.message || failure.code });
}

/** A lifecycle change the next status will not explain; host details stay as the host wrote them. */
function lifecycleFailureText(t: Translate, failure: ChetLifecycleFailure): string {
  if (failure.code === "chet_settings_unavailable") return t("chet.lifecycle.settingsUnavailable");
  if (failure.code === "codex_voice_recovery_pending") return t("chet.errors.recoveryPending");
  if (failure.code === "chet_start_failed") return t("chet.startFailed");
  if (failure.code === "chet_stop_failed") return t("chet.lifecycle.stopUnconfirmed");
  if (failure.action === "start" && failure.code === "chet_generation_changed") {
    return t("chet.newSessionStale");
  }
  if (failure.action === "restart") {
    const known = chetStartFailureText(t, failure.code, failure.details);
    if (known) return known;
    if (failure.code === "chet_generation_changed") return t("chet.restartGenerationChanged");
    if (failure.code === "codex_voice_call_active") return t("chet.callHoldsChet");
    if (failure.code === "codex_voice_settings_busy") {
      return t("codexVoiceAnalystSettingsWorkActive");
    }
    return t("chet.restartFailed", { error: failure.message || failure.code });
  }
  return t(
    failure.action === "start" ? "chet.lifecycle.startFailed" : "chet.lifecycle.stopFailed",
    { error: failure.message || failure.code },
  );
}
