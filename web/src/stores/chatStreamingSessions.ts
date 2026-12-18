import type { StreamingActivity } from "../types";

export const STREAMING_ACTIVITY_LOG_LIMIT = 12;
const STREAMING_REPLY_SESSION_LIMIT = 80;

export type StreamingReplySessionPhase = "pending" | "streaming" | "completed" | "failed";

export type StreamingReplySession = {
  pendingEventId: string;
  actorId: string;
  currentStreamId?: string;
  canonicalEventId?: string;
  phase: StreamingReplySessionPhase;
  updatedAt: number;
};

function isTerminalReplySessionPhase(phase: unknown): boolean {
  const value = String(phase || "").trim();
  return value === "completed" || value === "failed";
}

function normalizeActivityText(value: unknown): string {
  return String(value || "").trim();
}

function normalizeActivityStringList(value: unknown): string[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const normalized: string[] = [];
  const seen = new Set<string>();
  for (const item of value) {
    const text = normalizeActivityText(item);
    if (!text || seen.has(text)) continue;
    seen.add(text);
    normalized.push(text);
  }
  return normalized.length > 0 ? normalized : undefined;
}

export function mergeStreamingActivity(
  previous: StreamingActivity | undefined,
  next: StreamingActivity | undefined,
): StreamingActivity | null {
  const previousId = normalizeActivityText(previous?.id);
  const nextId = normalizeActivityText(next?.id);
  const activityId = nextId || previousId;
  const previousSummary = normalizeActivityText(previous?.summary);
  const nextSummary = normalizeActivityText(next?.summary);
  const summary = nextSummary || previousSummary;
  if (!activityId || !summary) return null;

  const previousFilePaths = normalizeActivityStringList(previous?.file_paths);
  const nextFilePaths = normalizeActivityStringList(next?.file_paths);
  const mergedFilePaths =
    previousFilePaths || nextFilePaths
      ? normalizeActivityStringList([...(previousFilePaths || []), ...(nextFilePaths || [])])
      : undefined;

  return {
    id: activityId,
    kind: normalizeActivityText(next?.kind) || normalizeActivityText(previous?.kind) || "thinking",
    status:
      normalizeActivityText(next?.status) || normalizeActivityText(previous?.status) || "updated",
    summary,
    detail:
      normalizeActivityText(next?.detail) || normalizeActivityText(previous?.detail) || undefined,
    ts: normalizeActivityText(previous?.ts) || normalizeActivityText(next?.ts) || undefined,
    raw_item_type:
      normalizeActivityText(next?.raw_item_type) ||
      normalizeActivityText(previous?.raw_item_type) ||
      undefined,
    tool_name:
      normalizeActivityText(next?.tool_name) ||
      normalizeActivityText(previous?.tool_name) ||
      undefined,
    server_name:
      normalizeActivityText(next?.server_name) ||
      normalizeActivityText(previous?.server_name) ||
      undefined,
    command:
      normalizeActivityText(next?.command) || normalizeActivityText(previous?.command) || undefined,
    cwd: normalizeActivityText(next?.cwd) || normalizeActivityText(previous?.cwd) || undefined,
    file_paths: mergedFilePaths,
    query:
      normalizeActivityText(next?.query) || normalizeActivityText(previous?.query) || undefined,
  };
}

export function dedupeStreamingActivities(
  activities: StreamingActivity[] | undefined,
): StreamingActivity[] {
  if (!Array.isArray(activities) || activities.length <= 0) return [];

  const activityOrder: string[] = [];
  const mergedById = new Map<string, StreamingActivity>();
  for (const activity of activities) {
    if (!activity || typeof activity !== "object") continue;
    const normalized = mergeStreamingActivity(undefined, activity);
    if (!normalized) continue;
    const existing = mergedById.get(normalized.id);
    if (!existing) {
      activityOrder.push(normalized.id);
      mergedById.set(normalized.id, normalized);
      continue;
    }
    const merged = mergeStreamingActivity(existing, normalized);
    if (merged) {
      mergedById.set(normalized.id, merged);
    }
  }

  return activityOrder
    .map((activityId) => mergedById.get(activityId))
    .filter((activity): activity is StreamingActivity => Boolean(activity));
}

export function sliceStreamingActivities(
  activities: StreamingActivity[] | undefined,
): StreamingActivity[] {
  return dedupeStreamingActivities(activities).slice(-STREAMING_ACTIVITY_LOG_LIMIT);
}

export function normalizeStreamingActivityLog(
  activities: StreamingActivity[] | undefined,
): StreamingActivity[] {
  return dedupeStreamingActivities(activities);
}

export function normalizeReplySessionTimestamp(ts?: string): number {
  const ms = Date.parse(String(ts || ""));
  return Number.isFinite(ms) ? ms : Date.now();
}

/**
 * Several members can answer one source message, so a reply session belongs to
 * a member and a source. Actor IDs cannot contain ":", so the key is unambiguous.
 */
export function replySessionKey(actorId: unknown, pendingEventId: unknown): string {
  const actor = String(actorId || "").trim();
  const pending = String(pendingEventId || "").trim();
  return actor && pending ? `${actor}:${pending}` : "";
}

type ReplySessionIndex = {
  replySessionsByKey: Record<string, StreamingReplySession>;
  replySessionKeyByStreamId: Record<string, string>;
};

/** Removes a session that no stream refers to any more, unless it is the one being kept. */
export function dropOrphanedReplySession(
  replySessionsByKey: Record<string, StreamingReplySession>,
  replySessionKeyByStreamId: Record<string, string>,
  sessionKey: string,
  keepKey = "",
): Record<string, StreamingReplySession> {
  const key = String(sessionKey || "").trim();
  if (!key || key === keepKey || !replySessionsByKey[key]) return replySessionsByKey;
  if (Object.values(replySessionKeyByStreamId).includes(key)) return replySessionsByKey;
  const next = { ...replySessionsByKey };
  delete next[key];
  return next;
}

export function pruneReplySessions(
  sessions: Record<string, StreamingReplySession>,
  replySessionKeyByStreamId: Record<string, string>,
): ReplySessionIndex {
  const values = Object.values(sessions);
  if (values.length <= STREAMING_REPLY_SESSION_LIMIT) {
    return { replySessionsByKey: sessions, replySessionKeyByStreamId };
  }

  const removable = values
    .filter((session) => session.phase === "completed" || session.phase === "failed")
    .sort((left, right) => left.updatedAt - right.updatedAt);
  if (removable.length <= 0) {
    return { replySessionsByKey: sessions, replySessionKeyByStreamId };
  }

  const overflow = Math.max(0, values.length - STREAMING_REPLY_SESSION_LIMIT);
  const nextSessions = { ...sessions };
  const nextKeyByStreamId = { ...replySessionKeyByStreamId };
  for (const session of removable.slice(0, overflow)) {
    const key = replySessionKey(session.actorId, session.pendingEventId);
    delete nextSessions[key];
    for (const streamId of Object.keys(nextKeyByStreamId)) {
      if (nextKeyByStreamId[streamId] === key) {
        delete nextKeyByStreamId[streamId];
      }
    }
  }

  return { replySessionsByKey: nextSessions, replySessionKeyByStreamId: nextKeyByStreamId };
}

export function upsertReplySession(
  replySessionsByKey: Record<string, StreamingReplySession>,
  replySessionKeyByStreamId: Record<string, string>,
  args: {
    pendingEventId: string;
    actorId: string;
    streamId?: string;
    phase?: StreamingReplySessionPhase;
    canonicalEventId?: string;
    updatedAt?: number;
  },
): ReplySessionIndex {
  const pendingEventId = String(args.pendingEventId || "").trim();
  const actorId = String(args.actorId || "").trim();
  const streamId = String(args.streamId || "").trim();
  const key = replySessionKey(actorId, pendingEventId);
  if (!key) {
    return { replySessionsByKey, replySessionKeyByStreamId };
  }

  const existing = replySessionsByKey[key];
  const requestedPhase = args.phase || existing?.phase || "pending";
  const keepTerminalSession =
    Boolean(existing) &&
    isTerminalReplySessionPhase(existing?.phase) &&
    !isTerminalReplySessionPhase(requestedPhase);
  const nextPhase = keepTerminalSession ? existing?.phase || "completed" : requestedPhase;
  const nextSession: StreamingReplySession = {
    pendingEventId,
    actorId,
    currentStreamId: keepTerminalSession
      ? existing?.currentStreamId || streamId
      : streamId || existing?.currentStreamId,
    canonicalEventId: args.canonicalEventId || existing?.canonicalEventId,
    phase: nextPhase,
    updatedAt: keepTerminalSession
      ? Number(existing?.updatedAt || 0)
      : Number.isFinite(Number(args.updatedAt))
        ? Number(args.updatedAt)
        : Date.now(),
  };

  const nextReplySessionsByKey = { ...replySessionsByKey, [key]: nextSession };
  const nextKeyByStreamId = { ...replySessionKeyByStreamId };
  if (streamId) {
    nextKeyByStreamId[streamId] = key;
  }
  return pruneReplySessions(nextReplySessionsByKey, nextKeyByStreamId);
}

/** Moves every member's session for one source to another source, such as a local ID to the posted event. */
export function migrateReplySession(
  replySessionsByKey: Record<string, StreamingReplySession>,
  replySessionKeyByStreamId: Record<string, string>,
  previousPendingEventId: string,
  nextPendingEventId: string,
): ReplySessionIndex {
  const fromId = String(previousPendingEventId || "").trim();
  const toId = String(nextPendingEventId || "").trim();
  if (!fromId || !toId || fromId === toId) {
    return { replySessionsByKey, replySessionKeyByStreamId };
  }

  const sources = Object.values(replySessionsByKey).filter(
    (session) => String(session.pendingEventId || "").trim() === fromId,
  );
  if (sources.length <= 0) {
    return { replySessionsByKey, replySessionKeyByStreamId };
  }

  const nextReplySessionsByKey = { ...replySessionsByKey };
  const nextKeyByStreamId = { ...replySessionKeyByStreamId };
  for (const source of sources) {
    const fromKey = replySessionKey(source.actorId, fromId);
    const toKey = replySessionKey(source.actorId, toId);
    const target = nextReplySessionsByKey[toKey];
    delete nextReplySessionsByKey[fromKey];
    nextReplySessionsByKey[toKey] = {
      pendingEventId: toId,
      actorId: source.actorId,
      currentStreamId: target?.currentStreamId || source.currentStreamId,
      canonicalEventId: target?.canonicalEventId || source.canonicalEventId,
      phase: target?.phase || source.phase,
      updatedAt: Math.max(target?.updatedAt || 0, source.updatedAt || 0, Date.now()),
    };
    for (const streamId of Object.keys(nextKeyByStreamId)) {
      if (nextKeyByStreamId[streamId] === fromKey) {
        nextKeyByStreamId[streamId] = toKey;
      }
    }
  }
  return pruneReplySessions(nextReplySessionsByKey, nextKeyByStreamId);
}
