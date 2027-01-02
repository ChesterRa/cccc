import type { GroupMeta, LedgerEvent } from "../../types";
import { pendingReplyView } from "./model";
import type { Summary, UserTaskItem } from "./usePendingSummary";

/**
 * A Group's requests are read only once its summary has confirmed that some are open. A failed
 * refresh keeps the last confirmed count, marked stale, so a brief outage does not clear the list.
 */
export function inboxReadable(summary: Summary | undefined): boolean {
  return (
    !!summary &&
    (summary.state === "fresh" || summary.state === "stale") &&
    (summary.pending ?? 0) > 0
  );
}

const NO_TASK_ITEMS: UserTaskItem[] = [];

/** Tasks handed to the user that the last confirmed count lists, a stale one included. */
export function inboxTasks(summary: Summary | undefined): UserTaskItem[] {
  const tasks = summary?.tasks;
  return tasks && tasks.state !== "unknown" && tasks.count > 0 ? tasks.items : NO_TASK_ITEMS;
}

/** A Group gets a section when it has requests to read or tasks to list. */
export function inboxListed(summary: Summary | undefined): boolean {
  return inboxReadable(summary) || inboxTasks(summary).length > 0;
}

/**
 * A Group with nothing to list gets one line when either kind cannot be confirmed: without a
 * count, or with a zero that a failed refresh left behind. What one kind lists is shown even
 * when the other cannot be read; its count then carries the "?".
 */
export function inboxUnknown(summary: Summary | undefined): boolean {
  if (!summary) return true;
  // Not read yet: the list says that it is loading.
  if (summary.unread) return false;
  if (inboxListed(summary)) return false;
  const tasks = summary.tasks;
  return (
    summary.pending === null ||
    (summary.state !== "fresh" && summary.pending === 0) ||
    tasks?.state === "unknown" ||
    tasks?.state === "stale"
  );
}

/** An open request stays listed until the ledger confirms an answer or a withdrawal. */
export function inboxStillOpen(event: LedgerEvent): boolean {
  const state = pendingReplyView(event)?.state;
  return state !== "answered" && state !== "withdrawn";
}

/** Working Groups first, then archived ones, each in the sidebar's order. */
export function inboxGroupOrder(
  orderedGroups: readonly GroupMeta[],
  archivedGroupIds: readonly string[],
): GroupMeta[] {
  const archived = new Set(archivedGroupIds);
  const id = (group: GroupMeta) => String(group.group_id || "").trim();
  return [
    ...orderedGroups.filter((group) => id(group) && !archived.has(id(group))),
    ...orderedGroups.filter((group) => id(group) && archived.has(id(group))),
  ];
}
