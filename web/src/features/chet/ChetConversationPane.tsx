import { useRef, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { SettingsNotice } from "../../components/modals/settings/SettingsKit";
import { Button } from "../../components/ui/button";
import type { ChetStartProblem } from "../../services/api/chet";
import type { ProcessRecoveryOwner } from "../../services/api/processRecovery";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { useVoiceViewedChetResults } from "../codexVoice/useVoiceViewedMessages";
import { isAcpAuthenticationCode } from "../../utils/runtimeConfirmationKeys";
import { ChetComposer } from "./ChetComposer";
import { ChetLifecycleKey, ChetLifecycleNote } from "./ChetLifecycleKey";
import { chetLifecycleNoteKey, chetPause } from "./chetLifecycle";
import { ChetTimeline } from "./ChetTimelineView";
import { savedTurnsNotYetLoaded } from "./chetTimeline";
import type { ChetConversation } from "./useChetConversation";

/**
 * Stops the shared Analyst's current work and its queue, whichever request started it. Words
 * only: an icon would make it look like stopping Chet itself.
 */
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
      {t("acpControls.cancel")}
    </Button>
  );
}

/**
 * Chet's conversation: one timeline above the composer. While the Analyst works, phones get
 * a stop line here; desktops find the same control on the Analyst bar.
 */
export function ChetConversationPane({
  controller,
  chet,
  isDark,
  visible,
  analystExpanded,
  onToggleAnalyst,
  analystBar,
  onReviewRecovery,
  onOpenGroupMessage,
  onBringToTerminal,
}: {
  controller: CodexVoiceSessionController;
  chet: ChetConversation;
  isDark: boolean;
  visible: boolean;
  analystExpanded: boolean;
  onToggleAnalyst(): void;
  analystBar?: ReactNode;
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
      case "hermes_setup_required":
        return t("chet.startHermesSetup");
      case "runtime_retired":
        return t(`common:daemonErrors.${problem.code}`);
      case "start_timeout":
        return t("chet.startTimeout");
      case "start_failed":
        return t("chet.startFailed");
    }
  };
  const notices = [
    startNotice(chet.status?.start_problem),
    chet.status?.history_write_failed ? t("chet.writeFailed") : "",
    chet.historyError ? t("chet.historyUnavailable", { error: chet.historyError }) : "",
    chet.statusError ? statusFailureText(t, chet.statusError) : "",
    chet.lifecycleError ? lifecycleFailureText(t, chet.lifecycleError) : "",
  ].filter(Boolean);
  // Phones keep Chet's stop on this pane's bottom line; desktops show it on the Activity bar.
  const lifecycleNote = chetLifecycleNoteKey(chet.lifecycle);
  return (
    <section
      ref={paneRef}
      className={`${visible ? "flex" : "hidden"} min-h-0 min-w-0 flex-col lg:flex`}
      id="codex-voice-conversation-pane"
      aria-label={t("chet.conversation")}
    >
      {analystExpanded ? (
        <div className="hidden min-h-14 flex-none items-center justify-end gap-3 border-b border-[var(--glass-border-subtle)] px-4 py-2 sm:px-5 lg:flex">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={onToggleAnalyst}
            aria-expanded
            aria-controls="codex-voice-analyst-pane"
            data-lcd-key
          >
            {t("codexVoiceHideAnalyst")}
          </Button>
        </div>
      ) : null}
      {/* Above the scrolling timeline, so a reader at its end still sees them. */}
      {notices.length ? (
        <div
          role="status"
          className="flex-none border-b border-[var(--glass-border-subtle)] px-4 py-2 sm:px-6"
        >
          <SettingsNotice tone="warning">
            <div className="space-y-1 break-words">
              {notices.map((notice) => (
                <p key={notice}>{notice}</p>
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
        <div
          className="flex flex-none flex-wrap items-center gap-2 border-t border-[var(--glass-border-subtle)] px-4 py-1.5 lg:hidden"
          data-chet-lifecycle={chet.lifecycle}
        >
          <ChetLifecycleNote lifecycle={chet.lifecycle} className="min-w-0 flex-1">
            {t(lifecycleNote)}
          </ChetLifecycleNote>
          <ChetLifecycleKey chet={chet} className="ml-auto !min-h-8" />
        </div>
      ) : controller.analystWorking ? (
        <div
          className="flex flex-none flex-wrap items-center gap-2 border-t border-[var(--glass-border-subtle)] px-4 py-1.5 text-xs text-[var(--color-text-muted)] lg:hidden"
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
      {analystBar}
      <ChetComposer
        draft={chet.draft}
        storageAvailable={chet.storageAvailable}
        problem={chet.composerProblem}
        duplicateRisk={chet.duplicateRisk}
        onText={chet.setText}
        onSend={chet.send}
        onDismissProblem={chet.clearComposerProblem}
        onReviewRecovery={onReviewRecovery}
        sendBlocked={chetPause(chet.lifecycle) ? t(lifecycleNote) : ""}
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

/** A start or stop the next status will not explain; host details stay as the host wrote them. */
function lifecycleFailureText(
  t: Translate,
  failure: { action: "start" | "stop"; code: string; message: string },
): string {
  if (failure.code === "chet_settings_unavailable") return t("chet.lifecycle.settingsUnavailable");
  if (failure.code === "codex_voice_recovery_pending") return t("chet.errors.recoveryPending");
  if (failure.code === "chet_start_failed") return t("chet.startFailed");
  if (failure.code === "chet_stop_failed") return t("chet.lifecycle.stopUnconfirmed");
  return t(
    failure.action === "start" ? "chet.lifecycle.startFailed" : "chet.lifecycle.stopFailed",
    { error: failure.message || failure.code },
  );
}
