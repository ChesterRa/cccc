import { describe, expect, it } from "vite-plus/test";

import { resolveActorRunningState } from "../../src/hooks/useActorDisplayState";

describe("resolveActorRunningState", () => {
  it("keeps a cached stopped actor provisionally running until status refresh", () => {
    expect(
      resolveActorRunningState({
        actor: { running: false, enabled: true },
        actorStatusProvisional: true,
      }),
    ).toEqual({ isRunning: true, assumeRunning: true });
  });

  it("accepts a confirmed stopped actor after status refresh", () => {
    expect(
      resolveActorRunningState({
        actor: { running: false, enabled: true },
        actorStatusProvisional: false,
      }),
    ).toEqual({ isRunning: false, assumeRunning: false });
  });
});
