import { createContext, useContext } from "react";

/** The name the chat shows for a member; an ID the Group does not know stays as it is. */
export type ActorNamer = (id: string) => string;

const asWritten: ActorNamer = (id) => id;

export const ActorNamesContext = createContext<ActorNamer>(asWritten);

export const useActorName = (): ActorNamer => useContext(ActorNamesContext);

/**
 * Names for the task panel, from the same map the chat uses, so a member reads the same in
 * both. A task may still name someone who has left the Group.
 */
export function actorNameFrom(names: ReadonlyMap<string, string>): ActorNamer {
  return (id) => names.get(id) ?? id;
}
