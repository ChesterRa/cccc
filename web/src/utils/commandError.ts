/** Signs Antigravity's ACP mode in; run in a terminal on the computer that runs CCCC. */
export const ANTIGRAVITY_ACP_LOGIN = "cccc setup --runtime antigravity --runtime-mode acp --login";

/**
 * The daemon codes whose fix is one sign-in command, with the account that command signs in to
 * (crates/cccc-daemon/src/ops/codex_voice_analyst.rs). formatDaemonError leaves these codes
 * unmapped (utils/daemonErrorText.ts), so the error keeps leading with `code: `. The code
 * decides, not the guidance's words: another error can quote them, as a failed rollback does
 * after its original.
 */
const LOGIN_COMMANDS = {
  antigravity_login_required: { runtime: "Antigravity", command: ANTIGRAVITY_ACP_LOGIN },
  copilot_login_required: { runtime: "GitHub Copilot", command: "copilot login" },
  kimi_login_required: { runtime: "Kimi Code", command: "kimi login" },
  kiro_login_required: { runtime: "Kiro", command: "kiro-cli login" },
  grok_login_required: { runtime: "Grok", command: "grok login" },
  auggie_login_required: { runtime: "Auggie", command: "auggie auth login" },
} as const;

export type LoginCommandCode = keyof typeof LOGIN_COMMANDS;

/** An error CCCC knows the fix for, and the command that fixes it. */
export type CommandError = {
  /** The command as CCCC knows it, not as the message happens to word it. */
  command: string;
  /** The account the command signs in to, by its product name. */
  runtime: string;
  /** The daemon error code the message leads with. */
  kind: LoginCommandCode;
};

/**
 * The fix for an error CCCC recognises by its leading daemon error code. Other errors get no
 * command to copy: an error can give several commands to run in order, and one picked out
 * alone loses that order; an error's text may also not be CCCC's own.
 */
export function commandInError(message: string): CommandError | null {
  const text = String(message || "");
  for (const kind of Object.keys(LOGIN_COMMANDS) as LoginCommandCode[]) {
    if (text.startsWith(`${kind}: `)) return { ...LOGIN_COMMANDS[kind], kind };
  }
  return null;
}
