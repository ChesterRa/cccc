/** An error that tells the user to run a CCCC command, with the command it names. */
export type CommandError = {
  /** The command exactly as the error quotes it. */
  command: string;
  /** Which fix the command is, when CCCC can say more than "run this". */
  kind: "antigravity_acp_login" | "command";
};

/**
 * The CCCC command an error message asks the user to run, if it quotes one in backticks, as
 * daemon errors do: "... Complete separate ACP login with `cccc setup ... --login`. ...".
 * Only a `cccc` command counts; other quoted text, such as an ID or a path, is not something to
 * copy into a terminal.
 */
export function commandInError(message: string): CommandError | null {
  const quoted = /`(cccc(?:\s+[^`]+)?)`/.exec(String(message || ""));
  const command = quoted?.[1].replace(/\s+/g, " ").trim();
  if (!command || command === "cccc") return null;
  const acpLogin = /antigravity/i.test(message) && /--runtime-mode acp\b/.test(command);
  return {
    command,
    kind: acpLogin && /--login\b/.test(command) ? "antigravity_acp_login" : "command",
  };
}
