// @vitest-environment happy-dom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

const sound = vi.hoisted(() => ({
  leader: false,
  listeners: new Set<() => void>(),
  event: vi.fn(),
  auth: vi.fn(),
  open: vi.fn(),
}));
vi.mock("../features/pageSound/controller", () => ({
  pageSoundRuntime: () => ({ leader: sound.leader, needsTest: false }),
  subscribePageSoundRuntime: (listener: () => void) => {
    sound.listeners.add(listener);
    return () => sound.listeners.delete(listener);
  },
  handlePageSoundEvent: sound.event,
  handlePageSoundAuthRequired: sound.auth,
  handlePageSoundStreamOpen: sound.open,
}));
// These tests exercise the hook; transport multiplexing has its own wire tests.
vi.mock("../services/realtime/eventStream", () => ({
  openEventStream: (url: string) => new FakeEventSource(url),
}));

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
const error = (code?: string) =>
  code
    ? new MessageEvent("error", { data: JSON.stringify({ ok: false, error: { code } }) })
    : new Event("error");

function Probe({ refreshGroups }: { refreshGroups: () => void }) {
  useGlobalEvents({ refreshGroups, refreshActors: () => undefined, selectedGroupId: "g1" });
  return null;
}

describe("useGlobalEvents and the page sounds", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;
  let refreshGroups = vi.fn<() => void>();

  beforeEach(async () => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    vi.useFakeTimers();
    FakeEventSource.instances = [];
    sound.leader = false;
    sound.listeners.clear();
    for (const fn of [sound.event, sound.auth, sound.open]) fn.mockReset();
    hidden = false;
    Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });
    refreshGroups = vi.fn<() => void>();
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    await act(async () => root.render(<Probe refreshGroups={refreshGroups} />));
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    vi.useRealTimers();
  });

  it("keeps the stream while hidden only on the page that plays sounds", () => {
    expect(live()).toHaveLength(1);
    setHidden(true);
    expect(live()).toHaveLength(0);

    setHidden(false);
    setLeader(true);
    setHidden(true);
    expect(live()).toHaveLength(1);
    expect(FakeEventSource.instances).toHaveLength(2);
  });

  it("opens the stream when a hidden page starts playing sounds and closes it when it stops", () => {
    setHidden(true);
    expect(live()).toHaveLength(0);
    setLeader(true);
    expect(live()).toHaveLength(1);
    setLeader(false);
    expect(live()).toHaveLength(0);
    // A visible page stays connected either way.
    setHidden(false);
    setLeader(true);
    setLeader(false);
    expect(live()).toHaveLength(1);
  });

  it("only plays sounds while hidden, then catches up the sidebar when shown", async () => {
    setLeader(true);
    const stream = live()[0];
    await act(async () => stream.open());
    refreshGroups.mockClear();
    setHidden(true);

    stream.emit("event", { kind: "group.update", group_id: "g1", id: "e1" });
    expect(sound.event).toHaveBeenCalledWith({ kind: "group.update", group_id: "g1", id: "e1" });
    expect(refreshGroups).not.toHaveBeenCalled();
    await act(async () => stream.open());
    expect(refreshGroups).not.toHaveBeenCalled();

    setHidden(false);
    expect(live()).toEqual([stream]);
    expect(refreshGroups).toHaveBeenCalledOnce();
  });

  it("leaves the catch-up to the reopened stream when it dropped while hidden", async () => {
    setLeader(true);
    const stream = live()[0];
    await act(async () => stream.open());
    refreshGroups.mockClear();
    setHidden(true);
    stream.emit("event", { kind: "group.update", group_id: "g1", id: "e1" });

    // The transport keeps the same stream while it reconnects.
    stream.readyState = 0;
    setHidden(false);
    expect(refreshGroups).not.toHaveBeenCalled();
    await act(async () => stream.open());
    expect(live()).toEqual([stream]);
    expect(refreshGroups).toHaveBeenCalledOnce();
  });

  it("keeps the stream for the transport to retry after three errors, polling the groups until it opens", async () => {
    const stream = live()[0];
    for (let i = 0; i < 3; i += 1) stream.onerror?.(error());
    expect(live()).toEqual([stream]);
    await vi.advanceTimersByTimeAsync(10_000);
    expect(refreshGroups).toHaveBeenCalledOnce();
    expect(FakeEventSource.instances).toEqual([stream]);

    await act(async () => stream.open());
    const calls = refreshGroups.mock.calls.length;
    await vi.advanceTimersByTimeAsync(120_000);
    expect(refreshGroups).toHaveBeenCalledTimes(calls);
  });

  it("does not fall back to polling while hidden, and clears a polling left from the foreground", async () => {
    const first = live()[0];
    first.onerror?.(error());
    first.onerror?.(error());
    first.onerror?.(error());
    expect(live()).toEqual([first]);
    expect(vi.getTimerCount()).toBe(1);

    setLeader(true);
    setHidden(true);
    expect(vi.getTimerCount()).toBe(0);
    const stream = live()[0];
    for (let i = 0; i < 5; i += 1) stream.onerror?.(error());
    expect(live()).toEqual([stream]);
    expect(vi.getTimerCount()).toBe(0);
    await vi.advanceTimersByTimeAsync(120_000);
    expect(refreshGroups).not.toHaveBeenCalled();
  });

  it("reports auth_required to the page sounds, and an open stream after it", async () => {
    const stream = live()[0];
    stream.onerror?.(error("global_stream_lagged"));
    stream.onerror?.(error());
    expect(sound.auth).not.toHaveBeenCalled();
    stream.onerror?.(error("auth_required"));
    expect(sound.auth).toHaveBeenCalledOnce();
    await act(async () => stream.open());
    expect(sound.open).toHaveBeenCalledOnce();
  });
});
