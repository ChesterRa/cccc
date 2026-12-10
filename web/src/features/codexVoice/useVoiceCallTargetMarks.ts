import { useEffect } from "react";
import type { VoiceTargetView } from "../../services/api/codexVoice";
import { useVoiceTargetStore } from "../../stores/useVoiceTargetStore";

/**
 * Publishes who the call in progress talks to, for the marks on that member and its Group. The
 * voice shell calls this once; the target is the confirmed one, so a pending switch moves no mark.
 */
export function usePublishVoiceCallTarget(target: VoiceTargetView | null): void {
  const setLive = useVoiceTargetStore((state) => state.setLive);
  // A new snapshot of the same target changes nothing: the store keeps its value.
  useEffect(() => setLive(target), [target, setLive]);
  useEffect(() => () => setLive(null), [setLive]);
}

/** Whether the call in progress talks to this Group's member, or to this member. */
export function useVoiceCallMarks(groupId: string, actorId?: string): boolean {
  return useVoiceTargetStore((state) => {
    const live = state.live;
    if (!live || live.kind !== "member" || live.group_id !== groupId) return false;
    return actorId === undefined || live.actor_id === actorId;
  });
}
