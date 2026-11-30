import type { RuntimeMode } from "../types";

/** Qoder and Mistral Vibe use a mode-specific command line, and new members start in ACP mode. */
export function commandChangesWithMode(runtime: string): boolean {
  return runtime === "qoder" || runtime === "vibe";
}

export function initialRuntimeMode(runtime: string): RuntimeMode {
  return commandChangesWithMode(runtime) ? "acp" : "default";
}

/**
 * The daemon checks these two modes separately: Antigravity's ACP adapter is installed by
 * CCCC, and Mistral Vibe's ACP mode is its own program, vibe-acp. Every other ACP runtime
 * reports one result for both modes, so a second state would repeat the first.
 */
export function detectsModesSeparately(runtime: string): boolean {
  return runtime === "antigravity" || runtime === "vibe";
}

const SETUP_HINT_KEYS: Readonly<Record<string, string>> = {
  qoder: "qoderRuntimeHint",
  vibe: "vibeRuntimeHint",
};

export function runtimeSetupHintKey(runtime: string): string | undefined {
  return SETUP_HINT_KEYS[runtime];
}
