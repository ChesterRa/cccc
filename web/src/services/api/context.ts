import type {
  AutomationRuleSet,
  BacklogSource,
  AutomationRunResult,
  CapabilityBlockEntry,
  CapabilityDomain,
  CapabilityImportRecord,
  CapabilityOverviewItem,
  CapabilitySourceState,
  CapabilityStateResult,
  ContextDetailLevel,
  CoordinationBrief,
  GroupAutomation,
  GroupContext,
  GroupSettings,
  LedgerEvent,
  MessageAttachment,
  MessageMode,
  MessageRef,
  TaskChecklistItem,
  TaskWaitingOn,
} from "../../types";
import {
  apiForm,
  apiJson,
  ApiResponse,
  asRecord,
  capabilityStateRequestKey,
  clearCapabilityStateRequests,
  clearContextRequest,
  contextRequestKey,
  FetchContextOptions,
  isTaskRevision,
  normalizeContext,
  reuseSharedReadRequest,
} from "./base";
import { fetchTaskById } from "./tasks";

export async function fetchContext(groupId: string, opts?: FetchContextOptions) {
  const gid = String(groupId || "").trim();
  const detail: ContextDetailLevel = opts?.detail || "summary";
  const params = new URLSearchParams();
  if (detail !== "summary") {
    params.set("detail", detail);
  }
  if (opts?.fresh) {
    clearContextRequest(gid);
    params.set("fresh", "1");
    params.set("_", String(Date.now()));
    if (opts?.noCache || opts?.signal) {
      return apiJson<unknown>(
        `/api/v1/groups/${encodeURIComponent(gid)}/context?${params.toString()}`,
        { signal: opts?.signal, cache: "no-store" },
      ).then((resp) => {
        if (!resp.ok) return resp as ApiResponse<GroupContext>;
        return { ok: true, result: normalizeContext(resp.result) } as ApiResponse<GroupContext>;
      });
    }
    return reuseSharedReadRequest(contextRequestKey(gid, detail), async () => {
      const resp = await apiJson<unknown>(
        `/api/v1/groups/${encodeURIComponent(gid)}/context?${params.toString()}`,
        { cache: "no-store" },
      );
      if (!resp.ok) return resp as ApiResponse<GroupContext>;
      return { ok: true, result: normalizeContext(resp.result) } as ApiResponse<GroupContext>;
    });
  }
  if (opts?.noCache || opts?.signal) {
    const suffix = params.toString();
    return apiJson<unknown>(
      `/api/v1/groups/${encodeURIComponent(gid)}/context${suffix ? `?${suffix}` : ""}`,
      { signal: opts?.signal },
    ).then((resp) => {
      if (!resp.ok) return resp as ApiResponse<GroupContext>;
      return { ok: true, result: normalizeContext(resp.result) } as ApiResponse<GroupContext>;
    });
  }
  return reuseSharedReadRequest(contextRequestKey(gid, detail), async () => {
    const suffix = params.toString();
    const resp = await apiJson<unknown>(
      `/api/v1/groups/${encodeURIComponent(gid)}/context${suffix ? `?${suffix}` : ""}`,
    );
    if (!resp.ok) return resp as ApiResponse<GroupContext>;
    return { ok: true, result: normalizeContext(resp.result) } as ApiResponse<GroupContext>;
  });
}

export async function contextSync(
  groupId: string,
  ops: Array<Record<string, unknown>>,
  dryRun: boolean = false,
  ifVersion?: string,
) {
  clearContextRequest(groupId);
  try {
    const response = await apiJson<unknown>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/context`,
      {
        method: "POST",
        body: JSON.stringify({
          ops,
          by: "user",
          dry_run: dryRun,
          ...(ifVersion !== undefined ? { if_version: ifVersion } : {}),
        }),
      },
    );
    // A successful HTTP status alone cannot prove a task write. In particular,
    // an empty response must not cause an editor to discard its draft.
    if (
      response.ok &&
      ops.some((op) => typeof op.op === "string" && op.op.startsWith("task.")) &&
      !receiptConfirmed(response.result, ops, dryRun)
    ) {
      return {
        ok: false,
        error: {
          code: "task_receipt_unconfirmed",
          message:
            "The task change could not be confirmed. It may have been applied; check the latest state before trying again.",
        },
      } as ApiResponse<never>;
    }
    // The same for constraints: an edit names the revision it answers to, and so does its receipt.
    if (
      response.ok &&
      ops.some((op) => changesConstraints(op)) &&
      !(
        receiptConfirmed(response.result, ops, dryRun) &&
        (dryRun || Number.isInteger(constraintsRevision(response.result)))
      )
    ) {
      return {
        ok: false,
        error: {
          code: "constraint_receipt_unconfirmed",
          message: "The answer did not confirm the change.",
        },
      } as ApiResponse<never>;
    }
    return response;
  } finally {
    clearContextRequest(groupId);
  }
}

function changesConstraints(op: Record<string, unknown>): boolean {
  return (
    op.op === "coordination.constraint.keep" ||
    op.op === "coordination.constraint.drop" ||
    (op.op === "coordination.brief.update" && op.constraints_rev !== undefined)
  );
}

function receiptConfirmed(
  value: unknown,
  ops: Array<Record<string, unknown>>,
  dryRun: boolean,
): boolean {
  const result = asRecord(value);
  if (
    result?.success !== true ||
    result.dry_run !== dryRun ||
    !Array.isArray(result.changes) ||
    result.changes.length !== ops.length
  )
    return false;
  const changes = result.changes;
  return ops.every((op, index) => {
    const change = asRecord(changes[index]);
    return (
      change?.index === index &&
      change.op === op.op &&
      (op.op !== "task.create" ||
        (typeof change.task_id === "string" && change.task_id.trim().length > 0))
    );
  });
}

/**
 * `constraintsRev` is the revision of the list the edit started from. With it the daemon refuses
 * the whole list once somebody else has changed it; without it the list replaces what is there.
 */
export async function updateCoordinationBrief(
  groupId: string,
  brief: CoordinationBrief,
  constraintsRev?: number,
) {
  const op: Record<string, unknown> = { op: "coordination.brief.update" };
  if (brief.objective !== undefined) op.objective = String(brief.objective || "");
  if (brief.current_focus !== undefined) op.current_focus = String(brief.current_focus || "");
  if (brief.constraints !== undefined) {
    op.constraints = Array.isArray(brief.constraints) ? brief.constraints : [];
    if (constraintsRev !== undefined) op.constraints_rev = constraintsRev;
  }
  if (brief.project_brief !== undefined) op.project_brief = String(brief.project_brief || "");
  if (brief.project_brief_stale !== undefined) op.project_brief_stale = !!brief.project_brief_stale;
  return contextSync(groupId, [op]);
}

/** Adds one constraint. `constraintsRev` is the revision of the list this was decided on. */
export async function keepConstraint(
  groupId: string,
  constraint: { text: string; constraintsRev: number; eventId?: string },
) {
  return contextSync(groupId, [
    {
      op: "coordination.constraint.keep",
      text: constraint.text,
      constraints_rev: constraint.constraintsRev,
      ...(constraint.eventId ? { event_id: constraint.eventId } : {}),
    },
  ]);
}

/** Withdraws one constraint. It never brings back the one it replaced. */
export async function dropConstraint(groupId: string, constraintId: string) {
  return contextSync(groupId, [
    { op: "coordination.constraint.drop", constraint_id: constraintId },
  ]);
}

/** The list's revision after a write, as its receipt states it. */
export function constraintsRevision(result: unknown): number | undefined {
  const revision = asRecord(result)?.constraints_rev;
  return typeof revision === "number" ? revision : undefined;
}

function revisionUnavailable(): ApiResponse<never> {
  return {
    ok: false,
    error: {
      code: "task_revision_unavailable",
      message: "The task revision is unavailable. Reload the task before trying again.",
    },
  };
}

function deleteReadFailure(error: {
  code: string;
  message: string;
  details?: unknown;
}): ApiResponse<never> {
  if (["task_not_found", "permission_denied", "group_not_found"].includes(error.code)) {
    return { ok: false, error };
  }
  return {
    ok: false,
    error: {
      code: "task_delete_check_unavailable",
      message: "Could not check the task before deletion. Nothing was deleted; try again.",
    },
  };
}

export type TaskUpdatePatch = Partial<{
  title: string;
  outcome: string;
  assignee: string | null;
  priority: string | null;
  parent_id: string | null;
  blocked_by: string[];
  waiting_on: TaskWaitingOn;
  handoff_to: string | null;
  task_type: string;
  notes: string;
  checklist: TaskChecklistItem[];
  status: string;
  /** null removes the link; the entry itself is not changed. */
  source: BacklogSource | null;
}>;

export async function updateCoordinationTask(
  groupId: string,
  taskId: string,
  patch: TaskUpdatePatch,
  expectedRev: number | undefined,
): Promise<ApiResponse<unknown>> {
  const fields = [
    "title",
    "outcome",
    "assignee",
    "priority",
    "parent_id",
    "blocked_by",
    "waiting_on",
    "handoff_to",
    "task_type",
    "notes",
    "checklist",
    "source",
  ] as const;
  const update: Record<string, unknown> = {};
  for (const field of fields) {
    if (patch[field] !== undefined) {
      // The task.update contract uses a string, including "" for no priority.
      update[field] = field === "priority" ? patch.priority || "" : patch[field];
    }
  }
  if (Object.keys(update).length === 0 && patch.status === undefined) {
    return { ok: true, result: {} };
  }
  if (!isTaskRevision(expectedRev)) return revisionUnavailable();

  const ops: Array<Record<string, unknown>> = [];
  if (Object.keys(update).length > 0) {
    ops.push({ op: "task.update", task_id: taskId, if_task_rev: expectedRev, ...update });
  }
  if (patch.status !== undefined) {
    ops.push({
      op: "task.move",
      task_id: taskId,
      status: patch.status,
      ...(ops.length === 0 ? { if_task_rev: expectedRev } : {}),
    });
  }
  return contextSync(groupId, ops);
}

export async function moveCoordinationTask(
  groupId: string,
  taskId: string,
  status: string,
  expectedRev: number | undefined,
) {
  if (!isTaskRevision(expectedRev)) return revisionUnavailable();
  return contextSync(groupId, [
    { op: "task.move", task_id: String(taskId || ""), status, if_task_rev: expectedRev },
  ]);
}

export async function restoreCoordinationTask(
  groupId: string,
  taskId: string,
  expectedRev: number | undefined,
) {
  if (!isTaskRevision(expectedRev)) return revisionUnavailable();
  return contextSync(groupId, [
    { op: "task.restore", task_id: String(taskId || ""), if_task_rev: expectedRev },
  ]);
}

export async function deleteCoordinationTaskConfirmed(
  groupId: string,
  taskId: string,
  confirmed: { rev: number | undefined; total: number; tasksVersion: string },
) {
  if (
    !isTaskRevision(confirmed.rev) ||
    !Number.isSafeInteger(confirmed.total) ||
    confirmed.total < 1 ||
    !confirmed.tasksVersion
  )
    return revisionUnavailable();

  const changed = (): ApiResponse<never> => ({
    ok: false,
    error: {
      code: "task_changed",
      message: "The state changed. Reload the task and confirm again.",
    },
  });

  // The confirmation came from one task-list snapshot. A root revision by
  // itself cannot detect a new or replaced child in its deletion subtree.
  const task = await fetchTaskById(groupId, taskId);
  if (!task.ok) return deleteReadFailure(task.error);
  if (
    task.result.tasksVersion !== confirmed.tasksVersion ||
    task.result.task.rev !== confirmed.rev ||
    task.result.deleteInfo.total !== confirmed.total ||
    !task.result.deleteInfo.allowed
  )
    return changed();

  // Pair that task snapshot with a whole-context revision from the same task
  // generation. The daemon checks if_version and if_task_rev under one lock.
  const context = await fetchContext(groupId, { fresh: true, detail: "summary", noCache: true });
  if (!context.ok) return deleteReadFailure(context.error);
  if (!context.result.version || !context.result.tasks_version) return revisionUnavailable();
  if (context.result.tasks_version !== task.result.tasksVersion) return changed();
  const response = await contextSync(
    groupId,
    [{ op: "task.delete", task_id: String(taskId || ""), if_task_rev: confirmed.rev }],
    false,
    context.result.version,
  );
  return !response.ok && response.error.code === "version_conflict" ? changed() : response;
}

export async function fetchSettings(groupId: string, init?: RequestInit & { noCache?: boolean }) {
  return apiJson<{ settings: GroupSettings }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/settings`,
    init,
  );
}

export async function fetchCapabilityOverview(opts?: {
  query?: string;
  limit?: number;
  offset?: number;
  includeIndexed?: boolean;
  kind?: "all" | "pack" | "mcp" | "skill";
  policy?: "all" | "actionable" | "blocked" | "indexed";
  sourceId?: string;
  groupId?: string;
  /** The language the daemon localizes release recommendations into. */
  locale?: string;
}) {
  const params = new URLSearchParams();
  if (String(opts?.locale || "").trim()) params.set("locale", String(opts?.locale || "").trim());
  if (String(opts?.query || "").trim()) params.set("query", String(opts?.query || "").trim());
  if (typeof opts?.limit === "number" && Number.isFinite(opts.limit)) {
    params.set("limit", String(Math.max(1, Math.trunc(opts.limit))));
  }
  if (typeof opts?.offset === "number" && Number.isFinite(opts.offset)) {
    params.set("offset", String(Math.max(0, Math.trunc(opts.offset))));
  }
  if (typeof opts?.includeIndexed === "boolean") {
    params.set("include_indexed", opts.includeIndexed ? "true" : "false");
  }
  if (String(opts?.kind || "").trim() && String(opts?.kind || "").trim() !== "all") {
    params.set("kind", String(opts?.kind || "").trim());
  }
  if (String(opts?.policy || "").trim() && String(opts?.policy || "").trim() !== "all") {
    params.set("policy", String(opts?.policy || "").trim());
  }
  if (String(opts?.sourceId || "").trim() && String(opts?.sourceId || "").trim() !== "all") {
    params.set("source_id", String(opts?.sourceId || "").trim());
  }
  if (String(opts?.groupId || "").trim()) {
    params.set("group_id", String(opts?.groupId || "").trim());
  }
  const suffix = params.toString() ? `?${params.toString()}` : "";
  return apiJson<{
    items: CapabilityOverviewItem[];
    count: number;
    total_count: number;
    offset: number;
    limit: number;
    has_more: boolean;
    query?: string;
    kind_counts?: { skill?: number; mcp?: number; pack?: number };
    /** Matches of the query enabled for the user in the Group, across every page. */
    enabled_count?: number;
    sources?: Record<string, CapabilitySourceState>;
    blocked_capabilities?: CapabilityBlockEntry[];
    allowlist_revision?: string;
    /** The release's recommendation areas, in its order and in the requested language. */
    domains?: CapabilityDomain[];
  }>(`/api/v1/capabilities/overview${suffix}`);
}

export async function fetchCapabilityAllowlist() {
  return apiJson<{
    revision: string;
    default: Record<string, unknown>;
    overlay: Record<string, unknown>;
    effective: Record<string, unknown>;
    default_source?: string;
    overlay_source?: string;
    overlay_error?: string;
    policy_source?: string;
    policy_error?: string;
    external_capability_safety_mode?: string;
  }>(`/api/v1/capabilities/allowlist?by=user`);
}

/** Blocks everywhere by default; a block an agent set for one Group is lifted with scope "group". */
export async function setCapabilityBlocked(
  capabilityId: string,
  blocked: boolean,
  reason: string = "",
  groupId?: string,
  scope: "global" | "group" = "global",
) {
  const body: Record<string, unknown> = {
    by: "user",
    actor_id: "user",
    capability_id: capabilityId,
    blocked,
    reason,
    scope,
  };
  if (String(groupId || "").trim()) body.group_id = String(groupId || "").trim();
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(`/api/v1/capabilities/block`, {
      method: "POST",
      body: JSON.stringify(body),
    });
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

/** Replaces the one global installation of an MCP; the fingerprint is the one the user reviewed. */
export async function updateCapabilityInstallation(
  capabilityId: string,
  expectedRecipeFingerprint: string,
  groupId?: string,
) {
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<{
      capability_id: string;
      updated: boolean;
      state: string;
      enabled_group_count?: number;
      refresh_required?: boolean;
    }>(`/api/v1/capabilities/update`, {
      method: "POST",
      body: JSON.stringify({
        by: "user",
        capability_id: capabilityId,
        expected_recipe_fingerprint: expectedRecipeFingerprint,
      }),
    });
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

export async function fetchGroupCapabilityState(
  groupId: string,
  actorId: string = "user",
  opts?: { capabilityId?: string; noCache?: boolean; signal?: AbortSignal; view?: string },
) {
  const gid = String(groupId || "").trim();
  const aid = String(actorId || "user").trim() || "user";
  const capabilityId = String(opts?.capabilityId || "").trim();
  const params = new URLSearchParams();
  params.set("actor_id", aid);
  if (capabilityId) params.set("capability_id", capabilityId);
  const view = String(opts?.view || "").trim();
  if (view) params.set("view", view);
  if (opts?.noCache) params.set("_", String(Date.now()));
  const load = () => {
    const suffix = params.toString() ? `?${params.toString()}` : "";
    return apiJson<CapabilityStateResult>(
      `/api/v1/groups/${encodeURIComponent(gid)}/capabilities/state${suffix}`,
      { signal: opts?.signal },
    );
  };
  if (opts?.signal) return load();
  if (opts?.noCache) {
    return reuseSharedReadRequest(
      `${capabilityStateRequestKey(gid, aid, capabilityId, view)}:no-cache`,
      load,
    );
  }
  return reuseSharedReadRequest(capabilityStateRequestKey(gid, aid, capabilityId, view), load);
}

export async function fetchSlashCommandCapabilityState(
  groupId: string,
  actorId: string = "user",
  opts?: { noCache?: boolean; signal?: AbortSignal },
) {
  return fetchGroupCapabilityState(groupId, actorId, { ...opts, view: "slash_commands" });
}

export async function enableGroupCapability(
  groupId: string,
  capabilityId: string,
  opts?: {
    enabled?: boolean;
    scope?: "session" | "actor" | "group";
    actorId?: string;
    ttlSeconds?: number;
    reason?: string;
  },
) {
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/enable`,
      {
        method: "POST",
        body: JSON.stringify({
          capability_id: capabilityId,
          enabled: opts?.enabled ?? true,
          scope: opts?.scope || "session",
          actor_id: opts?.actorId || "user",
          ttl_seconds: opts?.ttlSeconds || 3600,
          reason: opts?.reason || "",
        }),
      },
    );
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

export async function updateGroupCapabilityVisibility(
  groupId: string,
  capabilityId: string,
  opts?: { hidden?: boolean; actorId?: string; reason?: string },
) {
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/visibility`,
      {
        method: "POST",
        body: JSON.stringify({
          capability_id: capabilityId,
          hidden: opts?.hidden ?? true,
          actor_id: opts?.actorId || "user",
          reason: opts?.reason || "",
        }),
      },
    );
  } finally {
    // A read started before this write cannot reconcile its completed outcome.
    clearCapabilityStateRequests(groupId);
  }
}

export async function useGroupCapability(
  groupId: string,
  args: {
    capabilityId: string;
    actorId?: string;
    toolName?: string;
    toolArguments?: Record<string, unknown>;
    scope?: "session" | "actor" | "group";
    ttlSeconds?: number;
    reason?: string;
  },
) {
  const body: Record<string, unknown> = {
    capability_id: args.capabilityId,
    actor_id: args.actorId || "user",
    scope: args.scope || "session",
    ttl_seconds: args.ttlSeconds || 3600,
    reason: args.reason || "",
  };
  if (String(args.toolName || "").trim()) body.tool_name = String(args.toolName || "").trim();
  if (args.toolArguments) body.arguments = args.toolArguments;
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/use`,
      { method: "POST", body: JSON.stringify(body) },
    );
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

export async function importCapability(
  groupId: string,
  record: CapabilityImportRecord,
  opts?: {
    dryRun?: boolean;
    enableAfterImport?: boolean;
    scope?: "session" | "actor" | "group";
    actorId?: string;
    ttlSeconds?: number;
    reason?: string;
  },
) {
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/import`,
      {
        method: "POST",
        body: JSON.stringify({
          record,
          dry_run: opts?.dryRun || false,
          enable_after_import: opts?.enableAfterImport || false,
          scope: opts?.scope || "session",
          actor_id: opts?.actorId || "user",
          ttl_seconds: opts?.ttlSeconds || 3600,
          reason: opts?.reason || "",
        }),
      },
    );
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

export async function installCapabilityTarget(
  groupId: string,
  target: string,
  opts?: {
    scope?: "session" | "actor" | "group";
    actorId?: string;
    ttlSeconds?: number;
    reason?: string;
  },
) {
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/install`,
      {
        method: "POST",
        body: JSON.stringify({
          target,
          scope: opts?.scope || "actor",
          actor_id: opts?.actorId || "user",
          ttl_seconds: opts?.ttlSeconds || 3600,
          reason: opts?.reason || "",
        }),
      },
    );
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

export async function uninstallCapability(
  groupId: string,
  capabilityId: string,
  opts?: { actorId?: string; reason?: string },
) {
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/uninstall`,
      {
        method: "POST",
        body: JSON.stringify({
          capability_id: capabilityId,
          actor_id: opts?.actorId || "user",
          reason: opts?.reason || "",
        }),
      },
    );
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

export async function deleteCapabilitySource(
  groupId: string,
  sourceId: string,
  opts?: { actorId?: string; reason?: string },
) {
  return apiJson<Record<string, unknown>>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/sources/delete`,
    {
      method: "POST",
      body: JSON.stringify({
        source_id: sourceId,
        actor_id: opts?.actorId || "user",
        reason: opts?.reason || "",
      }),
    },
  );
}

export async function updateSettings(groupId: string, settings: Partial<GroupSettings>) {
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/settings`, {
    method: "PUT",
    body: JSON.stringify({ ...settings, by: "user" }),
  });
}

export async function fetchAutomation(groupId: string) {
  return apiJson<GroupAutomation>(`/api/v1/groups/${encodeURIComponent(groupId)}/automation`);
}

export async function updateAutomation(
  groupId: string,
  ruleset: AutomationRuleSet,
  expectedVersion?: number,
) {
  const body: Record<string, unknown> = {
    rules: ruleset.rules,
    snippets: ruleset.snippets,
    by: "user",
  };
  if (typeof expectedVersion === "number" && Number.isFinite(expectedVersion)) {
    body.expected_version = Math.trunc(expectedVersion);
  }
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/automation`, {
    method: "PUT",
    body: JSON.stringify(body),
  });
}

export async function manageAutomation(
  groupId: string,
  actions: Array<Record<string, unknown>>,
  expectedVersion?: number,
) {
  const body: Record<string, unknown> = { actions, by: "user" };
  if (typeof expectedVersion === "number" && Number.isFinite(expectedVersion)) {
    body.expected_version = Math.trunc(expectedVersion);
  }
  return apiJson<GroupAutomation>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/automation/manage`,
    { method: "POST", body: JSON.stringify(body) },
  );
}

export async function runAutomationRule(groupId: string, ruleId: string, expectedVersion?: number) {
  const body: Record<string, unknown> = { rule_id: ruleId, by: "user" };
  if (typeof expectedVersion === "number" && Number.isFinite(expectedVersion)) {
    body.expected_version = Math.trunc(expectedVersion);
  }
  return apiJson<AutomationRunResult>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/automation/run`,
    { method: "POST", body: JSON.stringify(body) },
  );
}

export async function resetAutomationBaseline(groupId: string, expectedVersion?: number) {
  const body: Record<string, unknown> = { by: "user" };
  if (typeof expectedVersion === "number" && Number.isFinite(expectedVersion)) {
    body.expected_version = Math.trunc(expectedVersion);
  }
  return apiJson<GroupAutomation>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/automation/reset_baseline`,
    { method: "POST", body: JSON.stringify(body) },
  );
}

export async function fetchInbox(groupId: string, actorId: string, limit = 200) {
  return apiJson<{ messages: LedgerEvent[] }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/inbox/${encodeURIComponent(actorId)}?by=user&limit=${limit}`,
  );
}

export async function readInbox(groupId: string, actorId: string, limit = 50) {
  return apiJson(
    `/api/v1/groups/${encodeURIComponent(groupId)}/inbox/${encodeURIComponent(actorId)}/read`,
    { method: "POST", body: JSON.stringify({ limit, by: "user" }) },
  );
}

/** The server's per-message attachment total; checked first to skip a doomed upload. */
export const MAX_MESSAGE_ATTACHMENT_BYTES = 100 * 1024 * 1024;

export function attachmentLimitError(files: readonly File[]) {
  const total = files.reduce((sum, file) => sum + Number(file.size || 0), 0);
  if (total <= MAX_MESSAGE_ATTACHMENT_BYTES) return null;
  return {
    ok: false as const,
    error: { code: "attachment_too_large", message: "Attachments exceed 100 MiB in total." },
  };
}

export async function sendMessage(
  groupId: string,
  text: string,
  to: string[],
  files?: File[],
  messageMode: MessageMode = "send",
  clientId = "",
  refs?: MessageRef[],
  signal?: AbortSignal,
) {
  if (files && files.length > 0) {
    const tooLarge = attachmentLimitError(files);
    if (tooLarge) return tooLarge;
    const form = new FormData();
    form.append("by", "user");
    form.append("text", text);
    form.append("to_json", JSON.stringify(to));
    form.append("path", "");
    form.append("message_mode", messageMode);
    if (clientId) form.append("client_id", clientId);
    if (refs && refs.length > 0) form.append("refs_json", JSON.stringify(refs));
    for (const file of files) form.append("files", file);
    return apiForm(`/api/v1/groups/${encodeURIComponent(groupId)}/send_upload`, form, { signal });
  }
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/send`, {
    method: "POST",
    body: JSON.stringify({
      text,
      by: "user",
      to,
      path: "",
      message_mode: messageMode,
      client_id: clientId,
      refs: refs || [],
    }),
    signal,
  });
}

export async function dispatchSlashSkill(
  groupId: string,
  payload: {
    taskText: string;
    command: string;
    capabilityId: string;
    to: string[];
    clientId?: string;
    replyTo?: string;
    quoteText?: string;
  },
) {
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/slash_skill_dispatch`, {
    method: "POST",
    body: JSON.stringify({
      task_text: payload.taskText,
      command: payload.command,
      capability_id: payload.capabilityId,
      to: payload.to || [],
      client_id: payload.clientId || "",
      reply_to: payload.replyTo || "",
      quote_text: payload.quoteText || "",
    }),
  });
}

export async function trackedSendMessage(
  groupId: string,
  payload: {
    title: string;
    text: string;
    to: string[];
    outcome?: string;
    checklist?: Array<{ text: string; status?: string }>;
    assignee?: string;
    waiting_on?: "none" | "user" | "actor" | "external" | string;
    handoff_to?: string;
    notes?: string;
    task_priority?: string;
    idempotency_key?: string;
    refs?: MessageRef[];
  },
) {
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/tracked_send`, {
    method: "POST",
    body: JSON.stringify({
      title: payload.title,
      text: payload.text,
      by: "user",
      to: payload.to || [],
      outcome: payload.outcome || "",
      checklist: payload.checklist || [],
      assignee: payload.assignee || "",
      waiting_on: payload.waiting_on || "actor",
      handoff_to: payload.handoff_to || "",
      notes: payload.notes || "",
      task_priority: payload.task_priority || "normal",
      idempotency_key: payload.idempotency_key || "",
      refs: payload.refs || [],
    }),
  });
}

export async function replyMessage(
  groupId: string,
  text: string,
  to: string[],
  replyTo: string,
  files?: File[],
  clientId = "",
  refs?: MessageRef[],
  quoteText = "",
  messageMode: "send" | "mail" = "send",
  signal?: AbortSignal,
) {
  if (files && files.length > 0) {
    const tooLarge = attachmentLimitError(files);
    if (tooLarge) return tooLarge;
    const form = new FormData();
    form.append("by", "user");
    form.append("text", text);
    form.append("to_json", JSON.stringify(to));
    form.append("reply_to", replyTo);
    form.append("message_mode", messageMode);
    if (quoteText) form.append("quote_text", quoteText);
    if (clientId) form.append("client_id", clientId);
    if (refs && refs.length > 0) form.append("refs_json", JSON.stringify(refs));
    for (const file of files) form.append("files", file);
    return apiForm(`/api/v1/groups/${encodeURIComponent(groupId)}/reply_upload`, form, { signal });
  }
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/reply`, {
    method: "POST",
    body: JSON.stringify({
      text,
      by: "user",
      to,
      reply_to: replyTo,
      message_mode: messageMode,
      quote_text: quoteText,
      client_id: clientId,
      refs: refs || [],
    }),
  });
}

export async function deliverMessage(
  groupId: string,
  sourceEventId: string,
  actorIds: string[],
  forceAmbiguous = false,
) {
  return apiJson(
    `/api/v1/groups/${encodeURIComponent(groupId)}/messages/${encodeURIComponent(sourceEventId)}/deliver`,
    {
      method: "POST",
      body: JSON.stringify({ actor_ids: actorIds, force_ambiguous: forceAmbiguous }),
    },
  );
}

export async function cancelReplyRequest(groupId: string, sourceEventId: string) {
  return apiJson(
    `/api/v1/groups/${encodeURIComponent(groupId)}/messages/${encodeURIComponent(sourceEventId)}/reply-request/cancel`,
    { method: "POST", body: JSON.stringify({}) },
  );
}

export async function relayMessage(
  dstGroupId: string,
  text: string,
  to: string[],
  src: { groupId: string; eventId: string },
  quoteText = "",
  attachments: MessageAttachment[] = [],
) {
  return apiJson(`/api/v1/groups/${encodeURIComponent(dstGroupId)}/send`, {
    method: "POST",
    body: JSON.stringify({
      text,
      by: "user",
      to,
      quote_text: quoteText,
      path: "",
      message_mode: "send",
      src_group_id: src.groupId,
      src_event_id: src.eventId,
      ...(attachments.length ? { attachments } : {}),
    }),
  });
}

export async function sendCrossGroupMessage(
  srcGroupId: string,
  dstGroupId: string,
  text: string,
  to: string[],
  messageMode: MessageMode = "send",
  files?: File[],
  options?: { replyTo?: string; quoteText?: string; clientId?: string; signal?: AbortSignal },
) {
  const replyMetadata = {
    ...(options?.replyTo ? { reply_to: options.replyTo } : {}),
    ...(options?.quoteText ? { quote_text: options.quoteText } : {}),
    ...(options?.clientId ? { client_id: options.clientId } : {}),
  };
  if (files && files.length > 0) {
    const tooLarge = attachmentLimitError(files);
    if (tooLarge) return tooLarge;
    // The daemon copies the uploaded files into the destination Group.
    const form = new FormData();
    form.append("by", "user");
    form.append("text", text);
    form.append("dst_group_id", dstGroupId);
    form.append("to_json", JSON.stringify(to));
    form.append("message_mode", messageMode);
    for (const [key, value] of Object.entries(replyMetadata)) form.append(key, value);
    for (const file of files) form.append("files", file);
    return apiForm(`/api/v1/groups/${encodeURIComponent(srcGroupId)}/send_upload`, form, {
      signal: options?.signal,
    });
  }
  return apiJson(`/api/v1/groups/${encodeURIComponent(srcGroupId)}/send_cross_group`, {
    method: "POST",
    body: JSON.stringify({
      text,
      by: "user",
      dst_group_id: dstGroupId,
      to,
      message_mode: messageMode,
      ...replyMetadata,
    }),
  });
}
