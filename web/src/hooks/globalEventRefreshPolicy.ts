const GLOBAL_REFRESH_EVENT_KINDS = new Set([
  "group.created",
  "group.updated",
  "group.deleted",
  "group.state_changed",
  "group.create",
  "group.update",
  "group.start",
  "group.stop",
  "group.set_state",
  "actor.remove",
  "actor.start",
  "actor.stop",
  "actor.restart",
  // Like a start, a new session can resume a stopped Group.
  "actor.new_session",
]);

const ACTOR_REFRESH_EVENT_KINDS = new Set([
  // actor.activity is projected directly by the selected group's ledger stream.
  // Refetching the full actor list here duplicates that owner and causes visible churn.
  "actor.remove",
  "actor.start",
  "actor.stop",
  "actor.restart",
  "actor.new_session",
  "group.state_changed",
  "group.start",
  "group.stop",
  "group.set_state",
]);

const CAPABILITY_REFRESH_EVENT_KINDS = new Set(["capability.changed"]);

// A message, or the explicit delivery of one, resumes its recipients' Group in the daemon
// without a group event. The global frame carries no sender or delivery state to tell.
const POSSIBLE_RESUME_EVENT_KINDS = new Set(["chat.message", "runtime.delivery"]);
const RESUMABLE_STATES = new Set(["paused", "idle", "stopped"]);

type CachedGroupState = { group_id?: string; state?: string; running?: boolean };

export function shouldRefreshGroupsAfterGlobalEvent(ev: unknown): boolean {
  return GLOBAL_REFRESH_EVENT_KINDS.has(eventKind(ev));
}

/**
 * Re-read a Group a message may have resumed rather than guess its new state: a cached copy
 * of that Group (its list entry, or the open document) records it paused, idle or stopped,
 * or has nothing running. A Group recorded active is not re-read while its members run, or
 * while whether they run is unknown, so messages in a running Group add no requests.
 */
export function shouldRefreshGroupsAfterPossibleResume(
  ev: unknown,
  groups: ReadonlyArray<CachedGroupState>,
  groupDoc?: CachedGroupState | null,
): boolean {
  if (!POSSIBLE_RESUME_EVENT_KINDS.has(eventKind(ev))) return false;
  const groupId = getGlobalEventGroupId(ev);
  if (!groupId) return false;
  const resumable = (group?: CachedGroupState | null) =>
    !!group &&
    String(group.group_id || "").trim() === groupId &&
    (RESUMABLE_STATES.has(String(group.state || "")) || group.running === false);
  return resumable(groupDoc) || groups.some(resumable);
}

/** The error count an `actor.activity` frame reports; earlier versions send none. */
export function activityErrorCount(ev: unknown): { groupId: string; count: number } | null {
  const count = (ev as { error_actor_count?: unknown } | null)?.error_actor_count;
  if (eventKind(ev) !== "actor.activity" || typeof count !== "number") return null;
  const groupId = getGlobalEventGroupId(ev);
  return groupId ? { groupId, count } : null;
}

export function shouldRefreshGroupsAfterGlobalEventsOpen(_hasConnectedOnce: boolean): boolean {
  return true;
}

export function shouldRefreshCapabilitiesAfterGlobalEventsOpen(
  _hasConnectedOnce: boolean,
): boolean {
  return true;
}

/** A hidden page stays connected only while it plays the page sounds. */
export function shouldKeepGlobalEventsConnected(
  documentHidden: boolean,
  playsPageSound = false,
): boolean {
  return !documentHidden || playsPageSound;
}

/** The code a global stream error carries, such as auth_required, or "" without one. */
export function globalEventErrorCode(event: Event | undefined): string {
  const data = (event as { data?: unknown } | undefined)?.data;
  if (typeof data !== "string") return "";
  try {
    const code = (JSON.parse(data) as { error?: { code?: unknown } } | null)?.error?.code;
    return typeof code === "string" ? code : "";
  } catch {
    return "";
  }
}

export function getGlobalEventGroupId(ev: unknown): string {
  if (!ev || typeof ev !== "object") return "";
  const directGroupId = String((ev as { group_id?: unknown }).group_id || "").trim();
  if (directGroupId) return directGroupId;
  const data = (ev as { data?: unknown }).data;
  if (!data || typeof data !== "object") return "";
  return String((data as { group_id?: unknown }).group_id || "").trim();
}

export function shouldRefreshActorsAfterGlobalEvent(ev: unknown, selectedGroupId: string): boolean {
  return matchesSelectedGroup(ev, selectedGroupId, ACTOR_REFRESH_EVENT_KINDS);
}

export function shouldRefreshCapabilitiesAfterGlobalEvent(
  ev: unknown,
  selectedGroupId: string,
): boolean {
  return matchesSelectedGroup(ev, selectedGroupId, CAPABILITY_REFRESH_EVENT_KINDS);
}

function eventKind(ev: unknown): string {
  if (!ev || typeof ev !== "object") return "";
  return String((ev as { kind?: unknown }).kind || "").trim();
}

function matchesSelectedGroup(
  ev: unknown,
  selectedGroupId: string,
  kinds: ReadonlySet<string>,
): boolean {
  if (!kinds.has(eventKind(ev))) return false;
  const selected = String(selectedGroupId || "").trim();
  return Boolean(selected) && getGlobalEventGroupId(ev) === selected;
}
