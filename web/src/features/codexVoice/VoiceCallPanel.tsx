import { useEffect, useRef, useState, type ReactElement } from "react";
import { useTranslation } from "react-i18next";
import { CodexVoiceCallLog } from "../../components/layout/CodexVoiceCallLog";
import { CodexVoiceMessageSources } from "./CodexVoiceMessageSources";
import { CloseIcon, StopIcon, VoiceWaveformIcon, VolumeIcon } from "../../components/Icons";
import { ProcessRecoveryDialog } from "../../components/modals/ProcessRecoveryDialog";
import { SettingsNotice } from "../../components/modals/settings/SettingsKit";
import { Button } from "../../components/ui/button";
import { Dialog, DialogContent, DialogTitle } from "../../components/ui/dialog";
import { IconButton } from "../../components/ui/icon-button";
import { Popover, PopoverAnchor, PopoverContent } from "../../components/ui/popover";
import type { ProcessRecoveryOwner } from "../../services/api/processRecovery";
import { sameVoiceTarget, useVoiceTargetStore } from "../../stores/useVoiceTargetStore";
import {
  codexVoiceCallReadinessProblem,
  codexVoiceCallStatus,
  codexVoiceDisplayIdentity,
} from "./codexVoiceControllerText";
import type { ChetDim } from "../chet/chetLifecycle";
import { microphoneNeedsSecureContext } from "./codexVoiceMedia";
import { SpeakingVoiceSelect } from "./SpeakingVoiceSelect";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";
import { voiceCallState } from "./voiceCallView";
import { VoiceMuteKey } from "./VoiceMuteKey";
import { VoiceProviderSelect } from "./VoiceProviderSelect";
import { VoiceTargetList } from "./VoiceTargetPicker";
import { voiceTargetLabel } from "./voiceTargetText";

type Props = {
  controller: CodexVoiceSessionController;
  open: boolean;
  onClose: () => void;
  /** Desktop: a panel opened above the sidebar's tool row (the anchor); phones: a bottom sheet. */
  presentation: "anchored" | "sheet";
  isDark: boolean;
  /** Starts a call with the chosen target, as the entry's start always has. */
  onStart: () => void;
  onOpenMessage?: (groupId: string, eventId: string) => void;
  /** Opens a message the voice announces, in its Group; available with or without a call. */
  onOpenSource?: (groupId: string, eventId: string) => void;
  /** Opens Chet, where a request the call gave it that ended without an answer can be read. */
  onOpenChet?: () => void;
  onOpenVoiceSettings?: () => void;
  /** Chet is not running; its row in the list shows it. */
  chetDim?: ChetDim | null;
  /** The anchor for the desktop panel: the sidebar's tool row. */
  children?: ReactElement;
};

/**
 * Everything about the realtime call that the sidebar's row has no room for: who the voice talks
 * to in full, switching, this call's service and voice, what it handed off and the transcript,
 * and starting or ending it. Closing the panel leaves the call running.
 */
export function VoiceCallPanel({
  controller,
  open,
  onClose,
  presentation,
  isDark,
  onStart,
  onOpenMessage,
  onOpenSource,
  onOpenChet,
  onOpenVoiceSettings,
  chetDim = null,
  children,
}: Props) {
  const { t } = useTranslation(["chat", "modals"]);
  const [recoveryOwners, setRecoveryOwners] = useState<ProcessRecoveryOwner[] | null>(null);
  // Closing by a click elsewhere leaves focus where the user clicked; any other close returns it
  // to the voice entry, the panel's trigger.
  const clickedOutside = useRef(false);
  // The recovery review takes the panel's place, so a phone never stacks two modal layers; it
  // returns to the panel when done, and goes with the panel when the panel is closed.
  const reviewing = recoveryOwners !== null;
  const panelOpen = open && !reviewing;
  useEffect(() => {
    if (!open) setRecoveryOwners(null);
  }, [open]);
  const body = (
    <PanelBody
      controller={controller}
      isDark={isDark}
      onClose={onClose}
      onStart={() => {
        onClose();
        onStart();
      }}
      onOpenMessage={onOpenMessage}
      onOpenSource={onOpenSource}
      onOpenChet={onOpenChet}
      sourcesActive={panelOpen}
      onOpenVoiceSettings={onOpenVoiceSettings}
      onReviewRecovery={setRecoveryOwners}
      showClose={presentation === "anchored"}
      chetDim={chetDim}
    />
  );
  const recovery = (
    <ProcessRecoveryDialog
      isOpen={open && reviewing}
      owners={recoveryOwners || []}
      isDark={isDark}
      onClose={() => setRecoveryOwners(null)}
    />
  );
  if (presentation === "sheet") {
    return (
      <>
        <Dialog open={panelOpen} onOpenChange={(next) => (next ? undefined : onClose())}>
          <DialogContent
            className="bottom-0 left-0 top-auto flex max-h-[85dvh] w-full translate-x-0 translate-y-0 flex-col rounded-b-none rounded-t-2xl pb-[max(1rem,env(safe-area-inset-bottom))]"
            data-voice-call-panel="sheet"
            onCloseAutoFocus={(event) => {
              // Handing over to the recovery review leaves focus to that dialog.
              if (reviewing) event.preventDefault();
            }}
          >
            <DialogTitle className="px-4 pb-1 pt-4 text-base">
              {t("voiceTarget.sheetTitle")}
            </DialogTitle>
            {body}
          </DialogContent>
        </Dialog>
        {recovery}
      </>
    );
  }
  return (
    <>
      <Popover open={panelOpen} onOpenChange={(next) => (next ? undefined : onClose())}>
        {children ? <PopoverAnchor asChild>{children}</PopoverAnchor> : null}
        <PopoverContent
          side="top"
          align="start"
          sideOffset={6}
          collisionPadding={8}
          // Capped by the room above the anchor, so a short window never pushes the title and
          // close key off the top.
          className="flex max-h-[min(640px,var(--radix-popover-content-available-height))] w-[min(480px,calc(100vw-1.5rem))] flex-col overflow-hidden p-0"
          data-voice-call-panel="anchored"
          aria-label={t("voiceTarget.sheetTitle")}
          onOpenAutoFocus={() => {
            clickedOutside.current = false;
          }}
          onPointerDownOutside={(event) => {
            // The voice entry toggles the panel itself; its hang-up ends the call in place.
            const target = event.target instanceof Element ? event.target : null;
            if (target?.closest("[data-voice-dock-zone]")) event.preventDefault();
            else clickedOutside.current = true;
          }}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            if (!clickedOutside.current && !reviewing)
              document
                .querySelector<HTMLElement>("[data-sidebar-tool-row] [data-voice-entry]")
                ?.focus();
          }}
        >
          {body}
        </PopoverContent>
      </Popover>
      {recovery}
    </>
  );
}

function PanelBody({
  controller,
  isDark,
  onClose,
  onStart,
  onOpenMessage,
  onOpenSource,
  onOpenChet,
  sourcesActive,
  onOpenVoiceSettings,
  onReviewRecovery,
  showClose,
  chetDim,
}: {
  controller: CodexVoiceSessionController;
  isDark: boolean;
  onClose: () => void;
  onStart: () => void;
  onOpenMessage?: (groupId: string, eventId: string) => void;
  onOpenSource?: (groupId: string, eventId: string) => void;
  onOpenChet?: () => void;
  /** The announced messages are read only while the panel shows. */
  sourcesActive: boolean;
  onOpenVoiceSettings?: () => void;
  onReviewRecovery: (owners: ProcessRecoveryOwner[]) => void;
  showClose: boolean;
  chetDim: ChetDim | null;
}) {
  const { t } = useTranslation(["chat", "modals"]);
  // The shared voice helpers read their words from the modals namespace.
  const { t: modalsT } = useTranslation("modals");
  const idleReset = useVoiceTargetStore((state) => state.idleReset);
  const state = voiceCallState(controller);
  const engaged = controller.isEngaged;
  const target = controller.target;
  const targetLabel = voiceTargetLabel(t, target);
  const callStatus = codexVoiceCallStatus(controller);
  const phaseLabel = t(`modals:${callStatus.labelKey}`);
  const identity = codexVoiceDisplayIdentity(controller);
  const providerLabel = t(`modals:codexVoiceProviders.${identity.provider}`);
  const readinessProblem = engaged
    ? ""
    : codexVoiceCallReadinessProblem(modalsT, controller.readiness);
  const stopLabel = t("voiceCall.endCall");
  const openSettings = onOpenVoiceSettings
    ? () => {
        onClose();
        onOpenVoiceSettings();
      }
    : undefined;
  const settingsLink = openSettings ? (
    <button
      type="button"
      onClick={openSettings}
      className="flex-none text-xs text-[var(--color-text-primary)] underline underline-offset-2 outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-accent-primary)]"
      data-voice-settings-link
    >
      {t("voiceCall.voiceSettings")}
    </button>
  ) : null;
  const ownedCall = engaged && Boolean(controller.owned);
  // This page's last call keeps its log, transcript and links until the next start (the
  // controller clears them then; a reload loses them). Another tab's call shows none of it.
  const lastCall =
    !engaged && (controller.callLog.length > 0 || controller.conversation.length > 0);
  // Over plain HTTP the browser gives no microphone, and nothing on this page can change that;
  // the notice above says to open CCCC over HTTPS.
  const insecure = microphoneNeedsSecureContext();
  const startLabel = controller.isStarting
    ? t("modals:codexVoiceStarting")
    : t("voiceTarget.start", { target: targetLabel });
  return (
    <div className="flex min-h-0 flex-1 flex-col text-sm" data-voice-call-panel-body>
      {showClose ? (
        <div className="flex items-center gap-2 border-b border-[var(--glass-border-subtle)] px-4 py-2.5">
          <span className="text-sm font-semibold text-[var(--color-text-primary)]">
            {t("voiceTarget.sheetTitle")}
          </span>
          <IconButton
            type="button"
            variant="ghost"
            size="sm"
            className="ml-auto"
            label={t("common:close")}
            onClick={onClose}
          >
            <CloseIcon size={14} />
          </IconButton>
        </div>
      ) : null}
      <div className="scrollbar-subtle min-h-0 flex-1 overflow-y-auto" data-voice-call-panel-scroll>
        {engaged ? (
          <div
            className="mx-4 mt-3 flex items-center gap-2 border border-[var(--color-text-primary)] bg-[var(--color-bg-primary)] px-3 py-2.5"
            data-voice-call-current
          >
            <span className="min-w-0 flex-1 leading-tight">
              <span className="block break-words font-semibold text-[var(--color-text-primary)]">
                {targetLabel}
              </span>
              <span
                className={
                  state === "listening" && controller.microphoneMuted
                    ? "text-xs text-amber-800 dark:text-amber-300"
                    : state === "listening" || state === "speaking"
                      ? "text-xs text-emerald-700 dark:text-emerald-400"
                      : "text-xs text-[var(--color-text-muted)]"
                }
              >
                {state === "elsewhere" ? t("modals:codexVoiceActiveElsewhere") : phaseLabel}
              </span>
            </span>
            <VoiceMuteKey controller={controller} />
            <Button
              type="button"
              variant="secondary"
              size="sm"
              data-lcd-key
              onClick={() => void controller.disconnect()}
              disabled={controller.phase === "stopping"}
              className="text-rose-600 dark:text-rose-400"
            >
              <StopIcon size={14} aria-hidden="true" />
              {stopLabel}
            </Button>
          </div>
        ) : null}
        {state === "switching" && controller.switching ? (
          <p
            className="mx-4 mt-2 border border-dashed border-amber-600 px-2 py-1 text-xs text-amber-800 dark:border-amber-400 dark:text-amber-300"
            data-voice-call-switching
          >
            {t("voiceTarget.switching", {
              target: voiceTargetLabel(t, controller.switching.target),
            })}
          </p>
        ) : null}
        {engaged ? (
          <div className="mx-4 mt-2 flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
            <span className="min-w-0 flex-1 truncate">
              {t("voiceCall.thisCall", { provider: providerLabel, voice: identity.voice || "—" })}
            </span>
            {settingsLink}
          </div>
        ) : null}

        {!engaged && controller.endNotice ? (
          <div className="mx-4 mt-3" role="status" data-voice-call-end-notice>
            <SettingsNotice tone="info">{controller.endNotice}</SettingsNotice>
          </div>
        ) : null}
        {controller.refreshError && !controller.owned ? (
          <div
            className="mx-4 mt-3 flex items-start gap-2"
            role="status"
            data-codex-voice-status-read
          >
            <SettingsNotice tone="warning" className="flex-1 break-words">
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
          <div className="mx-4 mt-3 space-y-2" role="alert">
            <SettingsNotice tone="error" role={null} className="break-words">
              {controller.error}
            </SettingsNotice>
            <div className="flex flex-wrap gap-2">
              {controller.recoveryOwners.length > 0 ? (
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  data-lcd-key
                  onClick={() => onReviewRecovery(controller.recoveryOwners)}
                >
                  {t("modals:codexVoiceReviewRecoveryRecords")}
                </Button>
              ) : null}
              <Button
                type="button"
                variant="ghost"
                size="sm"
                data-lcd-key
                onClick={controller.clearError}
              >
                {t("modals:codexVoiceDismissError")}
              </Button>
              {/* Before a call the link sits with the start controls below. */}
              {engaged ? settingsLink : null}
            </div>
          </div>
        ) : readinessProblem ? (
          <div className="mx-4 mt-3 flex items-start gap-2">
            <SettingsNotice tone="warning" className="flex-1 break-words">
              {readinessProblem}
            </SettingsNotice>
          </div>
        ) : null}
        {controller.playbackBlocked && controller.owned ? (
          <div className="mx-4 mt-3 flex items-center gap-2">
            <SettingsNotice tone="warning" className="flex-1">
              {t("modals:codexVoicePlaybackBlocked")}
            </SettingsNotice>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              data-lcd-key
              onClick={controller.resumeAudio}
            >
              <VolumeIcon size={15} />
              {t("modals:codexVoiceResumeAudio")}
            </Button>
          </div>
        ) : null}
        {controller.notificationPaused && engaged ? (
          <div className="mx-4 mt-3" role="status">
            <SettingsNotice tone="warning">{t("modals:voicePreferences.paused")}</SettingsNotice>
          </div>
        ) : null}

        {/* Another tab's call is switched from that tab; here it can only be ended. */}
        {controller.externalCall ? null : (
          <>
            <div className="mt-3 px-4 text-xs text-[var(--color-text-muted)]">
              {engaged ? t("voiceCall.switchTo") : t("voiceCall.talkTo")}
            </div>
            {!engaged && idleReset ? (
              <p className="px-4 pt-1 text-xs text-[var(--color-text-muted)]" data-voice-call-note>
                {t("voiceTarget.reset", { target: voiceTargetLabel(t, idleReset) })}
              </p>
            ) : null}
            {/* While a start, stop or switch settles, the list can be read but not used. */}
            <div
              inert={!controller.canChooseTarget || undefined}
              className={controller.canChooseTarget ? undefined : "opacity-60"}
              data-voice-target-choice={controller.canChooseTarget ? "open" : "held"}
            >
              <VoiceTargetList
                value={target}
                isDark={isDark}
                chetDim={chetDim}
                onChange={(next) => {
                  // Before a call this sets who it starts with; during this page's call it asks
                  // the host to switch.
                  if (!controller.canChooseTarget) return;
                  if (!engaged || !sameVoiceTarget(next, target)) controller.switchTarget(next);
                }}
              />
            </div>
            {/* Stopped members and Groups leave the list; this says why they are missing. */}
            <p className="px-4 pt-1 text-xs text-[var(--color-text-muted)]" data-voice-roster-note>
              {t("voiceCall.rosterNote")}
            </p>
          </>
        )}

        {ownedCall || lastCall ? (
          <div
            className="mx-4 mt-3 border-t border-[var(--glass-border-subtle)] pt-2"
            data-voice-call-log={ownedCall ? "current" : "last"}
          >
            {lastCall ? (
              // Labelled like the list's own heading above it.
              <div className="pb-1 text-xs text-[var(--color-text-muted)]">
                {t("voiceCall.lastCall")}
              </div>
            ) : null}
            <CodexVoiceCallLog
              log={controller.callLog}
              transcript={controller.conversation}
              limit={6}
              onOpenMessage={
                onOpenMessage
                  ? (groupId, eventId) => {
                      onClose();
                      onOpenMessage(groupId, eventId);
                    }
                  : undefined
              }
              // Opening Chet closes this panel; the two never show together.
              onOpenChet={onOpenChet}
            />
          </div>
        ) : null}
        <CodexVoiceMessageSources
          active={sourcesActive}
          outputStatus={controller.owned ? controller.outputStatus : undefined}
          onOpenSource={
            onOpenSource
              ? (groupId, eventId) => {
                  onClose();
                  onOpenSource(groupId, eventId);
                }
              : undefined
          }
        />
        {engaged ? (
          <p className="mx-4 mb-3 mt-2 text-xs text-[var(--color-text-muted)]">
            {t("voiceCall.keepsGoing")}
          </p>
        ) : (
          <div className="h-3" />
        )}
      </div>
      {!engaged ? (
        <div
          className="space-y-2 border-t border-[var(--glass-border-subtle)] px-4 pb-3 pt-3"
          data-voice-call-start-bar
        >
          <div className="flex flex-wrap items-center gap-2">
            <VoiceProviderSelect controller={controller} className="min-h-9 max-w-full text-xs" />
            <SpeakingVoiceSelect
              controller={controller}
              className="min-h-9 max-w-full rounded-lg border border-[var(--color-border-secondary)] bg-[var(--color-bg-primary)] px-2 text-xs text-[var(--color-text-primary)]"
            />
            {settingsLink}
          </div>
          <Button
            type="button"
            variant="secondary"
            className="min-h-11 w-full"
            // A stale readiness snapshot must not block a start; the start checks again and says why.
            disabled={controller.checking || controller.isStarting || insecure}
            onClick={onStart}
            data-voice-call-start
            title={startLabel}
          >
            <VoiceWaveformIcon size={17} aria-hidden="true" className="flex-none" />
            {/* A long Group or member name shortens here; the whole label is in the tooltip. */}
            <span className="min-w-0 truncate">{startLabel}</span>
          </Button>
        </div>
      ) : null}
    </div>
  );
}
