import type { LedgerEvent, LedgerEventStatusPayload } from "../../types";
import { apiForm, apiJson, type ApiResponse } from "./base";
import { attachmentLimitError } from "./context";

export type PendingReplyUnattended = {
  state: "fresh" | "unknown";
  needs_user: number | null;
  with_chet: number | null;
  unknown: number | null;
};

/** A task a member handed to the user: its step is ready and its instructions are listed. */
export type PendingUserTaskItem = {
  task_id: string;
  title: string;
  assignee: string | null;
  /** The assignee's title while it is a member with one; null otherwise. */
  assignee_title?: string | null;
  rev: number;
  /** Full event IDs of the messages that tell the user what to do, in order. */
  user_instructions: string[];
  /** Who a reply from the inbox goes to: the member the done notice would go to; null if none. */
  reply_target?: { id: string; title: string | null } | null;
};

export type PendingUserTasks =
  | { state: "fresh"; count: number; items: PendingUserTaskItem[] }
  | { state: "unknown"; count: null; items: null };

export type PendingReplySummary = {
  group_id: string;
  state: "fresh" | "unknown";
  pending: number | null;
  unattended?: PendingReplyUnattended;
  oldest_ts?: string | null;
  revision?: string;
  /** The newest message to the user not seen yet; null when none, absent when not known. */
  new_message_id?: string | null;
  as_of?: string;
  error?: unknown;
  /** Read on its own: its failure leaves the requests above as they are. Absent from a daemon
   * that does not list tasks. */
  user_tasks?: PendingUserTasks;
  /** What the user put off until later, and the counts without it. The fields above keep every
   * open item; absent from a daemon without snoozing. */
  snooze?: PendingSnoozes;
};

/** One item put off until `until` (RFC 3339, UTC). A request names its sender as the message
 * did when it was sent; `preview` is its question or first line, null when it has no text. */
export type PendingSnoozedItem =
  | {
      kind: "request";
      id: string;
      by: string;
      by_title?: string;
      ts: string;
      preview: string | null;
      until: string;
    }
  | { kind: "task"; id: string; until: string };

export type PendingSnoozes =
  | {
      state: "fresh";
      /** Requests that count now; null when the requests could not be read. */
      pending: number | null;
      /** Tasks that count now; null when the tasks could not be read. */
      task_count: number | null;
      unattended?: PendingReplyUnattended;
      items: PendingSnoozedItem[];
    }
  | { state: "unknown" };

export type PendingReplyPage = {
  events: LedgerEvent[];
  statuses: Record<string, LedgerEventStatusPayload>;
  total: number;
  has_more: boolean;
  before?: string | null;
};

/** A choice, other words, or (version 2) a choice with the user's note added. */
export type PendingReplyAnswer =
  | { v: 1; option_id: string }
  | { v: 1; text: string }
  | { v: 2; option_id: string; note: string };

export function fetchPendingReplySummary(init?: RequestInit) {
  return apiJson<{ groups: PendingReplySummary[] }>("/api/v1/reply-requests/summary", {
    ...init,
    cache: "no-store",
  });
}

/** `seen` is false when a newer message to the user has come since. */
export function markMessageSeen(groupId: string, eventId: string) {
  return apiJson<{ seen: boolean }>(`/api/v1/groups/${encodeURIComponent(groupId)}/messages/seen`, {
    method: "POST",
    body: JSON.stringify({ event_id: eventId }),
  });
}

/** `now` leaves out the requests put off until later, before paging. */
export function fetchPendingReplies(
  groupId: string,
  before?: string,
  init?: RequestInit,
  view?: "now",
) {
  const query = new URLSearchParams({ limit: "50" });
  if (before) query.set("before", before);
  if (view) query.set("view", view);
  return apiJson<PendingReplyPage>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/reply-requests/pending?${query}`,
    { ...init, cache: "no-store" },
  );
}

/**
 * Records an answer. Files pasted with it go up in the same request and land in the same
 * reply; without files the answer is sent as JSON, exactly as before.
 */
export async function answerPendingReply(
  groupId: string,
  eventId: string,
  clientId: string,
  answer: PendingReplyAnswer,
  files: readonly File[] = [],
  init?: RequestInit,
): Promise<ApiResponse<{ event: LedgerEvent; duplicate?: boolean }>> {
  const base = `/api/v1/groups/${encodeURIComponent(groupId)}/messages/${encodeURIComponent(eventId)}/reply-request`;
  if (files.length === 0) {
    return apiJson<{ event: LedgerEvent; duplicate?: boolean }>(`${base}/answer`, {
      ...init,
      method: "POST",
      body: JSON.stringify({ client_id: clientId, answer }),
    });
  }
  // The same total as any message; checked first so a doomed upload never starts.
  const tooLarge = attachmentLimitError(files);
  if (tooLarge) return tooLarge;
  const form = new FormData();
  form.append("client_id", clientId);
  form.append("answer", JSON.stringify(answer));
  for (const file of files) form.append("files", file);
  return apiForm<{ event: LedgerEvent; duplicate?: boolean }>(`${base}/answer_upload`, form, init);
}

export type UserStepDoneResult = {
  task_id: string;
  rev: number;
  /** recorded: a notice went into the ledger for the member who carries on; failed: none did. */
  notification: "recorded" | "failed";
};

// A mark that never answers must not hold the row: after this the list read again decides.
const STEP_DONE_TIMEOUT_MS = 10_000;

/**
 * Marks the user's step on a task done, for the revision whose instructions were shown. Only the
 * receipt for this task, at a later revision, with a known notice result, counts as marked: an
 * empty or foreign answer says nothing about the step, and the list read again decides.
 */
export async function markUserStepDone(
  groupId: string,
  taskId: string,
  taskRev: number,
): Promise<ApiResponse<UserStepDoneResult>> {
  const response = await apiJson<UserStepDoneResult>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/tasks/${encodeURIComponent(taskId)}/user-step-done`,
    {
      method: "POST",
      body: JSON.stringify({ if_task_rev: taskRev }),
      signal: AbortSignal.timeout(STEP_DONE_TIMEOUT_MS),
    },
  );
  if (!response.ok) return response;
  const receipt = response.result as Partial<UserStepDoneResult> | null | undefined;
  const rev = receipt?.rev;
  return receipt?.task_id === taskId &&
    typeof rev === "number" &&
    Number.isInteger(rev) &&
    rev > taskRev &&
    (receipt.notification === "recorded" || receipt.notification === "failed")
    ? response
    : {
        ok: false,
        error: { code: "unconfirmed_receipt", message: "The answer does not confirm this step." },
      };
}

/** The choices Snooze offers, in seconds: 3 hours, 1, 2 and 3 days, a week. */
export type SnoozeDuration = 10800 | 86400 | 172800 | 259200 | 604800;

export type SnoozeTarget =
  | { kind: "request"; id: string }
  | { kind: "task"; id: string; rev: number };

export type SnoozeReceipt = {
  group_id: string;
  kind: "request" | "task";
  id: string;
  until: string | null;
};

const SNOOZE_TIMEOUT_MS = 10_000;

/**
 * Puts a request or a task off for `duration` seconds from now, or brings it back with null.
 * `ifUntil` is the time it was put off until as the page last read it, null when it was not:
 * another device's newer choice is never overwritten. Only the receipt for this item, saying
 * what was asked, counts; anything else is left to the summary read again.
 */
export async function setSnooze(
  groupId: string,
  target: SnoozeTarget,
  duration: SnoozeDuration | null,
  ifUntil: string | null,
): Promise<ApiResponse<SnoozeReceipt>> {
  const body =
    target.kind === "task"
      ? { kind: "task", id: target.id, if_task_rev: target.rev }
      : { kind: "request", id: target.id };
  const response = await apiJson<SnoozeReceipt>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/snooze`,
    {
      method: "POST",
      body: JSON.stringify({ ...body, duration_seconds: duration, if_until: ifUntil }),
      // A write that never answers must not hold the clock: after this the page reads the list
      // again and says it could not confirm, without claiming the write failed.
      signal: AbortSignal.timeout(SNOOZE_TIMEOUT_MS),
    },
  );
  if (!response.ok) return response;
  const receipt = response.result as Partial<SnoozeReceipt> | null | undefined;
  const until = receipt?.until;
  return receipt?.group_id === groupId &&
    receipt.kind === target.kind &&
    receipt.id === target.id &&
    (duration === null
      ? until === null
      : typeof until === "string" && Number.isFinite(Date.parse(until)))
    ? response
    : {
        ok: false,
        error: { code: "unconfirmed_receipt", message: "The answer does not confirm this change." },
      };
}
