// Which code blocks in a reply can be brought to the Group terminal.

/** Languages replies tag shell commands with; an untagged block counts too. */
const SHELL_LANGUAGES = new Set([
  "",
  "bash",
  "sh",
  "shell",
  "zsh",
  "fish",
  "powershell",
  "pwsh",
  "ps1",
  "cmd",
  "bat",
]);

/** Longer text is not a command a user checks by eye before pressing Enter. */
const MAX_COMMAND_LENGTH = 4096;

/**
 * The command a fenced block holds when it is one printable line in a shell
 * language. The user reads it and presses Enter, so a control character (CR,
 * Tab and escape sequences included) refuses the block instead of being
 * removed from it.
 */
export function bringableCommand(language: string, content: string): string | null {
  if (!SHELL_LANGUAGES.has(language.trim().toLowerCase())) return null;
  const command = content.replace(/\r?\n$/, "");
  if (!command.trim() || command.length > MAX_COMMAND_LENGTH) return null;
  // eslint-disable-next-line no-control-regex
  return /[\u0000-\u001f\u007f-\u009f]/.test(command) ? null : command;
}
