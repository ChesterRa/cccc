import type { LedgerEvent, LedgerEventStatusPayload } from "../../types";
import { apiForm, apiJson, type ApiResponse } from "./base";
import { attachmentLimitError } from "./context";

export type PendingReplyUnattended = {
  state: "fresh" | "unknown";
  needs_user: number | null;
  with_chet: number | null;
  unknown: number | null;
};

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
};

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

export function fetchPendingReplies(groupId: string, before?: string, init?: RequestInit) {
  const query = new URLSearchParams({ limit: "50" });
  if (before) query.set("before", before);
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
