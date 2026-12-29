type Translate = (key: string, options?: Record<string, unknown>) => string;

/** The daemon's error code when a start command names a limit CCCC cannot keep. */
export const COMMAND_LIMIT_CODE = "command_limit_unsupported";

/** The options that limit a member in a way CCCC keeps. */
function instead(t: Translate, runtime: "codex" | "claude"): string {
  return runtime === "claude"
    ? "--disallowedTools Bash,Edit,Write,NotebookEdit"
    : t("common:commandLimit.codexInstead");
}

function limitText(t: Translate, reason: unknown, option: string): string | null {
  switch (reason) {
    case "codex_approval":
      return t("common:commandLimit.option", {
        runtime: "Codex",
        own: "approval_policy=never",
        option,
        instead: instead(t, "codex"),
      });
    case "claude_mode":
      return t("common:commandLimit.option", {
        runtime: "Claude Code",
        own: "--dangerously-skip-permissions",
        option,
        instead: instead(t, "claude"),
      });
    case "codex_sandbox":
      return t("common:commandLimit.sandbox");
    case "codex_unconfirmed":
      return t("common:commandLimit.unconfirmed", { mode: option });
    default:
      return null;
  }
}

/** Which limit CCCC cannot keep and what to write instead, or null for another error. */
export function commandLimitErrorText(t: Translate, error: unknown): string | null {
  if (!error || typeof error !== "object") return null;
  const { code, details } = error as { code?: unknown; details?: unknown };
  if (code !== COMMAND_LIMIT_CODE || !details || typeof details !== "object") return null;
  const limit = details as Record<string, unknown>;
  const text = limitText(t, limit.reason, String(limit.option ?? ""));
  if (!text) return null;
  // A Group start names the member whose command to correct.
  const named = limit.actor_id ? `${String(limit.actor_id)}: ${text}` : text;
  // A refused restart leaves the member running as it was.
  if (limit.still_running !== true) return named;
  return `${named}${/[。！？]$/.test(named) ? "" : " "}${t("common:commandLimit.stillRunning")}`;
}

// Options and `-c` keys, not any word that contains one: a model may be named sandbox-1.
const CODEX_SANDBOX = /\s(-s|--sandbox)(?=[\s=]|$)|[\s"'=]sandbox_mode\s*=/;
const CODEX_APPROVAL = /\s(-a|--ask-for-approval)(?=[\s=]|$)|[\s"'=]approval_policy\s*[.=]/;
const CODEX_PERMISSIONS = /[\s"'=]default_permissions\s*=/;
const SKIPS_APPROVALS = {
  claude: /\s--dangerously-skip-permissions(?=\s|$)/,
  codex: /\s--(yolo|dangerously-bypass-approvals-and-sandbox)(?=\s|$)/,
};

/** Whether a Codex command sets a sandbox or approvals of its own. */
export function setsCodexLimits(command: string | readonly string[]): boolean {
  const written = typeof command === "string" ? command : command.join(" ");
  return [CODEX_SANDBOX, CODEX_APPROVAL, CODEX_PERMISSIONS].some((limit) => limit.test(written));
}

/** What CCCC does with a member's command that neither skips approvals nor names a limit. */
export function skippedApprovalsNote(
  t: Translate,
  runtime: string,
  command: string,
): string | null {
  if (!command.trim() || (runtime !== "claude" && runtime !== "codex")) return null;
  if (SKIPS_APPROVALS[runtime].test(command)) return null;
  if (runtime === "codex" && CODEX_SANDBOX.test(command)) return null;
  return t("common:commandLimit.note", { instead: instead(t, runtime) });
}
