import { useEffect, useLayoutEffect, useState, type RefObject } from "react";
import { UnderlineTabs } from "../ui/underline-tabs";
import { useTranslation } from "react-i18next";
import {
  CodexVoiceAnalystPane,
  ChetActivityToggle,
} from "../../features/codexVoice/CodexVoiceConsolePanes";
import { CodexVoiceSplitLayout } from "../../features/codexVoice/CodexVoiceSplitLayout";
import { splitConversationWidth } from "../../features/codexVoice/codexVoiceSplitRatio";
import { useGroupStore } from "../../stores";
import { codexVoiceAnalystReadinessProblem } from "../../features/codexVoice/codexVoiceControllerText";
import type { CodexVoiceSessionController } from "../../features/codexVoice/useCodexVoiceSessionController";
import { ChetHead } from "../../features/chet/ChetHead";
import { ChetReadinessRows } from "../../features/chet/ChetReadinessRows";
import type { TerminalInterrupt } from "../../features/voice/NativeSessionTerminal";
import { ChetConversationPane } from "../../features/chet/ChetConversationPane";
import type { ChetConversation } from "../../features/chet/useChetConversation";
import { ChetEditDialog } from "../../features/chet/ChetEditDialog";
import {
  ChetActionBar,
  ChetHeadActions,
  ChetUnattendedSwitch,
} from "../../features/chet/ChetHeadActions";
import { useChetRestart } from "../../features/chet/useChetRestart";
import type { useCodexVoiceAnalystSettings } from "../../features/codexVoice/useCodexVoiceAnalystSettings";
import type { ProcessRecoveryOwner } from "../../services/api/processRecovery";
import { useModalA11y } from "../../hooks/useModalA11y";
import { ChevronDownIcon, EditIcon } from "../Icons";
import { Button } from "../ui/button";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import { ModalFrame, type ModalAnchor } from "./ModalFrame";
import { useChatObscuringView } from "../../hooks/useChatObscuringView";
import { ProcessRecoveryDialog } from "./ProcessRecoveryDialog";
import { useGroupTerminalAvailable } from "../../features/groupTerminal/groupTerminalAccess";
import { GroupTerminalTargetDialog } from "../../features/groupTerminal/GroupTerminalTargetDialog";
import { SettingsNotice } from "./settings/SettingsKit";
import { structuredVoiceRuntimeLabel } from "../../features/voice/voiceRuntimeOptions";

type Props = {
  isOpen: boolean;
  isDark: boolean;
  isSmallScreen: boolean;
  controller: CodexVoiceSessionController;
  chet: ChetConversation;
  /** Chet's Runtime draft, which the edit dialog shows. */
  settingsForm: ReturnType<typeof useCodexVoiceAnalystSettings>;
  /** Lets the draft read the saved settings while the edit dialog is open. */
  onSettingsActiveChange: (active: boolean) => void;
  onClose: () => void;
  onOpenSource?: (groupId: string, eventId: string) => void;
  /** Opens a Group's terminal with a command beside it; `beforeLeave` runs once it may. */
  onOpenGroupTerminal?: (groupId: string, command: string, beforeLeave?: () => void) => void;
};

type MobilePane = "conversation" | "analyst";
const VOICE_CONSOLE_SPLIT_MEDIA_QUERY = "(min-width: 1024px)";
/** The anchored panel's width with the Activity shown, as its class sets it. */
const PANEL_WIDTH = 1180;
/** ModalFrame's 1px border on each side. */
const PANEL_BORDERS = 2;
const NOTICE_ROW_CLASS =
  "flex flex-none flex-wrap items-center justify-between gap-3 border-b border-[var(--glass-border-subtle)] px-5 py-2.5 sm:px-6";

/**
 * Where Chet opens on desktop: above the sidebar's tool row at its left edge, with the voice
 * panel's 6px gap and 8px clear of the window's edges, so the row's two entries open the same
 * way, and the row itself left live. Measured against the dialog's own overlay, which follows the
 * visible viewport. Null when the row is not on screen; the dialog then opens centred.
 */
function useToolRowAnchor(
  active: boolean,
  panel: RefObject<HTMLDivElement | null>,
): ModalAnchor | null {
  const [anchor, setAnchor] = useState<ModalAnchor | null>(null);
  useLayoutEffect(() => {
    if (!active) return undefined;
    const read = () => {
      const box = panel.current?.parentElement?.getBoundingClientRect();
      const row = document
        .querySelector<HTMLElement>("aside [data-sidebar-tool-row]")
        ?.getBoundingClientRect();
      if (!box || !row || row.width <= 0 || row.height <= 0) {
        setAnchor(null);
        return;
      }
      // The voice panel's collision padding puts its left edge here, in line with the entries.
      const left = Math.max(8, Math.round(row.left - box.left));
      setAnchor({
        left,
        bottom: Math.round(box.bottom - row.top + 6),
        maxWidth: Math.round(box.width - left - 8),
        maxHeight: Math.round(row.top - 6 - box.top - 8),
        // The row stays live, so one press on the voice entry switches over, as one press on
        // Chet does from the voice panel, and the Chet entry closes Chet again.
        passThrough: {
          left: Math.round(row.left - box.left),
          top: Math.round(row.top - box.top),
          right: Math.round(row.right - box.left),
          bottom: Math.round(row.bottom - box.top),
        },
      });
    };
    read();
    window.addEventListener("resize", read);
    // The sidebar's resize handle reaches into the row, so the row can change width while Chet
    // is open; its pass-through area has to follow.
    const row = document.querySelector<HTMLElement>("aside [data-sidebar-tool-row]");
    const observer = row && typeof ResizeObserver !== "undefined" ? new ResizeObserver(read) : null;
    if (row) observer?.observe(row);
    return () => {
      window.removeEventListener("resize", read);
      observer?.disconnect();
    };
  }, [active, panel]);
  return active ? anchor : null;
}

function analystResultSignature(analyst: CodexVoiceSessionController["analyst"]): string {
  if (!analyst) return "";
  const completed = (analyst.manual_tasks || []).filter((task) => task.result).length;
  return `${analyst.generation}\n${completed}\n${analyst.last_result}`;
}

/**
 * Chet, the global assistant: its conversation, with the shared Analyst beside it. The realtime
 * voice is not here: it has its own entry and call panel, whoever it talks to. Closing only
 * hides the dialog; Chet's work and any call keep running.
 */
export function CodexVoiceAnalystModal({
  isOpen,
  isDark,
  isSmallScreen,
  controller,
  chet,
  settingsForm,
  onSettingsActiveChange,
  onClose,
  onOpenSource,
  onOpenGroupTerminal,
}: Props) {
  const { t } = useTranslation(["modals", "chat"]);
  const [analystExpanded, setAnalystExpanded] = useState(false);
  const [interrupt, setInterrupt] = useState<TerminalInterrupt | null>(null);
  const [recoveryOwners, setRecoveryOwners] = useState<ProcessRecoveryOwner[] | null>(null);
  // A command from an answer that names no Group waits here while the reader picks one.
  const [bringing, setBringing] = useState<string | null>(null);
  const terminalAvailable = useGroupTerminalAvailable();
  const hasGroups = useGroupStore((state) => state.groups.length > 0);
  // Chet and the Group picker close only once navigation may proceed: cancelled over
  // unsaved edits, both stay open and nothing is placed.
  const openTerminal =
    onOpenGroupTerminal && terminalAvailable && hasGroups
      ? (groupId: string, command: string) =>
          onOpenGroupTerminal(groupId, command, () => {
            setBringing(null);
            onClose();
          })
      : undefined;
  const bringToTerminal = openTerminal
    ? (command: string, groupId: string | null) => {
        const listed =
          !!groupId && useGroupStore.getState().groups.some((group) => group.group_id === groupId);
        if (groupId && listed) openTerminal(groupId, command);
        else setBringing(command);
      }
    : undefined;
  const [mobilePane, setMobilePane] = useState<MobilePane>("conversation");
  const [editing, setEditing] = useState(false);
  const refreshUnattended = useUnattendedStore((state) => state.refresh);
  useEffect(() => {
    if (isOpen) void refreshUnattended();
  }, [isOpen, refreshUnattended]);
  // Keep the parent on the modal stack so Escape returns focus to the key that opened Edit.
  const { modalRef } = useModalA11y(isOpen, onClose);
  const restart = useChetRestart(controller, chet);
  // A save that applied replaces whatever a restart reported before it.
  const savedNotice = settingsForm.saved;
  const clearLifecycleFeedback = chet.clearLifecycleFeedback;
  useEffect(() => {
    if (savedNotice) clearLifecycleFeedback();
  }, [savedNotice, clearLifecycleFeedback]);
  useChatObscuringView(isOpen);
  const anchor = useToolRowAnchor(isOpen && !isSmallScreen, modalRef);
  const [splitLayout, setSplitLayout] = useState(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return !isSmallScreen;
    }
    return window.matchMedia(VOICE_CONSOLE_SPLIT_MEDIA_QUERY).matches;
  });
  const analyst = controller.analyst;
  // After a failed turn the conversation may say that Chet tries again by itself. "Needs attention
  // before it can continue" would contradict that.
  const triesAgain = chet.status?.backoff && analyst?.phase === "needs_attention";
  const analystPhase = analyst && !triesAgain ? t(`codexVoiceAnalystPhase.${analyst.phase}`) : "";
  // The status names the running Chet's Runtime; the session read stands in only while it is
  // the same session.
  const runningRuntime =
    chet.status?.runtime ||
    (analyst?.runtime && analyst.generation === chet.status?.generation ? analyst.runtime : "");
  const runningRuntimeLabel = runningRuntime
    ? structuredVoiceRuntimeLabel(runningRuntime, "chet")
    : "";
  const analystVisible = isOpen && (splitLayout ? analystExpanded : mobilePane === "analyst");
  const terminalVisible = analystVisible && Boolean(analyst?.structured || analyst?.tui_ready);
  const analystProblem = codexVoiceAnalystReadinessProblem(t, controller.readiness);
  // Chet's runtime problem gets its readiness row unless the same words already show as the error.
  const showReadiness = Boolean(analystProblem) && analystProblem !== controller.analystError;
  const openEditor = () => setEditing(true);
  const attentionCount = analyst?.permissions?.length || 0;
  const analystErrorText =
    analyst?.phase === "needs_attention" ? analyst.last_error || controller.analystWarning : "";
  const resultSignature = analystResultSignature(analyst);
  const [seenResultSignature, setSeenResultSignature] = useState(resultSignature);
  if (analystVisible && seenResultSignature !== resultSignature) {
    setSeenResultSignature(resultSignature);
  }
  const hasNewResult =
    !analystVisible &&
    Boolean(analyst?.last_result || analyst?.manual_tasks?.length) &&
    resultSignature !== seenResultSignature;
  const analystNeedsLook =
    Boolean(analystProblem) || attentionCount > 0 || Boolean(analystErrorText) || hasNewResult;
  // A message opens in its Group, behind this dialog, so the dialog steps aside.
  const openSource = onOpenSource
    ? (groupId: string, eventId: string) => {
        onClose();
        onOpenSource(groupId, eventId);
      }
    : undefined;

  useEffect(() => {
    if (typeof window.matchMedia !== "function") return undefined;
    const query = window.matchMedia(VOICE_CONSOLE_SPLIT_MEDIA_QUERY);
    const update = () => setSplitLayout(query.matches);
    update();
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);

  // With the Activity hidden, Chet is as wide as its conversation pane beside the Activity: the
  // panel then holds only the conversation, and showing the Activity widens it to the right
  // without moving a line of it.
  const panelAnchor =
    anchor && splitLayout && !analystExpanded
      ? {
          ...anchor,
          width:
            PANEL_BORDERS +
            splitConversationWidth(Math.min(PANEL_WIDTH, anchor.maxWidth) - PANEL_BORDERS),
        }
      : anchor;

  return (
    <ModalFrame
      isOpen={isOpen}
      isDark={isDark}
      onClose={onClose}
      titleId="codex-voice-analyst-title"
      closeAriaLabel={t("chet.minimize")}
      closeIcon={<ChevronDownIcon size={18} aria-hidden="true" />}
      headerClassName={`!gap-1.5 !py-2 [&>div:first-child]:pr-0 [&>div:last-child]:gap-1 ${splitLayout ? "!px-3" : "!px-2 max-[350px]:!px-1 sm:!px-4"}`}
      panelClassName={
        anchor
          ? "h-[820px] w-[1180px] overflow-hidden"
          : "h-full w-full overflow-hidden sm:h-[min(820px,92vh)] sm:w-[min(1180px,97vw)]"
      }
      anchor={panelAnchor}
      modalRef={modalRef}
      title={
        <div className="flex items-center gap-1 sm:gap-2 @container/chetTitle">
          <ChetHead
            size={isSmallScreen ? 16 : 32}
            working={chet.working || controller.analystWorking}
            className="max-[350px]:hidden"
          />
          <h2 className="text-base font-semibold text-[var(--color-text-primary)]">
            {splitLayout ? (
              "Chet"
            ) : (
              <button
                type="button"
                data-chet-edit-key
                className="flex min-h-8 items-center gap-1 rounded-md hover:bg-[var(--glass-tab-bg)] focus-visible:outline-2 max-sm:min-h-11"
                title={t("modals:chet.edit.menu")}
                aria-label={t("modals:chet.edit.menu")}
                onClick={openEditor}
              >
                Chet
                <EditIcon size={16} aria-hidden="true" />
              </button>
            )}
          </h2>
          {splitLayout && (
            <ChetActivityToggle
              controller={controller}
              analystPhase={analystPhase}
              notReady={Boolean(analystProblem)}
              attentionCount={attentionCount}
              hasNewResult={hasNewResult}
              expanded={analystExpanded}
              onToggle={() => setAnalystExpanded((expanded) => !expanded)}
              lifecycle={chet.lifecycle}
            />
          )}
        </div>
      }
      headerActions={
        <>
          <ChetUnattendedSwitch />
          {!splitLayout && <ChetHeadActions controller={controller} chet={chet} />}
        </>
      }
    >
      <div className="relative flex min-h-0 flex-1 flex-col overflow-x-hidden overflow-y-auto">
        {controller.refreshError && !controller.owned ? (
          <div data-codex-voice-status-read className={NOTICE_ROW_CLASS} role="status">
            <SettingsNotice tone="warning" className="flex-1 basis-60 break-words">
              {controller.refreshError}
            </SettingsNotice>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              data-lcd-key
              disabled={controller.checking}
              onClick={() => void controller.refresh()}
            >
              {t("common:retry")}
            </Button>
          </div>
        ) : null}
        {controller.analystError ? (
          <div className={NOTICE_ROW_CLASS} role="alert">
            <SettingsNotice tone="error" role={null} className="flex-1 basis-60 break-words">
              {controller.analystError}
            </SettingsNotice>
            <div className="flex max-w-full shrink-0 flex-wrap items-center gap-2">
              {analystProblem && !showReadiness && (
                <Button type="button" variant="secondary" size="sm" onClick={openEditor}>
                  {t("codexVoiceOpenSettings")}
                </Button>
              )}
              <Button
                type="button"
                variant="ghost"
                size="sm"
                data-lcd-key
                onClick={controller.clearAnalystError}
              >
                {t("codexVoiceDismissError")}
              </Button>
            </div>
          </div>
        ) : null}

        {chet.status?.restart_required ? (
          <div className={NOTICE_ROW_CLASS} data-chet-restart-required>
            <SettingsNotice tone="warning" className="flex-1 basis-60 break-words">
              {t("chet.restartRequired.notice", {
                runtime: runningRuntimeLabel || t("chet.restartRequired.unknownRuntime"),
              })}
            </SettingsNotice>
            <Button
              type="button"
              variant="secondary"
              size="sm"
              disabled={
                chet.lifecycleAction !== null || controller.isEngaged || !chet.status?.generation
              }
              title={controller.isEngaged ? t("chet.callHoldsChet") : undefined}
              onClick={restart}
            >
              {chet.lifecycleAction === "restart" ? t("chet.restarting") : t("actors:relaunch")}
            </Button>
          </div>
        ) : null}
        {chet.restartOutcome ? (
          <div className={NOTICE_ROW_CLASS} role="status" data-chet-restarted>
            <SettingsNotice role={null} className="flex-1 basis-60 break-words">
              {t(
                chet.restartOutcome.discarded_work
                  ? "chet.restarted.discarded"
                  : chet.restartOutcome.started_new_session
                    ? "chet.restarted.newSession"
                    : "chet.restarted.sameSession",
              )}
            </SettingsNotice>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              data-lcd-key
              onClick={chet.clearLifecycleFeedback}
            >
              {t("codexVoiceDismissError")}
            </Button>
          </div>
        ) : null}

        {showReadiness ? (
          <div
            data-codex-voice-readiness
            className="flex flex-none flex-wrap items-start gap-x-4 gap-y-2 border-b border-[var(--glass-border-subtle)] px-4 py-2.5 text-sm sm:px-6"
          >
            <ChetReadinessRows analystProblem={analystProblem} />
            <Button
              type="button"
              variant="ghost"
              size="sm"
              data-lcd-key
              disabled={controller.checking}
              onClick={() => void controller.refresh()}
            >
              {t("settings:voiceSettings.refresh")}
            </Button>
            <Button
              type="button"
              variant="secondary"
              size="sm"
              className="flex-none"
              onClick={openEditor}
            >
              {t("codexVoiceOpenSettings")}
            </Button>
          </div>
        ) : null}

        <div className="flex min-h-0 flex-1 flex-col" data-codex-voice-console="true">
          {!splitLayout && (
            <UnderlineTabs
              className="flex-none"
              ariaLabel="Chet"
              fill
              tabs={(["conversation", "analyst"] as const).map((pane) => {
                const marked = pane === "analyst" && analystNeedsLook && mobilePane !== "analyst";
                return {
                  id: pane,
                  // The panes keep the ids the split layout already points at.
                  panelId:
                    pane === "conversation"
                      ? "codex-voice-conversation-pane"
                      : "codex-voice-analyst-pane",
                  label: (
                    <span className="inline-flex items-center justify-center gap-1.5">
                      {t(pane === "conversation" ? "chet.conversation" : "chet.activity")}
                      {marked ? (
                        <>
                          <span
                            data-codex-voice-analyst-dot
                            data-status-dot="attention"
                            className="h-1.5 w-1.5 rounded-full bg-amber-500"
                            aria-hidden="true"
                          />
                          <span className="sr-only"> · {t("codexVoiceAnalystHasUpdates")}</span>
                        </>
                      ) : null}
                    </span>
                  ),
                };
              })}
              activeId={mobilePane}
              onChange={(pane) => setMobilePane(pane as typeof mobilePane)}
            />
          )}

          <CodexVoiceSplitLayout
            enabled={splitLayout && analystExpanded}
            active={isOpen}
            conversation={
              <ChetConversationPane
                controller={controller}
                chet={chet}
                isDark={isDark}
                visible={splitLayout || mobilePane === "conversation"}
                desktopActivity={splitLayout ? (analystExpanded ? "open" : "closed") : undefined}
                activityError={
                  splitLayout && !analystExpanded && analystErrorText !== controller.analystError
                    ? analystErrorText
                    : undefined
                }
                onReviewRecovery={setRecoveryOwners}
                onOpenGroupMessage={openSource}
                onBringToTerminal={bringToTerminal}
              />
            }
            analyst={
              <CodexVoiceAnalystPane
                controller={controller}
                analystPhase={analystPhase}
                visible={analystVisible}
                terminalVisible={terminalVisible}
                onInterruptChange={splitLayout ? setInterrupt : undefined}
                isDark={isDark}
                notReady={Boolean(analystProblem)}
                chet={chet}
              />
            }
          />
        </div>
      </div>
      {splitLayout && (
        <ChetActionBar
          controller={controller}
          chet={chet}
          onEdit={openEditor}
          interrupt={
            terminalVisible &&
            interrupt &&
            interrupt.generation === chet.status?.generation &&
            !chet.status.restart_required
              ? interrupt.sendInterrupt
              : undefined
          }
        />
      )}
      <ChetEditDialog
        isOpen={isOpen && editing}
        isDark={isDark}
        form={settingsForm}
        controller={controller}
        status={chet.status}
        onActiveChange={onSettingsActiveChange}
        onClose={() => setEditing(false)}
      />
      <ProcessRecoveryDialog
        isOpen={recoveryOwners !== null}
        owners={recoveryOwners || []}
        isDark={isDark}
        onClose={() => setRecoveryOwners(null)}
      />
      {bringing !== null && openTerminal ? (
        <GroupTerminalTargetDialog
          command={bringing}
          isDark={isDark}
          onCancel={() => setBringing(null)}
          onChoose={(groupId) => openTerminal(groupId, bringing)}
        />
      ) : null}
    </ModalFrame>
  );
}
