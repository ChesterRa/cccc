/** Signs Antigravity's ACP mode in; run in a terminal on the computer that runs CCCC. */
export const ANTIGRAVITY_ACP_LOGIN = "cccc setup --runtime antigravity --runtime-mode acp --login";

/** An error CCCC knows the fix for, and the command that fixes it. */
export type CommandError = {
  /** The command as CCCC knows it, not as the message happens to word it. */
  command: string;
  kind: "antigravity_acp_login";
};

/**
 * The daemon's words when an Antigravity ACP session does not open, for any reason, worded in
 * crates/cccc-daemon/src/ops/codex_voice_analyst/antigravity.rs.
 */
const ANTIGRAVITY_ACP_SESSION_FAILED =
  "Antigravity ACP session initialization failed. " +
  `Complete separate ACP login with \`${ANTIGRAVITY_ACP_LOGIN}\`.`;

/**
 * The fix for an error CCCC recognises by the daemon's own words for it. Other errors get no
 * command to copy: an error can give several commands to run in order, and one picked out
 * alone loses that order; an error's text may also not be CCCC's own.
 */
export function commandInError(message: string): CommandError | null {
  const text = String(message || "");
  if (text.includes(ANTIGRAVITY_ACP_SESSION_FAILED)) {
    return { command: ANTIGRAVITY_ACP_LOGIN, kind: "antigravity_acp_login" };
  }
  return null;
}
