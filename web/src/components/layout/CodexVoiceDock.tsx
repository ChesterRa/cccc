import { useEffect, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import {
  codexVoiceCallStatus,
  codexVoiceDisplayIdentity,
} from "../../features/codexVoice/codexVoiceControllerText";
import { codexVoiceNeedsAttention } from "../../features/codexVoice/codexVoiceAttention";
import { VoiceTargetPicker } from "../../features/codexVoice/VoiceTargetPicker";
import { classNames } from "../../utils/classNames";
import { ChetHead } from "../../features/chet/ChetHead";
import { AlertIcon, ChevronDownIcon, StopIcon, VoiceWaveformIcon } from "../Icons";
import { IconButton } from "../ui/icon-button";
import { framedTouchIconKey, framedTouchKeyGap } from "../ui/toolbarKey";
import type { CodexVoiceDockProps } from "./codexVoiceDockTypes";
import { CodexVoiceCallLog } from "./CodexVoiceCallLog";
import { voiceTargetLabel } from "../../features/codexVoice/voiceTargetText";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import { sameVoiceTarget, useVoiceTargetStore } from "../../stores/useVoiceTargetStore";
import type { VoiceTargetView } from "../../services/api/codexVoice";

/**
 * The realtime voice's place in the sidebar, and on phones the bar under the app header. Chet's
 * entry stays put (its console, work, attention and unread marks), and beside it are the voice
 * keys: who the voice talks to, and start or hang up. When that is a member, a line under
 * Chet's name says so; during this page's call, what it handed to whom follows below.
 */
export function CodexVoiceDock({
  controller,
  chetWorking = false,
  chetAttention = false,
  chetUnread = false,
  collapsed = false,
  variant = "sidebar",
  isDark,
  onOpen,
  onStart,
  onOpenMessage,
  onOpenTargets,
}: CodexVoiceDockProps) {
  const { t } = useTranslation(["layout", "modals", "chat"]);
  const identity = codexVoiceDisplayIdentity(controller);
  const providerLabel = t(`modals:codexVoiceProviders.${identity.provider}`);
  const callStatus = codexVoiceCallStatus(controller);
  const unattended = useUnattendedStore((state) => state.unattended?.enabled === true);
  const attention = codexVoiceNeedsAttention({ controller, chetAttention, unattended });
  const phaseLabel = t(`modals:${callStatus.labelKey}`);
  const working = chetWorking || controller.analystWorking;
  const refreshUnattended = useUnattendedStore((state) => state.refresh);
  const idleReset = useVoiceTargetStore((state) => state.idleReset);
  useEffect(() => {
    void refreshUnattended();
    // Another browser may have changed the mode; read it again when this page shows.
    const onVisible = () => {
      if (document.visibilityState === "visible") void refreshUnattended();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, [refreshUnattended]);
  const unattendedLabel = unattended ? t("modals:chet.unattendedOn") : "";
  // A call names its own state; otherwise Chet's work, then what needs a look. Unattended
  // mode sits on its own unwrapped line in the dock so long states never clip it.
  const chetState = controller.isEngaged
    ? // The phase leads: a narrow row keeps it when the service and voice names are cut.
      [phaseLabel, providerLabel, identity.voice].filter(Boolean).join(" · ")
    : controller.refreshError
      ? phaseLabel
      : attention
        ? t("layout:codexVoiceAttention")
        : working
          ? t("modals:chet.state.working")
          : unattendedLabel
            ? ""
            : t("modals:chet.subtitle");
  const statusLabel = [unattendedLabel, chetState].filter(Boolean).join(" · ");

  const target = controller.target;
  const targetLabel = voiceTargetLabel(t, target);
  const switching = controller.switching;
  // Who the voice talks to, under Chet's name: shown for a member, or while a switch is pending.
  // The words go in the tooltip; the row shows the mark and the name.
  const targetLine = switching
    ? t("chat:voiceTarget.switching", { target: voiceTargetLabel(t, switching.target) })
    : target.kind === "member"
      ? t("chat:voiceTarget.line", { target: targetLabel })
      : "";
  const targetNode = switching ? (
    <span className="block truncate">{targetLine}</span>
  ) : target.kind === "member" ? (
    <VoiceTargetName target={target} />
  ) : null;
  const stopLabel = t(
    controller.externalCall ? "modals:codexVoiceStopExisting" : "modals:codexVoiceStop",
  );
  const startLabel = t("chat:voiceTarget.start", { target: targetLabel });
  const startDisabled = controller.checking || controller.isStarting;
  // The mark carries it; the words are for the tooltip and the button's name.
  const unreadLabel = chetUnread ? t("modals:chet.unread") : "";
  const identityTitle = ["Chet", targetLine, statusLabel, unreadLabel].filter(Boolean).join(" · ");
  const openLabel = [t("modals:chet.open"), unreadLabel].filter(Boolean).join(" · ");
  // The same rule as the phone's header key and sheet: see canChooseTarget.
  const pickerDisabled = !controller.canChooseTarget;
  const ownCall = controller.isEngaged && Boolean(controller.owned);

  const callControl = controller.isEngaged ? (
    <IconButton
      type="button"
      variant="ghost"
      size="sm"
      onClick={() => void controller.disconnect()}
      disabled={controller.phase === "stopping"}
      className={classNames("flex-none text-rose-500", collapsed ? "w-full" : framedTouchIconKey)}
      data-lcd-key
      label={stopLabel}
    >
      <StopIcon size={16} />
    </IconButton>
  ) : (
    <IconButton
      type="button"
      variant="ghost"
      size="sm"
      onClick={onStart}
      disabled={startDisabled}
      className={classNames(
        "flex-none text-[var(--color-text-secondary)]",
        collapsed ? "w-full" : framedTouchIconKey,
      )}
      data-lcd-key
      data-codex-voice-start
      label={startLabel}
    >
      <VoiceWaveformIcon size={16} />
    </IconButton>
  );
  const picker = (
    <VoiceTargetPicker
      value={target}
      isDark={isDark}
      disabled={pickerDisabled}
      onChange={(next) => {
        // A list left open while a start, stop or switch began acts on nothing.
        if (!controller.canChooseTarget) return;
        if (!sameVoiceTarget(next, target)) controller.switchTarget(next);
      }}
      trigger={
        <IconButton
          type="button"
          variant="ghost"
          size="sm"
          disabled={pickerDisabled}
          className={classNames(
            "flex-none text-[var(--color-text-secondary)]",
            collapsed ? "w-full" : framedTouchIconKey,
          )}
          data-lcd-key
          data-voice-target-key
          label={t("chat:voiceTarget.pick")}
        >
          <ChevronDownIcon size={16} />
        </IconButton>
      }
    />
  );

  // Notes beside the entry: a start that failed says why (whoever it was for), and a member
  // who left the roster says the next call goes to Chet. Both give way when a call runs.
  const failure =
    !controller.isEngaged && controller.phase === "failed" && controller.error
      ? controller.error
      : "";
  const resetNote =
    !controller.isEngaged && idleReset
      ? t("chat:voiceTarget.reset", { target: voiceTargetLabel(t, idleReset) })
      : "";
  const notes =
    failure || resetNote ? (
      <span className="block px-2 pt-1 text-xs" data-voice-call-note>
        {failure ? (
          <span className="block text-amber-700 dark:text-amber-300">{failure}</span>
        ) : null}
        {resetNote ? (
          <span className="block text-[var(--color-text-muted)]">{resetNote}</span>
        ) : null}
      </span>
    ) : null;
  const callLog = ownCall ? (
    <div className="pl-[3.25rem] pr-2">
      <CodexVoiceCallLog
        log={controller.callLog}
        transcript={controller.conversation}
        limit={variant === "mobile" ? 1 : 4}
        onOpenMessage={onOpenMessage}
      />
    </div>
  ) : null;

  if (variant === "mobile") {
    // During a call the bar keeps Chet's own key (its console, attention and unread marks, as in
    // the sidebar) and names who the voice talks to beside it; that name opens the switch sheet.
    const entry = controller.isEngaged ? (
      <>
        <IconButton
          type="button"
          variant="ghost"
          size="touch"
          className="relative flex-none text-[var(--color-text-secondary)]"
          onClick={onOpen}
          label={openLabel}
          title={["Chet", statusLabel, unreadLabel].filter(Boolean).join(" · ")}
          data-chet-mark
        >
          {attention ? <AlertIcon size={18} /> : <ChetHead size={32} working={working} />}
          {chetUnread ? <UnreadMark className="left-1.5 top-1.5" /> : null}
        </IconButton>
        <button
          type="button"
          onClick={onOpenTargets}
          disabled={pickerDisabled || !onOpenTargets}
          className="flex min-h-11 min-w-0 flex-1 flex-col justify-center rounded-xl px-2 py-1 text-left outline-none transition-colors hover:bg-[var(--glass-tab-bg-hover)] focus-visible:ring-2 focus-visible:ring-[var(--color-accent-primary)] disabled:opacity-60"
          aria-label={[t("chat:voiceTarget.pick"), targetLabel].join(" · ")}
          title={[targetLabel, chetState].join(" · ")}
          data-voice-target-strip
        >
          <span className="flex min-w-0 items-center gap-1 text-sm font-semibold text-[var(--color-text-primary)]">
            {switching ? (
              <span className="truncate">{targetLine}</span>
            ) : (
              <VoiceTargetName target={target} />
            )}
            <ChevronDownIcon size={14} className="flex-none opacity-70" />
          </span>
          <span className="mt-0.5 block truncate text-xs text-[var(--color-text-muted)]">
            {chetState}
          </span>
        </button>
      </>
    ) : (
      <ConsoleButton
        onOpen={onOpen}
        attention={attention}
        working={working}
        unread={chetUnread}
        title={identityTitle}
        unattended={unattendedLabel}
        target={targetNode}
        targetTitle={targetLine}
        status={chetState}
        label={openLabel}
      />
    );
    return (
      <div className="relative z-10 border-b border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-3 py-1 md:hidden">
        <div className="flex min-h-12 items-center gap-2">
          {entry}
          {callControl}
        </div>
        {callLog}
        {notes}
      </div>
    );
  }

  if (collapsed) {
    return (
      <div className="flex shrink-0 flex-col gap-1 border-t border-[var(--glass-border-subtle)] bg-[var(--color-sidebar-bg)] p-2 md:bg-transparent">
        <IconButton
          type="button"
          variant={controller.isEngaged ? "secondary" : "ghost"}
          size="touch"
          className={classNames(
            "relative w-full text-[var(--color-text-secondary)]",
            controller.isEngaged && "text-[var(--color-accent-primary)]",
          )}
          onClick={onOpen}
          label={openLabel}
          title={[identityTitle, failure].filter(Boolean).join(" · ")}
          data-chet-mark
        >
          {attention ? <AlertIcon size={18} /> : <ChetHead size={32} working={working} />}
          {chetUnread ? <UnreadMark className="left-1.5 top-1.5" /> : null}
        </IconButton>
        {picker}
        {callControl}
      </div>
    );
  }

  return (
    <div className="shrink-0 border-t border-[var(--glass-border-subtle)] bg-[var(--color-sidebar-bg)] px-2 py-2 md:py-1 md:bg-transparent">
      <div className={`flex items-center gap-1 ${framedTouchKeyGap}`}>
        <ConsoleButton
          onOpen={onOpen}
          attention={attention}
          working={working}
          unread={chetUnread}
          title={identityTitle}
          unattended={unattendedLabel}
          target={targetNode}
          targetTitle={targetLine}
          status={chetState}
          label={openLabel}
        />
        {picker}
        {callControl}
      </div>
      {callLog}
      {notes}
    </div>
  );
}

/** Something new in Chet's history: worth a glance, neither working nor waiting on you. */
function UnreadMark({ className }: { className: string }) {
  return (
    <span
      aria-hidden="true"
      data-chet-unread
      data-status-dot="neutral"
      className={classNames(
        "absolute h-2 w-2 rounded-full bg-[var(--color-accent-primary)]",
        className,
      )}
    />
  );
}

function ConsoleButton({
  onOpen,
  attention,
  working,
  unread,
  title,
  unattended,
  target,
  targetTitle,
  status,
  label,
}: {
  onOpen: () => void;
  attention: boolean;
  /** Chet's own work, not a call's: the head moves only for that. */
  working: boolean;
  unread: boolean;
  title: string;
  unattended: string;
  /** Who the voice talks to, when that is not Chet or a switch is pending. */
  target: ReactNode;
  targetTitle: string;
  status: string;
  label: string;
}) {
  return (
    <button
      type="button"
      onClick={onOpen}
      className="flex min-w-0 flex-1 cursor-pointer items-center gap-3 rounded-xl px-2 py-2 text-left outline-none transition-colors hover:bg-[var(--glass-tab-bg-hover)] focus-visible:ring-2 focus-visible:ring-[var(--color-accent-primary)]"
      aria-label={label}
      title={title}
    >
      <span
        className="relative flex h-8 min-h-[32px] w-8 min-w-[32px] flex-none items-center justify-center rounded-xl bg-[var(--glass-tab-bg)] text-[var(--color-text-secondary)]"
        data-chet-mark
      >
        {attention ? <AlertIcon size={17} /> : <ChetHead size={32} working={working} />}
        {unread ? <UnreadMark className="left-0.5 top-0.5" /> : null}
      </span>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-xs font-semibold text-[var(--color-text-primary)]">
          Chet
        </span>
        {unattended ? (
          <span
            data-chet-unattended
            className="mt-0.5 block text-xs text-[var(--color-text-secondary)]"
          >
            {unattended}
          </span>
        ) : null}
        {target ? (
          <span
            data-voice-target-line
            title={targetTitle}
            className="mt-0.5 flex min-w-0 items-center gap-1 text-xs text-[var(--color-text-primary)]"
          >
            <VoiceWaveformIcon size={14} className="flex-none" aria-hidden="true" />
            {target}
          </span>
        ) : null}
        {status ? (
          <span className="mt-0.5 block truncate text-xs text-[var(--color-text-muted)]">
            {status}
          </span>
        ) : null}
      </span>
    </button>
  );
}

/**
 * A member as "Group / name" within the row's width. The Group gives way first, down to its
 * first character; a name still too long is then cut as well. The whole target stays in the
 * tooltip and the list.
 */
function VoiceTargetName({ target }: { target: VoiceTargetView }) {
  if (target.kind === "chet") return <span className="truncate">Chet</span>;
  return (
    <span className="flex min-w-0 items-baseline overflow-hidden">
      <span className="min-w-[1.5em] truncate">{target.group_title || target.group_id}</span>
      {/* The name keeps its width unless it alone would leave the Group under 1.5em. */}
      <span className="max-w-[calc(100%-1.5em)] flex-none truncate whitespace-pre">
        {` / ${target.name}`}
      </span>
    </span>
  );
}
