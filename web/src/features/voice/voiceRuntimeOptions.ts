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
  "omp",
  "qoder",
  "vibe",
] as const;

export const secretaryRuntimes = structuredVoiceRuntimes.filter(
  (runtime) => runtime !== "vibe" && runtime !== "omp",
);

export function voiceRuntimeUsesAcp(runtime?: string): boolean {
  return supportsAcpMode(runtime);
}

/** Chet or the Voice Secretary. */
export type StructuredVoiceRole = "chet" | "secretary";

/**
 * Chet runs Hermes Agent as a member's default mode does: managed through the Hermes Gateway, with
 * Hermes's native terminal on the same session. Both roles run every other runtime that has an ACP
 * mode in that mode.
 */
export function chetUsesHermesGateway(runtime: string): boolean {
  return runtime === "hermes";
}

/**
 * Chet accepts a Profile of a runtime with an ACP mode only in that mode, except Grok Build and
 * Hermes Agent: Chet runs those the same way whichever mode the Profile was saved in, and
 * Profiles saved before Grok had a mode choice use the default mode.
 */
export function voiceRoleAcceptsProfileMode(
  profile: Pick<ActorProfile, "runtime" | "runtime_mode">,
): boolean {
  const runtime = String(profile.runtime || "")
    .trim()
    .toLowerCase();
  return (
    !supportsAcpMode(runtime) ||
    profile.runtime_mode === "acp" ||
    runtime === "grok" ||
    chetUsesHermesGateway(runtime)
  );
}

export function structuredVoiceRuntimeLabel(runtime: string, role: StructuredVoiceRole): string {
  const label = RUNTIME_INFO[runtime]?.label || runtime;
  if (role === "chet" && chetUsesHermesGateway(runtime)) return label;
  return supportsAcpMode(runtime) ? `${label} (ACP)` : runtime === "pi" ? `${label} (RPC)` : label;
}
