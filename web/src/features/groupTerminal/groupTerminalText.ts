import type { Terminal } from "@xterm/xterm";

/** How much of the scrollback the select-text view lays out. */
export const SELECT_TEXT_LINES = 1000;

/**
 * The terminal's recent output as plain text, for selecting and copying where the terminal
 * itself cannot be selected (a phone). Lines the terminal wrapped to its width are joined back
 * into one, so a long command or path copies whole; trailing blank rows are dropped.
 */
export function terminalText(terminal: Terminal, maxLines = SELECT_TEXT_LINES): string {
  const buffer = terminal.buffer.active;
  const start = Math.max(0, buffer.length - maxLines);
  const lines: string[] = [];
  for (let y = start; y < buffer.length; y++) {
    const line = buffer.getLine(y);
    if (!line) continue;
    // Trimming drops only cells never written, such as the one a wide character leaves at
    // the end of a row it did not fit; spaces that were output stay.
    const text = line.translateToString(true);
    if (line.isWrapped && lines.length > 0) lines[lines.length - 1] += text;
    else lines.push(text);
  }
  while (lines.length > 0 && lines[lines.length - 1].trim() === "") lines.pop();
  return lines.join("\n");
}
