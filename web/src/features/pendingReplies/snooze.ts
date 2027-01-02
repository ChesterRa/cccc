import {
  setSnooze,
  type PendingReplyUnattended,
  type SnoozeDuration,
  type SnoozeTarget,
} from "../../services/api/pendingReplies";
import type { GroupMeta } from "../../types";
import type { Summary, UnattendedBreakdown, UserTaskItem, UserTasks } from "./usePendingSummary";

/** What Snooze offers, in the order shown: 3 hours, 1, 2 and 3 days, a week. */
export const SNOOZE_DURATIONS: readonly SnoozeDuration[] = [10800, 86400, 172800, 259200, 604800];

export type SnoozedRequest = {
  kind: "request";
  id: string;
  /** The sender as the message named it when it was sent. */
  by: string;
  byName: string;
  ts: string;
  preview: string | null;
  until: string;
};
export type SnoozedTask = { kind: "task"; id: string; until: string };
export type SnoozedItem = SnoozedRequest | SnoozedTask;

/**
 * What the user put off in one Group, with the counts that leave it out. Stale keeps the last
 * confirmed block while a read fails; unknown means it cannot be read, so nothing is left out
 * and nothing can be put off.
 */
export type Snoozes =
  | {
      state: "fresh" | "stale";
      pending: number | null;
      taskCount: number | null;
      unattended?: UnattendedBreakdown;
      items: SnoozedItem[];
    }
  | { state: "unknown" };

const SNOOZES_UNKNOWN: Snoozes = { state: "unknown" };

function nonNegativeInt(value: unknown): value is number {
  return Number.isSafeInteger(value) && (value as number) >= 0;
}

function instant(value: unknown): value is string {
  return typeof value === "string" && Number.isFinite(Date.parse(value));
}

function parseItem(value: unknown): SnoozedItem | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const record = value as Record<string, unknown>;
  if (typeof record.id !== "string" || !record.id || !instant(record.until)) return null;
  if (record.kind === "task") return { kind: "task", id: record.id, until: record.until };
  if (
    record.kind !== "request" ||
    typeof record.by !== "string" ||
    !record.by ||
    !instant(record.ts) ||
    (record.preview !== null && typeof record.preview !== "string")
  )
    return null;
  const title = typeof record.by_title === "string" ? record.by_title.trim() : "";
  return {
    kind: "request",
    id: record.id,
    by: record.by,
    byName: title || record.by,
    ts: record.ts,
    preview: typeof record.preview === "string" && record.preview.trim() ? record.preview : null,
    until: record.until,
  };
}

function parseSnoozeUnattended(
  value: unknown,
  pending: number | null,
): UnattendedBreakdown | undefined | null {
  if (value === undefined) return undefined;
  const record = (value ?? {}) as Partial<PendingReplyUnattended>;
  if (
    pending !== null &&
    record.state === "fresh" &&
    nonNegativeInt(record.needs_user) &&
    nonNegativeInt(record.with_chet) &&
    nonNegativeInt(record.unknown) &&
    record.needs_user + record.with_chet + record.unknown === pending
  )
    return {
      state: "fresh",
      needsUser: record.needs_user,
      withChet: record.with_chet,
      unknown: record.unknown,
    };
  return { state: "unknown", needsUser: null, withChet: null, unknown: null };
}

/** Absent when the daemon does not snooze; anything it cannot vouch for is unknown. */
export function parseSnoozes(value: unknown): Snoozes | undefined {
  if (value === undefined) return undefined;
  if (!value || typeof value !== "object" || Array.isArray(value)) return SNOOZES_UNKNOWN;
  const record = value as Record<string, unknown>;
  if (
    record.state !== "fresh" ||
    (record.pending !== null && !nonNegativeInt(record.pending)) ||
    (record.task_count !== null && !nonNegativeInt(record.task_count)) ||
    !Array.isArray(record.items)
  )
    return SNOOZES_UNKNOWN;
  const items: SnoozedItem[] = [];
  const seen = new Set<string>();
  for (const raw of record.items) {
    const item = parseItem(raw);
    const key = item ? `${item.kind}:${item.id}` : "";
    if (!item || seen.has(key)) return SNOOZES_UNKNOWN;
    seen.add(key);
    items.push(item);
  }
  const pending = record.pending as number | null;
  const unattended = parseSnoozeUnattended(record.unattended, pending);
  return {
    state: "fresh",
    pending,
    taskCount: record.task_count as number | null,
    ...(unattended ? { unattended } : {}),
    items,
  };
}

/** The IDs of the requests put off in a Group, sorted: the Now pages start over when it changes. */
export function snoozedRequestKey(summary: Summary | undefined): string {
  const snooze = summary?.snooze;
  if (!snooze || snooze.state === "unknown") return "";
  return JSON.stringify(
    snooze.items
      .filter((item) => item.kind === "request")
      .map((item) => item.id)
      .sort(),
  );
}

/** Whether the Group's items can be put off now: the daemon snoozes and its state was read. */
export function snoozeWritable(summary: Summary | undefined): boolean {
  return summary?.snooze?.state === "fresh";
}

/**
 * A Group as Now shows it and counts it: what was put off is left out of its requests and tasks.
 * When the snooze state cannot be read, nothing is left out. The summary itself keeps every open
 * item, for the replies being written and the new-message dots.
 */
export function nowSummary(summary: Summary | undefined): Summary | undefined {
  const snooze = summary?.snooze;
  if (!summary || !snooze) return summary;
  const { snooze: _applied, ...rest } = summary;
  if (snooze.state === "unknown") return rest;
  const now: Summary = { ...rest };
  if (summary.pending !== null) {
    now.pending = snooze.pending;
    delete now.unattended;
    if (snooze.unattended) now.unattended = snooze.unattended;
  }
  const tasks = summary.tasks;
  if (tasks && tasks.state !== "unknown") {
    const put = new Set(snooze.items.filter((item) => item.kind === "task").map((item) => item.id));
    const items = tasks.items.filter((item) => !put.has(item.taskId));
    now.tasks =
      snooze.taskCount === null
        ? ({ state: "unknown", count: null, items: null } satisfies UserTasks)
        : { state: tasks.state, count: items.length, items };
  }
  return now;
}

type Translator = (key: string, options?: Record<string, unknown>) => string;

function dayStart(date: Date): number {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
}

/**
 * When something comes back, in the reader's time zone: today or tomorrow by name, a weekday
 * within the week, else the date. Always with the time, so the choice is never a guess.
 */
export function snoozeTimeText(until: Date, now: Date, language: string, t: Translator): string {
  const time = new Intl.DateTimeFormat(language, {
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).format(until);
  const days = Math.round((dayStart(until) - dayStart(now)) / 86_400_000);
  if (days <= 0) return t("snoozeToday", { time });
  if (days === 1) return t("snoozeTomorrow", { time });
  if (days < 7)
    return t("snoozeWeekday", {
      day: new Intl.DateTimeFormat(language, { weekday: "short" }).format(until),
      time,
    });
  return t("snoozeDate", {
    date: new Intl.DateTimeFormat(language, { month: "short", day: "numeric" }).format(until),
    time,
  });
}

/** The name of a choice: 3 hours, 1 day, 2 days, 3 days, 1 week. */
export function snoozeDurationLabel(seconds: SnoozeDuration, t: Translator): string {
  if (seconds === 604800) return t("snoozeWeek");
  if (seconds < 86400) return t("snoozeHours", { count: seconds / 3600 });
  return t("snoozeDays", { count: seconds / 86400 });
}

/** Codes that say the item is no longer what the page showed: read the list again. */
const CHANGED = new Set(["snooze_conflict", "task_conflict", "task_not_found"]);

export type SnoozeResult = "done" | "changed" | "failed";

/**
 * Writes one snooze choice and says how it went. Whatever happens, the list is read again: the
 * summary, not this page, decides what counts now.
 */
export async function writeSnooze(
  groupId: string,
  target: SnoozeTarget,
  duration: SnoozeDuration | null,
  ifUntil: string | null,
  onChanged: () => void,
): Promise<{ result: SnoozeResult; until: string | null }> {
  const response = await setSnooze(groupId, target, duration, ifUntil).catch(() => null);
  onChanged();
  if (response?.ok) return { result: "done", until: response.result.until };
  if (response && CHANGED.has(String(response.error?.code || "")))
    return { result: "changed", until: null };
  return { result: "failed", until: null };
}

export type SnoozedRow = {
  key: string;
  groupId: string;
  groupTitle: string;
  item: SnoozedItem;
  /** The task as the summary lists it, for its title and the revision a change is made on. */
  task: UserTaskItem | null;
  /** The Group's snooze state was read just now, so the row can be changed. */
  writable: boolean;
};

/**
 * Everything put off in the Groups shown, soonest back first, whichever page its request was
 * on. A task the summary no longer lists is not shown: there is nothing to open or change.
 */
export function snoozedRows(
  groups: readonly GroupMeta[],
  summaries: Record<string, Summary>,
): SnoozedRow[] {
  const rows: SnoozedRow[] = [];
  for (const group of groups) {
    const groupId = String(group.group_id || "").trim();
    const summary = summaries[groupId];
    const snooze = summary?.snooze;
    if (!groupId || !snooze || snooze.state === "unknown") continue;
    const tasks = summary.tasks && summary.tasks.state !== "unknown" ? summary.tasks.items : [];
    const groupTitle = String(group.title || "").trim() || groupId;
    for (const item of snooze.items) {
      const task = item.kind === "task" ? (tasks.find((t) => t.taskId === item.id) ?? null) : null;
      if (item.kind === "task" && !task) continue;
      rows.push({
        key: JSON.stringify([groupId, item.kind, item.id]),
        groupId,
        groupTitle,
        item,
        task,
        writable: snoozeWritable(summary),
      });
    }
  }
  const compare = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
  return rows.sort(
    (a, b) =>
      Date.parse(a.item.until) - Date.parse(b.item.until) ||
      compare(a.groupId, b.groupId) ||
      compare(a.item.kind, b.item.kind) ||
      compare(a.item.id, b.item.id),
  );
}
