import { describe, expect, it } from "vite-plus/test";

import { getRuntimeRingTone } from "./runtimeRingTone";

describe("runtime ring tone", () => {
  it("asks for attention while a running agent reports that it is blocked", () => {
    const actor = { id: "peer1", runtime: "custom", runner: "pty", runner_effective: "pty" };
    expect(getRuntimeRingTone({ actor }, true, "blocked")).toBe("attention");
    expect(getRuntimeRingTone({ actor }, true, "idle")).toBe("idle");
    expect(getRuntimeRingTone({ actor }, false, "blocked")).toBe("stopped");
  });
});
