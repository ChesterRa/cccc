import { describe, expect, it } from "vite-plus/test";
import type { Actor } from "../../types";
import { chatSetupRequirements } from "./chatSetupRequirements";

describe("chatSetupRequirements", () => {
  it("treats only device-kind native Actors as remote-only without checking source ID strings", () => {
    const deviceActor: Actor = {
      id: "remote-1",
      external_session_id: "opaque-id",
      external_session_kind: "device",
    };
    const localActor: Actor = {
      id: "local-1",
      external_session_id: "remote:spoofed-prefix",
      external_session_kind: "local",
    };
    const legacyShapeActor: Actor = {
      id: "legacy-1",
      external_session_id: "remote:without-projection",
    };

    expect(chatSetupRequirements("g-device", "", [deviceActor], true).needsScope).toBe(false);
    expect(chatSetupRequirements("g-mixed", "", [deviceActor, localActor], true).needsScope).toBe(
      true,
    );
    expect(chatSetupRequirements("g-local", "", [legacyShapeActor], true).needsScope).toBe(true);
  });

  it("asks to resume terminal sessions only for a confirmed offline group of local native members", () => {
    const native = (id: string, extra: Partial<Actor> = {}): Actor => ({
      id,
      external_session_id: `session-${id}`,
      external_session_kind: "local",
      enabled: true,
      ...extra,
    });
    const managed: Actor = { id: "managed-1", enabled: true };
    const device: Actor = { id: "device-1", external_session_kind: "device", enabled: true };
    const nativeOnly = [native("n1"), native("n2")];

    const offline = chatSetupRequirements("g", "/repo", nativeOnly, false, "offline");
    expect(offline.needsNativeResume).toBe(true);
    expect(offline.nativeResumeActorId).toBe("n1");
    // CCCC cannot start these sessions, so it does not offer to start the group instead.
    expect(offline.needsStart).toBe(false);
    expect(offline.showSetupCard).toBe(true);

    // Not while the status is loading or unknown, nor for a deliberate pause or stop.
    for (const status of [null, "unknown", "paused", "stop", "run", "idle"] as const) {
      expect(chatSetupRequirements("g", "/repo", nativeOnly, false, status).needsNativeResume).toBe(
        false,
      );
    }
    // A managed member can be started by CCCC; a device member is resumed on another computer.
    expect(
      chatSetupRequirements("g", "/repo", [...nativeOnly, managed], false, "offline")
        .needsNativeResume,
    ).toBe(false);
    expect(
      chatSetupRequirements("g", "/repo", [native("n1"), device], false, "offline")
        .needsNativeResume,
    ).toBe(false);
    // Disabled members do not run either way, so they do not change the answer.
    const withDisabledManaged = [{ ...managed, enabled: false }, native("n3")];
    const resumed = chatSetupRequirements("g", "/repo", withDisabledManaged, false, "offline");
    expect(resumed.needsNativeResume).toBe(true);
    expect(resumed.nativeResumeActorId).toBe("n3");
    expect(chatSetupRequirements("g", "/repo", [], false, "offline").needsNativeResume).toBe(false);
    expect(
      chatSetupRequirements("g", "/repo", [native("n4", { enabled: false })], false, "offline")
        .needsNativeResume,
    ).toBe(false);
  });
});
