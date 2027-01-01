import { useMemo } from "react";

import type { Actor } from "../types";
import { getActorDisplayWorkingState } from "../utils/terminalWorkingState";

export type ActorDisplayState = {
  isRunning: boolean;
  assumeRunning: boolean;
  workingState: string;
};

type UseActorDisplayStateInput = { actor: Actor; actorStatusProvisional?: boolean };

export function resolveActorRunningState(args: {
  actor: Pick<Actor, "running" | "enabled">;
  actorStatusProvisional: boolean;
}): Pick<ActorDisplayState, "isRunning" | "assumeRunning"> {
  const runningKnown = typeof args.actor.running === "boolean";
  const observedRunning = runningKnown ? Boolean(args.actor.running) : Boolean(args.actor.enabled);
  const assumeRunning =
    !observedRunning && args.actorStatusProvisional && args.actor.enabled !== false;
  return { isRunning: observedRunning || assumeRunning, assumeRunning };
}

export function useActorDisplayState({
  actor,
  actorStatusProvisional = false,
}: UseActorDisplayStateInput): ActorDisplayState {
  return useMemo(() => {
    const { isRunning, assumeRunning } = resolveActorRunningState({
      actor,
      actorStatusProvisional,
    });
    return { isRunning, assumeRunning, workingState: getActorDisplayWorkingState(actor) };
  }, [actor, actorStatusProvisional]);
}
