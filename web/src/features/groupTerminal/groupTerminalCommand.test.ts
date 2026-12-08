import { describe, expect, it } from "vite-plus/test";
import { bringableCommand } from "./groupTerminalCommand";

describe("bringableCommand", () => {
  it("takes one line from an untagged or shell block, without the fence's newline", () => {
    expect(bringableCommand("", "ls -la\n")).toBe("ls -la");
    expect(bringableCommand("BASH", "npm test\n")).toBe("npm test");
    expect(bringableCommand("powershell", "Get-ChildItem\r\n")).toBe("Get-ChildItem");
  });

  it("refuses code in other languages", () => {
    expect(bringableCommand("python", "print(1)\n")).toBeNull();
    expect(bringableCommand("json", '{"a":1}\n')).toBeNull();
  });

  it("refuses anything that could run or change the line before the user presses Enter", () => {
    expect(bringableCommand("bash", "echo a\necho b\n")).toBeNull();
    expect(bringableCommand("bash", "ls\n\n")).toBeNull();
    expect(bringableCommand("bash", "echo safe\rrm -rf build\n")).toBeNull();
    expect(bringableCommand("bash", "echo\tx\n")).toBeNull();
    expect(bringableCommand("bash", "echo \x1b[31mred\n")).toBeNull();
    expect(bringableCommand("bash", "echo \u009b31m\n")).toBeNull();
    expect(bringableCommand("bash", "echo \x7f\n")).toBeNull();
  });

  it("refuses a blank block and text too long to check by eye", () => {
    expect(bringableCommand("bash", "   \n")).toBeNull();
    expect(bringableCommand("bash", "a".repeat(4096))).toBe("a".repeat(4096));
    expect(bringableCommand("bash", "a".repeat(4097))).toBeNull();
  });
});
