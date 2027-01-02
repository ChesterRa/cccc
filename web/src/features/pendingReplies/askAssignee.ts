import { hasComposerDraft, useComposerStore } from "../../stores/useComposerStore";

/**
 * Addresses the selected Group's composer to the member who owns a task, when nothing of the
 * user's is waiting there: a draft keeps its text, recipients and destination. The member
 * belongs to this Group, so an empty composer aimed at another Group is brought back to it.
 */
export function addressComposerToMember(groupId: string, memberId: string) {
  const composer = useComposerStore.getState();
  if (composer.activeGroupId !== groupId || hasComposerDraft(composer)) return;
  composer.setDestGroupId(groupId);
  composer.setToText(memberId);
}
