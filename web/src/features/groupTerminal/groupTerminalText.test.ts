// @vitest-environment happy-dom
import { Terminal } from "@xterm/xterm";
import { afterEach, expect, it } from "vite-plus/test";
import { terminalText } from "./groupTerminalText";

// The real terminal, so wrapping, wide characters and unwritten cells behave as on screen.
const terminals: Terminal[] = [];
async function terminalWith(output: string, cols = 5, rows = 6): Promise<Terminal> {
  const terminal = new Terminal({ cols, rows, scrollback: 50, allowProposedApi: true });
  terminals.push(terminal);
  await new Promise<void>((resolve) => terminal.write(output, resolve));
  return terminal;
}
afterEach(() => {
  for (const terminal of terminals.splice(0)) terminal.dispose();
});

it("joins a row wrapped before a wide character without the empty cell it left", async () => {
  expect(terminalText(await terminalWith("1234中"))).toBe("1234中");
});

it("keeps spaces that were output at the wrap and inside the line", async () => {
  expect(terminalText(await terminalWith("1234 中"))).toBe("1234 中");
  expect(terminalText(await terminalWith("12   x"))).toBe("12   x");
});

it("keeps separate lines apart and drops trailing blank rows", async () => {
  expect(terminalText(await terminalWith("ab\r\ncd\r\n\r\n"))).toBe("ab\ncd");
});

it("lays out only the most recent rows", async () => {
  const terminal = await terminalWith(
    Array.from({ length: 10 }, (_, i) => `l${i}`).join("\r\n"),
    5,
    4,
  );
  expect(terminalText(terminal, 3)).toBe("l7\nl8\nl9");
});
