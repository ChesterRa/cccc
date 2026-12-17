import { describe, expect, it } from "vite-plus/test";

import { commandInError } from "./commandError";

// formatDaemonError's text for the daemon's `antigravity_login_required` error.
const ACP =
  "antigravity_login_required: Sign in to Antigravity on the CCCC host with `cccc setup --runtime antigravity --runtime-mode acp --login`, then start it again.";

describe("commandInError", () => {
  it("gives the login command for the Antigravity ACP login refusal", () => {
    expect(commandInError(ACP)).toEqual({
      command: "cccc setup --runtime antigravity --runtime-mode acp --login",
      runtime: "Antigravity",
      kind: "antigravity_login_required",
    });
    // The code decides, whatever the guidance after it says.
    expect(commandInError("antigravity_login_required: Sign in first.")?.command).toBe(
      "cccc setup --runtime antigravity --runtime-mode acp --login",
    );
  });

  it.each([
    ["copilot_login_required", "GitHub Copilot", "copilot login"],
    ["kimi_login_required", "Kimi Code", "kimi login"],
    ["kiro_login_required", "Kiro", "kiro-cli login"],
    ["grok_login_required", "Grok", "grok login"],
    ["auggie_login_required", "Auggie", "auggie auth login"],
  ] as const)("gives the sign-in command for %s", (kind, runtime, command) => {
    expect(commandInError(`${kind}: Sign in first.`)).toEqual({ command, runtime, kind });
  });

  it.each([
    ["an error with nothing quoted", "daemon unavailable"],
    // These sign-ins have no single command, so the daemon's own guidance stands.
    ["Droid's missing key", "droid_login_required: Set a valid `FACTORY_API_KEY`."],
    ["Qoder's sign-in", "qoder_login_required: Sign in with `qoder login`."],
    ["Vibe's credentials", "vibe_credentials_required: Run `vibe-acp --setup`."],
    ["a sign-in code quoted after another error", "rollback_failed: copilot_login_required: x"],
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
