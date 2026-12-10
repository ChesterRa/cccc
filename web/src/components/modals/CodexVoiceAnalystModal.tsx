import { useEffect, useState } from "react";
import { UnderlineTabs } from "../ui/underline-tabs";
import { useTranslation } from "react-i18next";
import {
  CodexVoiceAnalystPane,
  CodexVoiceAnalystSummaryBar,
} from "../../features/codexVoice/CodexVoiceConsolePanes";
import { CodexVoiceSplitLayout } from "../../features/codexVoice/CodexVoiceSplitLayout";
import { useGroupStore, useModalStore } from "../../stores";
import { CodexVoiceMessageSources } from "../../features/codexVoice/CodexVoiceMessageSources";
import {
  voicePhaseDotState,
  voicePhaseHasLocalActivity,
} from "../../features/codexVoice/codexVoicePhase";
import {
  codexVoiceAnalystReadinessProblem,
  codexVoiceCallReadinessProblem,
  codexVoiceCallStatus,
  codexVoiceDisplayIdentity,
} from "../../features/codexVoice/codexVoiceControllerText";
import type { CodexVoiceSessionController } from "../../features/codexVoice/useCodexVoiceSessionController";
import { ChetHead } from "../../features/chet/ChetHead";
import { ChetReadinessRows } from "../../features/chet/ChetReadinessRows";
import { ChetConversationPane, ChetStopWorkButton } from "../../features/chet/ChetConversationPane";
import type { ChetConversation } from "../../features/chet/useChetConversation";
import type { ProcessRecoveryOwner } from "../../services/api/processRecovery";
import { useModalA11y } from "../../hooks/useModalA11y";
import {
  ChevronDownIcon,
  MicrophoneIcon,
  MicrophoneOffIcon,
  SettingsIcon,
  StopIcon,
  VoiceWaveformIcon,
  VolumeIcon,
} from "../Icons";
import { Button } from "../ui/button";
import { IconButton } from "../ui/icon-button";
import { Switch } from "../ui/switch";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import { ModalFrame } from "./ModalFrame";
import { useChatObscuringView } from "../../hooks/useChatObscuringView";
import { ProcessRecoveryDialog } from "./ProcessRecoveryDialog";
import { useGroupTerminalAvailable } from "../../features/groupTerminal/groupTerminalAccess";
import { GroupTerminalTargetDialog } from "../../features/groupTerminal/GroupTerminalTargetDialog";
import { SettingsNotice } from "./settings/SettingsKit";
import { VoiceProviderSelect } from "../../features/codexVoice/VoiceProviderSelect";
import { SpeakingVoiceSelect } from "../../features/codexVoice/SpeakingVoiceSelect";
import { CHET_TARGET } from "../../stores/useVoiceTargetStore";

type Props = {
  isOpen: boolean;
  isDark: boolean;
  isSmallScreen: boolean;
  controller: CodexVoiceSessionController;
  chet: ChetConversation;
  onClose: () => void;
  onOpenSource?: (groupId: string, eventId: string) => void;
  /** Opens a Group's terminal with a command beside it; `beforeLeave` runs once it may. */
  onOpenGroupTerminal?: (groupId: string, command: string, beforeLeave?: () => void) => void;
};

type MobilePane = "conversation" | "analyst";
const VOICE_CONSOLE_SPLIT_MEDIA_QUERY = "(min-width: 1024px)";
const IN_CALL_PHASES = new Set(["listening", "responding", "speaking", "analysing"]);
const NOTICE_ROW_CLASS =
  "flex flex-none flex-wrap items-center justify-between gap-3 border-b border-[var(--glass-border-subtle)] px-5 py-2.5 sm:px-6";

function analystResultSignature(analyst: CodexVoiceSessionController["analyst"]): string {
  if (!analyst) return "";
  const completed = (analyst.manual_tasks || []).filter((task) => task.result).length;
  return `${analyst.generation}\n${completed}\n${analyst.last_result}`;
}

/**
 * Chet, the global assistant: typed and spoken requests in one conversation, with the
 * shared Analyst beside it. Closing only hides the dialog; work and calls keep running.
 */
export function CodexVoiceAnalystModal({
  isOpen,
  isDark,
  isSmallScreen,
  controller,
  chet,
  onClose,
  onOpenSource,
  onOpenGroupTerminal,
}: Props) {
  const { t } = useTranslation(["modals", "chat"]);
  const [analystExpanded, setAnalystExpanded] = useState(false);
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
  const openSettings = useModalStore((state) => state.openCodexVoiceSettings);
  const openSettingsTarget = useModalStore((state) => state.openSettingsTarget);
  const [mobilePane, setMobilePane] = useState<MobilePane>("conversation");
  const unattended = useUnattendedStore((state) => state.unattended);
  const unattendedSaving = useUnattendedStore((state) => state.saving);
  const unattendedError = useUnattendedStore((state) => state.error);
  const refreshUnattended = useUnattendedStore((state) => state.refresh);
  const setUnattended = useUnattendedStore((state) => state.setEnabled);
  useEffect(() => {
    if (isOpen) void refreshUnattended();
  }, [isOpen, refreshUnattended]);
  const { modalRef } = useModalA11y(isOpen, onClose);
  useChatObscuringView(isOpen);
  const [splitLayout, setSplitLayout] = useState(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return !isSmallScreen;
    }
    return window.matchMedia(VOICE_CONSOLE_SPLIT_MEDIA_QUERY).matches;
  });
  const analyst = controller.analyst;
  // A call needs only the voice connection; a problem with Chet's runtime shows in its rows.
  const callStatus = codexVoiceCallStatus(controller);
  const phaseLabel = t(callStatus.labelKey);
  const identity = codexVoiceDisplayIdentity(controller);
  const providerLabel = t(`codexVoiceProviders.${identity.provider}`);
  const analystPhase = analyst ? t(`codexVoiceAnalystPhase.${analyst.phase}`) : "";
  const analystVisible = isOpen && (splitLayout ? analystExpanded : mobilePane === "analyst");
  const terminalVisible = analystVisible && Boolean(analyst?.structured || analyst?.tui_ready);
  const callProblem = codexVoiceCallReadinessProblem(t, controller.readiness);
  const analystProblem = codexVoiceAnalystReadinessProblem(t, controller.readiness);
  const callBlocked = callStatus.blocked;
  // A call that is not ready yet is noted beside the voice controls; the full readiness
  // list is for an Analyst problem, which stops Chet's work and text even when a call can start.
  const showReadiness =
    Boolean(analystProblem) &&
    (!controller.error ||
      (callProblem !== controller.error && analystProblem !== controller.error));
  const openProblemSettings = () =>
    openSettingsTarget({
      scope: "global",
      tab: "voice",
      voiceSection: "realtime",
      voiceAnalyst: !!analystProblem,
    });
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
  const callAnnouncement = controller.externalCall
    ? phaseLabel
    : IN_CALL_PHASES.has(controller.phase)
      ? t("codexVoiceInCall")
      : controller.phase === "failed" || controller.checking
        ? ""
        : phaseLabel;
  const touchTarget = "max-sm:min-h-11 pointer-coarse:min-h-11";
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

  const dotState = callBlocked
    ? "attention"
    : voicePhaseDotState(controller.phase, controller.externalCall);
  const callDot = (
    <span
      data-status-motion={
        !callBlocked &&
        voicePhaseHasLocalActivity(controller.phase, {
          microphoneMuted: controller.microphoneMuted,
          externalCall: controller.externalCall,
          playbackBlocked: controller.playbackBlocked,
        })
          ? "working"
          : undefined
      }
      data-status-dot={dotState}
      className={`h-2 w-2 flex-none ${!callBlocked && dotState === "attention" ? "animate-pulse" : ""}`}
      aria-hidden="true"
    />
  );

  // Before a call: what the next call uses. During one: who is speaking and how it goes.
  const voiceStatus = controller.isEngaged ? (
    <div className="flex min-w-0 items-center gap-1.5 text-xs text-[var(--color-text-muted)]">
      {callDot}
      <span
        className="min-w-0 truncate"
        title={[providerLabel, identity.voice, phaseLabel].filter(Boolean).join(" · ")}
      >
        {[providerLabel, identity.voice, phaseLabel].filter(Boolean).join(" · ")}
      </span>
    </div>
  ) : (
    <>
      {/* Phones keep these choices in Settings, so the composer stays one row. */}
      <VoiceProviderSelect
        controller={controller}
        className={`min-h-9 max-w-full text-xs max-sm:hidden ${touchTarget}`}
      />
      <SpeakingVoiceSelect
        controller={controller}
        className={`min-h-9 max-w-full rounded-lg border border-[var(--color-border-secondary)] bg-[var(--color-bg-primary)] px-2 text-xs text-[var(--color-text-primary)] max-sm:hidden ${touchTarget}`}
      />
      {callBlocked ? (
        <button
          type="button"
          className="flex min-w-0 items-center gap-1.5 rounded text-left text-xs text-amber-700 hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-border-focus)] dark:text-amber-300"
          data-status-tone="warning"
          title={callProblem || phaseLabel}
          onClick={openProblemSettings}
        >
          {callDot}
          {/* On phones the buttons beside it leave less than one line; two lines fit the row. */}
          <span className="max-sm:line-clamp-2 sm:truncate">{phaseLabel}</span>
        </button>
      ) : controller.checking ? (
        <span className="flex min-w-0 items-center gap-1.5 text-xs text-[var(--color-text-muted)]">
          {callDot}
          <span className="truncate">{phaseLabel}</span>
        </span>
      ) : null}
    </>
  );

  const voiceActions = controller.isEngaged ? (
    <>
      {controller.owned ? (
        <IconButton
          type="button"
          variant="ghost"
          size="sm"
          data-lcd-key
          className="max-sm:h-11 max-sm:w-11"
          onClick={controller.toggleMicrophone}
          disabled={controller.isStarting || controller.phase === "stopping"}
          label={controller.microphoneMuted ? t("codexVoiceUnmute") : t("codexVoiceMute")}
          aria-pressed={controller.microphoneMuted}
        >
          {controller.microphoneMuted ? (
            <MicrophoneOffIcon size={17} />
          ) : (
            <MicrophoneIcon size={17} />
          )}
        </IconButton>
      ) : null}
      <Button
        type="button"
        variant="secondary"
        size="sm"
        data-lcd-key
        onClick={() => void controller.disconnect()}
        disabled={controller.phase === "stopping"}
        className="text-rose-500 max-sm:min-h-11"
      >
        <StopIcon size={15} aria-hidden="true" />
        {controller.externalCall ? t("codexVoiceStopExisting") : t("codexVoiceStop")}
      </Button>
    </>
  ) : (
    <Button
      type="button"
      variant="secondary"
      size="sm"
      data-lcd-key
      className="max-sm:min-h-11"
      // Chet's console calls Chet, whoever the sidebar's voice key would call.
      onClick={() => void controller.start(CHET_TARGET)}
      disabled={controller.checking || controller.isStarting}
    >
      <VoiceWaveformIcon size={15} aria-hidden="true" />
      {controller.isStarting
        ? t("codexVoiceStarting")
        : t("chat:voiceTarget.start", { target: "Chet" })}
    </Button>
  );

  return (
    <ModalFrame
      isOpen={isOpen}
      isDark={isDark}
      onClose={onClose}
      titleId="codex-voice-analyst-title"
      closeAriaLabel={t("chet.minimize")}
      closeIcon={<ChevronDownIcon size={18} aria-hidden="true" />}
      headerClassName="!gap-2 !px-3 !py-2 sm:!px-4 [&>div:first-child]:pr-0 [&>div:last-child]:gap-1"
      panelClassName="h-full w-full overflow-hidden sm:h-[min(820px,92vh)] sm:w-[min(1180px,97vw)]"
      modalRef={modalRef}
      title={
        <div className="flex min-w-0 flex-wrap items-baseline gap-x-2">
          {/* Same title scale as the other dialogs: title in the base size, its context
              line one step smaller. The head uses the sidebar entry's size; its pixel
              grid only comes in whole sizes (16 or 32). */}
          <ChetHead
            size={32}
            working={chet.working || controller.analystWorking}
            className="self-center"
          />
          <h2 className="text-base font-semibold text-[var(--color-text-primary)]">Chet</h2>
          <span className="truncate text-sm text-[var(--color-text-secondary)]">
            {t("chet.subtitle")}
          </span>
          <span className="sr-only" aria-live="polite" aria-atomic="true">
            {isOpen ? callAnnouncement : ""}
          </span>
        </div>
      }
      headerActions={
        <>
          <label
            className="flex cursor-pointer items-center gap-1.5 text-xs text-[var(--color-text-secondary)]"
            title={
              unattendedError
                ? t("chet.unattendedFailed", { error: unattendedError })
                : t("chet.unattendedHint")
            }
            data-unattended={unattended?.enabled ? "on" : "off"}
          >
            <span className={unattendedError ? "text-rose-500" : undefined}>
              {t("chet.unattended")}
            </span>
            <Switch
              checked={Boolean(unattended?.enabled)}
              disabled={!unattended || unattendedSaving}
              onChange={(event) => void setUnattended(event.target.checked)}
              aria-label={t("chet.unattended")}
            />
          </label>
          <IconButton
            type="button"
            variant="ghost"
            size="sm"
            data-lcd-key
            className="max-sm:h-11 max-sm:w-11"
            onClick={openSettings}
            label={t("codexVoiceSettings")}
          >
            <SettingsIcon size={17} />
          </IconButton>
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
        {controller.error ? (
          <div className={NOTICE_ROW_CLASS} role="alert">
            <SettingsNotice tone="error" role={null} className="flex-1 basis-60 break-words">
              {controller.error}
            </SettingsNotice>
            <div className="flex max-w-full shrink-0 flex-wrap items-center gap-2">
              {analystProblem && !showReadiness && (
                <Button type="button" variant="secondary" size="sm" onClick={openProblemSettings}>
                  {t("codexVoiceOpenSettings")}
                </Button>
              )}
              {controller.recoveryOwners.length > 0 ? (
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  data-lcd-key
                  onClick={() => setRecoveryOwners(controller.recoveryOwners)}
                >
                  {t("codexVoiceReviewRecoveryRecords")}
                </Button>
              ) : null}
              <Button
                type="button"
                variant="ghost"
                size="sm"
                data-lcd-key
                onClick={controller.clearError}
              >
                {t("codexVoiceDismissError")}
              </Button>
            </div>
          </div>
        ) : null}

        {controller.playbackBlocked && controller.owned ? (
          <div className={NOTICE_ROW_CLASS}>
            <SettingsNotice tone="warning" className="flex-1 basis-60">
              {t("codexVoicePlaybackBlocked")}
            </SettingsNotice>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              data-lcd-key
              onClick={controller.resumeAudio}
            >
              <VolumeIcon size={15} />
              {t("codexVoiceResumeAudio")}
            </Button>
          </div>
        ) : null}

        {showReadiness ? (
          <div
            data-codex-voice-readiness
            className="flex flex-none flex-wrap items-start gap-x-4 gap-y-2 border-b border-[var(--glass-border-subtle)] px-4 py-2.5 text-sm sm:px-6"
          >
            <ChetReadinessRows
              readiness={controller.readiness}
              callProblem={callProblem}
              analystProblem={analystProblem}
            />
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
              onClick={openProblemSettings}
            >
              {t("codexVoiceOpenSettings")}
            </Button>
          </div>
        ) : null}

        {controller.notificationPaused && controller.isEngaged ? (
          <div role="status" className={NOTICE_ROW_CLASS}>
            <SettingsNotice tone="warning">{t("voicePreferences.paused")}</SettingsNotice>
          </div>
        ) : null}
        <div className="flex min-h-0 flex-1 flex-col" data-codex-voice-console="true">
          <UnderlineTabs
            className="flex-none lg:hidden"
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

          <CodexVoiceSplitLayout
            enabled={splitLayout && analystExpanded}
            active={isOpen}
            conversation={
              <ChetConversationPane
                controller={controller}
                chet={chet}
                isDark={isDark}
                visible={splitLayout || mobilePane === "conversation"}
                analystExpanded={analystExpanded}
                onToggleAnalyst={() => setAnalystExpanded((expanded) => !expanded)}
                onReviewRecovery={setRecoveryOwners}
                onOpenGroupMessage={openSource}
                onBringToTerminal={bringToTerminal}
                voiceStatus={voiceStatus}
                voiceActions={voiceActions}
                analystBar={
                  analystExpanded ? null : (
                    <CodexVoiceAnalystSummaryBar
                      controller={controller}
                      analystPhase={analystPhase}
                      notReady={Boolean(analystProblem)}
                      attentionCount={attentionCount}
                      errorText={analystErrorText}
                      hasNewResult={hasNewResult}
                      onExpand={() => setAnalystExpanded(true)}
                      actions={
                        controller.analystWorking ? (
                          <ChetStopWorkButton controller={controller} />
                        ) : null
                      }
                    />
                  )
                }
                sources={
                  <CodexVoiceMessageSources
                    active={isOpen}
                    outputStatus={controller.owned ? controller.outputStatus : undefined}
                    onOpenSource={openSource}
                  />
                }
              />
            }
            analyst={
              <div className={splitLayout && !analystExpanded ? "hidden" : "contents"}>
                <CodexVoiceAnalystPane
                  controller={controller}
                  analystPhase={analystPhase}
                  visible={mobilePane === "analyst"}
                  terminalVisible={terminalVisible}
                  isDark={isDark}
                  notReady={Boolean(analystProblem)}
                />
              </div>
            }
          />
        </div>
      </div>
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
