import type { LedgerEvent } from "../../types";
import { hasTaskRef } from "../taskView/taskConversationModel";

/** The most recent follow-up messages shown; the conversation holds every one. */
export const FOLLOW_UP_LIMIT = 20;

function recipients(event: LedgerEvent): string[] {
  const to = (event.data as { to?: unknown } | undefined)?.to;
  return Array.isArray(to) ? to.filter((id): id is string => typeof id === "string") : [];
}

function replyTo(event: LedgerEvent): string {
  const parent = (event.data as { reply_to?: unknown } | undefined)?.reply_to;
  return typeof parent === "string" ? parent.trim() : "";
}

/**
 * What the user and the members said about the step after its latest instruction: messages
 * that carry the task's reference, and the replies down from them or from the instructions,
 * from or to the user. A message that only names the task in its text, such as a status list,
 * starts no thread, and what came before, such as an instruction the member replaced, stays out.
 * `events` come oldest first, so a reply follows what it answers; `since` is a time in ms.
 */
export function followUpEvents(
  events: readonly LedgerEvent[],
  taskId: string,
  instructions: readonly string[],
  since: number,
): LedgerEvent[] {
  const given = new Set(instructions);
  const thread = new Set(instructions);
  const seen = new Set<string>();
  const shown: LedgerEvent[] = [];
  for (const event of events) {
    const id = String(event.id || "").trim();
    if (!id || seen.has(id)) continue;
    seen.add(id);
    const parent = replyTo(event);
    if (!hasTaskRef(event, taskId) && !(parent && thread.has(parent))) continue;
    thread.add(id);
    if (given.has(id)) continue;
    if (!(Date.parse(String(event.ts || "")) > since)) continue;
    if (event.by !== "user" && !recipients(event).includes("user")) continue;
    shown.push(event);
  }
  return shown.slice(-FOLLOW_UP_LIMIT);
}

/**
 * Names for the members the follow-up shows, since the list of waiting steps has no member
 * list: the name each one signed its messages in this conversation with, then the current
 * names the summary gives, which win. An ID without either stays as it is.
 */
export function followUpNames(
  events: readonly LedgerEvent[],
  current: ReadonlyArray<{ id: string; name: string } | null>,
): Map<string, string> {
  const names = new Map<string, string>();
  for (const event of events) {
    const by = String(event.by || "").trim();
    const title = (event.data as { sender_title?: unknown } | undefined)?.sender_title;
    if (by && by !== "user" && typeof title === "string" && title.trim()) {
      names.set(by, title.trim());
    }
  }
  for (const member of current) {
    if (member && member.id !== "user" && member.name) names.set(member.id, member.name);
  }
  return names;
}
