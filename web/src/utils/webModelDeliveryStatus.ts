import {
  isBrowserWebModelRuntime,
  type Actor,
  type ChatMessageData,
  type LedgerEvent,
  type WebModelDeliveryAttention,
  type WebModelDeliveryStatusPayload,
} from "../types";
import { isConnectMessage, isCrossInstanceInboundMessage } from "./crossInstanceMessages";
import { isInboundCopy } from "./inboundCopy";

// The user's own forward names its source, yet is sent here like any message. The cross-group
// transport writes `<group>::user`, or, in copies from earlier releases, its own client ID.
function isUserForward(event: LedgerEvent, data: ChatMessageData | undefined): boolean {
  return event.by === "user" && !data?.client_id?.startsWith("cross_group:");
}

// Message rows and pinned copies must agree on the local browser recipients.
// Use the expanded recipients in member order, independent of receipt order.
export function browserGroupRecipientIds(event: LedgerEvent, actors: readonly Actor[]): string[] {
  const recipients = event._obligation_status;
  const data = event.data as ChatMessageData | undefined;
  if (
    event.kind !== "chat.message" ||
    !recipients ||
    data?.message_mode === "mail" ||
    (isInboundCopy(event) && !isUserForward(event, data)) ||
    data?.dst_group_id ||
    isCrossInstanceInboundMessage(event.by, data) ||
    isConnectMessage(data) ||
    data?.connect_message ||
    event._connect_delivery
  ) {
    return [];
  }
  return actors
    .filter(
      (actor) =>
        isBrowserWebModelRuntime(actor.runtime) &&
        Object.prototype.hasOwnProperty.call(recipients, actor.id),
    )
    .map((actor) => actor.id);
}

export type WebModelDeliveryState =
  | "submitting"
  | "submitted"
  | "bound"
  | "pending"
  | "ambiguous"
  | "failed";

export type WebModelDeliveryStatus = {
  state: WebModelDeliveryState;
  actorId: string;
  deliveryId: string;
  updatedAt: string;
  /** Readable reason for the status tooltip. */
  detail: string;
  /** Machine-readable browser evidence, such as `composer_occupied`, when the record has it. */
  evidence?: string;
  /** The batch stays unverified, but the member's delivery target has resolved it after review or
   *  moved on to a later batch, so nothing is left to check and resume. */
  recoveryClosed?: boolean;
};

type Translate = (key: string, options?: Record<string, unknown>) => string;

// The browser evidence codes CCCC recognizes (`browser_submission_code` in cccc-core). Group
// visitors and exhibits see one of these in place of the diagnostics.
export const WEB_MODEL_DELIVERY_EVIDENCE_CODES: ReadonlySet<string> = new Set([
  "composer_occupied",
  "message_echo",
  "conversation_url_changed",
  "composer_cleared",
  "generation_started",
  "staged_draft_changed",
  "deferred_retry_budget_exhausted",
  "interrupted_dispatch",
  "interrupted_browser_turn",
  "browser_error_after_dispatch_fence",
  "submit_unverified",
  "click_dispatch_unknown",
  "running_without_echo",
]);

/** Hover text for a delivery status: a recognized evidence code reads as its sentence, and any
 *  other detail stays as recorded. */
export function webModelDeliveryDetailText(t: Translate, detail: string): string {
  const text = detail.trim();
  return WEB_MODEL_DELIVERY_EVIDENCE_CODES.has(text)
    ? t(`chat:webModelDelivery.evidence.${text}`)
    : text;
}

export const WEB_MODEL_DELIVERY_APP_PERMISSION_HINT_MAX_AGE_MS = 30 * 60 * 1000;

export function webModelDeliveryNeedsAppPermissionHint(
  status?: WebModelDeliveryStatus | null,
  dismissed = false,
): boolean {
  if (dismissed) return false;
  return (
    status?.state === "submitting" ||
    status?.state === "submitted" ||
    status?.state === "pending" ||
    status?.state === "bound" ||
    status?.state === "ambiguous"
  );
}

export function webModelDeliveryStatusIsFreshForAppPermissionHint(
  status?: WebModelDeliveryStatus | null,
  nowMs = Date.now(),
  maxAgeMs = WEB_MODEL_DELIVERY_APP_PERMISSION_HINT_MAX_AGE_MS,
): boolean {
  if (!status) return false;
  const updatedMs = Date.parse(String(status.updatedAt || ""));
  if (!Number.isFinite(updatedMs)) return false;
  const ageMs = Number(nowMs) - updatedMs;
  return ageMs >= 0 && ageMs <= Math.max(0, Number(maxAgeMs));
}

/** CCCC held this batch back because a different draft occupied the composer, so the
 *  conversation never received it and nothing in it can be waiting for app access. */
function heldBackByDraft(status: WebModelDeliveryStatus): boolean {
  return status.state === "ambiguous" && status.evidence === "composer_occupied";
}

export function latestWebModelDeliveryStatusNeedingAppPermissionHint(
  statuses: Record<string, WebModelDeliveryStatus> | undefined,
  dismissed = false,
  options?: { nowMs?: number; maxAgeMs?: number },
): WebModelDeliveryStatus | null {
  if (dismissed || !statuses) return null;
  const nowMs = options?.nowMs ?? Date.now();
  const maxAgeMs = options?.maxAgeMs ?? WEB_MODEL_DELIVERY_APP_PERMISSION_HINT_MAX_AGE_MS;
  const all = Object.values(statuses).filter((status) =>
    webModelDeliveryStatusIsFreshForAppPermissionHint(status, nowMs, maxAgeMs),
  );
  // While an Actor's latest delivery is held back by a draft, an earlier batch of the same Actor
  // must not bring the permission notice back: the draft is what blocks it.
  const latestByActor = new Map<string, WebModelDeliveryStatus>();
  for (const status of all) {
    const current = latestByActor.get(status.actorId);
    if (!current || String(status.updatedAt || "") >= String(current.updatedAt || "")) {
      latestByActor.set(status.actorId, status);
    }
  }
  let latest: WebModelDeliveryStatus | null = null;
  for (const status of all) {
    // A batch closed for recovery was reviewed and released: it brings no notice itself, yet as an
    // Actor's latest batch it still keeps that Actor's earlier batches quiet while a draft holds it.
    if (status.recoveryClosed) continue;
    if (heldBackByDraft(latestByActor.get(status.actorId) ?? status)) continue;
    if (!webModelDeliveryNeedsAppPermissionHint(status)) continue;
    if (!latest || String(status.updatedAt || "") >= String(latest.updatedAt || "")) {
      latest = status;
    }
  }
  return latest;
}

/** Orders two ledger times. The daemon writes six fractional digits, finer than `Date.parse`
 *  keeps, so UTC times are compared on their digits; other forms fall back to `Date.parse`. */
export function compareRecordTimes(a: string, b: string): number {
  const digits = (value: string) => {
    const match = /^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})(?:\.(\d+))?(?:Z|[+-]00:00)$/.exec(
      value.trim(),
    );
    return match ? `${match[1]}.${(match[2] ?? "").padEnd(9, "0").slice(0, 9)}` : null;
  };
  const left = digits(a);
  const right = digits(b);
  if (left !== null && right !== null) return left < right ? -1 : left > right ? 1 : 0;
  const leftMs = Date.parse(a);
  const rightMs = Date.parse(b);
  if (!Number.isFinite(leftMs) || !Number.isFinite(rightMs)) {
    return Number(Number.isFinite(leftMs)) - Number(Number.isFinite(rightMs));
  }
  return Math.sign(leftMs - rightMs);
}

type BatchView = { state?: string; actor?: string; delivery?: string; closed?: boolean };

/** The daemon closes recovery for a batch that the member's delivery target has resolved or moved
 *  past. A raw record or an older read of the same, still unverified batch carries no marker and
 *  must not reopen it; a later confirmed state of the batch needs none. */
function keepsRecoveryClosed(winner: BatchView, other: BatchView): boolean {
  return (
    winner.state === "ambiguous" &&
    !winner.closed &&
    other.closed === true &&
    !!winner.delivery &&
    winner.actor === other.actor &&
    winner.delivery === other.delivery
  );
}

/** The later of two observations of one message's browser delivery. A response or a reloaded row
 *  without one keeps the observation already shown; on equal times the incoming one wins. */
export function newerWebModelDeliveryStatus(
  incoming?: WebModelDeliveryStatusPayload,
  existing?: WebModelDeliveryStatusPayload,
): WebModelDeliveryStatusPayload | undefined {
  if (!incoming) return existing;
  if (!existing) return incoming;
  const [winner, other] =
    compareRecordTimes(String(incoming.updated_at || ""), String(existing.updated_at || "")) >= 0
      ? [incoming, existing]
      : [existing, incoming];
  const view = (payload: WebModelDeliveryStatusPayload): BatchView => ({
    state: payload.state,
    actor: payload.actor_id,
    delivery: payload.delivery_id,
    closed: payload.recovery_closed === true,
  });
  return keepsRecoveryClosed(view(winner), view(other))
    ? { ...winner, recovery_closed: true }
    : winner;
}

const DELIVERY_KIND_TO_STATE: Record<string, WebModelDeliveryState> = {
  "web_model.browser_delivery.submitting": "submitting",
  "web_model.browser_delivery.submitted": "submitted",
  "web_model.browser_delivery.bound": "bound",
  "web_model.browser_delivery.pending": "pending",
  "web_model.browser_delivery.ambiguous": "ambiguous",
  "web_model.browser_delivery.failed": "failed",
};

const DELIVERY_STATES: WebModelDeliveryState[] = [
  "submitting",
  "submitted",
  "bound",
  "pending",
  "ambiguous",
  "failed",
];

function eventData(event: LedgerEvent): Record<string, unknown> {
  return event.data && typeof event.data === "object"
    ? (event.data as Record<string, unknown>)
    : {};
}

function eventIds(data: Record<string, unknown>): string[] {
  const ids = Array.isArray(data.event_ids)
    ? data.event_ids.map((id) => String(id || "").trim()).filter((id) => id)
    : [];
  if (ids.length > 0) return ids;
  const triggerId = String(data.trigger_event_id || "").trim();
  return triggerId ? [triggerId] : [];
}

function browserEvidence(data: Record<string, unknown>): string {
  const browser =
    data.browser && typeof data.browser === "object"
      ? (data.browser as Record<string, unknown>)
      : {};
  return String(browser.submission_evidence || data.submission_evidence || "").trim();
}

/** Ambiguous and failed records show their recorded reason first; the others keep their evidence
 *  first, as before. */
function browserDetail(state: WebModelDeliveryState, data: Record<string, unknown>): string {
  const error = String(data.error || data.commit_error || "").trim();
  const evidence = browserEvidence(data);
  return state === "ambiguous" || state === "failed" ? error || evidence : evidence || error;
}

function statusFromMessageEvent(event: LedgerEvent): WebModelDeliveryStatus | null {
  const eventId = String(event.id || "").trim();
  if (!eventId) return null;
  const payload = event._web_model_delivery_status as WebModelDeliveryStatusPayload | undefined;
  if (!payload || typeof payload !== "object") return null;
  const state = String(payload.state || "").trim() as WebModelDeliveryState;
  if (!state || !DELIVERY_STATES.includes(state)) return null;
  return {
    state,
    actorId: String(payload.actor_id || "").trim(),
    deliveryId: String(payload.delivery_id || "").trim(),
    updatedAt: String(payload.updated_at || "").trim(),
    detail: String(payload.detail || "").trim(),
    evidence: String(payload.submission_evidence || "").trim(),
    recoveryClosed: payload.recovery_closed === true,
  };
}

export function buildWebModelDeliveryStatusByEventId(
  events: LedgerEvent[] | undefined,
  browserActorIds?: ReadonlySet<string>,
): Record<string, WebModelDeliveryStatus> {
  const statuses: Record<string, WebModelDeliveryStatus> = {};
  // A window can list a message's stored status and the raw records in any order: the later
  // record wins, not the later position.
  const view = (status: WebModelDeliveryStatus): BatchView => ({
    state: status.state,
    actor: status.actorId,
    delivery: status.deliveryId,
    closed: status.recoveryClosed === true,
  });
  const keep = (eventId: string, status: WebModelDeliveryStatus) => {
    const current = statuses[eventId];
    if (!current) {
      statuses[eventId] = status;
      return;
    }
    const [winner, other] =
      compareRecordTimes(status.updatedAt, current.updatedAt) >= 0
        ? [status, current]
        : [current, status];
    statuses[eventId] = keepsRecoveryClosed(view(winner), view(other))
      ? { ...winner, recoveryClosed: true }
      : winner;
  };
  for (const event of Array.isArray(events) ? events : []) {
    const messageStatus = statusFromMessageEvent(event);
    if (messageStatus && event.id) {
      keep(String(event.id), messageStatus);
      continue;
    }
    const kind = String(event.kind || "").trim();
    const state = DELIVERY_KIND_TO_STATE[kind];
    if (!state) continue;
    const data = eventData(event);
    const ids = eventIds(data);
    if (ids.length === 0) continue;
    const status: WebModelDeliveryStatus = {
      state,
      actorId: String(data.actor_id || "").trim(),
      deliveryId: String(data.delivery_id || "").trim(),
      updatedAt: String(event.ts || "").trim(),
      detail: browserDetail(state, data),
      evidence: browserEvidence(data),
    };
    for (const id of ids) {
      keep(id, status);
    }
  }
  // Historical browser receipts do not offer controls or app-permission hints
  // for Actors that now use native event delivery (or no longer exist).
  if (browserActorIds) {
    for (const [eventId, status] of Object.entries(statuses)) {
      if (!browserActorIds.has(status.actorId)) delete statuses[eventId];
    }
  }
  return statuses;
}

/** Delivery statuses for the conversation on screen. Message rows also read the statuses stored on
 *  the rows shown, which a sender filter or a task conversation may have read beyond the live
 *  conversation, so those rows keep their label; the app permission notice reads only the live
 *  conversation, so choosing a view neither brings it up nor takes it away. */
export function chatWebModelDeliveryStatuses(
  liveEvents: LedgerEvent[],
  shownRows: LedgerEvent[],
  browserActorIds: ReadonlySet<string>,
): { live: Record<string, WebModelDeliveryStatus>; rows: Record<string, WebModelDeliveryStatus> } {
  return {
    live: buildWebModelDeliveryStatusByEventId(liveEvents, browserActorIds),
    rows: buildWebModelDeliveryStatusByEventId([...liveEvents, ...shownRows], browserActorIds),
  };
}

/** What a running ChatGPT Web Model member's browser delivery needs from the user, if anything:
 *  the same state its runtime panel shows. The Agent bar tile, its label and the Agent tab read
 *  this one rule. */
export function webModelDeliveryAttention(
  actor: Actor,
  isRunning: boolean,
): WebModelDeliveryAttention | null {
  if (!isRunning || !isBrowserWebModelRuntime(actor.runtime)) return null;
  const value = actor.web_model_delivery_attention;
  return value === "ambiguous" || value === "blocked" || value === "failed" ? value : null;
}
