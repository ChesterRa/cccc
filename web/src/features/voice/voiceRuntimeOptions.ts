import { RUNTIME_INFO, supportsAcpMode } from "../../types";
import { runtimePreviewKeys } from "../../utils/runtimePreview";

// Chet and Runtime Profiles share the managed runtime catalog.
export const structuredVoiceRuntimes = [
  "codex",
  "claude",
  "grok",
  "opencode",
  "kilo",
  "pi",
  "antigravity",
  "copilot",
  "devin",
  "cursor",
  "kimi",
  "auggie",
  "kiro",
  "hermes",
  "droid",
  "qoder",
  "vibe",
] as const;

export const secretaryRuntimes = structuredVoiceRuntimes.filter((runtime) => runtime !== "vibe");

export function voiceRuntimeUsesAcp(runtime?: string): boolean {
  return supportsAcpMode(runtime);
}

export function structuredVoiceRuntimeLabel(runtime: string, t: (key: string) => string): string {
  const preview = runtimePreviewKeys(runtime);
  const label = preview ? t(preview.label) : RUNTIME_INFO[runtime]?.label || runtime;
  return supportsAcpMode(runtime) ? `${label} (ACP)` : runtime === "pi" ? `${label} (RPC)` : label;
}
