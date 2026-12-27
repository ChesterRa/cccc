import { beforeEach, describe, expect, it, vi } from "vite-plus/test";

import type { GroupMeta } from "../types";

const fetchGroups = vi.hoisted(() => vi.fn());
vi.mock("../services/api", async (original) => ({
  ...(await original<typeof import("../services/api")>()),
  fetchGroups,
}));

import { groupViewCache } from "./groupStoreCore";
import { useGroupStore } from "./useGroupStore";

const row = (group_id: string, errors: number, available?: boolean): GroupMeta => ({
  group_id,
  title: group_id,
  running: true,
  state: "active",
  runtime_status: {
    lifecycle_state: "active",
    available,
    runtime_running: true,
    running_actor_count: 1,
    error_actor_count: errors,
  },
});
const errorsOf = (id: string) =>
  useGroupStore.getState().groups.find((group) => group.group_id === id)?.runtime_status
    ?.error_actor_count;

describe("first Group list", () => {
  beforeEach(() => {
    fetchGroups.mockReset();
    useGroupStore.setState({
      groups: [],
      groupsLoaded: false,
      initialGroupsFailed: false,
      selectedGroupId: "",
    });
  });

  it("distinguishes a failed or incomplete read from a confirmed empty list", async () => {
    const store = useGroupStore.getState();
    for (const response of [{ ok: false }, { ok: true, result: {} }]) {
      fetchGroups.mockResolvedValueOnce(response);
      await store.refreshGroups();
      expect(useGroupStore.getState()).toMatchObject({
        groupsLoaded: false,
        initialGroupsFailed: true,
      });
    }
    fetchGroups.mockResolvedValueOnce({ ok: true, result: { groups: [] } });
    await store.refreshGroups();
    expect(useGroupStore.getState()).toMatchObject({
      groupsLoaded: true,
      initialGroupsFailed: false,
    });
  });

  it("keeps a list supplied by a notification while a slow first request fails", async () => {
    const store = useGroupStore.getState();
    let answer = (_value: unknown) => {};
    fetchGroups.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));
    const request = store.refreshGroups();
    const group = row("target", 0);
    store.setGroups([group]);
    answer({ ok: false });
    await request;
    fetchGroups.mockResolvedValueOnce({ ok: true, result: {} });
    await store.refreshGroups();
    expect(useGroupStore.getState()).toMatchObject({
      groups: [group],
      groupsLoaded: true,
      initialGroupsFailed: false,
    });
  });
});

describe("error counts from the live stream", () => {
  beforeEach(() => {
    groupViewCache.clear();
    fetchGroups.mockReset();
    useGroupStore.setState({ groups: [row("a", 0), row("b", 0)], groupDoc: null });
  });

  it.each([
    ["a first error", 0, 1],
    ["a cleared error", 1, 0],
    // Nothing to change on screen yet, but the older answer still must not bring it back.
    ["a count already shown", 1, 0, 0],
  ])("keeps %s that arrives before an older list answer", async (_, older, live, shown = older) => {
    useGroupStore.setState({ groups: [row("a", 0), row("b", shown)] });
    let answer = (_value: unknown) => {};
    fetchGroups.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));

    const read = useGroupStore.getState().refreshGroups();
    useGroupStore.getState().applyGroupErrorCount("b", live);
    answer({ ok: true, result: { groups: [row("a", 0), row("b", older)] } });
    await read;
    expect(errorsOf("b")).toBe(live);

    // The next answer was read afterwards, so it counts again.
    fetchGroups.mockResolvedValueOnce({ ok: true, result: { groups: [row("a", 0), row("b", 3)] } });
    await useGroupStore.getState().refreshGroups();
    expect(errorsOf("b")).toBe(3);
  });

  it("shows no count while the Group's members cannot be observed", () => {
    useGroupStore.setState({ groups: [row("b", 0, false)] });
    useGroupStore.getState().applyGroupErrorCount("b", 1);
    expect(errorsOf("b")).toBe(0);
  });

  it("never saves the open Group's document under another Group", () => {
    const open = { group_id: "a", title: "open" };
    useGroupStore.setState({ groupDoc: open });
    useGroupStore.getState().updateGroupRuntimeState("b", { running_actor_count: 2 });
    useGroupStore.getState().applyGroupErrorCount("b", 1);
    expect(groupViewCache.get("b")?.groupDoc).toBeUndefined();
    expect(useGroupStore.getState().groupDoc).toEqual(open);
    expect(errorsOf("b")).toBe(1);
  });
});
