import type {
  AgentState,
  ActorRuntimeState,
  BacklogSource,
  ConstraintMeta,
  ContextDetailLevel,
  GroupContext,
  GroupPresentation,
  GroupTasksSummary,
  PresentationBrowserSurfaceState,
  PresentationCard,
  PresentationCardType,
  PresentationContent,
  PresentationSlot,
  PresentationTableData,
  Task,
  TaskBoardEntry,
  TaskChecklistItem,
} from "../../types";
import { frameResourceUrl } from "../../features/connect/protocol";
import { frameAccessPaused } from "../../features/connect/frameAccess";
import { isGatewayStatus, isTimeout, noAnswerText } from "../../utils/noAnswer";

export type ApiResponse<T> =
  | { ok: true; result: T; error?: null }
  | {
      ok: false;
      result?: unknown;
      error: { code: string; message: string; details?: unknown; httpStatus?: number };
    };

export type FetchContextOptions = {
  fresh?: boolean;
  detail?: ContextDetailLevel;
  noCache?: boolean;
  signal?: AbortSignal;
};

type SharedReadPromise = Promise<ApiResponse<unknown>>;
type RecentReadEntry = { response: ApiResponse<unknown>; expiresAt: number };

type UnknownRecord = Record<string, unknown>;
type ApiErrorShape = { code?: string; message?: string; details?: unknown };

let cachedToken: string | null = null;
const FORCE_LOGIN_KEY = "cccc_force_token_login";

let authRequiredHandler: (() => void) | null = null;

const sharedReadRequests = new Map<string, SharedReadPromise>();
const recentReadResponses = new Map<string, RecentReadEntry>();
const recentReadGenerations = new Map<string, number>();

export { NO_ANSWER_CODES } from "../../utils/noAnswer";

/** Which sentence a failed request gets: the caller's deadline running out is not "cannot reach". */
const failed = (error: unknown, what: "read" | "change") =>
  isTimeout(error) ? (what === "read" ? "slow" : "slowChange") : what;

export const RECENT_BOOTSTRAP_READ_TTL_MS = 1000;

let globalReadEpoch = 0;

export function onAuthRequired(handler: () => void): () => void {
  authRequiredHandler = handler;
  return () => {
    if (authRequiredHandler === handler) authRequiredHandler = null;
  };
}

export function isAuthRequiredErrorCode(code: unknown): boolean {
  const normalized = String(code || "")
    .trim()
    .toLowerCase();
  return normalized === "unauthorized" || normalized === "auth_required";
}

function clearAllReadRequestCaches(): void {
  globalReadEpoch += 1;
  sharedReadRequests.clear();
  recentReadResponses.clear();
  recentReadGenerations.clear();
}

const authChangeListeners = new Set<() => void>();

/** Run `listener` whenever this browser's credentials change: a sign-in, a sign-out, or a
 *  session the server stopped accepting. What belonged to the previous person is dropped there. */
export function onAuthChange(listener: () => void): () => void {
  authChangeListeners.add(listener);
  return () => {
    authChangeListeners.delete(listener);
  };
}

export function setAuthToken(token: string): void {
  clearAllReadRequestCaches();
  cachedToken = token;
  try {
    sessionStorage.setItem("cccc_dev_token", token);
  } catch {
    void 0;
  }
  authChangeListeners.forEach((listener) => listener());
}

export function clearAuthToken(): void {
  clearAllReadRequestCaches();
  cachedToken = "";
  try {
    sessionStorage.removeItem("cccc_dev_token");
  } catch {
    void 0;
  }
  authChangeListeners.forEach((listener) => listener());
}

export function setForceTokenLogin(): void {
  try {
    sessionStorage.setItem(FORCE_LOGIN_KEY, "1");
  } catch {
    void 0;
  }
}

export function clearForceTokenLogin(): void {
  try {
    sessionStorage.removeItem(FORCE_LOGIN_KEY);
  } catch {
    void 0;
  }
}

export function shouldForceTokenLogin(): boolean {
  try {
    return sessionStorage.getItem(FORCE_LOGIN_KEY) === "1";
  } catch {
    return false;
  }
}

export function removeAuthTokenFromUrl(): void {
  try {
    const current = new URL(window.location.href);
    if (!current.searchParams.has("token")) return;
    current.searchParams.delete("token");
    const search = current.searchParams.toString();
    window.history.replaceState(
      window.history.state,
      "",
      `${current.pathname}${search ? `?${search}` : ""}${current.hash}`,
    );
  } catch {
    void 0;
  }
}

function getAuthToken(): string | null {
  if (cachedToken !== null) return cachedToken || null;

  const urlParams = new URLSearchParams(window.location.search);
  const urlToken = urlParams.get("token");
  if (urlToken) {
    removeAuthTokenFromUrl();
  }

  try {
    const stored = sessionStorage.getItem("cccc_dev_token");
    if (stored) {
      cachedToken = stored;
      return stored;
    }
  } catch {
    void 0;
  }

  cachedToken = "";
  return null;
}

function getAuthHeaders(): Record<string, string> {
  const token = getAuthToken();
  return token ? { Authorization: `Bearer ${token}` } : {};
}

export function withAuthToken(url: string): string {
  return frameResourceUrl(url);
}

export function refreshAuthTokenInUrl(url: string): string {
  try {
    const parsed = new URL(url, window.location.href);
    if (!parsed.searchParams.has("token")) return url;
    if (parsed.origin !== window.location.origin) return url;
    parsed.searchParams.delete("token");
    const absolute = /^[a-z][a-z\d+.-]*:/i.test(url);
    return absolute ? parsed.toString() : `${parsed.pathname}${parsed.search}${parsed.hash}`;
  } catch {
    return url;
  }
}

function makeErrorResponse<T>(code: string, message: string, httpStatus?: number): ApiResponse<T> {
  return {
    ok: false,
    error: { code, message, ...(httpStatus === undefined ? {} : { httpStatus }) },
  };
}

export function reuseSharedReadRequest<T>(
  key: string,
  loader: () => Promise<ApiResponse<T>>,
): Promise<ApiResponse<T>> {
  const hit = sharedReadRequests.get(key);
  if (hit) return hit as Promise<ApiResponse<T>>;

  const task = loader().finally(() => {
    if (sharedReadRequests.get(key) === task) {
      sharedReadRequests.delete(key);
    }
  }) as SharedReadPromise;
  sharedReadRequests.set(key, task);
  return task as Promise<ApiResponse<T>>;
}

export function reuseRecentReadRequest<T>(
  key: string,
  ttlMs: number,
  loader: () => Promise<ApiResponse<T>>,
): Promise<ApiResponse<T>> {
  const cached = recentReadResponses.get(key);
  if (cached && cached.expiresAt > Date.now()) {
    return Promise.resolve(cached.response as ApiResponse<T>);
  }
  const requestEpoch = globalReadEpoch;
  const requestGeneration = recentReadGenerations.get(key) || 0;
  return reuseSharedReadRequest(key, async () => {
    const response = await loader();
    const generationStillCurrent =
      globalReadEpoch === requestEpoch &&
      (recentReadGenerations.get(key) || 0) === requestGeneration;
    if (response.ok && generationStillCurrent) {
      recentReadResponses.set(key, {
        response: response as ApiResponse<unknown>,
        expiresAt: Date.now() + ttlMs,
      });
    } else {
      recentReadResponses.delete(key);
    }
    return response;
  });
}

export function clearSharedReadRequest(key: string): void {
  sharedReadRequests.delete(key);
}

export function clearRecentReadRequest(key: string): void {
  recentReadGenerations.set(key, (recentReadGenerations.get(key) || 0) + 1);
  recentReadResponses.delete(key);
  clearSharedReadRequest(key);
}

export function actorsReadOnlyRequestKey(groupId: string, includeInternal = false): string {
  return `actors:${String(groupId || "").trim()}:read-only:${includeInternal ? "internal" : "standard"}`;
}

export function groupsRequestKey(): string {
  return "groups:list";
}

export function groupPromptsRequestKey(groupId: string): string {
  return `group-prompts:${String(groupId || "").trim()}`;
}

export function ledgerStatusesRequestKey(groupId: string, eventIds: string[]): string {
  const normalizedIds = eventIds
    .map((eventId) => String(eventId || "").trim())
    .filter((eventId) => eventId);
  return `ledger-statuses:${String(groupId || "").trim()}:${normalizedIds.join(",")}`;
}

export function pingRequestKey(includeHome: boolean): string {
  return includeHome ? "ping:include-home" : "ping:default";
}

export function webAccessSessionRequestKey(): string {
  return "web-access-session";
}

export function contextRequestKey(groupId: string, detail: ContextDetailLevel): string {
  return `context:${String(groupId || "").trim()}:${detail}`;
}

export function capabilityStateRequestKey(
  groupId: string,
  actorId: string,
  capabilityId: string = "",
  view: string = "",
): string {
  return [
    "capability-state",
    String(groupId || "").trim(),
    String(actorId || "user").trim() || "user",
    String(capabilityId || "").trim(),
    String(view || "").trim(),
  ].join(":");
}

export function clearGroupsReadRequest(): void {
  clearRecentReadRequest(groupsRequestKey());
}

export function invalidateGroupsRead(): void {
  clearGroupsReadRequest();
}

export function clearPingReadRequest(includeHome?: boolean): void {
  if (typeof includeHome === "boolean") {
    clearRecentReadRequest(pingRequestKey(includeHome));
    return;
  }
  clearRecentReadRequest(pingRequestKey(false));
  clearRecentReadRequest(pingRequestKey(true));
}

export function clearWebAccessSessionReadRequest(): void {
  clearRecentReadRequest(webAccessSessionRequestKey());
}

export function clearActorsReadOnlyRequest(groupId: string): void {
  clearSharedReadRequest(actorsReadOnlyRequestKey(groupId, false));
  clearSharedReadRequest(actorsReadOnlyRequestKey(groupId, true));
}

export function clearContextRequest(groupId: string, detail?: ContextDetailLevel): void {
  const details = detail ? [detail] : (["overview", "summary", "full"] as const);
  for (const level of details) {
    clearSharedReadRequest(contextRequestKey(groupId, level));
  }
}

export function clearCapabilityStateRequests(groupId?: string): void {
  const gid = String(groupId || "").trim();
  const prefix = gid ? `capability-state:${gid}:` : "capability-state:";
  for (const key of Array.from(sharedReadRequests.keys())) {
    if (key.startsWith(prefix)) {
      sharedReadRequests.delete(key);
    }
  }
}

export function invalidateContextRead(groupId: string): void {
  clearContextRequest(groupId);
}

export function asRecord(value: unknown): UnknownRecord | null {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as UnknownRecord)
    : null;
}

export function asString(value: unknown): string {
  return typeof value === "string" ? value : value == null ? "" : String(value);
}

export function asOptionalString(value: unknown): string | null {
  const text = asString(value).trim();
  return text ? text : null;
}

export function asStringArray(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value.map((item) => asString(item).trim()).filter(Boolean);
}

/** A source is whole or absent: a part of one cannot find its entry. */
export function normalizeBacklogSource(value: unknown): BacklogSource | null {
  const record = asRecord(value);
  const source = {
    scope_key: asString(record?.scope_key),
    path: asString(record?.path),
    entry_id: asString(record?.entry_id),
  };
  return source.scope_key && source.path && source.entry_id ? source : null;
}

function formatDaemonEndpoint(details: UnknownRecord | null): string {
  const endpoint = asRecord(details?.endpoint);
  if (!endpoint) return "";
  const path = asString(endpoint.path).trim();
  if (path) return path;
  const host = asString(endpoint.host).trim();
  const port = asString(endpoint.port).trim();
  if (host && port) return `${host}:${port}`;
  return host || port;
}

function formatDaemonReason(details: UnknownRecord | null): string {
  const phase = asString(details?.phase).trim();
  const reason = asString(details?.reason).trim().replace(/_/g, " ");
  return [phase, reason].filter(Boolean).join(" ");
}

export function formatApiErrorMessage(error: ApiErrorShape): string {
  const code = asString(error.code).trim();
  const baseMessage = asString(error.message).trim() || "Request failed";
  if (code !== "daemon_unavailable") return baseMessage;

  const details = asRecord(error.details);
  const transport = asString(details?.transport).trim();
  const endpoint = formatDaemonEndpoint(details);
  const reason = formatDaemonReason(details);
  const diagnostics = [
    transport ? [transport, endpoint].filter(Boolean).join(" ") : endpoint,
    reason,
  ].filter(Boolean);
  return diagnostics.length > 0 ? `${baseMessage} · ${diagnostics.join(" · ")}` : baseMessage;
}

export function normalizeApiResponse<T>(data: unknown): ApiResponse<T> {
  const record = asRecord(data);
  if (!record) {
    return makeErrorResponse("PARSE_ERROR", "Invalid API response");
  }
  if (record.ok === false) {
    const errorRecord = asRecord(record.error);
    const code = asString(errorRecord?.code).trim() || "UNKNOWN_ERROR";
    const message = formatApiErrorMessage({
      code,
      message: asString(errorRecord?.message).trim() || "Request failed",
      details: errorRecord?.details,
    });
    return {
      ok: false,
      result: record.result,
      error: { code, message, details: errorRecord?.details },
    };
  }
  if (record.ok !== true || !Object.prototype.hasOwnProperty.call(record, "result")) {
    return makeErrorResponse("PARSE_ERROR", "Invalid API response");
  }
  return record as ApiResponse<T>;
}

export function normalizeChecklistItem(value: unknown, index: number): TaskChecklistItem | null {
  const record = asRecord(value);
  if (!record) return null;
  const text = asString(record.text);
  if (!text.trim()) return null;
  const id = asString(record.id) || `item-${index + 1}`;
  const status = record.status == null ? record.status : asString(record.status);
  return { id, text, status };
}

export function isTaskRevision(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

export function normalizeTask(value: unknown): Task | null {
  const record = asRecord(value);
  if (!record) return null;
  const id = asString(record.id).trim();
  if (!id) return null;

  const title = asString(record.title).trim() || id;
  const outcome = asString(record.outcome);
  const rawChecklist = Array.isArray(record.checklist) ? record.checklist : [];
  const checklistIds = new Set(
    rawChecklist.map((item) => asString(asRecord(item)?.id)).filter(Boolean),
  );
  let nextChecklistId = 1;
  const checklist = rawChecklist
    .map((item, index) => {
      const normalized = normalizeChecklistItem(item, index);
      if (!normalized) return null;
      if (!asString(asRecord(item)?.id)) {
        while (checklistIds.has(`item-${nextChecklistId}`)) nextChecklistId += 1;
        normalized.id = `item-${nextChecklistId}`;
        checklistIds.add(normalized.id);
        nextChecklistId += 1;
      }
      return normalized;
    })
    .filter((item): item is TaskChecklistItem => !!item);

  return {
    id,
    rev: isTaskRevision(record.rev) ? record.rev : undefined,
    title,
    outcome,
    status: asString(record.status).trim() || undefined,
    assignee: asOptionalString(record.assignee),
    priority: asOptionalString(record.priority),
    parent_id: asOptionalString(record.parent_id),
    blocked_by: asStringArray(record.blocked_by),
    open_blocked_by: Array.isArray(record.open_blocked_by)
      ? asStringArray(record.open_blocked_by)
      : undefined,
    waiting_on: asString(record.waiting_on).trim() || undefined,
    user_instructions: Array.isArray(record.user_instructions)
      ? asStringArray(record.user_instructions)
      : undefined,
    handoff_to: asOptionalString(record.handoff_to),
    task_type: asOptionalString(record.task_type),
    notes: asString(record.notes),
    checklist,
    created_at: asOptionalString(record.created_at),
    updated_at: asOptionalString(record.updated_at),
    archived_from: asOptionalString(record.archived_from),
    source: normalizeBacklogSource(record.source),
    progress:
      typeof record.progress === "number"
        ? record.progress
        : checklist.length > 0
          ? checklist.filter((item) => item.status === "done").length / checklist.length
          : undefined,
  };
}

function normalizeAgentState(value: unknown): AgentState | null {
  const record = asRecord(value);
  if (!record) return null;
  const id = asString(record.id).trim();
  if (!id) return null;

  const hotRecord = asRecord(record.hot);
  const warmRecord = asRecord(record.warm);

  return {
    id,
    hot: {
      active_task_id: asOptionalString(hotRecord?.active_task_id),
      focus: asOptionalString(hotRecord?.focus),
      next_action: asOptionalString(hotRecord?.next_action),
      blockers: asStringArray(hotRecord?.blockers),
    },
    warm: {
      what_changed: asOptionalString(warmRecord?.what_changed),
      open_loops: asStringArray(warmRecord?.open_loops),
      commitments: asStringArray(warmRecord?.commitments),
      environment_summary: asOptionalString(warmRecord?.environment_summary),
      user_model: asOptionalString(warmRecord?.user_model),
      persona_notes: asOptionalString(warmRecord?.persona_notes),
    },
    updated_at: asOptionalString(record.updated_at),
  };
}

function normalizeActorRuntimeState(value: unknown): ActorRuntimeState | null {
  const record = asRecord(value);
  if (!record) return null;
  const id = asString(record.id).trim();
  if (!id) return null;
  return {
    id,
    runtime: asOptionalString(record.runtime) || undefined,
    runner: asOptionalString(record.runner) || undefined,
    runner_effective: asOptionalString(record.runner_effective) || undefined,
    running: typeof record.running === "boolean" ? record.running : undefined,
    idle_seconds: typeof record.idle_seconds === "number" ? record.idle_seconds : null,
    effective_working_state: asOptionalString(record.effective_working_state) || undefined,
    effective_working_reason: asOptionalString(record.effective_working_reason) || undefined,
    effective_working_updated_at: asOptionalString(record.effective_working_updated_at),
    effective_active_task_id: asOptionalString(record.effective_active_task_id),
  };
}

function normalizeTaskSummary(value: unknown, tasks: Task[]): GroupTasksSummary {
  const record = asRecord(value);
  if (record) {
    return {
      total: Number(record.total || 0),
      planned: Number(record.planned || 0),
      active: Number(record.active || 0),
      done: Number(record.done || 0),
      archived: Number(record.archived || 0) || undefined,
      root_count: Number(record.root_count || 0) || undefined,
    };
  }

  const summary: GroupTasksSummary = {
    total: tasks.length,
    planned: 0,
    active: 0,
    done: 0,
    archived: 0,
  };
  for (const task of tasks) {
    const status = asString(task.status || "planned").toLowerCase();
    if (status === "active") summary.active += 1;
    else if (status === "done") summary.done += 1;
    else if (status === "archived") summary.archived = Number(summary.archived || 0) + 1;
    else summary.planned += 1;
  }
  return summary;
}

function normalizeBoardEntries(value: unknown): TaskBoardEntry[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const items: Array<string | Task | null> = value.map((item) => {
    if (typeof item === "string") {
      const id = item.trim();
      return id ? id : null;
    }
    return normalizeTask(item);
  });
  return items.filter((item): item is string | Task => item !== null);
}

function normalizeConstraintMeta(value: unknown): ConstraintMeta[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const entries: ConstraintMeta[] = [];
  for (const item of value) {
    const record = asRecord(item);
    const id = asString(record?.id).trim();
    // One unreadable entry would move every later one to the wrong constraint.
    if (!record || !id) return undefined;
    const replaced = asRecord(record.replaces);
    entries.push({
      id,
      recorded_by: asOptionalString(record.recorded_by) ?? undefined,
      recorded_at: asOptionalString(record.recorded_at) ?? undefined,
      source_at: asOptionalString(record.source_at) ?? undefined,
      ...(replaced
        ? {
            replaces: {
              id: asString(replaced.id),
              date: asOptionalString(replaced.date) ?? undefined,
            },
          }
        : {}),
    });
  }
  return entries;
}

function normalizeConstraintSources(value: unknown): Record<string, string> | undefined {
  const record = asRecord(value);
  if (!record) return undefined;
  return Object.fromEntries(
    Object.entries(record).filter(
      (entry): entry is [string, string] => typeof entry[1] === "string" && !!entry[1],
    ),
  );
}

export function normalizeContext(raw: unknown): GroupContext {
  const record = asRecord(raw) ?? {};
  const coordination = asRecord(record.coordination) ?? {};
  const tasks = Array.isArray(coordination.tasks)
    ? coordination.tasks.map((item) => normalizeTask(item)).filter((item): item is Task => !!item)
    : undefined;
  const agentStates = Array.isArray(record.agent_states)
    ? record.agent_states
        .map((item) => normalizeAgentState(item))
        .filter((item): item is AgentState => !!item)
    : [];
  const actorsRuntime = Array.isArray(record.actors_runtime)
    ? record.actors_runtime
        .map((item) => normalizeActorRuntimeState(item))
        .filter((item): item is ActorRuntimeState => !!item)
    : [];
  const briefRecord = asRecord(coordination.brief);
  const summary = normalizeTaskSummary(record.tasks_summary, tasks || []);
  const boardRecord = asRecord(record.board);
  const attentionRecord = asRecord(record.attention);
  const metaRecord = asRecord(record.meta);

  return {
    version: asString(record.version).trim() || undefined,
    tasks_version: asString(record.tasks_version).trim() || undefined,
    coordination: {
      brief: briefRecord
        ? {
            objective: asString(briefRecord.objective),
            current_focus: asString(briefRecord.current_focus),
            // As stored, one for one: their details go by position, and saving the list back
            // keeps an entry's origin only while its words are exactly the same.
            constraints: Array.isArray(briefRecord.constraints)
              ? briefRecord.constraints.map(asString)
              : [],
            project_brief: asString(briefRecord.project_brief),
            project_brief_stale: !!briefRecord.project_brief_stale,
            updated_by: asOptionalString(briefRecord.updated_by),
            updated_at: asOptionalString(briefRecord.updated_at),
          }
        : null,
      tasks,
      constraints_rev:
        typeof coordination.constraints_rev === "number" ? coordination.constraints_rev : undefined,
      constraint_meta: normalizeConstraintMeta(coordination.constraint_meta),
      constraint_sources: normalizeConstraintSources(coordination.constraint_sources),
    },
    agent_states: agentStates,
    actors_runtime: actorsRuntime,
    attention: attentionRecord
      ? {
          blocked: Array.isArray(attentionRecord.blocked)
            ? normalizeBoardEntries(attentionRecord.blocked) || []
            : typeof attentionRecord.blocked === "number"
              ? attentionRecord.blocked
              : undefined,
          waiting_user: Array.isArray(attentionRecord.waiting_user)
            ? normalizeBoardEntries(attentionRecord.waiting_user) || []
            : typeof attentionRecord.waiting_user === "number"
              ? attentionRecord.waiting_user
              : undefined,
          pending_handoffs: Array.isArray(attentionRecord.pending_handoffs)
            ? normalizeBoardEntries(attentionRecord.pending_handoffs) || []
            : typeof attentionRecord.pending_handoffs === "number"
              ? attentionRecord.pending_handoffs
              : undefined,
        }
      : null,
    board: boardRecord
      ? {
          planned: normalizeBoardEntries(boardRecord.planned),
          active: normalizeBoardEntries(boardRecord.active),
          done: normalizeBoardEntries(boardRecord.done),
          archived: normalizeBoardEntries(boardRecord.archived),
        }
      : null,
    tasks_summary: summary,
    meta: metaRecord ? { ...metaRecord } : {},
  };
}

function normalizePresentationTable(value: unknown): PresentationTableData | null {
  const record = asRecord(value);
  if (!record) return null;
  const columns = Array.isArray(record.columns) ? record.columns.map((item) => asString(item)) : [];
  const rows = Array.isArray(record.rows)
    ? record.rows.map((row) => (Array.isArray(row) ? row.map((cell) => asString(cell)) : []))
    : [];
  return { columns, rows };
}

function normalizePresentationContent(value: unknown): PresentationContent {
  const record = asRecord(value) ?? {};
  const rawMode = asString(record.mode).trim();
  return {
    mode: rawMode === "reference" || rawMode === "workspace_link" ? rawMode : "inline",
    markdown: asOptionalString(record.markdown),
    table: normalizePresentationTable(record.table),
    url: asOptionalString(record.url),
    blob_rel_path: asOptionalString(record.blob_rel_path),
    workspace_rel_path: asOptionalString(record.workspace_rel_path),
    mime_type: asOptionalString(record.mime_type),
    file_name: asOptionalString(record.file_name),
  };
}

export function normalizePresentationCard(value: unknown): PresentationCard | null {
  const record = asRecord(value);
  if (!record) return null;
  const slotId = asString(record.slot_id).trim();
  const title = asString(record.title).trim();
  if (!slotId || !title) return null;

  const rawCardType = asString(record.card_type).trim();
  const cardType: PresentationCardType =
    rawCardType === "markdown" ||
    rawCardType === "table" ||
    rawCardType === "image" ||
    rawCardType === "pdf" ||
    rawCardType === "web_preview"
      ? rawCardType
      : "file";

  return {
    slot_id: slotId,
    title,
    card_type: cardType,
    published_by: asString(record.published_by).trim() || "user",
    published_at: asString(record.published_at).trim(),
    source_label: asString(record.source_label).trim(),
    source_ref: asString(record.source_ref).trim(),
    summary: asString(record.summary).trim(),
    content: normalizePresentationContent(record.content),
  };
}

function normalizePresentationSlot(value: unknown, fallbackIndex: number): PresentationSlot {
  const record = asRecord(value) ?? {};
  const index = Number(record.index || fallbackIndex);
  const normalizedIndex = Number.isFinite(index) && index > 0 ? index : fallbackIndex;
  const slotId = asString(record.slot_id).trim() || `slot-${normalizedIndex}`;
  return { slot_id: slotId, index: normalizedIndex, card: normalizePresentationCard(record.card) };
}

export function normalizePresentation(raw: unknown): GroupPresentation {
  const record = asRecord(raw) ?? {};
  const rawSlots = Array.isArray(record.slots) ? record.slots : [];
  const slotsById = new Map<string, PresentationSlot>();
  rawSlots.forEach((slot, index) => {
    const normalized = normalizePresentationSlot(slot, index + 1);
    slotsById.set(normalized.slot_id, normalized);
  });

  const orderedSlots = Array.from({ length: 4 }, (_, index) => {
    const slotId = `slot-${index + 1}`;
    const existing = slotsById.get(slotId);
    return existing || { slot_id: slotId, index: index + 1, card: null };
  });

  const highlightSlotId = asString(record.highlight_slot_id).trim();
  return {
    v: Number(record.v || 1) || 1,
    updated_at: asString(record.updated_at).trim(),
    highlight_slot_id: highlightSlotId,
    slots: orderedSlots,
  };
}

export function normalizePresentationBrowserSurfaceState(
  value: unknown,
): PresentationBrowserSurfaceState {
  const record = asRecord(value) ?? {};
  const errorRecord = asRecord(record.error);
  const metadataRecord = asRecord(record.metadata);
  const viewerRecord = asRecord(record.viewer);
  const vncRecord = asRecord(viewerRecord?.vnc);
  return {
    active: !!record.active,
    state: asString(record.state).trim() || "idle",
    message: asOptionalString(record.message),
    error: errorRecord
      ? { code: asOptionalString(errorRecord.code), message: asOptionalString(errorRecord.message) }
      : null,
    strategy: asOptionalString(record.strategy),
    url: asOptionalString(record.url),
    initial_url: asOptionalString(record.initial_url),
    width: Number.isFinite(Number(record.width)) ? Number(record.width) : 0,
    height: Number.isFinite(Number(record.height)) ? Number(record.height) : 0,
    started_at: asOptionalString(record.started_at),
    updated_at: asOptionalString(record.updated_at),
    last_frame_seq: Number.isFinite(Number(record.last_frame_seq))
      ? Number(record.last_frame_seq)
      : 0,
    last_frame_at: asOptionalString(record.last_frame_at),
    controller_attached: !!record.controller_attached,
    metadata: metadataRecord
      ? {
          display: asOptionalString(metadataRecord.display),
          display_owned: !!metadataRecord.display_owned,
          display_owner: asOptionalString(metadataRecord.display_owner),
          adopted: !!metadataRecord.adopted,
        }
      : null,
    viewer: viewerRecord
      ? {
          kind: asOptionalString(viewerRecord.kind),
          vnc: vncRecord
            ? {
                available: !!vncRecord.available,
                error: asOptionalString(vncRecord.error),
                started_at: asOptionalString(vncRecord.started_at),
              }
            : null,
        }
      : null,
  };
}

export async function apiJson<T>(path: string, init?: RequestInit): Promise<ApiResponse<T>> {
  if (frameAccessPaused()) {
    return makeErrorResponse("NETWORK_ERROR", noAnswerText("paused"));
  }
  return apiJsonRequest<T>(path, init, true);
}

// Only Connect's admission checks use this while an embedded page is paused.
export async function apiFrameControl<T>(
  path: string,
  init?: RequestInit,
): Promise<ApiResponse<T>> {
  return apiJsonRequest<T>(path, init, false);
}

async function apiJsonRequest<T>(
  path: string,
  init: RequestInit | undefined,
  notifyAuth: boolean,
): Promise<ApiResponse<T>> {
  const what = /^(GET|HEAD)$/i.test(init?.method || "GET") ? "read" : "change";
  let resp: Response;
  try {
    resp = await fetch(path, {
      ...init,
      headers: {
        "content-type": "application/json",
        ...getAuthHeaders(),
        ...(init?.headers || {}),
      },
    });
  } catch (error) {
    return makeErrorResponse("NETWORK_ERROR", noAnswerText(failed(error, what)));
  }

  if (notifyAuth && resp.status === 401) {
    authRequiredHandler?.();
  }

  let text: string;
  try {
    text = await resp.text();
  } catch (error) {
    return makeErrorResponse("NETWORK_ERROR", noAnswerText(failed(error, what)), resp.status);
  }
  if (!text) {
    if (resp.ok) {
      return { ok: true, result: {} as T };
    }
    return makeErrorResponse(
      "EMPTY_RESPONSE",
      isGatewayStatus(resp.status)
        ? noAnswerText(what, resp.status)
        : `Server returned ${resp.status} with empty body`,
      resp.status,
    );
  }

  try {
    const data = JSON.parse(text);
    if (
      notifyAuth &&
      !data.ok &&
      resp.status === 401 &&
      isAuthRequiredErrorCode(data.error?.code)
    ) {
      authRequiredHandler?.();
    }
    const result = normalizeApiResponse<T>(data);
    return result.ok ? result : { ...result, error: { ...result.error, httpStatus: resp.status } };
  } catch {
    if (!resp.ok) {
      const statusText = resp.statusText ? ` ${resp.statusText}` : "";
      return makeErrorResponse(
        "HTTP_ERROR",
        isGatewayStatus(resp.status)
          ? noAnswerText(what, resp.status)
          : `Server returned ${resp.status}${statusText}: ${text.slice(0, 100)}`,
        resp.status,
      );
    }
    return makeErrorResponse(
      "PARSE_ERROR",
      `Invalid JSON response: ${text.slice(0, 100)}`,
      resp.status,
    );
  }
}

export async function apiForm<T>(
  path: string,
  form: FormData,
  init?: RequestInit,
): Promise<ApiResponse<T>> {
  if (frameAccessPaused()) {
    return makeErrorResponse("NETWORK_ERROR", noAnswerText("paused"));
  }
  let resp: Response;
  try {
    resp = await fetch(path, {
      ...(init || {}),
      method: init?.method || "POST",
      body: form,
      headers: { ...getAuthHeaders(), ...(init?.headers || {}) },
    });
  } catch (error) {
    return makeErrorResponse("NETWORK_ERROR", noAnswerText(failed(error, "change")));
  }

  if (resp.status === 401) {
    authRequiredHandler?.();
  }

  let text: string;
  try {
    text = await resp.text();
  } catch (error) {
    return makeErrorResponse("NETWORK_ERROR", noAnswerText(failed(error, "change")));
  }
  if (!text) {
    if (resp.ok) {
      return { ok: true, result: {} as T };
    }
    return makeErrorResponse(
      "EMPTY_RESPONSE",
      isGatewayStatus(resp.status)
        ? noAnswerText("change", resp.status)
        : `Server returned ${resp.status} with empty body`,
    );
  }

  try {
    const data = JSON.parse(text);
    if (!data.ok && resp.status === 401 && isAuthRequiredErrorCode(data.error?.code)) {
      authRequiredHandler?.();
    }
    return normalizeApiResponse<T>(data);
  } catch {
    return makeErrorResponse(
      "PARSE_ERROR",
      isGatewayStatus(resp.status)
        ? noAnswerText("change", resp.status)
        : `Invalid JSON response: ${text.slice(0, 100)}`,
    );
  }
}

/**
 * Read a download name out of a Content-Disposition header.
 *
 * Browsers hand header values back decoded as ISO-8859-1, so the plain
 * `filename=` parameter is mojibake whenever the server put non-ASCII bytes
 * there. Prefer the percent-encoded RFC 5987 `filename*` parameter, which is
 * pure ASCII on the wire and decodes back to the original UTF-8 name.
 */
export function filenameFromContentDisposition(header: string, fallback: string): string {
  const extended = /(?:^|;)\s*filename\*\s*=\s*UTF-8''([^;\s]+)/i.exec(header);
  if (extended) {
    try {
      const decoded = decodeURIComponent(extended[1]).trim();
      if (decoded) return decoded;
    } catch {
      // A malformed escape falls through to the ASCII parameter below.
    }
  }
  const plain = /(?:^|;)\s*filename\s*=\s*"?([^";]+)"?/i.exec(header);
  return plain?.[1].trim() || fallback;
}
