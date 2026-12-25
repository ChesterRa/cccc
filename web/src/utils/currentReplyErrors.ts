import { isWebModelRuntime, type Actor, type ChatMessageData, type LedgerEvent } from "../types";
import { isConnectMessage, isCrossInstanceInboundMessage } from "./crossInstanceMessages";
import { isFormalChatMessageEvent } from "./chatSend";
import { hasRenderableChatMessageContent } from "./ledgerEventHandlers";
import { getTerminalProgramReport } from "./terminalProgramStatus";

function reportsError(actor: Actor): boolean {
  if (
    actor.running !== true ||
    actor.internal_kind ||
    actor.external_session_id ||
    actor.external_session_kind ||
    actor.runtime_state_source === "external_session" ||
    isWebModelRuntime(actor.runtime) ||
    isWebModelRuntime(actor.effective_runtime)
  )
    return false;
  return (
    actor.effective_working_state === "error" || getTerminalProgramReport(actor)?.state === "error"
  );
}

function localMessage(groupId: string, ev: LedgerEvent): boolean {
  const data = ev.data as ChatMessageData | undefined;
  return (
    !!groupId &&
    ev.group_id === groupId &&
    isFormalChatMessageEvent(ev) &&
    !data?.pending_placeholder &&
    data?.message_mode !== "mail" &&
    !data?.dst_group_id &&
    !data?.connect_message &&
    !ev._connect_delivery &&
    !isConnectMessage(data) &&
    !isCrossInstanceInboundMessage(ev.by, data) &&
    !data?.client_id?.startsWith("cross_group:")
  );
}

// A cached or provisional receipt can predate a new member with the same ID.
function stillWaiting(ev: LedgerEvent, actor: Actor) {
  const status = ev._obligation_status?.[actor.id];
  return (
    status &&
    !status.replied &&
    !status.cancelled &&
    Date.parse(ev.ts || "") > Date.parse(actor.created_at || "")
  );
}

// A person can open an older, unanswered request explicitly. The detail is the
// recipient's current report, separate from that particular message's receipt.
export function currentRecipientErrors(groupId: string, ev: LedgerEvent, actors: readonly Actor[]) {
  if (ev.by !== "user" || !localMessage(groupId, ev)) return [];
  return actors.filter((actor) => reportsError(actor) && stillWaiting(ev, actor));
}

// Each member gets at most one mark in the unfiltered live history. For plain
// sends a later chat message is enough to withdraw it, even without a reply link.
export function currentReplyErrors(
  groupId: string,
  events: readonly LedgerEvent[] | undefined,
  actors: readonly Actor[],
): Map<string, string[]> {
  const result = new Map<string, string[]>();
  if (!events?.length) return result;
  const remaining = new Set(actors.filter(reportsError));
  const spoke = new Set<string>();
  for (let i = events.length - 1; i >= 0 && remaining.size; i--) {
    const ev = events[i];
    if (!ev.id || !localMessage(groupId, ev)) continue;
    if (ev.by !== "user") {
      if (ev.by && hasRenderableChatMessageContent(ev)) spoke.add(ev.by);
      continue;
    }
    if (!ev._obligation_status) continue;
    for (const actor of remaining) {
      const status = ev._obligation_status[actor.id];
      if (!status) continue;
      remaining.delete(actor);
      if (!stillWaiting(ev, actor) || (!status.reply_requested && spoke.has(actor.id))) continue;
      const ids = result.get(ev.id) ?? [];
      ids.push(actor.id);
      result.set(ev.id, ids);
    }
  }
  return result;
}

// Terminal reports carry state only. A managed turn may provide a redacted explanation.
export function currentErrorDetail(actor: Actor): string | undefined {
  if (actor.effective_working_state !== "error") return undefined;
  const reason = actor.effective_working_reason?.trim();
  if (
    !reason ||
    /^(headless_\w+|managed_agent_session|provider_headless_session|antigravity_hook)$/.test(reason)
  )
    return undefined;
  return reason;
}
