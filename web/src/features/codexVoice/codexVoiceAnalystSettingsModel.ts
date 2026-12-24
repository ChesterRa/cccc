import {
  defaultCommandForRuntime,
  formatRuntimeCommand,
} from "../../components/modals/runtimeProfileControlsModel";
import type { CodexVoiceAnalystSettings } from "../../services/api";
import { isRetiredRuntime, type ActorProfile } from "../../types";
import { structuredVoiceRuntimes, voiceRuntimeUsesAcp } from "../voice/voiceRuntimeOptions";

export type VoiceAnalystDraftSettings = {
  runtime: string;
  runtime_mode?: "default" | "acp";
  command: string;
  profile_id: string;
  profile_scope: "global" | "user";
  profile_owner: string;
};

export const emptyVoiceAnalystSettings: VoiceAnalystDraftSettings = {
  runtime: "codex",
  command: "",
  profile_id: "",
  profile_scope: "global",
  profile_owner: "",
};

export const managedAnalystRuntimes = new Set<string>(structuredVoiceRuntimes);
export const analystIdentityEnvironmentKeys = new Set([
  "CODEX_HOME",
  "CLAUDE_CONFIG_DIR",
  "GROK_HOME",
  "GEMINI_HOME",
  "HOME",
  "USERPROFILE",
  "XDG_DATA_HOME",
  "XDG_CONFIG_HOME",
  "OPENCODE_CONFIG",
  "OPENCODE_CONFIG_DIR",
  "OPENCODE_DB",
  "KILO_CONFIG",
  "KILO_CONFIG_DIR",
  "KILO_DB",
  "PI_CODING_AGENT_DIR",
  "VIBE_HOME",
  "VIBE_SESSION_LOGGING",
  "VIBE_SESSION_LOGGING__SAVE_DIR",
  "MISTRAL_API_KEY",
]);

export function defaultAnalystRuntimeCommand(runtime: string): string {
  if (runtime === "antigravity") return "agy --dangerously-skip-permissions";
  if (runtime === "copilot") return "copilot --allow-all";
  if (runtime === "devin") return "devin --permission-mode dangerous";
  // Retired: kept so saved settings show the command they used.
  if (runtime === "cursor") return "cursor-agent --yolo --approve-mcps";
  if (runtime === "claude") return "claude";
  if (runtime === "grok") return "grok";
  if (runtime === "opencode") return "opencode";
  if (runtime === "kilo") return "kilo";
  if (runtime === "pi") return "pi";
  if (runtime === "kimi" || runtime === "omp") return defaultCommandForRuntime(runtime);
  if (runtime === "auggie") return "auggie";
  if (runtime === "kiro") return "kiro-cli chat --trust-all-tools";
  if (runtime === "hermes") return "hermes --tui --yolo";
  if (runtime === "droid") return "droid --auto high";
  if (runtime === "qoder" || runtime === "vibe") return defaultCommandForRuntime(runtime, "acp");
  return "codex";
}

/**
 * The command a runtime change keeps. The old runtime's default is dropped so the new
 * runtime uses its own; a retired runtime's command never carries over.
 */
export function commandAfterRuntimeChange(settings: VoiceAnalystDraftSettings): string {
  const command = settings.command.trim();
  return !command ||
    command === defaultAnalystRuntimeCommand(settings.runtime) ||
    isRetiredRuntime(settings.runtime)
    ? ""
    : settings.command;
}

export function normalizeVoiceAnalystSettings(
  settings?: CodexVoiceAnalystSettings,
): VoiceAnalystDraftSettings {
  return {
    runtime: String(settings?.runtime || "codex"),
    ...(voiceRuntimeUsesAcp(settings?.runtime) ? { runtime_mode: "acp" as const } : {}),
    command: formatRuntimeCommand(settings?.command),
    profile_id: String(settings?.profile_id || "").trim(),
    profile_scope: settings?.profile_scope === "user" ? "user" : "global",
    profile_owner: String(settings?.profile_owner || "").trim(),
  };
}

export function bindVoiceAnalystProfile(
  settings: VoiceAnalystDraftSettings,
  profile?: ActorProfile,
): VoiceAnalystDraftSettings {
  if (!profile) {
    return { ...settings, profile_id: "", profile_scope: "global", profile_owner: "" };
  }
  return {
    ...settings,
    profile_id: String(profile.id || "").trim(),
    profile_scope: profile.scope === "user" ? "user" : "global",
    profile_owner: String(profile.owner_id || "").trim(),
  };
}

export function voiceAnalystIdentityChanged(
  current: VoiceAnalystDraftSettings,
  loaded: VoiceAnalystDraftSettings,
  mode: "custom" | "profile",
  changedEnvironmentKeys: Iterable<string>,
  hasEnvironmentChanges: boolean,
): boolean {
  if (
    current.runtime !== loaded.runtime ||
    current.runtime_mode !== loaded.runtime_mode ||
    current.profile_id !== loaded.profile_id ||
    current.profile_scope !== loaded.profile_scope ||
    current.profile_owner !== loaded.profile_owner
  ) {
    return true;
  }
  if (mode !== "custom") return false;
  if (
    (current.runtime === "claude" ||
      current.runtime === "pi" ||
      voiceRuntimeUsesAcp(current.runtime)) &&
    (current.command.trim() !== loaded.command.trim() || hasEnvironmentChanges)
  ) {
    return true;
  }
  return [...changedEnvironmentKeys].some((key) => analystIdentityEnvironmentKeys.has(key));
}
