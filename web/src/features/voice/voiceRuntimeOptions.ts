import { RUNTIME_INFO, supportsAcpMode } from "../../types";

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

export function structuredVoiceRuntimeLabel(runtime: string): string {
  const label = RUNTIME_INFO[runtime]?.label || runtime;
  return supportsAcpMode(runtime) ? `${label} (ACP)` : runtime === "pi" ? `${label} (RPC)` : label;
}
