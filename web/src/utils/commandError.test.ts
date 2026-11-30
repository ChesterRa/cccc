import { describe, expect, it } from "vite-plus/test";

import { commandInError } from "./commandError";

const ACP =
  "io_error: runtime_error: Antigravity ACP session initialization failed. Complete separate ACP login with `cccc setup --runtime antigravity --runtime-mode acp --login`. ACP session/new failed (code -32000): Authentication required";

describe("commandInError", () => {
  it("finds the login command in the Antigravity ACP authentication error", () => {
    expect(commandInError(ACP)).toEqual({
      command: "cccc setup --runtime antigravity --runtime-mode acp --login",
      kind: "antigravity_acp_login",
    });
  });

  it("finds any other quoted CCCC command without claiming to know what it fixes", () => {
    expect(commandInError("Run `cccc setup --runtime deepseek` first.")).toEqual({
      command: "cccc setup --runtime deepseek",
      kind: "command",
    });
    // Antigravity's own setup without a login is not the login fix.
    expect(
      commandInError("Antigravity is missing; run `cccc setup --runtime antigravity`.")?.kind,
    ).toBe("command");
  });

  it("joins a command the message wrapped over lines into one line to paste", () => {
    expect(commandInError("Run `cccc  setup\n  --runtime deepseek`.")?.command).toBe(
      "cccc setup --runtime deepseek",
    );
  });

  it.each([
    ["an error with nothing quoted", "daemon unavailable"],
    ["a quoted ID", "Actor `a1b2c3` was not found"],
    ["a quoted path", "could not read `/tmp/cccc/state`"],
    ["another program's command", "install it with `npm i -g kimi`"],
    ["the bare program name", "the `cccc` command is not on PATH"],
    ["an unclosed quote", "run `cccc setup --runtime deepseek"],
    ["a word that only starts like it", "see `ccccd status`"],
  ])("offers nothing to copy for %s", (_label, message) => {
    expect(commandInError(message)).toBeNull();
  });
});
