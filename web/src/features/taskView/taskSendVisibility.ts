import type { LedgerEvent } from "../../types";
import { taskMembershipTest } from "./taskConversationModel";

function replyTarget(event: LedgerEvent | null | undefined): string {
  const data = event?.data as { reply_to?: unknown } | undefined;
  return typeof data?.reply_to === "string" ? data.reply_to.trim() : "";
}

/**
 * Tells whether a message about to be sent will appear in the task's view, judged against the
 * messages that view shows now. It does when it names the task, or when it answers one of the
 * task's own messages or a reply under one. Answering a message shown only as context above a
 * task message starts a separate branch, which the view leaves out (collectTaskConversation).
 */
export function sentMessageShowsInTaskView(
  sent: LedgerEvent,
  displayed: readonly LedgerEvent[],
  taskId: string,
): boolean {
  const belongs = taskMembershipTest(taskId);
  if (belongs(sent)) return true;
  const byId = new Map<string, LedgerEvent>();
  for (const event of displayed) {
    const id = String(event.id || "").trim();
    if (id) byId.set(id, event);
  }
  // Walk up the shown chain: a message under the task's own messages is a reply in the thread,
  // while a chain that never reaches one is context shown above them.
  const seen = new Set<string>();
  for (let id = replyTarget(sent); id && !seen.has(id); ) {
    seen.add(id);
    const event = byId.get(id);
    if (!event) return false;
    if (belongs(event)) return true;
    id = replyTarget(event);
  }
  return false;
}
