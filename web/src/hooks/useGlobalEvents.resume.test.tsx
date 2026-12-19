// @vitest-environment happy-dom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

const sound = vi.hoisted(() => ({ leader: false, listeners: new Set<() => void>() }));
vi.mock("../features/pageSound/controller", () => ({
  pageSoundRuntime: () => ({ leader: sound.leader, needsTest: false }),
  subscribePageSoundRuntime: (listener: () => void) => {
    sound.listeners.add(listener);
    return () => sound.listeners.delete(listener);
  },
  handlePageSoundEvent: () => undefined,
  handlePageSoundAuthRequired: () => undefined,
  handlePageSoundStreamOpen: () => undefined,
}));
// These tests exercise the hook; transport multiplexing has its own wire tests.
vi.mock("../services/realtime/eventStream", () => ({
  openEventStream: (url: string) => new FakeEventSource(url),
}));

import { useGroupStore } from "../stores";
import type { GroupMeta } from "../types";
import { useGlobalEvents } from "./useGlobalEvents";

class FakeEventSource {
  static instances: FakeEventSource[] = [];
  onopen: ((event: Event) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  readyState = 0;
  closed = false;
  private listeners = new Map<string, (event: Event) => void>();
  constructor(public readonly url: string) {
    FakeEventSource.instances.push(this);
  }
  addEventListener(kind: string, listener: EventListener) {
    this.listeners.set(kind, listener as (event: Event) => void);
  }
  open() {
    this.readyState = 1;
    this.onopen?.(new Event("open"));
  }
  emit(kind: string, data: unknown) {
    this.listeners.get(kind)?.(new MessageEvent(kind, { data: JSON.stringify(data) }));
  }
  close() {
    this.closed = true;
  }
}

let hidden = false;
function setHidden(next: boolean) {
  hidden = next;
  document.dispatchEvent(new Event("visibilitychange"));
}
function setLeader(next: boolean) {
  sound.leader = next;
  for (const listener of [...sound.listeners]) listener();
}
const live = () => FakeEventSource.instances.filter((source) => !source.closed);
// The transport delivers a server error frame as an error event on the open stream.
const lagged = () =>
  new MessageEvent("error", {
    data: JSON.stringify({ ok: false, error: { code: "global_stream_lagged", message: "" } }),
  });
const setGroups = (groups: GroupMeta[]) => useGroupStore.setState({ groups, groupDoc: null });

type RefreshActors = (groupId: string, opts?: { includeUnread?: boolean }) => void;

function Probe(props: {
  refreshGroups: () => void;
  refreshActors: RefreshActors;
  refreshCapabilities: (groupId: string) => void;
}) {
  useGlobalEvents({ ...props, selectedGroupId: "g1" });
  return null;
}

describe("useGlobalEvents catch-up for resumes and a lagged stream", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;
  let refreshGroups = vi.fn<() => void>();
  let refreshActors = vi.fn<RefreshActors>();
  let refreshCapabilities = vi.fn<(groupId: string) => void>();

  async function openStream() {
    const stream = live()[0];
    await act(async () => stream.open());
    for (const fn of [refreshGroups, refreshActors, refreshCapabilities]) fn.mockClear();
    return stream;
  }

  beforeEach(async () => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    vi.useFakeTimers();
    FakeEventSource.instances = [];
    sound.leader = false;
    sound.listeners.clear();
    hidden = false;
    Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });
    setGroups([]);
    refreshGroups = vi.fn<() => void>();
    refreshActors = vi.fn<RefreshActors>();
    refreshCapabilities = vi.fn<(groupId: string) => void>();
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    await act(async () =>
      root.render(
        <Probe
          refreshGroups={refreshGroups}
          refreshActors={refreshActors}
          refreshCapabilities={refreshCapabilities}
        />,
      ),
    );
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    vi.useRealTimers();
  });

  it("re-reads the selected Group once a message reaches it while cached paused", async () => {
    const stream = await openStream();
    setGroups([{ group_id: "g1", state: "active", running: true }]);
    stream.emit("event", { kind: "chat.message", group_id: "g1" });
    expect(refreshGroups).not.toHaveBeenCalled();
    expect(refreshActors).not.toHaveBeenCalled();

    // The cache as it is when the event arrives decides, not as the stream found it.
    setGroups([{ group_id: "g1", state: "paused", running: true }]);
    stream.emit("event", { kind: "chat.message", group_id: "g1" });
    expect(refreshGroups).toHaveBeenCalledOnce();
    expect(refreshActors).toHaveBeenCalledExactlyOnceWith("g1", { includeUnread: false });
  });

  it("re-reads another Group after a delivery without refreshing the selected actors", async () => {
    const stream = await openStream();
    setGroups([
      { group_id: "g1", state: "active", running: true },
      { group_id: "g2", state: "stopped", running: false },
    ]);
    stream.emit("event", { kind: "runtime.delivery", group_id: "g2" });
    expect(refreshGroups).toHaveBeenCalledOnce();
    expect(refreshActors).not.toHaveBeenCalled();
  });

  it("catches up after a lagged stream instead of counting it as a failure", async () => {
    const stream = await openStream();
    for (let i = 0; i < 3; i += 1) stream.onerror?.(lagged());
    expect(refreshGroups).toHaveBeenCalledTimes(3);
    expect(refreshActors).toHaveBeenCalledTimes(3);
    expect(refreshCapabilities).toHaveBeenCalledTimes(3);

    // Three counted failures would start polling the Group list after 10 seconds.
    await vi.advanceTimersByTimeAsync(120_000);
    expect(refreshGroups).toHaveBeenCalledTimes(3);
    expect(live()).toEqual([stream]);
  });

  it("sends no request for a lag on a hidden page, and catches up once when shown", async () => {
    setLeader(true);
    const stream = await openStream();
    setHidden(true);
    stream.onerror?.(lagged());
    expect(refreshGroups).not.toHaveBeenCalled();
    expect(refreshActors).not.toHaveBeenCalled();

    setHidden(false);
    expect(live()).toEqual([stream]);
    expect(refreshGroups).toHaveBeenCalledOnce();
    expect(refreshActors).toHaveBeenCalledOnce();
  });

  it("leaves a lag on a hidden page to the reopened stream when it dropped meanwhile", async () => {
    setLeader(true);
    const stream = await openStream();
    setHidden(true);
    stream.onerror?.(lagged());
    // The transport keeps the same stream while it reconnects.
    stream.readyState = 0;
    setHidden(false);
    expect(refreshGroups).not.toHaveBeenCalled();

    await act(async () => stream.open());
    expect(live()).toEqual([stream]);
    expect(refreshGroups).toHaveBeenCalledOnce();
    expect(refreshActors).toHaveBeenCalledOnce();
  });

  it("ends on the state read after the message, though an older read was in flight", async () => {
    const stream = await openStream();
    const groupsResponse = (state: GroupMeta["state"]) =>
      new Response(
        JSON.stringify({
          ok: true,
          result: { groups: [{ group_id: "g1", state, running: true }] },
        }),
      );
    let answerFirstRead: (response: Response) => void = () => undefined;
    const fetch = vi
      .fn()
      .mockReturnValueOnce(new Promise<Response>((resolve) => (answerFirstRead = resolve)))
      .mockResolvedValueOnce(groupsResponse("active"));
    vi.stubGlobal("fetch", fetch);
    const store = useGroupStore.getState();
    try {
      useGroupStore.setState({ selectedGroupId: "g1" });
      setGroups([{ group_id: "g1", state: "paused", running: true }]);
      await act(async () =>
        root.render(
          <Probe
            refreshGroups={store.refreshGroups}
            refreshActors={refreshActors}
            refreshCapabilities={refreshCapabilities}
          />,
        ),
      );

      // A read started before the message resumed the Group answers paused.
      const olderRead = store.refreshGroups();
      stream.emit("event", { kind: "chat.message", group_id: "g1" });
      await act(async () => {
        answerFirstRead(groupsResponse("paused"));
        await olderRead;
        for (let i = 0; i < 20; i += 1) await Promise.resolve();
      });

      expect(fetch).toHaveBeenCalledTimes(2);
      expect(useGroupStore.getState().groups).toEqual([
        expect.objectContaining({ group_id: "g1", state: "active" }),
      ]);
    } finally {
      vi.unstubAllGlobals();
      useGroupStore.setState(store);
    }
  });
});
