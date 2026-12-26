import type { DirItem, DirSuggestion, RuntimeInfo } from "../../types";
import {
  apiJson,
  asRecord,
  NO_ANSWER_CODES,
  pingRequestKey,
  RECENT_BOOTSTRAP_READ_TTL_MS,
  reuseRecentReadRequest,
  type ApiResponse,
} from "./base";

export async function fetchPing(options?: { includeHome?: boolean }) {
  const includeHome = Boolean(options?.includeHome);
  // The Web reads this query as a strict boolean: "1" is rejected with 400.
  const suffix = includeHome ? "?include_home=true" : "";
  return reuseRecentReadRequest(pingRequestKey(includeHome), RECENT_BOOTSTRAP_READ_TTL_MS, () =>
    apiJson<{
      home?: string;
      daemon: unknown;
      version: string;
      build?: { source_id?: string };
      web?: {
        mode?: string;
        read_only?: boolean;
        assets_id?: string | null;
        entry_script?: string | null;
      };
    }>(`/api/v1/ping${suffix}`),
  );
}

/** Whether CCCC answers right now. A reply of its own counts, an error included. */
export async function ccccAnswers(timeoutMs: number): Promise<boolean> {
  const response = await apiJson<unknown>("/api/v1/ping", {
    signal: AbortSignal.timeout(timeoutMs),
  });
  return response.ok || !NO_ANSWER_CODES.has(response.error.code);
}

export async function fetchRuntimes() {
  const response = await apiJson<unknown>("/api/v1/runtimes");
  if (!response.ok) return response;
  const result = asRecord(response.result);
  if (
    !Array.isArray(result?.runtimes) ||
    !result.runtimes.every(isRuntimeInfo) ||
    !Array.isArray(result.available) ||
    !result.available.every((name) => typeof name === "string")
  ) {
    return invalidResponse<{ runtimes: RuntimeInfo[]; available: string[] }>(
      "Invalid Runtime detection response",
    );
  }
  return { ok: true as const, result: { runtimes: result.runtimes, available: result.available } };
}

function isRuntimeInfo(value: unknown): value is RuntimeInfo {
  const info = asRecord(value);
  if (
    !info ||
    typeof info.name !== "string" ||
    typeof info.display_name !== "string" ||
    typeof info.available !== "boolean"
  )
    return false;
  if (info.mode_availability === undefined) return true;
  const modes = asRecord(info.mode_availability);
  return (
    !!modes &&
    Object.entries(modes).every(
      ([mode, available]) => ["default", "acp"].includes(mode) && typeof available === "boolean",
    )
  );
}

export async function fetchDirSuggestions() {
  const response = await apiJson<unknown>("/api/v1/fs/recent");
  if (!response.ok) return response;
  const result = asRecord(response.result);
  if (!Array.isArray(result?.suggestions)) {
    return invalidResponse<{ suggestions: DirSuggestion[] }>("Invalid filesystem recent response");
  }
  const suggestions = result.suggestions.filter(isDirSuggestion);
  if (suggestions.length !== result.suggestions.length) {
    return invalidResponse<{ suggestions: DirSuggestion[] }>("Invalid filesystem recent response");
  }
  return { ok: true as const, result: { suggestions } };
}

type DirectoryContents = {
  path: string;
  parent: string | null;
  items: DirItem[];
  readable?: boolean;
};

export async function fetchDirContents(path: string): Promise<ApiResponse<DirectoryContents>> {
  const response = await apiJson<unknown>(`/api/v1/fs/list?path=${encodeURIComponent(path)}`);
  if (!response.ok) return response;
  const result = asRecord(response.result);
  if (
    !result ||
    typeof result.path !== "string" ||
    !(result.parent === null || typeof result.parent === "string") ||
    !Array.isArray(result.items) ||
    !result.items.every(isDirItem) ||
    (result.readable !== undefined && typeof result.readable !== "boolean")
  ) {
    return invalidResponse<DirectoryContents>("Invalid filesystem list response");
  }
  return {
    ok: true as const,
    result: {
      path: result.path,
      parent: result.parent,
      items: result.items,
      ...(typeof result.readable === "boolean" ? { readable: result.readable } : {}),
    },
  };
}

export async function createDirectory(parent: string, name: string) {
  const response = await apiJson<unknown>("/api/v1/fs/directory", {
    method: "POST",
    body: JSON.stringify({ parent, name }),
  });
  if (!response.ok) return response;
  const result = asRecord(response.result);
  if (!result || typeof result.path !== "string" || !result.path.trim()) {
    return invalidResponse<{ path: string }>("Invalid filesystem create response");
  }
  return { ok: true as const, result: { path: result.path } };
}

export async function resolveScopeRoot(path: string) {
  return apiJson<{ path: string; scope_root: string; scope_key: string; git_remote: string }>(
    `/api/v1/fs/scope_root?path=${encodeURIComponent(path)}`,
  );
}

function invalidResponse<T>(message: string): ApiResponse<T> {
  return { ok: false, error: { code: "invalid_response", message } };
}

function isDirItem(value: unknown): value is DirItem {
  const item = asRecord(value);
  return (
    !!item &&
    typeof item.name === "string" &&
    typeof item.path === "string" &&
    typeof item.is_dir === "boolean"
  );
}

function isDirSuggestion(value: unknown): value is DirSuggestion {
  const item = asRecord(value);
  return (
    !!item &&
    typeof item.name === "string" &&
    typeof item.path === "string" &&
    typeof item.icon === "string"
  );
}
