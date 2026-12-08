import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { AccountIcon, CloseIcon, PauseIcon, PlayIcon } from "../../components/Icons";
import { Button } from "../../components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "../../components/ui/popover";
import type { GroupTerminalInviteeRequest } from "../../services/api/groupTerminal";
import {
  canJoinGroupTerminal,
  type GroupTerminalCollaboration,
  type GroupTerminalMember,
} from "./groupTerminalCollaboration";
import { useGroupTerminalStore } from "./groupTerminalStore";

export const headerButton =
  "flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-[var(--color-text-tertiary)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] disabled:opacity-35 focus-visible:outline-2 pointer-coarse:h-10 pointer-coarse:w-10 aria-pressed:bg-[var(--glass-tab-bg-active)] aria-pressed:text-[var(--color-text-primary)]";

const labelledHeaderButton =
  "flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2 text-xs text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] disabled:opacity-35 focus-visible:outline-2 pointer-coarse:h-10 pointer-coarse:px-3";

const menuItem =
  "flex w-full min-w-0 items-center gap-2 rounded-lg px-3 py-2 text-left text-sm hover:bg-[var(--glass-tab-bg)] focus-visible:outline-2 disabled:opacity-40";

// How long the invitee's mark shows a new input, from when this page saw it.
const RECENT_INPUT_MS = 15_000;

/** Re-renders once when the given time passes. */
function useUntil(until: number): boolean {
  const [, setTick] = useState(0);
  const active = until > Date.now();
  useEffect(() => {
    const left = until - Date.now();
    if (left <= 0) return;
    const timer = window.setTimeout(() => setTick((tick) => tick + 1), left + 50);
    return () => window.clearTimeout(timer);
  }, [until]);
  return active;
}

type ControlsProps = {
  groupId: string;
  collaboration: GroupTerminalCollaboration | null;
  /** The invited agent's name, or null when no one is invited. */
  name: string | null;
  members: GroupTerminalMember[];
  /** Name the invite button in words: a phone shows no hover title. Not in grid tiles. */
  labelled?: boolean;
};

/** The title bar's part: invite someone, or see, pause and release who is invited. */
export function GroupTerminalCollaborationControls({
  groupId,
  collaboration,
  name,
  members,
  labelled = false,
}: ControlsProps) {
  const { t } = useTranslation("chat");
  const busy = useGroupTerminalStore((state) => state.byGroup[groupId]?.collaborating ?? false);
  const inputSeenAt = useGroupTerminalStore((state) => state.byGroup[groupId]?.inputSeenAt ?? 0);
  const invite = useGroupTerminalStore((state) => state.invite);
  const endCollab = useGroupTerminalStore((state) => state.endCollab);
  const setAgentPaused = useGroupTerminalStore((state) => state.setAgentPaused);
  const [inviteOpen, setInviteOpen] = useState(false);
  const [detailsOpen, setDetailsOpen] = useState(false);
  const recentInput = useUntil(inputSeenAt + RECENT_INPUT_MS);
  // Only a member the daemon would accept is offered; the others would be refused.
  const running = members.filter(canJoinGroupTerminal);
  const invited = collaboration?.invited ?? null;
  // Inviting someone else ends the current collaboration, so the same choices serve both.
  const choices: Array<{ key: string; label: string; invitee: GroupTerminalInviteeRequest }> = [
    ...running
      .filter((member) => !(invited?.kind === "member" && invited.actor_id === member.id))
      .map((member) => ({
        key: member.id,
        label: member.title || member.id,
        invitee: { kind: "member" as const, actor_id: member.id },
      })),
    ...(invited?.kind === "chet"
      ? []
      : [{ key: "chet", label: t("groupTerminal.chet"), invitee: { kind: "chet" as const } }]),
  ];
  const choiceButtons = (close: () => void) =>
    choices.map((choice) => (
      <button
        key={choice.key}
        type="button"
        className={menuItem}
        disabled={busy}
        onClick={() => {
          close();
          void invite(groupId, choice.invitee);
        }}
      >
        <span className="min-w-0 truncate">{choice.label}</span>
      </button>
    ));

  if (!collaboration || !name) {
    return (
      <Popover open={inviteOpen} onOpenChange={setInviteOpen}>
        <PopoverTrigger asChild>
          <button
            type="button"
            className={labelled ? labelledHeaderButton : headerButton}
            data-lcd-key
            disabled={busy || !collaboration}
            title={t("groupTerminal.invite")}
            aria-label={t("groupTerminal.invite")}
            data-group-terminal-invite
          >
            <AccountIcon size={15} />
            {labelled ? <span aria-hidden="true">{t("groupTerminal.inviteShort")}</span> : null}
          </button>
        </PopoverTrigger>
        <PopoverContent align="end" className="w-64 p-1.5" data-group-terminal-invite-menu>
          <div className="px-3 pb-1 pt-1.5 text-xs text-[var(--color-text-secondary)]">
            {t("groupTerminal.inviteMenu")}
          </div>
          {choiceButtons(() => setInviteOpen(false))}
          {running.length < members.length ? (
            <p className="px-3 pb-1.5 pt-1 text-xs text-[var(--color-text-tertiary)]">
              {t("groupTerminal.inviteStoppedHint")}
            </p>
          ) : null}
        </PopoverContent>
      </Popover>
    );
  }

  const writes = collaboration.recent_writes;
  const uncertain = writes[0]?.result === "uncertain";
  // Only this invitee's own inputs light the mark: after a switch the list starts empty.
  const mark = uncertain
    ? "bg-amber-500"
    : recentInput && writes.length > 0
      ? "bg-[var(--color-accent-primary)]"
      : "bg-[var(--color-text-tertiary)] opacity-50";
  return (
    <>
      <div
        className={`flex h-7 min-w-0 max-w-[9rem] shrink items-center rounded-full border border-[var(--glass-border-subtle)] text-xs pointer-coarse:h-9 ${collaboration.paused ? "opacity-60" : ""}`}
        data-group-terminal-invitee
      >
        <Popover open={detailsOpen} onOpenChange={setDetailsOpen}>
          <PopoverTrigger asChild>
            <button
              type="button"
              className="flex h-full min-w-0 items-center gap-1.5 rounded-l-full pl-2 pr-1 hover:bg-[var(--glass-tab-bg)] focus-visible:outline-2"
              title={t("groupTerminal.recentInputs", { name })}
              aria-label={t("groupTerminal.recentInputs", { name })}
            >
              <span aria-hidden="true" className={`h-2 w-2 shrink-0 rounded-full ${mark}`} />
              <span className="min-w-0 truncate">{name}</span>
            </button>
          </PopoverTrigger>
          <PopoverContent
            align="end"
            className="w-80 max-w-[calc(100vw-1.5rem)] p-3"
            data-group-terminal-recent
          >
            <div className="mb-2 text-xs font-medium text-[var(--color-text-secondary)]">
              {t("groupTerminal.recentInputs", { name })}
            </div>
            {writes.length === 0 ? (
              <p className="text-xs text-[var(--color-text-tertiary)]">
                {t("groupTerminal.noInputs")}
              </p>
            ) : (
              <ol className="flex flex-col gap-2">
                {writes.map((write, index) => (
                  <li key={`${write.at_ms}-${index}`} className="flex flex-col gap-0.5 text-xs">
                    <div className="flex items-center gap-2 text-[var(--color-text-tertiary)]">
                      <span>{new Date(write.at_ms).toLocaleTimeString()}</span>
                      <span>
                        {t(
                          write.action === "run"
                            ? "groupTerminal.inputRun"
                            : "groupTerminal.inputKeys",
                        )}
                      </span>
                      {write.result === "uncertain" ? (
                        <span className="text-amber-600 dark:text-amber-300">
                          {t("groupTerminal.inputUncertain")}
                        </span>
                      ) : null}
                    </div>
                    {/* A long command scrolls within its entry, so the rest stays in reach. */}
                    <code className="max-h-24 overflow-y-auto whitespace-pre-wrap break-all font-mono text-[var(--color-text-primary)]">
                      {write.text}
                    </code>
                  </li>
                ))}
              </ol>
            )}
            {choices.length > 0 ? (
              <div
                className="mt-3 border-t border-[var(--glass-border-subtle)] pt-2"
                data-group-terminal-switch
              >
                <div className="px-3 pb-1 text-xs text-[var(--color-text-secondary)]">
                  {t("groupTerminal.switchTo")}
                </div>
                {choiceButtons(() => setDetailsOpen(false))}
              </div>
            ) : null}
          </PopoverContent>
        </Popover>
        <button
          type="button"
          className="flex h-full shrink-0 items-center rounded-r-full pl-1 pr-2 text-[var(--color-text-tertiary)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 disabled:opacity-35"
          disabled={busy}
          title={t("groupTerminal.endCollab", { name })}
          aria-label={t("groupTerminal.endCollab", { name })}
          onClick={() => void endCollab(groupId)}
          data-group-terminal-end-collab
        >
          <CloseIcon size={12} />
        </button>
      </div>
      <button
        type="button"
        className={headerButton}
        data-lcd-key
        disabled={busy}
        aria-pressed={collaboration.paused}
        title={t(collaboration.paused ? "groupTerminal.resumeAgent" : "groupTerminal.pauseAgent", {
          name,
        })}
        aria-label={t(
          collaboration.paused ? "groupTerminal.resumeAgent" : "groupTerminal.pauseAgent",
          { name },
        )}
        onClick={() => void setAgentPaused(groupId, !collaboration.paused)}
        data-group-terminal-pause
      >
        {collaboration.paused ? <PlayIcon size={13} /> : <PauseIcon size={13} />}
      </button>
    </>
  );
}

function remainingText(expiresAtMs: number): string {
  const seconds = Math.max(0, Math.ceil((expiresAtMs - Date.now()) / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

/** A held lock, counted down on this page's clock; the daemon decides when it ends. */
function LockHeldText({
  name,
  reason,
  expiresAtMs,
}: {
  name: string;
  reason: string;
  expiresAtMs: number;
}) {
  const { t } = useTranslation("chat");
  const [remaining, setRemaining] = useState(() => remainingText(expiresAtMs));
  useEffect(() => {
    const timer = window.setInterval(() => setRemaining(remainingText(expiresAtMs)), 1000);
    return () => window.clearInterval(timer);
  }, [expiresAtMs]);
  return <>{t("groupTerminal.lockHeld", { name, reason, remaining })}</>;
}

// Failures with a clear next step get their own words; others show the daemon's.
const FAILURE_TEXT: Record<string, string> = {
  group_terminal_changed: "groupTerminal.collabTerminalChanged",
  group_terminal_closed: "groupTerminal.collabTerminalChanged",
  group_terminal_control_changed: "groupTerminal.collabControlChanged",
  group_terminal_chet_unavailable: "groupTerminal.collabChetUnavailable",
  actor_not_found: "groupTerminal.collabMemberGone",
};

const bar =
  "flex flex-none flex-wrap items-center gap-2 border-t border-white/10 bg-[#16181b] px-3 py-2 text-left text-xs text-slate-200";
const quietButton = "text-slate-200 hover:bg-white/10 hover:text-white";

type BannersProps = {
  groupId: string;
  collaboration: GroupTerminalCollaboration | null;
  name: string | null;
};

/** Above the keys: a lock request or lock, an unfinished paste, and a failed change. */
export function GroupTerminalCollaborationBanners({ groupId, collaboration, name }: BannersProps) {
  const { t } = useTranslation("chat");
  const entry = useGroupTerminalStore((state) => state.byGroup[groupId]);
  const decideLock = useGroupTerminalStore((state) => state.decideLock);
  const unlock = useGroupTerminalStore((state) => state.unlock);
  const clearPaste = useGroupTerminalStore((state) => state.clearPaste);
  const dismiss = useGroupTerminalStore((state) => state.dismissCollaborationFailure);
  const busy = entry?.collaborating ?? false;
  const failure = entry?.collaborationFailure ?? null;
  const lock = name ? collaboration?.lock : null;
  const pasteId = collaboration?.interrupted_paste_id ?? null;

  return (
    <>
      {lock && !lock.held ? (
        <div className={bar} role="alert" data-group-terminal-lock-request>
          <span className="min-w-0 flex-1 break-words">
            {t("groupTerminal.lockRequested", { name, reason: lock.reason, minutes: lock.minutes })}
          </span>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            disabled={busy}
            onClick={() => void decideLock(groupId, lock.request_id, true)}
          >
            {t("groupTerminal.lockApprove")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className={quietButton}
            disabled={busy}
            onClick={() => void decideLock(groupId, lock.request_id, false)}
          >
            {t("groupTerminal.lockDecline")}
          </Button>
        </div>
      ) : null}
      {lock?.held ? (
        <div className={bar} role="status" data-group-terminal-lock-held>
          <span className="min-w-0 flex-1 break-words tabular-nums">
            <LockHeldText
              key={lock.expires_at_ms}
              name={name ?? ""}
              reason={lock.reason}
              expiresAtMs={lock.expires_at_ms}
            />
          </span>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            disabled={busy}
            onClick={() => void unlock(groupId)}
            data-group-terminal-unlock
          >
            {t("groupTerminal.unlock")}
          </Button>
        </div>
      ) : null}
      {pasteId ? (
        <div className={bar} role="alert" data-group-terminal-paste-interrupted>
          <span className="min-w-0 flex-1 break-words">{t("groupTerminal.pasteInterrupted")}</span>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            disabled={busy}
            onClick={() => void clearPaste(groupId, pasteId)}
          >
            {t("groupTerminal.pasteHandled")}
          </Button>
        </div>
      ) : null}
      {failure ? (
        <div className={bar} role="alert" data-group-terminal-collab-failure>
          <span className="min-w-0 flex-1 break-words">
            {FAILURE_TEXT[failure.code]
              ? t(FAILURE_TEXT[failure.code])
              : t("groupTerminal.collaborationFailed", { message: failure.message })}
          </span>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className={quietButton}
            onClick={() => dismiss(groupId)}
          >
            {t("groupTerminal.dismiss")}
          </Button>
        </div>
      ) : null}
    </>
  );
}
