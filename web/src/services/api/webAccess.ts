import type {
  MembershipState,
  RemoteAccessState,
  WebAccessSession,
  WebBranding,
} from "../../types";
import {
  apiForm,
  apiJson,
  clearPingReadRequest,
  clearWebAccessSessionReadRequest,
  RECENT_BOOTSTRAP_READ_TTL_MS,
  reuseRecentReadRequest,
  webAccessSessionRequestKey,
} from "./base";

export type WebLoginExchange = "signed_in" | "expired" | "origin_mismatch" | "failed";

type ExchangeAnswer = { ok?: unknown; error?: { code?: unknown } };

// The sign-in page can neither be left nor retried while a request is out: on a stalled
// network, give up and let the person choose Sign In again.
const EXCHANGE_TIMEOUT_MS = 10_000;

/**
 * Redeem a one-time sign-in code. It bypasses apiJson on purpose: no stored bearer goes
 * along, and the 401 of a used link must not sign out a page that is already open.
 */
export async function exchangeWebLogin(code: string): Promise<WebLoginExchange> {
  let resp: Response;
  try {
    resp = await fetch("/api/v1/web_access/exchange", {
      method: "POST",
      credentials: "same-origin",
      mode: "same-origin",
      cache: "no-store",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code }),
      // The same signal also ends a body that stops arriving.
      signal: AbortSignal.timeout(EXCHANGE_TIMEOUT_MS),
    });
  } catch {
    return "failed";
  }
  let data: ExchangeAnswer | null = null;
  try {
    data = (await resp.json()) as ExchangeAnswer | null;
  } catch {
    // A page from something in between, not CCCC's answer.
  }
  // Only CCCC's own answer says the cookie changed, not a proxy's page that happens to be 200.
  if (resp.status === 200 && data?.ok === true) return "signed_in";
  const errorCode = typeof data?.error?.code === "string" ? data.error.code : "";
  if (resp.status === 401 && errorCode === "web_login_grant_invalid") return "expired";
  if (resp.status === 403 && errorCode === "csrf_origin_invalid") return "origin_mismatch";
  return "failed";
}

export interface Observability {
  developer_mode?: boolean;
  terminal_transcript?: {
    enabled?: boolean;
    per_actor_bytes?: number;
    persist?: boolean;
    strip_ansi?: boolean;
  };
  terminal_ui?: { scrollback_lines?: number };
  runtime_visibility?: {
    peer_runtime?: "hidden" | "visible" | string;
    assistant_runtime?: "hidden" | "visible" | string;
  };
}

export interface AccessTokenEntry {
  token?: string;
  token_id?: string;
  token_preview?: string;
  user_id: string;
  is_admin: boolean;
  allowed_groups: string[];
  created_at: string;
}

export async function fetchObservability() {
  return apiJson<{ observability: Observability }>("/api/v1/observability");
}

export async function updateObservability(args: {
  developerMode: boolean;
  terminalTranscriptPerActorBytes?: number;
  terminalUiScrollbackLines?: number;
  peerRuntimeVisibility?: "hidden" | "visible";
  assistantRuntimeVisibility?: "hidden" | "visible";
}) {
  clearWebAccessSessionReadRequest();
  try {
    return await apiJson<{ observability: Observability }>("/api/v1/observability", {
      method: "PUT",
      body: JSON.stringify({
        by: "user",
        developer_mode: args.developerMode,
        terminal_transcript_per_actor_bytes: args.terminalTranscriptPerActorBytes,
        terminal_ui_scrollback_lines: args.terminalUiScrollbackLines,
        peer_runtime_visibility: args.peerRuntimeVisibility,
        assistant_runtime_visibility: args.assistantRuntimeVisibility,
      }),
    });
  } finally {
    clearWebAccessSessionReadRequest();
  }
}

export async function fetchRemoteAccessState() {
  return apiJson<{ remote_access: RemoteAccessState }>("/api/v1/remote_access");
}

/** Reads, once, the addresses a phone may open. Only on demand: the server may ask Tailscale or WSL. */
export async function fetchPhoneEntries(signal?: AbortSignal) {
  return apiJson<{ remote_access: RemoteAccessState }>("/api/v1/remote_access?phone_entries=1", {
    signal,
  });
}

export async function fetchMembership(signal?: AbortSignal) {
  return apiJson<{ membership: MembershipState }>("/api/v1/membership", { signal });
}

export async function startMembershipLogin() {
  return apiJson<{ membership: MembershipState }>("/api/v1/membership/login?by=user", {
    method: "POST",
  });
}

export async function pollMembershipLogin() {
  return apiJson<{ membership: MembershipState }>("/api/v1/membership/login/poll?by=user", {
    method: "POST",
  });
}

export async function logoutMembership() {
  return apiJson<{ membership: MembershipState }>("/api/v1/membership/logout?by=user", {
    method: "POST",
  });
}

export async function startMembershipReach() {
  return apiJson<{ membership: MembershipState }>("/api/v1/membership/reach/on?by=user", {
    method: "POST",
  });
}

export async function stopMembershipReach() {
  return apiJson<{ membership: MembershipState }>("/api/v1/membership/reach/off?by=user", {
    method: "POST",
  });
}

export async function createMembershipReachWebLogin() {
  return apiJson<{ web_url: string; expires_at_epoch: number }>(
    "/api/v1/membership/reach/web-login",
    { method: "POST" },
  );
}

export async function fetchWebAccessSession() {
  return reuseRecentReadRequest(webAccessSessionRequestKey(), RECENT_BOOTSTRAP_READ_TTL_MS, () =>
    apiJson<{ web_access_session: WebAccessSession }>("/api/v1/web_access/session", {
      signal: AbortSignal.timeout(10000),
    }),
  );
}

export async function fetchWebBranding() {
  return apiJson<{ branding: WebBranding }>("/api/v1/branding");
}

export async function updateWebBranding(args: {
  productName?: string;
  clearLogoIcon?: boolean;
  clearFavicon?: boolean;
}) {
  return apiJson<{ branding: WebBranding }>("/api/v1/branding", {
    method: "PUT",
    body: JSON.stringify({
      by: "user",
      product_name: args.productName,
      clear_logo_icon: Boolean(args.clearLogoIcon),
      clear_favicon: Boolean(args.clearFavicon),
    }),
  });
}

export async function uploadWebBrandingAsset(assetKind: "logo_icon" | "favicon", file: File) {
  const form = new FormData();
  form.append("by", "user");
  form.append("file", file);
  return apiForm<{ branding: WebBranding }>(`/api/v1/branding/assets/${assetKind}`, form);
}

export async function clearWebBrandingAsset(assetKind: "logo_icon" | "favicon") {
  return apiJson<{ branding: WebBranding }>(`/api/v1/branding/assets/${assetKind}?by=user`, {
    method: "DELETE",
  });
}

export async function logoutWebAccess() {
  clearWebAccessSessionReadRequest();
  try {
    return await apiJson<{ signed_out: boolean }>("/api/v1/web_access/logout", { method: "POST" });
  } finally {
    clearWebAccessSessionReadRequest();
  }
}

export async function updateRemoteAccessConfig(args: {
  provider?: "off" | "manual" | "tailscale";
  mode?: string;
  enabled?: boolean;
  requireAccessToken?: boolean;
  webHost?: string;
  webPort?: number;
  webPublicUrl?: string;
}) {
  clearPingReadRequest();
  clearWebAccessSessionReadRequest();
  try {
    return await apiJson<{ remote_access: RemoteAccessState }>("/api/v1/remote_access", {
      method: "PUT",
      body: JSON.stringify({
        by: "user",
        provider: args.provider,
        mode: args.mode,
        enabled: args.enabled,
        require_access_token: args.requireAccessToken,
        web_host: args.webHost,
        web_port: args.webPort,
        web_public_url: args.webPublicUrl,
      }),
    });
  } finally {
    clearPingReadRequest();
    clearWebAccessSessionReadRequest();
  }
}

export async function startRemoteAccess() {
  return apiJson<{ remote_access: RemoteAccessState }>("/api/v1/remote_access/start?by=user", {
    method: "POST",
  });
}

export async function stopRemoteAccess() {
  return apiJson<{ remote_access: RemoteAccessState }>("/api/v1/remote_access/stop?by=user", {
    method: "POST",
  });
}

export async function applyRemoteAccess() {
  clearPingReadRequest();
  clearWebAccessSessionReadRequest();
  try {
    return await apiJson<{
      accepted: boolean;
      remote_access: RemoteAccessState;
      target_local_url?: string | null;
      target_remote_url?: string | null;
    }>("/api/v1/remote_access/apply?by=user", { method: "POST" });
  } finally {
    clearPingReadRequest();
    clearWebAccessSessionReadRequest();
  }
}

export async function fetchAccessTokens() {
  return apiJson<{ access_tokens: AccessTokenEntry[] }>("/api/v1/access-tokens");
}

export async function createAccessToken(
  userId: string,
  isAdmin: boolean,
  allowedGroups: string[],
  customToken?: string,
  bootstrapToken?: string,
) {
  clearWebAccessSessionReadRequest();
  const body: Record<string, unknown> = {
    user_id: userId,
    is_admin: isAdmin,
    allowed_groups: allowedGroups,
  };
  if (customToken?.trim()) body.custom_token = customToken.trim();
  if (bootstrapToken?.trim()) body.bootstrap_token = bootstrapToken.trim();
  try {
    return await apiJson<{ access_token: AccessTokenEntry }>("/api/v1/access-tokens", {
      method: "POST",
      body: JSON.stringify(body),
    });
  } finally {
    clearWebAccessSessionReadRequest();
  }
}

export async function updateAccessToken(
  tokenId: string,
  updates: { allowed_groups?: string[]; is_admin?: boolean },
) {
  clearWebAccessSessionReadRequest();
  try {
    return await apiJson<{ access_token: AccessTokenEntry }>(
      `/api/v1/access-tokens/${encodeURIComponent(tokenId)}`,
      { method: "PATCH", body: JSON.stringify(updates) },
    );
  } finally {
    clearWebAccessSessionReadRequest();
  }
}

export async function revealAccessToken(tokenId: string) {
  return apiJson<{ token: string }>(`/api/v1/access-tokens/${encodeURIComponent(tokenId)}/reveal`);
}

export async function deleteAccessToken(tokenId: string) {
  clearWebAccessSessionReadRequest();
  try {
    return await apiJson<{
      deleted: boolean;
      access_tokens_remain?: boolean;
      deleted_current_session?: boolean;
    }>(`/api/v1/access-tokens/${encodeURIComponent(tokenId)}`, { method: "DELETE" });
  } finally {
    clearWebAccessSessionReadRequest();
  }
}
