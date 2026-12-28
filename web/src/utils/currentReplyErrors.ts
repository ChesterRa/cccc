import type { Actor, ChatMessageData, LedgerEvent } from "../types";
import { shouldShowInConversation } from "../hooks/chat/chatTabBasics";
import { startupInputGeneration } from "../hooks/useStartupInputWaiting";
import { isConnectMessage, isCrossInstanceInboundMessage } from "./crossInstanceMessages";
import { isFormalChatMessageEvent } from "./chatSend";
import {
  getRecipientActorIdsForEvent,
  hasRenderableChatMessageContent,
} from "./ledgerEventHandlers";
import { localMember, localRuntime, reportsError } from "./memberError";
import { resumePaused } from "./resumeRefusal";
import { runtimeConfirmationKeys } from "./runtimeConfirmationKeys";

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
  confirmations?: { id: string; runtime?: string; paused?: string; open: () => void }[];
  startup?: { id: string; generation: string; open: () => void }[];
};

/** Use the same explanation as the member's terminal, including a reported sign-in requirement. */
export function pausedStartup(actor: Actor): string | undefined {
  if (
    actor.running !== false ||
    actor.enabled === false ||
    actor.runtime_retired ||
    actor.runtime_confirmation_required ||
    !localMember(actor)
  )
    return undefined;
  if (resumePaused(actor)) return "runtimeResumeFailedTitle";
  if (!actor.runtime_confirmation_paused) return undefined;
  return runtimeConfirmationKeys(
    actor.effective_runtime || actor.runtime,
    actor.runtime_confirmation_pause_reason,
  ).paused;
}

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
  const pause = pausedStartup(actor);
  if (pause) return pause === pausedStartup(current);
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
    if (
      pausedStartup(actor) ||
      (actor.runtime_confirmation_required && localRuntime(actor)) ||
      waitingTerminal(actor)
    )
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
      const paused = pausedStartup(actor);
      const starting = waitingTerminal(actor);
      if (paused || starting) {
        // An old receipt can still name the previous holder of a role.
        const mode = (ev.data as ChatMessageData | undefined)?.message_mode;
        if (mode !== "send" && mode !== "request_reply") continue;
        if (!getRecipientActorIdsForEvent(ev, [actor]).length) continue;
      }
      const pending = stillWaiting(ev, actor) && (status.reply_requested || !spoke.has(actor.id));
      if (actor.runtime_confirmation_required || paused || starting) {
        // ChatTab checks the current Group and member. A saved waiting_reason can
        // predate a resume, but on a failed attempt it still proves retryability.
        const retryable =
          status.delivery_state === "failed" &&
          (paused ? !!status.waiting_reason : status.waiting_reason === "not_submitted");
        // Nothing is written to a terminal before it is ready, so what is claimed for it waits.
        // What a conversation had claimed before it was lost may have arrived.
        const heldHere =
          (status.delivery_state === "claimed" && !resumePaused(actor)) ||
          (paused ? status.delivery_state === "" || retryable : !!starting && retryable);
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
      const paused = pausedStartup(actor);
      if (actor.runtime_confirmation_required || paused) {
        (attention.confirmations ??= []).push({
          id: actor.id,
          runtime: actor.effective_runtime || actor.runtime,
          paused,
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
