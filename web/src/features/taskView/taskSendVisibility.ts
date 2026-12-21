import type { LedgerEvent } from "../../types";
import { replyTarget, taskMembershipTest } from "./taskConversationModel";

/**
 * Tells whether a message about to be sent will appear in the task's view, judged against the
 * view's members now (collectTaskConversation's memberIds). It does when it names the task, or
 * when it answers one of the task's own messages or a reply under one. Answering a message shown
 * only as context above a task message starts a separate branch, which the view leaves out.
 */
export function sentMessageShowsInTaskView(
  sent: LedgerEvent,
  memberIds: ReadonlySet<string>,
  taskId: string,
): boolean {
  if (taskMembershipTest(taskId)(sent)) return true;
  const target = replyTarget(sent);
  return !!target && memberIds.has(target);
}
