import { isWebModelRuntime, type Actor, type ChatMessageData, type LedgerEvent } from "../types";
import { shouldShowInConversation } from "../hooks/chat/chatTabBasics";
import { startupInputGeneration } from "../hooks/useStartupInputWaiting";
import { isConnectMessage, isCrossInstanceInboundMessage } from "./crossInstanceMessages";
import { isFormalChatMessageEvent } from "./chatSend";
import { hasRenderableChatMessageContent } from "./ledgerEventHandlers";
import { getTerminalProgramReport } from "./terminalProgramStatus";

function localRuntime(actor: Actor): boolean {
  return (
    actor.running === true &&
    !actor.internal_kind &&
    !actor.external_session_id &&
    !actor.external_session_kind &&
    actor.runtime_state_source !== "external_session" &&
    !isWebModelRuntime(actor.runtime) &&
    !isWebModelRuntime(actor.effective_runtime)
  );
}

function reportsError(actor: Actor): boolean {
  return (
    localRuntime(actor) &&
    !actor.runtime_confirmation_required &&
    (actor.effective_working_state === "error" ||
      getTerminalProgramReport(actor)?.state === "error")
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
    shouldShowInConversation(ev) &&
    !data?.src_group_id &&
    !data?.dst_group_id &&
    !data?.connect_message &&
    !ev._connect_delivery &&
    !isConnectMessage(data) &&
    !isCrossInstanceInboundMessage(ev.by, data) &&
    !data?.client_id?.startsWith("cross_group:")
  );
}

// A local handoff is another member's new send, not a relay or a reply.
function localHandoff(ev: LedgerEvent, actors: readonly Actor[]): boolean {
  const data = ev.data as ChatMessageData | undefined;
  return (
    !data?.reply_to &&
    (data?.message_mode === "send" || data?.message_mode === "request_reply") &&
    actors.some((actor) => actor.id === ev.by && !actor.internal_kind)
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
  if (!localMessage(groupId, ev) || (ev.by !== "user" && !localHandoff(ev, actors))) return [];
  return actors.filter((actor) => reportsError(actor) && stillWaiting(ev, actor));
}

export type ReplyAttention = {
  errors?: string[];
  confirmations?: { id: string; runtime?: string; open: () => void }[];
  startup?: { id: string; generation: string; open: () => void }[];
};

function waitingTerminal(actor: Actor): string {
  if (
    actor.enabled === false ||
    actor.runtime_retired ||
    actor.runtime_confirmation_paused ||
    actor.runtime_confirmation_required ||
    !localRuntime(actor) ||
    reportsError(actor)
  )
    return "";
  return startupInputGeneration(actor);
}

// A member can restart with the same registration and a different terminal.
export function sameTerminalNotice(actor: Actor, current: Actor): boolean {
  if (actor.runtime_confirmation_required) return current.runtime_confirmation_required === true;
  const generation = waitingTerminal(actor);
  return !!generation && generation === waitingTerminal(current);
}

// Each member gets at most one mark in the unfiltered live history. For plain
// sends a later chat message is enough to withdraw it, even without a reply link.
export function currentReplyAttention(
  groupId: string,
  events: readonly LedgerEvent[] | undefined,
  actors: readonly Actor[],
  terminals?: { visible: readonly Actor[]; open: (actor: Actor) => void },
): Map<string, ReplyAttention> {
  const result = new Map<string, ReplyAttention>();
  if (!events?.length) return result;
  const remaining = new Set(actors.filter(reportsError));
  for (const actor of terminals?.visible ?? []) {
    if ((actor.runtime_confirmation_required && localRuntime(actor)) || waitingTerminal(actor))
      remaining.add(actor);
  }
  const held = new Map<Actor, string>();
  const spoke = new Set<string>();
  for (let i = events.length - 1; i >= 0 && remaining.size; i--) {
    const ev = events[i];
    if (!ev.id || !localMessage(groupId, ev)) continue;
    if (ev.by !== "user") {
      if (ev.by && hasRenderableChatMessageContent(ev)) spoke.add(ev.by);
      if (!localHandoff(ev, actors)) continue;
    }
    if (!ev._obligation_status) continue;
    for (const actor of remaining) {
      const status = ev._obligation_status[actor.id];
      if (!status || ev.by === actor.id) continue;
      const pending = stillWaiting(ev, actor) && (status.reply_requested || !spoke.has(actor.id));
      if (actor.runtime_confirmation_required || waitingTerminal(actor)) {
        // A startup gate alone says nothing about a particular delivery. Only a
        // retryable failure proves that the attempt ended before submission.
        const heldHere = actor.runtime_confirmation_required
          ? status.delivery_state === "claimed"
          : status.delivery_state === "failed" && status.waiting_reason === "not_submitted";
        if (pending && heldHere) {
          if (ev.by === "user" || !held.has(actor)) held.set(actor, ev.id);
          if (ev.by !== "user") continue;
        }
        remaining.delete(actor);
        continue;
      }
      remaining.delete(actor);
      if (!pending) continue;
      const attention = result.get(ev.id) ?? {};
      (attention.errors ??= []).push(actor.id);
      result.set(ev.id, attention);
    }
  }
  if (terminals) {
    for (const [actor, id] of held) {
      const attention = result.get(id) ?? {};
      const open = () => terminals.open(actor);
      if (actor.runtime_confirmation_required) {
        (attention.confirmations ??= []).push({
          id: actor.id,
          runtime: actor.effective_runtime || actor.runtime,
          open,
        });
      } else {
        (attention.startup ??= []).push({
          id: actor.id,
          generation: startupInputGeneration(actor),
          open,
        });
      }
      result.set(id, attention);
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
