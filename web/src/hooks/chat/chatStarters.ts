import type { ComposerState } from "../../stores/useComposerStore";
import { hasComposerDraft } from "../../stores/useComposerStore";
import type { Actor, GroupSettings } from "../../types";

/**
 * Whether an empty chat may offer opening messages. They are written to one running foreman, so
 * the composer's default recipient has to be that foreman. Settings that have not loaded yet are
 * unknown, not "foreman", and a member list from the cache does not say who is running now.
 */
export function startersReachForeman(input: {
  emptyChat: boolean;
  readOnly: boolean;
  composerGroupSettled: boolean;
  destGroupId: string;
  selectedGroupId: string;
  defaultSendTo: GroupSettings["default_send_to"] | undefined;
  actorsSettled: boolean;
  actors: Actor[];
}): boolean {
  return (
    input.emptyChat &&
    !input.readOnly &&
    input.composerGroupSettled &&
    input.destGroupId === input.selectedGroupId &&
    input.defaultSendTo === "foreman" &&
    input.actorsSettled &&
    input.actors.some((actor) => actor.role === "foreman" && isRunningMember(actor))
  );
}

export function isRunningMember(actor: Actor): boolean {
  return actor.enabled !== false && actor.running === true;
}

/** An opening message goes only into an untouched message to the default recipient. */
export function starterFits(
  draft: Parameters<typeof hasComposerDraft>[0] & Pick<ComposerState, "toText" | "messageMode">,
): boolean {
  return !hasComposerDraft(draft) && !draft.toText.trim() && draft.messageMode !== "mail";
}
