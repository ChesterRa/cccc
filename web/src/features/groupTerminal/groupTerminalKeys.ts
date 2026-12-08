// Keys a phone keyboard lacks, sent as a desktop keyboard would send them.

export type TerminalKey = "escape" | "tab" | "up" | "down" | "left" | "right";

const CURSOR_FINAL: Record<Extract<TerminalKey, "up" | "down" | "left" | "right">, string> = {
  up: "A",
  down: "B",
  right: "C",
  left: "D",
};

/** Arrow keys follow the cursor key mode a full-screen program selects (DECCKM). */
export function terminalKeySequence(key: TerminalKey, applicationCursorKeys: boolean): string {
  if (key === "escape") return "\x1b";
  if (key === "tab") return "\t";
  return `${applicationCursorKeys ? "\x1bO" : "\x1b["}${CURSOR_FINAL[key]}`;
}

/**
 * Applies a held Ctrl to the next typed character, as a keyboard does: letters
 * and `@[\]^_` become control codes, `?` becomes DEL. Returns null when the
 * input is not one such character, so the caller sends it unchanged.
 */
export function controlCharacter(input: string): string | null {
  if (input.length !== 1) return null;
  if (input === "?") return "\x7f";
  if (input === " ") return "\x00";
  const code = input.charCodeAt(0);
  const upper = code >= 0x61 && code <= 0x7a ? code - 0x20 : code;
  return upper >= 0x40 && upper <= 0x5f ? String.fromCharCode(upper - 0x40) : null;
}
