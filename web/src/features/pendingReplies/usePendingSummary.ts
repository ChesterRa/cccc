import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  fetchPendingReplySummary,
  markMessageSeen,
  type PendingReplySummary,
} from "../../services/api/pendingReplies";
import { parseSnoozes, type Snoozes } from "./snooze";

export type UnattendedBreakdown =
  | { state: "fresh"; needsUser: number; withChet: number; unknown: number }
  | { state: "unknown"; needsUser: null; withChet: null; unknown: null };

export type Summary = {
  state: "fresh" | "stale" | "unknown";
  pending: number | null;
  unattended?: UnattendedBreakdown;
  revision?: string;
  newMessageId?: string | null;
  oldestTs?: string | null;
  asOf?: string;
  accessDenied?: boolean;
  /** The running daemon has no such operation, as one from another build may not. */
  daemonUnsupported?: boolean;
  /** No read has finished yet: the state is not known to be unavailable. */
  unread?: boolean;
  /** Tasks handed to the user, read on their own; absent when the daemon does not list them. */
  tasks?: UserTasks;
  /** What was put off until later; absent when the daemon does not snooze. The fields above
   * still count it: nowSummary leaves it out where Now is shown. */
  snooze?: Snoozes;
};

export type UserTaskItem = {
  taskId: string;
  title: string;
  assignee: string | null;
  /** How the assignee is shown: its title while it is a member with one, else its ID. */
  assigneeName: string | null;
  rev: number;
  /** Full event IDs of the messages that say what to do, in order. */
  instructions: string[];
  /**
   * Who a reply written here goes to: the member the daemon would notify when the step is
   * marked done. Null when the Group has no one to take it, or the daemon did not say.
   */
  replyTarget: { id: string; name: string } | null;
};

export type UserTasks =
  | { state: "fresh" | "stale"; count: number; items: UserTaskItem[] }
  | { state: "unknown"; count: null; items: null };

const UNKNOWN: Summary = { state: "unknown", pending: null };
// Every finished read replaces it, by a summary or by one of the UNKNOWN forms above.
const UNREAD: Summary = { ...UNKNOWN, unread: true };
const UNATTENDED_UNKNOWN: UnattendedBreakdown = {
  state: "unknown",
  needsUser: null,
  withChet: null,
  unknown: null,
};
const INTERVAL_MS = 5000;
// One stalled read would otherwise hold up every Group's next refresh.
const SUMMARY_TIMEOUT_MS = 10_000;
const TASKS_UNKNOWN: UserTasks = { state: "unknown", count: null, items: null };

function nonNegativeInt(value: unknown): value is number {
  return Number.isSafeInteger(value) && (value as number) >= 0;
}

function parseUnattended(value: unknown, pending: number): UnattendedBreakdown | undefined {
  if (value === undefined) return undefined;
  if (!value || typeof value !== "object" || Array.isArray(value)) return UNATTENDED_UNKNOWN;
  const record = value as Record<string, unknown>;
  if (
    record.state === "fresh" &&
    nonNegativeInt(record.needs_user) &&
    nonNegativeInt(record.with_chet) &&
    nonNegativeInt(record.unknown) &&
    record.needs_user + record.with_chet + record.unknown === pending
  ) {
    return {
      state: "fresh",
      needsUser: record.needs_user,
      withChet: record.with_chet,
      unknown: record.unknown,
    };
  }
  return UNATTENDED_UNKNOWN;
}

function parseUserTaskItem(value: unknown): UserTaskItem | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const record = value as Record<string, unknown>;
  const instructions = record.user_instructions;
  if (
    typeof record.task_id !== "string" ||
    !record.task_id ||
    typeof record.title !== "string" ||
    (record.assignee !== null && typeof record.assignee !== "string") ||
    !nonNegativeInt(record.rev) ||
    !Array.isArray(instructions) ||
    !instructions.length ||
    !instructions.every((id) => typeof id === "string" && id)
  )
    return null;
  const assignee = (record.assignee as string | null) || null;
  const title = typeof record.assignee_title === "string" ? record.assignee_title.trim() : "";
  return {
    taskId: record.task_id,
    title: record.title,
    assignee,
    assigneeName: title || assignee,
    rev: record.rev,
    instructions: [...(instructions as string[])],
    replyTarget: parseReplyTarget(record.reply_target),
  };
}

/** Only a member the daemon names: never guessed from the assignee or the instructions' author. */
function parseReplyTarget(value: unknown): UserTaskItem["replyTarget"] {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const record = value as Record<string, unknown>;
  const id = typeof record.id === "string" ? record.id.trim() : "";
  if (!id) return null;
  const title = typeof record.title === "string" ? record.title.trim() : "";
  return { id, name: title || id };
}

/** Absent when the daemon does not list tasks; anything it cannot vouch for is unknown, never 0. */
function parseUserTasks(value: unknown): UserTasks | undefined {
  if (value === undefined) return undefined;
  if (!value || typeof value !== "object" || Array.isArray(value)) return TASKS_UNKNOWN;
  const record = value as Record<string, unknown>;
  if (
    record.state !== "fresh" ||
    !nonNegativeInt(record.count) ||
    !Array.isArray(record.items) ||
    record.items.length !== record.count
  )
    return TASKS_UNKNOWN;
  const items: UserTaskItem[] = [];
  for (const raw of record.items) {
    const item = parseUserTaskItem(raw);
    if (!item) return TASKS_UNKNOWN;
    items.push(item);
  }
  return { state: "fresh", count: record.count, items };
}

function validSummary(value: PendingReplySummary): Summary {
  // Read first and kept either way: requests that cannot be counted leave the tasks usable.
  const tasks = parseUserTasks(value.user_tasks);
  const snooze = parseSnoozes(value.snooze);
  const withTasks = { ...(tasks ? { tasks } : {}), ...(snooze ? { snooze } : {}) };
  if (
    value.state !== "fresh" ||
    !Number.isSafeInteger(value.pending) ||
    (value.pending as number) < 0 ||
    typeof value.revision !== "string" ||
    !value.revision
  )
    return { ...UNKNOWN, ...withTasks };
  const unattended = parseUnattended(value.unattended, value.pending as number);
  return {
    state: "fresh",
    pending: value.pending,
    ...(unattended ? { unattended } : {}),
    ...withTasks,
    revision: value.revision,
    ...(value.new_message_id === null || typeof value.new_message_id === "string"
      ? { newMessageId: value.new_message_id || null }
      : {}),
    oldestTs: value.oldest_ts,
    asOf: value.as_of,
  };
}

/** A failed read keeps the last confirmed counts of both kinds, marked stale. */
function staleSummary(previous: Summary | undefined): Summary {
  const tasks = previous?.tasks;
  const snooze = previous?.snooze;
  const withTasks = {
    ...(tasks
      ? { tasks: tasks.state === "unknown" ? tasks : { ...tasks, state: "stale" as const } }
      : {}),
    ...(snooze
      ? { snooze: snooze.state === "unknown" ? snooze : { ...snooze, state: "stale" as const } }
      : {}),
  };
  if (previous?.pending != null) return { ...previous, state: "stale", ...withTasks };
  return { ...UNKNOWN, ...withTasks };
}

/** A single user-scoped read supplies all sidebar counts; failures are never zero. */
export function usePendingSummary(enabled: boolean, groupIds: readonly string[]) {
  const key = JSON.stringify([...new Set(groupIds.filter(Boolean))].sort());
  const ids = useMemo<string[]>(() => JSON.parse(key), [key]);
  const [entries, setEntries] = useState<Record<string, Summary>>({});
  // Messages the person has had in front of them on this page, until a summary has answered for
  // them. One that it still calls new is reported and no longer shown as new here.
  const [attended, setAttended] = useState(() => new Set<string>());
  const forgetPerson = useCallback(() => setAttended(new Set()), []);
  const trigger = useRef<() => void>(() => {});
  const refresh = useCallback(() => trigger.current(), []);

  useEffect(() => {
    if (!enabled) {
      setEntries({});
      trigger.current = () => {};
      return;
    }
    let closed = false;
    let pending = false;
    let again = false;
    const controller = new AbortController();
    const allowed = new Set(ids);
    setEntries((current) => Object.fromEntries(ids.map((id) => [id, current[id] ?? UNREAD])));
    const read = async () => {
      if (!enabled || !ids.length || closed) return;
      if (pending) {
        again = true;
        return;
      }
      pending = true;
      const asked = [...attended];
      const response = await fetchPendingReplySummary({
        signal: AbortSignal.any([controller.signal, AbortSignal.timeout(SUMMARY_TIMEOUT_MS)]),
      }).catch(() => null);
      if (!closed) {
        if (response?.ok && response.result && Array.isArray(response.result.groups)) {
          const found = new Map<string, Summary>();
          const duplicates = new Set<string>();
          for (const group of response.result.groups) {
            if (!group || typeof group.group_id !== "string" || !allowed.has(group.group_id))
              continue;
            if (found.has(group.group_id)) duplicates.add(group.group_id);
            else found.set(group.group_id, validSummary(group));
          }
          const told = new Set<string>();
          for (const [groupId, summary] of found) {
            const id = summary.newMessageId;
            if (!id || !attended.has(id)) continue;
            told.add(id);
            found.set(groupId, { ...summary, newMessageId: null });
            // Until it is recorded, the next summary calls it new again and so does this.
            void markMessageSeen(groupId, id).catch(() => null);
          }
          for (const id of asked) if (!told.has(id)) attended.delete(id);
          setEntries(
            Object.fromEntries(
              ids.map((id) => [id, duplicates.has(id) ? UNKNOWN : (found.get(id) ?? UNKNOWN)]),
            ),
          );
        } else {
          const code =
            response && !response.ok ? String(response.error?.code || "").toLowerCase() : "";
          const denied = [
            "auth_required",
            "unauthorized",
            "permission_denied",
            "forbidden",
            "read_only",
          ].includes(code);
          const daemonUnsupported = code === "unknown_op";
          if (denied) attended.clear();
          setEntries((current) =>
            Object.fromEntries(
              ids.map((id) => {
                const previous = current[id];
                return [
                  id,
                  denied
                    ? { ...UNKNOWN, accessDenied: true }
                    : daemonUnsupported
                      ? { ...UNKNOWN, daemonUnsupported: true }
                      : previous?.accessDenied
                        ? previous
                        : staleSummary(previous),
                ];
              }),
            ),
          );
        }
      }
      pending = false;
      if (again && !closed) {
        again = false;
        void read();
      }
    };
    const visibleRead = () => {
      if (document.visibilityState !== "hidden") void read();
    };
    trigger.current = () => void read();
    visibleRead();
    const timer = window.setInterval(visibleRead, INTERVAL_MS);
    document.addEventListener("visibilitychange", visibleRead);
    return () => {
      closed = true;
      controller.abort();
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", visibleRead);
      trigger.current = () => {};
    };
  }, [attended, enabled, ids]);

  // A scope change is applied immediately, even before the effect runs.
  const summaries = useMemo(
    () => (enabled ? Object.fromEntries(ids.map((id) => [id, entries[id] ?? UNREAD])) : {}),
    [enabled, entries, ids],
  );
  return { summaries, refresh, attended, forgetPerson };
}
