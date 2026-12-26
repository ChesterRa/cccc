import { describe, expect, it } from "vite-plus/test";

import {
  activityErrorCount,
  shouldRefreshActorsAfterGlobalEvent,
  shouldRefreshGroupsAfterGlobalEvent,
  shouldRefreshGroupsAfterPossibleResume,
} from "./globalEventRefreshPolicy";

describe("useGlobalEvents error count", () => {
  it("reads the count from member activity only", () => {
    const activity = { kind: "actor.activity", group_id: "g1", error_actor_count: 1 };
    expect(activityErrorCount(activity)).toEqual({ groupId: "g1", count: 1 });
    expect(activityErrorCount({ ...activity, error_actor_count: 0 })?.count).toBe(0);
    // An earlier version, another event, or no Group.
    expect(activityErrorCount({ kind: "actor.activity", group_id: "g1" })).toBeNull();
    expect(activityErrorCount({ ...activity, kind: "chat.message" })).toBeNull();
    expect(activityErrorCount({ ...activity, group_id: "" })).toBeNull();
  });
});

describe("useGlobalEvents possible resume refresh", () => {
  const message = { kind: "chat.message", group_id: "g1" };
  const running = { group_id: "g1", state: "active" as const, running: true };

  it.each([
    ["paused", true],
    ["idle", true],
    ["stopped", false],
    // Whether its members run is unknown, but its record already says it can resume.
    ["paused", undefined],
  ])("re-reads a Group recorded %s (running %s) after a message or delivery", (state, run) => {
    const groups = [{ group_id: "g1", state, running: run }];
    expect(shouldRefreshGroupsAfterPossibleResume(message, groups)).toBe(true);
    expect(
      shouldRefreshGroupsAfterPossibleResume({ kind: "runtime.delivery", group_id: "g1" }, groups),
    ).toBe(true);
  });

  it("re-reads an active Group with nothing running", () => {
    expect(shouldRefreshGroupsAfterPossibleResume(message, [{ ...running, running: false }])).toBe(
      true,
    );
  });

  it("adds no reads for an active Group that runs or whose running is unknown", () => {
    expect(shouldRefreshGroupsAfterPossibleResume(message, [running])).toBe(false);
    expect(
      shouldRefreshGroupsAfterPossibleResume(message, [{ ...running, running: undefined }]),
    ).toBe(false);
  });

  it("ignores other events and other Groups' cached copies", () => {
    const paused = { group_id: "g1", state: "paused", running: true };
    expect(
      shouldRefreshGroupsAfterPossibleResume({ kind: "actor.activity", group_id: "g1" }, [paused]),
    ).toBe(false);
    expect(
      shouldRefreshGroupsAfterPossibleResume(
        { kind: "chat.message", group_id: "g2" },
        [{ ...running, group_id: "g2" }, paused],
        paused,
      ),
    ).toBe(false);
    expect(shouldRefreshGroupsAfterPossibleResume({ kind: "chat.message" }, [paused])).toBe(false);
  });

  it("also reads the open document of the same Group", () => {
    const pausedDoc = { group_id: "g1", state: "paused", running: true };
    expect(shouldRefreshGroupsAfterPossibleResume(message, [running], pausedDoc)).toBe(true);
    expect(shouldRefreshGroupsAfterPossibleResume(message, [running], null)).toBe(false);
  });

  it("refreshes Groups and the selected actors after a new session", () => {
    const event = { kind: "actor.new_session", group_id: "g1" };
    expect(shouldRefreshGroupsAfterGlobalEvent(event)).toBe(true);
    expect(shouldRefreshActorsAfterGlobalEvent(event, "g1")).toBe(true);
  });
});

describe("useGlobalEvents actor status refresh", () => {
  it("does not refetch actors for activity events handled by the group ledger stream", () => {
    expect(
      shouldRefreshActorsAfterGlobalEvent(
        { kind: "actor.activity", group_id: "g_active" },
        "g_active",
      ),
    ).toBe(false);
  });

  it("still refreshes actors for selected-group lifecycle changes", () => {
    expect(
      shouldRefreshActorsAfterGlobalEvent(
        { kind: "actor.start", group_id: "g_active" },
        "g_active",
      ),
    ).toBe(true);
  });
});
