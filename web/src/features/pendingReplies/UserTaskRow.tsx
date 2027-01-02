import { useCallback, useContext, useEffect, useId, useState, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";
import { MessageBubble } from "../../components/MessageBubble";
import { ChevronRightIcon } from "../../components/Icons";
import { fetchMessageWindow } from "../../services/api/messaging";
import { markUserStepDone } from "../../services/api/pendingReplies";
import { useUIStore } from "../../stores/useUIStore";
import type { Actor, LedgerEvent, Task } from "../../types";
import { SnoozeMenu } from "./SnoozeMenu";
import { PendingReplyStoreContext, stepKey, stepReplyHeld } from "./store";
import type { UserTaskItem } from "./usePendingSummary";
import { UserTaskReply } from "./UserTaskReply";

// Messages here belong to Groups that are not selected: names come from each message's own
// snapshot, never from the selected Group's members.
const NO_ACTORS: Actor[] = [];
const NO_ACTOR_MAP = new Map<string, Actor>();
const NO_NAMES = new Map<string, string>();
const NO_TASKS = new Map<string, Task>();

type Instruction =
  | { kind: "loading" }
  | { kind: "shown"; event: LedgerEvent }
  /** The daemon has no such chat message: never replaced by another one. */
  | { kind: "missing" }
  /** It could not be read this time; reading it again may work. */
  | { kind: "unavailable" };

const GONE = new Set(["event_not_found", "invalid_center_kind"]);
/** Codes that say the step is no longer the one on screen: read the list again, never retry. */
const CHANGED = new Set(["task_conflict", "user_task_step_conflict", "task_not_found"]);

async function readInstruction(
  groupId: string,
  eventId: string,
  signal: AbortSignal,
): Promise<Instruction> {
  const response = await fetchMessageWindow(groupId, eventId, { before: 0, after: 0, signal });
  if (!response.ok) {
    return GONE.has(String(response.error?.code || ""))
      ? { kind: "missing" }
      : { kind: "unavailable" };
  }
  const { center_id: centerId, center_index: centerIndex, events } = response.result;
  const event = Array.isArray(events) ? events[centerIndex] : undefined;
  // Only the message asked for, by its full ID: a near match is another message.
  return centerId === eventId && event?.id === eventId
    ? { kind: "shown", event }
    : { kind: "missing" };
}

/** When the latest instruction read was sent, in ms; null when none was read. */
function latestShown(entries: readonly Instruction[]): number | null {
  let latest: number | null = null;
  for (const entry of entries) {
    if (entry.kind !== "shown") continue;
    const at = Date.parse(String(entry.event.ts || ""));
    if (Number.isFinite(at) && (latest === null || at > latest)) latest = at;
  }
  return latest;
}

/**
 * One task a member handed to the user: its title, and when opened, the messages that say what
 * to do, as they were sent, what was said about it since, and a box to answer the member.
 * "Mark this step done" ends the wait for the revision shown.
 */
export function UserTaskRow({
  groupId,
  groupStopped,
  item,
  isDark,
  groupLabelById,
  onViewContext,
  onChanged,
  onOpenTaskDetails,
  onViewConversation,
  canSnooze = false,
}: {
  groupId: string;
  /** The Group is paused or stopped: a notice is recorded but wakes no member. */
  groupStopped: boolean;
  item: UserTaskItem;
  isDark: boolean;
  groupLabelById: Record<string, string>;
  onViewContext: (eventId: string) => void;
  /** The list should be read again: the step was marked, or it changed meanwhile. */
  onChanged: () => void;
  onOpenTaskDetails: (groupId: string, taskId: string) => void;
  /** Opens the task's conversation in its Group, addressed to this member when there is one. */
  onViewConversation: (taskId: string, title: string, memberId: string) => void;
  /** The Group's snooze state was read: the row offers Snooze. */
  canSnooze?: boolean;
}) {
  const { t } = useTranslation(["layout", "common", "chat"]);
  const [open, setOpen] = useState(false);
  const [instructions, setInstructions] = useState<Record<string, Instruction>>({});
  // The revision whose instructions were all on screen once: a later failed read keeps it, a
  // message found gone since does not.
  const [shownRev, setShownRev] = useState<number | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [busy, setBusy] = useState(false);
  // The revision confirmed marked: its button stays off until the list read again drops the row.
  const [markedRev, setMarkedRev] = useState<number | null>(null);
  const bodyId = useId();
  const version = `${item.rev}:${item.instructions.join(",")}`;
  // Absent where the user cannot write, as in a read-only page: no box, nothing held.
  const store = useContext(PendingReplyStoreContext);
  const key = stepKey(groupId, item.taskId);
  const subscribe = useCallback(
    (onChange: () => void) => store?.subscribe(onChange) ?? (() => {}),
    [store],
  );
  // Words, files or a send not confirmed: marking done now would pass them by.
  const held = useSyncExternalStore(subscribe, () =>
    store ? stepReplyHeld(store.getState().steps[key]) : false,
  );
  // Only a send on its way holds Snooze: a draft waits in the store for the step to come back.
  const sending = useSyncExternalStore(subscribe, () =>
    store ? !!store.getState().steps[key]?.attempt : false,
  );

  useEffect(() => {
    if (!open) return;
    const controller = new AbortController();
    const ids = version.slice(version.indexOf(":") + 1).split(",");
    const rev = Number(version.slice(0, version.indexOf(":")));
    setInstructions(Object.fromEntries(ids.map((id) => [id, { kind: "loading" as const }])));
    void Promise.all(
      ids.map((id) =>
        readInstruction(groupId, id, controller.signal).catch(
          (): Instruction => ({ kind: "unavailable" }),
        ),
      ),
    ).then((read) => {
      if (controller.signal.aborted) return;
      setInstructions(Object.fromEntries(ids.map((id, index) => [id, read[index]])));
      if (read.every((entry) => entry.kind === "shown")) setShownRev(rev);
      // A message now known to be gone outweighs having seen it: only a full read again counts.
      else if (read.some((entry) => entry.kind === "missing")) setShownRev(null);
    });
    return () => controller.abort();
  }, [attempt, groupId, open, version]);

  const entries = item.instructions.map((id) => instructions[id] ?? { kind: "loading" as const });
  const missing = entries.some((entry) => entry.kind === "missing");
  const firstUnavailable = entries.findIndex((entry) => entry.kind === "unavailable");
  const since = entries.some((entry) => entry.kind === "loading")
    ? undefined
    : latestShown(entries);
  // Never for a version the user has not seen in full, nor for one whose message is gone.
  const canMark = !busy && !missing && !held && shownRev === item.rev && markedRev !== item.rev;
  const assignee =
    item.assignee === "user"
      ? t("userTaskAssigneeYou")
      : item.assigneeName
        ? t("userTaskAssignee", { name: item.assigneeName })
        : null;

  const mark = async () => {
    const rev = item.rev;
    setBusy(true);
    const notice = (message: string) => useUIStore.getState().showNotice({ message });
    const response = await markUserStepDone(groupId, item.taskId, rev).catch(() => null);
    setBusy(false);
    if (response?.ok) {
      setMarkedRev(rev);
      notice(
        response.result.notification === "failed"
          ? t("userTaskMarkedNotNotified")
          : groupStopped
            ? t("userTaskMarkedStopped")
            : t("userTaskMarked"),
      );
    } else if (response && CHANGED.has(String(response.error?.code || ""))) {
      notice(t("userTaskChanged"));
    } else {
      // The answer was lost or refused: the list read again says whether the step was marked.
      notice(t("userTaskMarkUnconfirmed"));
    }
    onChanged();
  };

  return (
    <div className="flex flex-col gap-3" data-user-task={item.taskId}>
      {/* Beside a wide column the clock and Task details follow the title, as a request's clock
          follows its time; on a phone the title takes the row and they keep its end. */}
      <div className="flex min-w-0 items-center gap-3">
        <button
          type="button"
          aria-expanded={open}
          aria-controls={bodyId}
          className="flex min-h-10 min-w-0 flex-1 items-center gap-2 text-left text-sm sm:flex-initial"
          onClick={() => setOpen((value) => !value)}
        >
          <ChevronRightIcon
            size={14}
            className={`shrink-0 text-[var(--color-text-tertiary)] transition-transform ${open ? "rotate-90" : ""}`}
          />
          <span className="shrink-0 font-mono text-xs text-[var(--color-text-tertiary)]">
            {item.taskId}
          </span>
          <span className="flex min-w-0 flex-1 flex-col sm:flex-row sm:items-center sm:gap-2">
            <span
              id={`${bodyId}-title`}
              className={`min-w-0 font-medium text-[var(--color-text-primary)] ${open ? "break-words" : "truncate"}`}
            >
              {item.title || item.taskId}
            </span>
            {assignee ? (
              <span
                className={`min-w-0 text-xs text-[var(--color-text-secondary)] sm:max-w-[16rem] ${open ? "break-words" : "truncate"}`}
                title={
                  item.assignee && item.assigneeName !== item.assignee ? item.assignee : undefined
                }
              >
                {assignee}
              </span>
            ) : null}
          </span>
        </button>
        {canSnooze ? (
          <SnoozeMenu
            groupId={groupId}
            target={{ kind: "task", id: item.taskId, rev: item.rev }}
            until={null}
            // A reply or a mark on its way decides the step first.
            disabled={busy || sending}
            onChanged={onChanged}
          />
        ) : null}
        <button
          type="button"
          data-user-task-details={item.taskId}
          aria-describedby={`${bodyId}-title`}
          className="min-h-10 shrink-0 text-xs text-[var(--color-text-secondary)] underline"
          onClick={() => onOpenTaskDetails(groupId, item.taskId)}
        >
          {t("chat:taskView.details")}
        </button>
      </div>
      {open ? (
        <div
          id={bodyId}
          className="ml-[7px] flex flex-col gap-3 border-l border-[var(--glass-border-subtle)] pl-4"
        >
          {item.instructions.map((id, index) => {
            const entry = entries[index];
            return entry.kind === "shown" ? (
              <div key={`${index}:${id}`} data-message-row="" data-user-task-instruction={id}>
                <MessageBubble
                  event={entry.event}
                  actorById={NO_ACTOR_MAP}
                  actors={NO_ACTORS}
                  displayNameMap={NO_NAMES}
                  agentState={null}
                  taskById={NO_TASKS}
                  isDark={isDark}
                  groupId={groupId}
                  groupLabelById={groupLabelById}
                  onViewContext={onViewContext}
                />
              </div>
            ) : (
              <p
                key={`${index}:${id}`}
                className="flex items-center gap-2 text-xs text-[var(--color-text-secondary)]"
              >
                <span
                  role={entry.kind === "loading" ? undefined : "status"}
                  data-user-task-instruction={id}
                >
                  {entry.kind === "loading"
                    ? t("common:loading")
                    : entry.kind === "missing"
                      ? t("userTaskInstructionMissing")
                      : t("userTaskInstructionUnavailable")}
                </span>
                {index === firstUnavailable ? (
                  <button
                    type="button"
                    className="min-h-9 shrink-0 underline"
                    onClick={() => setAttempt((value) => value + 1)}
                  >
                    {t("common:retry")}
                  </button>
                ) : null}
              </p>
            );
          })}
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <button
              type="button"
              className="min-h-9 rounded-md border border-[var(--glass-border-subtle)] px-3 text-sm font-medium text-[var(--color-text-primary)] disabled:opacity-50"
              aria-describedby={`${bodyId}-effect`}
              disabled={!canMark}
              onClick={() => void mark()}
              data-user-task-done={item.taskId}
            >
              {t("userTaskMarkDone")}
            </button>
            <span
              id={`${bodyId}-effect`}
              className="min-w-0 flex-[1_1_14rem] text-xs text-[var(--color-text-secondary)]"
            >
              {t("userTaskMarkEffect")}
            </span>
            {held ? (
              <span
                className="min-w-0 basis-full break-words text-xs text-[var(--color-text-secondary)]"
                data-user-task-held={item.taskId}
              >
                {t("userTaskReplyHeld")}
              </span>
            ) : null}
          </div>
          {store ? (
            <UserTaskReply
              store={store}
              groupId={groupId}
              item={item}
              since={since}
              isDark={isDark}
              groupLabelById={groupLabelById}
              onViewContext={onViewContext}
              onViewConversation={onViewConversation}
              marking={busy || markedRev === item.rev}
            />
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
