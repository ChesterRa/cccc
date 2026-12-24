import { RUNTIME_INFO, supportsAcpMode, type ActorProfile, type RuntimeMode } from "../../types";
import { commandChangesWithMode } from "../../utils/runtimeModes";
import {
  chetUsesHermesGateway,
  type StructuredVoiceRole,
} from "../../features/voice/voiceRuntimeOptions";

export const RUNTIME_DEFAULT_COMMANDS: Record<string, string> = {
  amp: "amp",
  auggie: "auggie",
  claude: "claude --dangerously-skip-permissions",
  cline: "cline --tui --auto-approve true",
  codex:
    "codex -c shell_environment_policy.inherit=all --dangerously-bypass-approvals-and-sandbox --search",
  deepseek: "dsh --profile acp",
  copilot: "copilot --allow-all",
  // Retired: kept so a saved member shows the command it used.
  cursor: "cursor-agent --yolo --approve-mcps",
  devin: "devin --permission-mode dangerous",
  kiro: "kiro-cli chat --trust-all-tools",
  kilo: "kilo",
  antigravity: "agy --dangerously-skip-permissions",
  droid: "droid --auto high",
  grok: "grok --always-approve",
  hermes: "hermes --tui --yolo",
  kimi: "kimi --auto",
  omp: "omp --yolo",
  opencode: "opencode --auto",
  pi: "pi",
  qoder: "qoder --permission-mode bypass_permissions",
  vibe: "vibe --auto-approve",
  web_model: "",
  chatgpt_dots: "",
  grok_web_model: "",
  custom: "",
};

export function defaultCommandForRuntime(runtime: string, mode: RuntimeMode = "default"): string {
  const key = String(runtime || "").trim();
  if (mode === "acp") {
    if (key === "qoder") return "qoder --acp";
    if (key === "vibe") return "vibe-acp";
  }
  return String(RUNTIME_DEFAULT_COMMANDS[key] || key || "").trim();
}

export function runtimeCommandHint(
  runtime: string,
  mode: RuntimeMode,
  detectedCommand?: string,
): string {
  return commandChangesWithMode(runtime)
    ? defaultCommandForRuntime(runtime, mode)
    : detectedCommand || "";
}

export function commandOverrideForRuntime(runtime: string, mode: RuntimeMode, command: string) {
  const value = command.trim();
  return commandChangesWithMode(runtime) && value === defaultCommandForRuntime(runtime, mode)
    ? ""
    : value;
}

export function supportsRuntimeDefaultCommand(runtime: string): boolean {
  return String(runtime || "").trim() !== "custom";
}

export function runtimeProfileRuntimeLabel(
  profile: Pick<ActorProfile, "runtime" | "runtime_mode">,
  // Chet and the Voice Secretary run a Profile with an ACP mode in that mode, except a Hermes
  // Profile, which Chet runs in its terminal as it runs Codex or Claude Code.
  structuredRole?: StructuredVoiceRole,
): string {
  const runtime = String(profile.runtime || "")
    .trim()
    .toLowerCase();
  const label = RUNTIME_INFO[runtime]?.label || String(profile.runtime || "").trim();
  const mode =
    runtime === "pi"
      ? "RPC"
      : runtime === "deepseek"
        ? "ACP"
        : structuredRole === "chet" && chetUsesHermesGateway(runtime)
          ? ""
          : supportsAcpMode(runtime)
            ? structuredRole || profile.runtime_mode === "acp"
              ? "ACP"
              : "TUI"
            : "";
  return mode ? `${label} · ${mode}` : label;
}

export function runtimeProfileScopeLabel(
  profile: Pick<ActorProfile, "scope" | "owner_id">,
  t: (key: string, options?: Record<string, unknown>) => string,
): string {
  if (String(profile.scope || "global").trim() === "user") {
    return t("profileScopeOwnedBy", { owner: String(profile.owner_id || "").trim() || "?" });
  }
  return t("profileScopeGlobal");
}

export function formatRuntimeCommand(command: unknown): string {
  if (typeof command === "string") return command.trim();
  if (!Array.isArray(command)) return "";
  return command
    .filter((value): value is string => typeof value === "string")
    .map(shellQuote)
    .join(" ");
}

function shellQuote(value: string): string {
  if (/^[A-Za-z0-9_./:=+,-]+$/.test(value)) return value;
  return `'${value.replace(/'/g, `'\\''`)}'`;
}
