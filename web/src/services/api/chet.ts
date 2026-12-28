import { apiJson, type ApiResponse } from "./base";
import type { CodexVoiceAnalystInfo } from "./codexVoice";
import {
  type AcpAuthenticationCode,
  isAcpAuthenticationCode,
} from "../../utils/runtimeConfirmationKeys";

/** A label captured with an input. It is not an authorization or a workspace path. */
export type ChetGroupContext = { group_id: string; group_title: string; scope_key: string | null };

export type ChetTextRequest = { text: string; context: ChetGroupContext | null };

export type ChetOutcome = {
  generation: string;
  turn_id: string;
  status: string;
  text: string;
  error: string;
};

/** One turn of a call, written once: when it finished, or as far as it got when the call ended. */
export type ChetTranscript = {
  call_id: string;
  turn_id: string;
  /** Order in which the call first saw this turn, from 1. */
  seq: number;
  role: "user" | "assistant";
  text: string;
  final_update: boolean;
  complete: boolean;
};

/** Who wrote a Group message to Chet, as the host verified it when it registered the message. */
export type ChetGroupSender = { kind: "user" } | { kind: "actor"; actor_id: string };

/** A Group message to Chet. The Group ledger holds its text; this names where it is. */
export type ChetGroupInput = {
  group_id: string;
  group_generation: string;
  event_id: string;
  sender: ChetGroupSender;
  reply_to: string | null;
};

/**
 * A Group message as its ledger shows it now. Unavailable when the Group or the message is
 * gone, the Group was re-created, or its ledger could not be read.
 */
export type ChetGroupSource =
  | {
      status: "available";
      group_title: string;
      sender_title: string;
      text: string;
      sent_at: string;
      has_attachments: boolean;
      /** The text stops at a size limit; the Group holds the rest. */
      truncated: boolean;
      /** Sent to the user; Chet held it as an unattended copy. */
      copy?: boolean;
      /** Chet's reply to the sender that this Group's ledger shows, if any. */
      reply_event_id: string | null;
    }
  | { status: "unavailable" };

type Base = { id: string; created_at: string };

/**
 * Durable facts about the global assistant. A registered input is not proof that a
 * Runtime received it, and a voice delegation is the voice model's request, not the
 * user's words.
 */
export type ChetRecord =
  | (Base & { kind: "input"; request: ChetTextRequest })
  | (Base & {
      kind: "voice_delegation";
      delegation: { call_id: string; delegation_id: string; text: string };
    })
  | (Base & { kind: "group_input"; input: ChetGroupInput })
  /** The host took a Group message to submit: not proof that a Runtime received it. */
  | (Base & { kind: "group_dispatch"; input_id: string })
  | (Base & { kind: "receipt"; input_id: string; receipt: { generation: string; turn_id: string } })
  | (Base & { kind: "result"; input_ids: string[]; outcome: ChetOutcome })
  | (Base & {
      kind: "not_started";
      input_id: string;
      reason: string;
      /** A Group input whose wait for Chet expired: it was never sent. */
      wait_expired?: boolean;
    })
  | (Base & { kind: "transcript"; transcript: ChetTranscript });

/**
 * Why Hermes could not start for Chet. The host names the case and never echoes Hermes's own
 * text, paths or credentials.
 */
export const HERMES_START_PROBLEM_CODES = [
  "hermes_mcp_entry_conflict",
  "hermes_profile_unavailable",
  "hermes_cli_missing",
  "hermes_setup_required",
  "hermes_gateway_unavailable",
  "hermes_start_failed",
] as const;
export type HermesStartProblemCode = (typeof HERMES_START_PROBLEM_CODES)[number];
export function isHermesStartProblemCode(code: unknown): code is HermesStartProblemCode {
  return (HERMES_START_PROBLEM_CODES as readonly unknown[]).includes(code);
}

/** Chet's program is missing, or the installed Claude Code is older than CCCC can use. */
export type ChetProgramProblem =
  | { code: "command_not_found" }
  | { code: "claude_outdated"; installed: string; required: string };

/** `fields` holds the versions: the start problem itself, or a failed switch's details. */
export function chetProgramProblem(code: unknown, fields: unknown): ChetProgramProblem | null {
  if (code === "command_not_found") return { code };
  if (code !== "claude_outdated" || !isObject(fields)) return null;
  const { installed, required } = fields;
  const version = /^\d+\.\d+\.\d+$/;
  return isString(installed) &&
    isString(required) &&
    version.test(installed) &&
    version.test(required)
    ? { code, installed, required }
    : null;
}

/** A recognized reason the last Chet start failed. */
export type ChetStartProblem =
  | ChetProgramProblem
  | { code: "claude_workspace_untrusted"; workspace: string }
  | { code: HermesStartProblemCode }
  | { code: AcpAuthenticationCode }
  | { code: "start_timeout" }
  | { code: "runtime_retired" }
  | { code: "start_failed" };

function startProblem(value: unknown): ChetStartProblem | null | undefined {
  if (value === undefined || value === null) return null;
  if (!isObject(value) || !isString(value.code)) return undefined;
  if (isAcpAuthenticationCode(value.code)) return { code: value.code };
  if (isHermesStartProblemCode(value.code)) return { code: value.code };
  const program = chetProgramProblem(value.code, value);
  if (program) return program;
  switch (value.code) {
    case "claude_workspace_untrusted":
      return isString(value.workspace)
        ? { code: "claude_workspace_untrusted", workspace: value.workspace }
        : { code: "start_failed" };
    case "start_timeout":
      return { code: "start_timeout" };
    case "runtime_retired":
      return { code: "runtime_retired" };
    case "start_failed":
      return { code: "start_failed" };
    default:
      // Newer host start-problem codes stay visible as a generic start failure without
      // invalidating live status or echoing raw fields.
      return { code: "start_failed" };
  }
}

/** Live work the Web host can confirm right now; history holds everything else. */
export type ChetStatus = {
  generation: string | null;
  preparing: string[];
  queued: string[];
  working: string[];
  history_write_failed: boolean;
  /** A recognized reason the last Chet start failed; null while Chet runs or none is known. */
  start_problem: ChetStartProblem | null;
  /**
   * Present while Group messages wait because Chet's turn for the last one failed: how many wait,
   * and when Chet tries one of them.
   */
  backoff?: { waiting: number; next_try_at: string };
  /** The owner was busy, so only `preparing` is known; nothing else may be inferred. */
  owner_busy: boolean;
  /**
   * The user stopped Chet: nothing starts it again until they start it. With a `generation`
   * the stop has not finished yet.
   */
  manually_stopped: boolean;
  /** The Runtime the running Chet was started with; absent while none runs. */
  runtime?: string;
  /**
   * The saved settings or the shared Profile they use changed after this Chet started. It keeps
   * its old Runtime and takes no new input until it is restarted.
   */
  restart_required?: boolean;
  /**
   * Present only after the host confirmed that the earlier session refuses to resume and no
   * Chet runs: passing it to `startChet` starts a new session instead of retrying the old one.
   */
  fresh_start_token?: string;
};

export type ChetSources = ReadonlyMap<string, ChetGroupSource>;

export type ChetPage = {
  records: ChetRecord[];
  /** Group messages this page names, by their input ID. */
  sources: ChetSources;
  /** Records this page could not show: malformed, or of a kind this build does not know. */
  skipped: number;
  /** Cursor for older records; null at the start of history. */
  before: string | null;
  /** Cursor for records appended after this page. */
  after: string;
  has_more: boolean;
};

export type ChetRegistration = "inserted" | "existing";

const isString = (value: unknown): value is string => typeof value === "string";
const isObject = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value);
const isStringArray = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every(isString);

function isContext(value: unknown): value is ChetGroupContext | null {
  return (
    value === null ||
    (isObject(value) &&
      isString(value.group_id) &&
      isString(value.group_title) &&
      (value.scope_key === null || isString(value.scope_key)))
  );
}

function isGroupInput(value: unknown): value is ChetGroupInput {
  if (!isObject(value) || !isObject(value.sender)) return false;
  const { sender } = value;
  return (
    isString(value.group_id) &&
    isString(value.group_generation) &&
    isString(value.event_id) &&
    (value.reply_to === null || value.reply_to === undefined || isString(value.reply_to)) &&
    (sender.kind === "user" || (sender.kind === "actor" && isString(sender.actor_id)))
  );
}

function isGroupSource(value: unknown): value is ChetGroupSource {
  if (!isObject(value)) return false;
  if (value.status === "unavailable") return true;
  return (
    value.status === "available" &&
    ["group_title", "sender_title", "text", "sent_at"].every((key) => isString(value[key])) &&
    typeof value.has_attachments === "boolean" &&
    typeof value.truncated === "boolean" &&
    (value.copy === undefined || typeof value.copy === "boolean") &&
    (value.reply_event_id === null || isString(value.reply_event_id))
  );
}

/** A source this build cannot read counts as unavailable rather than hiding its input. */
function sources(value: unknown): ChetSources {
  const map = new Map<string, ChetGroupSource>();
  if (!isObject(value)) return map;
  for (const [id, source] of Object.entries(value)) {
    map.set(id, isGroupSource(source) ? source : { status: "unavailable" });
  }
  return map;
}

function isTranscript(value: unknown): value is ChetTranscript {
  return (
    isObject(value) &&
    isString(value.call_id) &&
    isString(value.turn_id) &&
    Number.isSafeInteger(value.seq) &&
    (value.seq as number) > 0 &&
    (value.role === "user" || value.role === "assistant") &&
    isString(value.text) &&
    typeof value.final_update === "boolean" &&
    typeof value.complete === "boolean"
  );
}

/** Whether a value is a record this build can show. */
export function isChetRecord(value: unknown): value is ChetRecord {
  if (!isObject(value) || !isString(value.id) || !isString(value.created_at)) return false;
  switch (value.kind) {
    case "input":
      return (
        isObject(value.request) && isString(value.request.text) && isContext(value.request.context)
      );
    case "voice_delegation":
      return (
        isObject(value.delegation) &&
        isString(value.delegation.call_id) &&
        isString(value.delegation.delegation_id) &&
        isString(value.delegation.text)
      );
    case "group_input":
      return isGroupInput(value.input);
    case "group_dispatch":
      return isString(value.input_id);
    case "receipt":
      return (
        isString(value.input_id) &&
        isObject(value.receipt) &&
        isString(value.receipt.generation) &&
        isString(value.receipt.turn_id)
      );
    case "result":
      return (
        isStringArray(value.input_ids) &&
        isObject(value.outcome) &&
        ["generation", "turn_id", "status", "text", "error"].every((key) =>
          isString((value.outcome as Record<string, unknown>)[key]),
        )
      );
    case "not_started":
      return isString(value.input_id) && isString(value.reason);
    case "transcript":
      return isTranscript(value.transcript);
    default:
      return false;
  }
}

function page(result: unknown): ChetPage | null {
  if (!isObject(result) || !Array.isArray(result.records) || !isString(result.after)) return null;
  if (!(result.before === undefined || result.before === null || isString(result.before)))
    return null;
  const records = result.records.filter(isChetRecord);
  return {
    records,
    sources: sources(result.sources),
    skipped: result.records.length - records.length,
    before: isString(result.before) ? result.before : null,
    after: result.after,
    has_more: result.has_more === true,
  };
}

function invalid<T>(message: string): ApiResponse<T> {
  return { ok: false, error: { code: "invalid_response", message } };
}

/** The newest records, or the page before `before`. */
export async function fetchChetHistory(
  options: { before?: string; limit?: number } = {},
  signal?: AbortSignal,
): Promise<ApiResponse<ChetPage>> {
  const query = new URLSearchParams();
  if (options.before) query.set("before", options.before);
  if (options.limit) query.set("limit", String(options.limit));
  const suffix = query.size ? `?${query}` : "";
  const response = await apiJson<unknown>(`/api/v1/chet/history${suffix}`, { signal });
  if (!response.ok) return response;
  const parsed = page(response.result);
  return parsed ? { ok: true, result: parsed } : invalid("Chet history response is malformed");
}

/** Records appended after `after`. */
export async function fetchChetHistoryAfter(
  after: string,
  signal?: AbortSignal,
): Promise<ApiResponse<ChetPage>> {
  const response = await apiJson<unknown>(
    `/api/v1/chet/history?after=${encodeURIComponent(after)}`,
    { signal },
  );
  if (!response.ok) return response;
  const parsed = page(response.result);
  return parsed ? { ok: true, result: parsed } : invalid("Chet history response is malformed");
}

/**
 * Every record about one input: the input itself and what followed it, with the Group message
 * it names, if any. Empty if unknown.
 */
export async function fetchChetInput(
  id: string,
  signal?: AbortSignal,
): Promise<ApiResponse<{ records: ChetRecord[]; sources: ChetSources }>> {
  const response = await apiJson<unknown>(`/api/v1/chet/inputs/${encodeURIComponent(id)}`, {
    signal,
  });
  if (!response.ok) return response;
  const result = isObject(response.result) ? response.result : undefined;
  const records = result?.records;
  // The host answers an unknown ID with `records: null`.
  if (records === null) return { ok: true, result: { records: [], sources: new Map() } };
  if (!Array.isArray(records)) return invalid("Chet input response is malformed");
  return {
    ok: true,
    result: { records: records.filter(isChetRecord), sources: sources(result?.sources) },
  };
}

function chetBackoff(value: unknown): ChetStatus["backoff"] {
  return isObject(value) &&
    typeof value.waiting === "number" &&
    value.waiting > 0 &&
    isString(value.next_try_at) &&
    !Number.isNaN(Date.parse(value.next_try_at))
    ? { waiting: value.waiting, next_try_at: value.next_try_at }
    : undefined;
}

function chetStatus(response: ApiResponse<unknown>): ApiResponse<ChetStatus> {
  if (!response.ok) return response;
  const value = response.result;
  if (
    !isObject(value) ||
    !(value.generation === null || isString(value.generation)) ||
    !isStringArray(value.preparing) ||
    !isStringArray(value.queued) ||
    !isStringArray(value.working) ||
    typeof value.history_write_failed !== "boolean" ||
    typeof value.manually_stopped !== "boolean" ||
    startProblem(value.start_problem) === undefined
  ) {
    return invalid("Chet status response is malformed");
  }
  const backoff = chetBackoff(value.backoff);
  return {
    ok: true,
    result: {
      generation: value.generation,
      preparing: value.preparing,
      queued: value.queued,
      working: value.working,
      history_write_failed: value.history_write_failed,
      start_problem: startProblem(value.start_problem) ?? null,
      ...(backoff ? { backoff } : {}),
      owner_busy: value.owner_busy === true,
      manually_stopped: value.manually_stopped,
      ...(isString(value.runtime) && value.runtime ? { runtime: value.runtime } : {}),
      restart_required: value.restart_required === true,
      ...(isString(value.fresh_start_token) && value.fresh_start_token
        ? { fresh_start_token: value.fresh_start_token }
        : {}),
    },
  };
}

export async function fetchChetStatus(signal?: AbortSignal): Promise<ApiResponse<ChetStatus>> {
  return chetStatus(await apiJson<unknown>("/api/v1/chet/status", { signal }));
}

/**
 * Starts Chet's session and clears a stop; it sends Chet no work. Answers with the status the
 * start left, or `chet_start_failed` with the reason that status also shows. With
 * `newSessionFor`, the status's `fresh_start_token`, it starts a new session in place of one that
 * refuses to resume; a token that no longer applies answers `chet_generation_changed`.
 */
export async function startChet(newSessionFor?: string): Promise<ApiResponse<ChetStatus>> {
  return chetStatus(
    await apiJson<unknown>("/api/v1/chet/start", {
      method: "POST",
      ...(newSessionFor ? { body: JSON.stringify({ new_session_for: newSessionFor }) } : {}),
    }),
  );
}

/** What applying settings or a restart did, as the host reports it. */
export type ChetApplyOutcome = {
  analyst: CodexVoiceAnalystInfo | null;
  restarted: boolean;
  started_new_session: boolean;
  discarded_work: boolean;
};

/**
 * Restarts the running Chet named by `generation` with its saved settings. A Chet that has
 * changed since answers `chet_generation_changed`; one with work asks for `discardCurrentWork`.
 */
export async function restartChet(
  generation: string,
  discardCurrentWork = false,
): Promise<ApiResponse<ChetApplyOutcome>> {
  return apiJson<ChetApplyOutcome>("/api/v1/chet/restart", {
    method: "POST",
    body: JSON.stringify({
      generation,
      ...(discardCurrentWork ? { discard_current_work: true } : {}),
    }),
  });
}

/**
 * Stops Chet and keeps it stopped until it is started again; its history stays. A stop that
 * could not confirm the session ended answers `chet_stop_failed` and may be tried again.
 */
export async function stopChet(): Promise<ApiResponse<ChetStatus>> {
  return chetStatus(await apiJson<unknown>("/api/v1/chet/stop", { method: "POST" }));
}

/**
 * Registers one input. Only a first registration is delivered; the same ID again returns
 * `existing` and runs nothing. Any other outcome leaves the registration unknown.
 */
export async function submitChetInput(
  id: string,
  request: ChetTextRequest,
): Promise<ApiResponse<ChetRegistration>> {
  const response = await apiJson<unknown>("/api/v1/chet/inputs", {
    method: "POST",
    body: JSON.stringify({ id, request }),
  });
  if (!response.ok) return response;
  const registration = isObject(response.result) ? response.result.registration : undefined;
  return registration === "inserted" || registration === "existing"
    ? { ok: true, result: registration }
    : invalid("Chet registration response is malformed");
}

/**
 * Codes the Web host returns before it registers anything: invalid input, authorization,
 * read-only Web, the Voice start gate and a stopped Chet (the host says so only for an input it
 * knows it never registered). Every other failure, including other 400s such as an unknown
 * history write and a lost response, leaves the registration unknown.
 */
const REFUSED_BEFORE_REGISTRATION = new Set([
  "invalid_request",
  "invalid_args",
  "unauthorized",
  "auth_required",
  "admin_required",
  "permission_denied",
  "read_only",
  "codex_voice_recovery_pending",
  "codex_voice_restarting",
  "chet_stopped",
  "chet_restart_required",
]);

export function chetSubmissionRefused(code: string): boolean {
  return REFUSED_BEFORE_REGISTRATION.has(code);
}

/** The ID already names a different request; the original must be reviewed, not replaced. */
export const CHET_ID_CONFLICT = "chet_history_id_conflict";

/** Unattended mode: while on, Group messages to the user are also given to Chet to handle. */
export type ChetUnattended = { enabled: boolean; since: string | null };

function unattended(result: unknown): ApiResponse<ChetUnattended> {
  const value = isObject(result) ? result.unattended : undefined;
  if (!isObject(value) || typeof value.enabled !== "boolean") {
    return invalid("Unattended mode response is malformed");
  }
  return {
    ok: true,
    result: { enabled: value.enabled, since: isString(value.since) ? value.since : null },
  };
}

export async function fetchChetUnattended(
  signal?: AbortSignal,
): Promise<ApiResponse<ChetUnattended>> {
  const response = await apiJson<unknown>("/api/v1/chet/unattended", { signal });
  return response.ok ? unattended(response.result) : response;
}

export async function updateChetUnattended(enabled: boolean): Promise<ApiResponse<ChetUnattended>> {
  const response = await apiJson<unknown>("/api/v1/chet/unattended", {
    method: "PUT",
    body: JSON.stringify({ enabled }),
  });
  return response.ok ? unattended(response.result) : response;
}
