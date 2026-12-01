import { describe, expect, it } from "vite-plus/test";

import { commandInError } from "./commandError";

const ACP =
  "io_error: runtime_error: Antigravity ACP session initialization failed. Complete separate ACP login with `cccc setup --runtime antigravity --runtime-mode acp --login`. ACP session/new failed (code -32000): Authentication required";

describe("commandInError", () => {
  it("gives the login command for the Antigravity ACP sign-in failure", () => {
    expect(commandInError(ACP)).toEqual({
      command: "cccc setup --runtime antigravity --runtime-mode acp --login",
      kind: "antigravity_acp_login",
    });
  });

  it.each([
    ["an error with nothing quoted", "daemon unavailable"],
    ["another quoted CCCC command", "Run `cccc setup --runtime deepseek` first."],
    [
      "an error that names several commands in order",
      "Stop the daemon with `cccc daemon stop --keep-agents`, then review it with `cccc daemon process-recovery`.",
    ],
    ["Antigravity's setup without the login", "run `cccc setup --runtime antigravity`."],
    [
      "the login command outside the daemon's words",
      "try `cccc setup --runtime antigravity --runtime-mode acp --login` maybe",
    ],
    [
      "the login sentence without the daemon's sentence before it",
      "Complete separate ACP login with `cccc setup --runtime antigravity --runtime-mode acp --login`.",
    ],
  ])("offers no command for %s", (_label, message) => {
    expect(commandInError(message)).toBeNull();
  });
});
