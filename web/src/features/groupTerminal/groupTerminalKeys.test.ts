import { describe, expect, it } from "vitest";
import { controlCharacter, terminalKeySequence } from "./groupTerminalKeys";

describe("group terminal keys", () => {
  it("sends arrows in the cursor key mode the program selected", () => {
    expect(terminalKeySequence("up", false)).toBe("\x1b[A");
    expect(terminalKeySequence("left", false)).toBe("\x1b[D");
    expect(terminalKeySequence("up", true)).toBe("\x1bOA");
    expect(terminalKeySequence("right", true)).toBe("\x1bOC");
    expect(terminalKeySequence("escape", true)).toBe("\x1b");
    expect(terminalKeySequence("tab", false)).toBe("\t");
  });

  it("applies a held Ctrl only to characters a keyboard would change", () => {
    expect(controlCharacter("c")).toBe("\x03");
    expect(controlCharacter("C")).toBe("\x03");
    expect(controlCharacter("d")).toBe("\x04");
    expect(controlCharacter("[")).toBe("\x1b");
    expect(controlCharacter("?")).toBe("\x7f");
    expect(controlCharacter(" ")).toBe("\x00");
    for (const input of ["1", "ß", "é", "cd", "", "\r", "`"]) {
      expect(controlCharacter(input)).toBeNull();
    }
  });
});
