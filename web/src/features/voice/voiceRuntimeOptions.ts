import { RUNTIME_INFO, supportsAcpMode, type ActorProfile } from "../../types";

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

/**
 * Chet and the Voice Secretary run a runtime that has an ACP mode in that mode only. A Grok
 * Build Profile runs the same command in either mode, and Profiles saved before Grok had a
 * mode choice use the default mode, so a Grok Profile in either mode is accepted.
 */
export function voiceRoleAcceptsProfileMode(
  profile: Pick<ActorProfile, "runtime" | "runtime_mode">,
): boolean {
  const runtime = String(profile.runtime || "")
    .trim()
    .toLowerCase();
  return !supportsAcpMode(runtime) || profile.runtime_mode === "acp" || runtime === "grok";
}

export function structuredVoiceRuntimeLabel(runtime: string): string {
  const label = RUNTIME_INFO[runtime]?.label || runtime;
  return supportsAcpMode(runtime) ? `${label} (ACP)` : runtime === "pi" ? `${label} (RPC)` : label;
}
