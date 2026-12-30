import { describe, expect, it } from "vite-plus/test";
import { getNextStartActorRuntime, getRunningActorRuntime } from "./headlessRuntimeSupport";

describe("the runtime running now and the one saved for the next start", () => {
  it("follows the observed process while it runs", () => {
    const saved = { runtime: "codex", effective_runtime: "claude", running: true };
    expect(getRunningActorRuntime(saved)).toBe("claude");
    expect(getNextStartActorRuntime(saved)).toBe("codex");
  });

  it("is the saved runtime when nothing differs or nothing was observed", () => {
    for (const actor of [
      { runtime: "claude", effective_runtime: "claude", running: true },
      // A primary PTY reports no effective runtime unless the list was asked for it.
      { runtime: "claude", running: true },
    ]) {
      expect(getRunningActorRuntime(actor)).toBe("claude");
      expect(getNextStartActorRuntime(actor)).toBe("");
    }
  });

  it("does not let an old observation name a member that is stopped or unobserved", () => {
    for (const running of [false, undefined]) {
      const actor = { runtime: "web_model", effective_runtime: "claude", running };
      expect(getRunningActorRuntime(actor)).toBe("web_model");
      expect(getNextStartActorRuntime(actor)).toBe("");
    }
    expect(getRunningActorRuntime(null)).toBe("");
    expect(getNextStartActorRuntime(undefined)).toBe("");
  });
});
