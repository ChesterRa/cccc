import { describe, expect, it } from "vite-plus/test";

import { commandInError } from "./commandError";

// formatDaemonError's text for the daemon's `antigravity_login_required` error.
const ACP =
  "antigravity_login_required: Complete separate Antigravity ACP login on the CCCC host with `cccc setup --runtime antigravity --runtime-mode acp --login`, then start it again.";

describe("commandInError", () => {
  it("gives the login command for the Antigravity ACP login refusal", () => {
    expect(commandInError(ACP)).toEqual({
      command: "cccc setup --runtime antigravity --runtime-mode acp --login",
      kind: "antigravity_acp_login",
    });
    // The code decides, whatever the guidance after it says.
    expect(commandInError("antigravity_login_required: Sign in first.")?.command).toBe(
      "cccc setup --runtime antigravity --runtime-mode acp --login",
    );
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
      "the retired wording that every session failure used to carry",
      "Antigravity ACP session initialization failed. Complete separate ACP login with `cccc setup --runtime antigravity --runtime-mode acp --login`.",
    ],
    [
      "another error that quotes the login guidance",
      `rollback_failed: ${ACP.slice("antigravity_login_required: ".length)}; rollback failed: actor.stop`,
    ],
    [
      "an Antigravity session failure that is not a login refusal",
      "io_error: ACP session/load failed (code -32002): Session not found in the current GEMINI_HOME",
    ],
  ])("offers no command for %s", (_label, message) => {
    expect(commandInError(message)).toBeNull();
  });
});
