import { describe, expect, it } from "vite-plus/test";

import type { Actor } from "../types";
import type { ActorActivityUpdate } from "./sse/runtimeStatus";
import {
  computeGroupRuntimeFromActorActivityUpdates,
  getRuntimeStatusFallbackForGroup,
} from "./useSSE";

describe("SSE actor activity runtime projection", () => {
  it("does not call a running actor with unobserved turn state idle", () => {
    const runtime = computeGroupRuntimeFromActorActivityUpdates(
      [],
      [{ id: "headless", running: true, effective_working_state: "unknown" }],
      { lifecycle_state: "active" },
    );
    expect(runtime.lifecycle_state).toBe("active");
    expect(runtime.runtime_running).toBe(true);
  });
  it("drops an older running observation for an agent the daemon could not observe", () => {
    const actors: Actor[] = [
      { id: "t1", runtime: "custom", runner: "pty", running: true },
      { id: "c1", runtime: "claude", runner: "headless", running: true },
    ];
    const unobserved = {
      id: "c1",
      effective_working_state: "unknown",
      effective_working_reason: "runtime_owner_unavailable",
      runtime_observation_error: "session owner could not confirm this member",
    };

    const runtime = computeGroupRuntimeFromActorActivityUpdates(actors, [unobserved], {
      lifecycle_state: "active",
    });

    expect(runtime).toEqual({ lifecycle_state: "active", available: false });
    const recovered = computeGroupRuntimeFromActorActivityUpdates(
      [actors[0], { ...actors[1], ...unobserved, running: undefined }],
      [{ id: "c1", running: true, effective_working_state: "idle" }],
      { lifecycle_state: "active" },
    );
    expect(recovered.running_actor_count).toBe(2);
    expect(recovered.available).toBeUndefined();
  });

  it("does not derive stopped lifecycle from zero running actors", () => {
    const actors: Actor[] = [
      { id: "claude-1", role: "foreman", runtime: "codex", runner: "pty", running: true },
    ];

    const runtime = computeGroupRuntimeFromActorActivityUpdates(
      actors,
      [{ id: "claude-1", running: false }],
      { lifecycle_state: "active" },
    );

    expect(runtime.lifecycle_state).toBe("active");
    expect(runtime.runtime_running).toBe(false);
    expect(runtime.running_actor_count).toBe(0);
  });

  it("preserves paused lifecycle while reporting running actors", () => {
    const runtime = computeGroupRuntimeFromActorActivityUpdates(
      [],
      [{ id: "claude-1", running: true }],
      { lifecycle_state: "paused" },
    );

    expect(runtime.lifecycle_state).toBe("paused");
    expect(runtime.runtime_running).toBe(true);
    expect(runtime.running_actor_count).toBe(1);
  });

  it("keeps a recorded active lifecycle when every running actor goes idle", () => {
    const actors: Actor[] = [
      {
        id: "claude-1",
        role: "peer",
        runtime: "claude",
        runner: "pty",
        running: true,
        effective_working_state: "working",
      },
    ];

    const runtime = computeGroupRuntimeFromActorActivityUpdates(
      actors,
      [{ id: "claude-1", running: true, effective_working_state: "idle" }],
      { lifecycle_state: "active" },
    );

    // The menus act on this state: a derived "idle" offered Resume for a running Group.
    expect(runtime.lifecycle_state).toBe("active");
    expect(runtime.runtime_running).toBe(true);
    expect(runtime.running_actor_count).toBe(1);
  });

  it("counts members whose own session or terminal program reports an error", () => {
    const member = { running: true, effective_working_state: "error" };
    const count = (actors: Partial<Actor>[], updates: ActorActivityUpdate[] = []) =>
      computeGroupRuntimeFromActorActivityUpdates(actors as Actor[], updates).error_actor_count;

    expect(count([{ id: "claude-1", ...member }])).toBe(1);
    expect(
      count([
        {
          id: "pi-1",
          running: true,
          effective_working_state: "waiting",
          effective_working_reason: "pty_running_state_unknown",
          terminal_program_status: {
            session_started_at: "t",
            revision: 1,
            state: "error",
            waiting_for: null,
          },
        },
      ]),
    ).toBe(1);
    // CCCC does not host these, or nothing runs.
    expect(count([{ id: "native", ...member, external_session_id: "s1" }])).toBe(0);
    expect(count([{ id: "web", ...member, runtime: "web_model" }])).toBe(0);
    expect(count([{ id: "claude-1", ...member, running: false }])).toBe(0);
    // Disabled, its process still stopping.
    expect(count([{ id: "claude-1", ...member, enabled: false }])).toBe(0);
    // Its next turn clears it.
    expect(
      count(
        [{ id: "claude-1", ...member }],
        [{ id: "claude-1", running: true, effective_working_state: "working" }],
      ),
    ).toBe(0);
  });

  it("keeps a recorded idle lifecycle while an actor works", () => {
    const runtime = computeGroupRuntimeFromActorActivityUpdates(
      [],
      [{ id: "claude-1", running: true, effective_working_state: "working" }],
      { lifecycle_state: "idle" },
    );

    expect(runtime.lifecycle_state).toBe("idle");
    expect(runtime.runtime_running).toBe(true);
    expect(runtime.running_actor_count).toBe(1);
  });

  it("uses the event group runtime fallback instead of the selected groupDoc", () => {
    const selectedRuntime = {
      lifecycle_state: "active",
      runtime_running: true,
      running_actor_count: 1,
      has_running_foreman: true,
    };
    const targetRuntime = {
      lifecycle_state: "stopped",
      runtime_running: false,
      running_actor_count: 0,
      has_running_foreman: false,
    };

    const fallback = getRuntimeStatusFallbackForGroup(
      {
        groupDoc: {
          group_id: "selected",
          state: "active",
          running: true,
          runtime_status: selectedRuntime,
        },
        groups: [
          { group_id: "target", state: "stopped", running: false, runtime_status: targetRuntime },
        ],
      } as ReturnType<typeof import("../stores").useGroupStore.getState>,
      "target",
    );

    expect(fallback).toBe(targetRuntime);
    expect(
      computeGroupRuntimeFromActorActivityUpdates(
        [],
        [{ id: "claude-1", running: false }],
        fallback,
      ).lifecycle_state,
    ).toBe("stopped");
  });

  it.each(["working", "idle"])(
    "keeps a recorded stop while a %s actor runs and still counts it",
    (effective_working_state) => {
      const runtime = computeGroupRuntimeFromActorActivityUpdates(
        [{ id: "claude-1", role: "foreman", running: false }],
        [{ id: "claude-1", running: true, effective_working_state }],
        {
          lifecycle_state: "stopped",
          runtime_running: false,
          running_actor_count: 0,
          has_running_foreman: false,
        },
      );

      // Whatever resumed the Group writes an event, or is a message the global stream
      // re-reads the Group for; the Web does not guess the new lifecycle meanwhile.
      expect(runtime.lifecycle_state).toBe("stopped");
      expect(runtime.runtime_running).toBe(true);
      expect(runtime.running_actor_count).toBe(1);
      expect(runtime.has_running_foreman).toBe(true);
    },
  );
});
