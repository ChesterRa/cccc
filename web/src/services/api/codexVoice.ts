import { apiJson, withAuthToken } from "./base";

export type VoiceNotificationScope = "off" | "to_user" | "all_chat";
export type VoicePreferences = {
  revision: number;
  groups: Record<string, VoiceNotificationScope>;
  suppress_viewed: boolean;
  verbosity: "concise" | "standard" | "detailed";
  style: "natural" | "direct" | "patient";
};
export type VoiceMessageRef = { group_id: string; event_id: string };
export type VoiceNotification = {
  sequence: number;
  source: VoiceMessageRef;
  kind: "request_reply" | "background";
  by: string;
  handoff: { analyst_generation: string; accepted: boolean } | null;
  processed: boolean;
  attempted: boolean;
  output_status: "processing" | "ready" | "unconfirmed" | "submitted" | "suppressed";
  suppression_reason: "viewed" | "policy" | "source_unavailable" | null;
};
export type VoiceNotificationSnapshot = {
  messages: VoiceNotification[];
  pending_count: number;
  unconfirmed_count: number;
  suppressed_count: number;
};
export const fetchVoicePreferences = () =>
  apiJson<{ preferences: VoicePreferences }>("/api/v1/codex_voice/preferences");
export const saveVoicePreferences = (preferences: VoicePreferences) =>
  apiJson<{ preferences: VoicePreferences }>("/api/v1/codex_voice/preferences", {
    method: "PUT",
    body: JSON.stringify({ preferences }),
  });
export const fetchVoiceNotifications = () =>
  apiJson<VoiceNotificationSnapshot>("/api/v1/codex_voice/notifications");
export const markVoiceMessagesViewed = (messages: VoiceMessageRef[]) =>
  apiJson<{ observed: number }>("/api/v1/codex_voice/messages/viewed", {
    method: "POST",
    body: JSON.stringify({ messages }),
  });

export type VoiceCallMode = "assistant" | "persona";
export type VoiceProvider = "codex" | "grok";
/** Quoted recent speech from one call, attached only to explicit delegations. */
export type VoiceHandoffContext = {
  messages: { role: "user" | "assistant"; text: string; incomplete: boolean }[];
  truncated: boolean;
};
export type VoiceProviderInfo = {
  id: VoiceProvider;
  voices: string[];
  default_voice: string;
  credentials_available: boolean;
  native_runtime_available: boolean;
};
export type GrokVoiceConnection = {
  transport: "websocket_pcm";
  url: string;
  client_secret: string;
  expires_at: number;
  session: Record<string, unknown>;
};
export type VoiceApplicationContext = { id: string; instructions: string; mode?: VoiceCallMode };

export type CodexVoiceCallInfo = {
  provider?: VoiceProvider;
  generation: string;
  analyst_generation: string | null;
  mode: VoiceCallMode;
  voice: string;
  connected: boolean;
};

export type CodexVoiceAnalystInfo = {
  generation: string;
  tui_ready: boolean;
  structured?: boolean;
  queued_inputs?: number;
  permissions?: AcpPermission[];
  progress?: string;
  last_error?: string;
  manual_task_id?: string | null;
  manual_tasks?: VoiceManualInvestigation[];
  phase: "waiting" | "ready" | "working" | "needs_attention";
  last_result: string;
  warning: string;
};

export type VoiceManualInvestigation = {
  id: string;
  text: string;
  call_generation: string | null;
  status: string;
  result: string;
  error: string;
};

export type CodexVoiceActiveResult = {
  providers?: VoiceProviderInfo[];
  call: CodexVoiceCallInfo | null;
  analyst: CodexVoiceAnalystInfo | null;
  voices: string[];
  default_voice: string;
  readiness: CodexVoiceReadiness;
};

export type CodexVoiceReadiness = {
  realtime_provider?: VoiceProvider;
  realtime_runtime_available?: boolean;
  supported_modes: VoiceCallMode[];
  analyst_runtime: string;
  analyst_runtime_available: boolean;
  analyst_runtime_setup_required?: boolean;
  /** Chet's saved Runtime or Profile uses a retired runtime and will not start. */
  runtime_retired?: true;
  realtime_credentials_available: boolean;
};

export type CodexVoiceStartResult = {
  provider_connection?: GrokVoiceConnection | null;
  call: CodexVoiceCallInfo;
  analyst: CodexVoiceAnalystInfo | null;
  answer_sdp: string;
  experimental: boolean;
};

export type CodexVoiceAnalystSettings = {
  runtime?: string;
  runtime_mode?: "default" | "acp";
  command?: string[];
  profile_id?: string;
  profile_scope?: "global" | "user";
  profile_owner?: string;
};

export type CodexVoiceAnalystSettingsResult = {
  settings: CodexVoiceAnalystSettings;
  environment_keys: string[];
};

export async function fetchActiveCodexVoiceCall() {
  return apiJson<CodexVoiceActiveResult>("/api/v1/codex_voice/calls/active");
}

export async function startCodexVoiceCall(args: {
  provider?: VoiceProvider;
  clientSessionId: string;
  offerSdp?: string;
  voice: string;
  applicationContext?: VoiceApplicationContext;
  signal?: AbortSignal;
}) {
  return apiJson<CodexVoiceStartResult>("/api/v1/codex_voice/calls", {
    method: "POST",
    signal: args.signal,
    body: JSON.stringify({
      client_session_id: args.clientSessionId,
      ...(args.provider ? { provider: args.provider } : {}),
      offer_sdp: args.offerSdp,
      voice: args.voice,
      ...(args.applicationContext ? { application_context: args.applicationContext } : {}),
    }),
  });
}

export async function stopCodexVoiceCall(generation: string) {
  return apiJson<{ stopped: boolean }>(
    `/api/v1/codex_voice/calls/${encodeURIComponent(generation)}`,
    { method: "DELETE" },
  );
}

export async function prepareCodexVoiceNotificationOutput(
  generation: string,
  resultId: string,
  signal?: AbortSignal,
) {
  return apiJson<{ message: unknown | null }>(
    `/api/v1/codex_voice/calls/${encodeURIComponent(generation)}/notification-output`,
    { method: "POST", body: JSON.stringify({ result_id: resultId }), signal },
  );
}

export async function resetCodexVoiceAnalyst(generation: string) {
  return apiJson<{ analyst: CodexVoiceAnalystInfo }>(
    `/api/v1/codex_voice/analysts/${encodeURIComponent(generation)}/reset`,
    { method: "POST" },
  );
}

export async function cancelCodexVoiceAnalyst(generation: string) {
  return apiJson<{ cancelled: boolean }>(
    `/api/v1/codex_voice/analysts/${encodeURIComponent(generation)}/cancel`,
    { method: "POST" },
  );
}

export function getCodexVoiceWebSocketUrl(generation: string): string {
  const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
  return withAuthToken(
    `${protocol}//${window.location.host}/api/v1/codex_voice/calls/${encodeURIComponent(generation)}/events`,
  );
}

export function getCodexVoiceTerminalWebSocketUrl(generation: string, query: string): string {
  const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
  const base = `${protocol}//${window.location.host}/api/v1/codex_voice/analysts/${encodeURIComponent(generation)}/terminal`;
  return `${base}${query ? `?${query}` : ""}`;
}

export async function fetchCodexVoiceAnalystSettings() {
  return apiJson<CodexVoiceAnalystSettingsResult>("/api/v1/codex_voice/analyst-settings");
}

export async function updateCodexVoiceAnalystSettings(args: {
  settings: {
    runtime: string;
    runtime_mode?: "default" | "acp";
    command: string;
    profile_id: string;
    profile_scope: "global" | "user";
    profile_owner: string;
  };
  environmentSet: Record<string, string>;
  environmentUnset: string[];
  environmentClear: boolean;
  discardCurrentWork: boolean;
}) {
  return apiJson<{
    analyst: CodexVoiceAnalystInfo | null;
    restarted: boolean;
    started_new_session: boolean;
    discarded_work: boolean;
  }>("/api/v1/codex_voice/analyst-settings", {
    method: "PUT",
    body: JSON.stringify({
      settings: args.settings,
      environment_set: args.environmentSet,
      environment_unset: args.environmentUnset,
      environment_clear: args.environmentClear,
      discard_current_work: args.discardCurrentWork,
    }),
  });
}

export type AcpQuestion = {
  id: string;
  prompt: string;
  options: { id: string; label: string }[];
  allowMultiple?: boolean;
};
export type AcpInteractionResponse =
  | {
      outcome:
        | { outcome: "answered"; answers: { questionId: string; selectedOptionIds: string[] }[] }
        | { outcome: "accepted" | "rejected" | "skipped" | "cancelled" };
    }
  | { value: string }
  | { cancelled: true };
export type AcpPermission = {
  // Opaque token for this pending interaction; not the provider's RPC id.
  request_id: string;
  title: string;
  kind: string;
  details?: unknown;
  questions?: AcpQuestion[];
  plan?: string;
  overview?: string;
  message?: string;
  options?: string[];
  placeholder?: string;
  prefill?: string;
};
export function controlCodexVoiceAnalyst(
  generation: string,
  command:
    | { action: "input"; input_id: string; text: string; call_generation?: string | null }
    | { action: "permission"; request_id: string; allow: boolean }
    | { action: "interaction"; request_id: string; response: AcpInteractionResponse },
) {
  return apiJson<{ accepted?: boolean; analyst?: CodexVoiceAnalystInfo | null }>(
    `/api/v1/codex_voice/analysts/${encodeURIComponent(generation)}/control`,
    { method: "POST", body: JSON.stringify(command) },
  );
}
