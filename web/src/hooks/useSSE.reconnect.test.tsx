// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import { useGroupStore, useModalStore } from "../stores";
import type { GroupPresentation } from "../types";
import * as api from "../services/api";
import { useSSE } from "./useSSE";

const fixtures = vi.hoisted(() => ({
  sources: [] as Array<{
    url: string;
    onopen: (() => void) | null;
    onerror: (() => void) | null;
    close: () => void;
    addEventListener: () => void;
  }>,
}));
vi.mock("../services/realtime/eventStream", () => ({
  openEventStream: (url: string) => {
    const source = { url, onopen: null, onerror: null, close: vi.fn(), addEventListener: vi.fn() };
    fixtures.sources.push(source);
    return source;
  },
}));
vi.mock("./sse/reconcileLedgerTail", () => ({
  reconcileLedgerTail: vi.fn().mockResolvedValue(""),
}));
vi.mock("../services/api", () => ({
  withAuthToken: (path: string) => path,
  fetchGroup: vi.fn().mockResolvedValue({ ok: false }),
  fetchContext: vi.fn().mockResolvedValue({ ok: false }),
  fetchPresentation: vi.fn(),
  invalidateContextRead: vi.fn(),
}));

it("refreshes actor unread on a socket reopening the same initially connected ledger subscription", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  fixtures.sources.length = 0;
  const original = useGroupStore.getState();
  const refreshActors = vi.fn().mockResolvedValue(undefined);
  useGroupStore.setState({ selectedGroupId: "g", actors: [], chatByGroup: {}, refreshActors });
  let connection: ReturnType<typeof useSSE>;
  function Probe() {
    connection = useSSE({
      activeTabRef: { current: "chat" },
      chatAtBottomRef: { current: false },
      actorsRef: { current: [] },
    });
    return null;
  }
  const host = document.createElement("div");
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Probe />));
    await act(async () => connection!.connectStream("g"));
    const ledger = fixtures.sources.find((source) => source.url.includes("/ledger/stream"));
    expect(ledger).toBeTruthy();
    await act(async () => {
      ledger!.onopen!();
      await Promise.resolve();
    });
    expect(refreshActors).toHaveBeenCalledWith("g", { includeUnread: true });
    refreshActors.mockClear();
    await act(async () => {
      ledger!.onopen!();
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(refreshActors).toHaveBeenCalledWith("g", { includeUnread: true });
  } finally {
    await act(async () => root.unmount());
    useGroupStore.setState(original, true);
  }
});

it("shows and marks what was published or cleared while the page was away", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  fixtures.sources.length = 0;
  const original = useGroupStore.getState();
  const originalModal = useModalStore.getState();
  // One entry per slot: the time its card was published, or nothing for an empty slot.
  const board = (...times: string[]): GroupPresentation => ({
    v: 1,
    slots: times.map((published_at, i) => ({
      slot_id: `slot-${i + 1}`,
      index: i + 1,
      card: published_at
        ? { slot_id: "", title: "", card_type: "file", published_by: "", published_at, content: {} }
        : null,
    })),
  });
  const served = (presentation: GroupPresentation) =>
    vi
      .mocked(api.fetchPresentation)
      .mockResolvedValue({ ok: true, result: { group_id: "g", presentation } } as Awaited<
        ReturnType<typeof api.fetchPresentation>
      >);
  const marks = () => Object.keys(useModalStore.getState().presentationAttention.g || {});
  useGroupStore.setState({
    selectedGroupId: "g",
    actors: [],
    chatByGroup: {},
    refreshActors: vi.fn().mockResolvedValue(undefined),
    groupPresentation: board("1", "1", "1", ""),
  });
  useModalStore.setState({ presentationAttention: { g: { "slot-3": true } } });
  let connection: ReturnType<typeof useSSE>;
  function Probe() {
    connection = useSSE({
      activeTabRef: { current: "chat" },
      chatAtBottomRef: { current: false },
      actorsRef: { current: [] },
    });
    return null;
  }
  const root = createRoot(document.createElement("div"));
  const open = () =>
    act(async () => {
      fixtures.sources.find((source) => source.url.includes("/ledger/stream"))!.onopen!();
      await new Promise((resolve) => setTimeout(resolve));
    });
  try {
    await act(async () => root.render(<Probe />));
    await act(async () => connection!.connectStream("g"));
    await open();
    expect(marks()).toEqual(["slot-3"]);
    // Kept, replaced, cleared, new.
    const now = board("1", "2", "", "2");
    served(now);
    await open();
    expect(useGroupStore.getState().groupPresentation).toEqual(now);
    expect(marks().sort()).toEqual(["slot-2", "slot-4"]);
    // Nothing new since: a mark the person cleared stays cleared.
    useModalStore.setState({ presentationAttention: {} });
    await open();
    expect(marks()).toEqual([]);
  } finally {
    await act(async () => root.unmount());
    useGroupStore.setState(original, true);
    useModalStore.setState(originalModal, true);
  }
});
