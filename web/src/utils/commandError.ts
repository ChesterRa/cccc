/** Signs Antigravity's ACP mode in; run in a terminal on the computer that runs CCCC. */
export const ANTIGRAVITY_ACP_LOGIN = "cccc setup --runtime antigravity --runtime-mode acp --login";

/** An error CCCC knows the fix for, and the command that fixes it. */
export type CommandError = {
  /** The command as CCCC knows it, not as the message happens to word it. */
  command: string;
  kind: "antigravity_acp_login";
};

/**
 * How formatDaemonError leads the daemon's error when Antigravity ACP refuses a session for a
 * missing login (crates/cccc-daemon/src/ops/codex_voice_analyst.rs). The code decides, not the
 * guidance's words: another error can quote them, as a failed rollback does after its original.
 */
const ANTIGRAVITY_ACP_LOGIN_REQUIRED = "antigravity_login_required: ";

/**
 * The fix for an error CCCC recognises by its leading daemon error code. Other errors get no
 * command to copy: an error can give several commands to run in order, and one picked out
 * alone loses that order; an error's text may also not be CCCC's own.
 */
export function commandInError(message: string): CommandError | null {
  const text = String(message || "");
  if (text.startsWith(ANTIGRAVITY_ACP_LOGIN_REQUIRED)) {
    return { command: ANTIGRAVITY_ACP_LOGIN, kind: "antigravity_acp_login" };
  }
  return null;
}
