import type { Actor, GroupDoc } from "../../types";
import type { GroupStatusKey } from "../../utils/groupStatus";

/**
 * What the chat still needs before the team can work. A group made entirely of remote
 * sessions does not need a local project scope. A group whose enabled members all run in
 * the user's own terminals on this computer cannot be started by CCCC: once it is offline
 * (after a reboot, say), those sessions are resumed where they were opened. `statusKey` is
 * the selected Group's confirmed status, or null while it is still loading or unknown.
 */
export function chatSetupRequirements(
  groupId: string,
  projectRoot: string,
  actors: Actor[],
  running: boolean | null,
  statusKey: GroupStatusKey | null = null,
) {
  const remoteOnly =
    actors.length > 0 && actors.every((actor) => actor.external_session_kind === "device");
  const enabled = actors.filter((actor) => actor.enabled !== false);
  const nativeResumeActorId =
    !!groupId &&
    statusKey === "offline" &&
    enabled.length > 0 &&
    enabled.every((actor) => actor.external_session_kind === "local")
      ? enabled[0].id
      : "";
  const needsNativeResume = nativeResumeActorId !== "";
  const needsScope = !!groupId && !projectRoot && !remoteOnly;
  const needsActors = !!groupId && actors.length === 0;
  const needsStart = !!groupId && actors.length > 0 && running === false && !needsNativeResume;
  return {
    needsScope,
    needsActors,
    needsStart,
    needsNativeResume,
    nativeResumeActorId,
    showSetupCard: needsScope || needsActors || needsStart || needsNativeResume,
  };
}

export function projectScopeRoot(groupDoc: GroupDoc | null): string {
  if (!groupDoc) return "";
  const key = String(groupDoc.active_scope_key || "");
  if (!key) return "";
  const scopes = Array.isArray(groupDoc.scopes) ? groupDoc.scopes : [];
  const hit = scopes.find((scope) => String(scope.scope_key || "") === key);
  return String(hit?.url || "");
}
