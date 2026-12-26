// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import type { LedgerEvent } from "../../types";

const daemon = vi.hoisted(() => ({
  news: {} as Record<string, string | null | undefined>,
  marked: [] as string[][],
  failing: false,
  denied: false,
}));
vi.mock("../../services/api/pendingReplies", () => ({
  fetchPendingReplySummary: async () => {
    if (daemon.denied) return { ok: false, error: { code: "permission_denied" } };
    const groups = Object.entries(daemon.news).map(([group_id, new_message_id]) => ({
      group_id,
      state: "fresh",
      pending: 0,
      revision: "r",
      new_message_id,
    }));
    return { ok: true, result: { groups } };
  },
  markMessageSeen: async (groupId: string, id: string) => {
    daemon.marked.push([groupId, id]);
    if (daemon.failing) return { ok: false, error: { code: "x" } };
    if (daemon.news[groupId] === id) daemon.news[groupId] = null;
    return { ok: true, result: { seen: true } };
  },
}));

const GROUPS = ["g1", "g2"];
let mod: {
  seen: typeof import("./useNewsSeen");
  dots: typeof import("./useVisiblePendingSummary");
  provider: typeof import("./PendingReplyProvider");
  composer: typeof import("../../stores/useComposerStore");
  ui: typeof import("../../stores/useUIStore");
  store: typeof import("../../stores/useGroupStore");
};
let host: HTMLElement;
let root: Root;
let onTop: string[] = [];
let open = "";

function Dot({ id }: { id: string }) {
  return <i data-dot={id}>{mod.dots.useGroupNews(id) ? "lit" : ""}</i>;
}
function Chat({ id }: { id: string }) {
  mod.seen.useNewsSeen(id);
  return null;
}
function Page({ id, rows }: { id: string; rows: string[] }) {
  return (
    <mod.provider.PendingReplyProvider enabled groupIds={GROUPS}>
      <Chat id={id} />
      {GROUPS.map((group) => (
        <Dot key={group} id={group} />
      ))}
      {rows.map((row) => (
        <div key={row} data-message-row="true" data-message-id={row} />
      ))}
    </mod.provider.PendingReplyProvider>
  );
}

/** What the page shows: the open Group, its rows, and which of them are on screen. */
async function show(id: string, rows: string[], visible = rows) {
  onTop = visible;
  if (id !== open) mod.store.useGroupStore.setState({ selectedGroupId: id });
  mod.store.useGroupStore.getState().setEvents(
    rows.map((row) => ({ id: row, kind: "chat.message" }) as LedgerEvent),
    id,
  );
  open = id;
  await act(async () => root.render(<Page id={id} rows={rows} />));
}
const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const touch = () => act(async () => void window.dispatchEvent(new Event("pointerdown")));
const lit = (id: string) => host.querySelector(`[data-dot="${id}"]`)?.textContent === "lit";
const openedByPage = (value: boolean) =>
  act(async () => mod.store.useGroupStore.setState({ openedByPage: value }));

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.resetModules();
  vi.useFakeTimers();
  mod = {
    seen: await import("./useNewsSeen"),
    dots: await import("./useVisiblePendingSummary"),
    provider: await import("./PendingReplyProvider"),
    composer: await import("../../stores/useComposerStore"),
    ui: await import("../../stores/useUIStore"),
    store: await import("../../stores/useGroupStore"),
  };
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  open = "";
  Object.assign(daemon, {
    news: { g1: null, g2: null },
    marked: [],
    failing: false,
    denied: false,
  });
  mod.ui.useUIStore.setState({ activeTab: "chat", chatObscuringViews: 0, isSmallScreen: false });
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  // There is no layout here. Each row gets its own place; only those on screen can be hit.
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    function (this: HTMLElement) {
      const id = this.dataset.messageId ?? "";
      return onTop.includes(id)
        ? new DOMRect(0, 10 + 50 * onTop.indexOf(id), 100, 40)
        : new DOMRect(0, 5000, 100, 40);
    },
  );
  document.elementFromPoint = (_x: number, y: number) =>
    document.querySelector(`[data-message-id="${onTop[Math.floor((y - 10) / 50)]}"]`);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("useNewsSeen", () => {
  it("counts opening the Group for what was already new, however late it is on screen", async () => {
    daemon.news.g1 = "m1";
    await show("g1", []);
    await wait(8000);
    expect(lit("g1")).toBe(true);
    await show("g1", ["m1"]);
    await wait(600);
    expect(daemon.marked).toEqual([["g1", "m1"]]);
    expect(lit("g1")).toBe(false);
  });

  it("does not count a Group that the page opened by itself", async () => {
    await show("g2", []);
    await wait(6000);
    daemon.news.g1 = "m1";
    await openedByPage(true);
    await show("g1", ["m1"]);
    await wait(60_000);
    expect(lit("g1")).toBe(true);
    expect(daemon.marked).toEqual([]);
    await touch();
    await wait(100);
    expect(lit("g1")).toBe(false);
    expect(daemon.marked).toEqual([["g1", "m1"]]);
  });

  it("leaves a message that came after the person's last action until the next one", async () => {
    await show("g1", ["m0"]);
    await wait(6000);
    await touch();
    // Even right after it: nobody did anything since.
    await wait(80);
    await show("g1", ["m0", "m1"]);
    daemon.news.g1 = "m1";
    await wait(60_000);
    expect(lit("g1")).toBe(true);
    expect(daemon.marked).toEqual([]);
    await touch();
    await wait(100);
    expect(lit("g1")).toBe(false);
    expect(daemon.marked).toEqual([["g1", "m1"]]);
  });

  it("never lights for what was read before the page learned that it is new", async () => {
    await show("g1", ["m0"]);
    await wait(6000);
    await show("g1", ["m0", "m1"]);
    await touch();
    // The next summary, up to five seconds later, is the first to call it new.
    daemon.news.g1 = "m1";
    for (let i = 0; i < 60; i += 1) {
      await wait(100);
      expect(lit("g1")).toBe(false);
    }
    expect(daemon.marked).toEqual([["g1", "m1"]]);
  });

  it("reports it for a Group the person has left meanwhile", async () => {
    await show("g1", ["m0", "m1"]);
    await wait(6000);
    daemon.news.g1 = "m1"; // The page has not asked since.
    await touch(); // The click that opens the other Group.
    await show("g2", ["n0"]);
    await wait(6000);
    expect(daemon.marked).toEqual([["g1", "m1"]]);
    expect(lit("g1")).toBe(false);
  });

  it("counts what a scroll brings on screen, also when it glides on after the touch", async () => {
    await show("g1", ["m0", "m1", "m2"], ["m0"]);
    await wait(6000);
    const scroll = () => act(async () => void window.dispatchEvent(new Event("touchmove")));
    // Not known to be new yet: the end of the scroll shows it.
    await scroll();
    onTop = ["m0", "m1"];
    await wait(600);
    daemon.news.g1 = "m1";
    await wait(6000);
    expect(daemon.marked).toEqual([["g1", "m1"]]);
    // Known to be new: it counts whenever it gets there.
    daemon.news.g1 = "m2";
    await wait(6000);
    expect(lit("g1")).toBe(true);
    await scroll();
    await wait(3000);
    expect(lit("g1")).toBe(true);
    onTop = ["m1", "m2"];
    await wait(600);
    expect(daemon.marked).toEqual([
      ["g1", "m1"],
      ["g1", "m2"],
    ]);
  });

  it("waits until the message is in front, in a focused page", async () => {
    daemon.news.g1 = "m1";
    vi.mocked(document.hasFocus).mockReturnValue(false);
    await show("g1", ["m1"]);
    await touch();
    await wait(6000);
    vi.mocked(document.hasFocus).mockReturnValue(true);
    onTop = [];
    await touch();
    await wait(6000);
    expect(daemon.marked).toEqual([]);
    onTop = ["m1"];
    await wait(600);
    expect(daemon.marked).toEqual([["g1", "m1"]]);
  });

  it("waits while another view covers the messages; coming back to them counts", async () => {
    mod.ui.useUIStore.setState({ chatObscuringViews: 1 });
    daemon.news.g1 = "m1";
    await show("g1", ["m1"]);
    await touch();
    await wait(6000);
    expect(daemon.marked).toEqual([]);
    await act(async () => mod.ui.useUIStore.setState({ chatObscuringViews: 0 }));
    await wait(600);
    expect(daemon.marked).toEqual([["g1", "m1"]]);
  });

  it("counts coming back for what is new by then, not for what comes later", async () => {
    await show("g1", ["m0", "m1", "m2"]);
    await wait(6000);
    daemon.news.g1 = "m1";
    await act(async () => void window.dispatchEvent(new Event("focus")));
    await wait(600);
    expect(daemon.marked).toEqual([["g1", "m1"]]);
    daemon.news.g1 = "m2";
    await wait(4000);
    await wait(4000);
    expect(daemon.marked).toHaveLength(1);
    expect(lit("g1")).toBe(true);
  });

  it("tells the daemon again with each summary until it is recorded", async () => {
    daemon.failing = true;
    daemon.news.g1 = "m1";
    await show("g1", ["m1"]);
    await wait(600);
    expect(daemon.marked).toHaveLength(1);
    await wait(15_000);
    expect(daemon.marked).toHaveLength(4);
    expect(lit("g1")).toBe(false);
    daemon.failing = false;
    await wait(5000);
    expect(daemon.news.g1).toBe(null);
    await wait(15_000);
    expect(daemon.marked).toHaveLength(5);
  });

  it.each(["at once", "after one who may not read here"])(
    "does not report what one person read for the next one on this page (%s)",
    async (when) => {
      await show("g1", ["m0", "m1"]);
      await wait(6000);
      await touch();
      // Somebody else signs in, in another window, before the next summary.
      vi.mocked(document.hasFocus).mockReturnValue(false);
      daemon.denied = when !== "at once";
      if (daemon.denied) await wait(6000);
      await act(async () => mod.composer.useComposerStore.getState().forgetPersonDrafts());
      daemon.denied = false;
      daemon.news.g1 = "m1";
      await wait(6000);
      expect(lit("g1")).toBe(true);
      expect(daemon.marked).toEqual([]);
      // That person comes to this page.
      vi.mocked(document.hasFocus).mockReturnValue(true);
      await act(async () => void window.dispatchEvent(new Event("focus")));
      await wait(600);
      expect(daemon.marked).toEqual([["g1", "m1"]]);
    },
  );

  it("keeps what was read only until a summary has answered for it", async () => {
    await show("g1", ["m0", "m1"]);
    await wait(6000);
    await touch();
    vi.mocked(document.hasFocus).mockReturnValue(false);
    await wait(6000);
    // The browser's credential changed in another window, and this page does not know yet.
    daemon.news.g1 = "m1";
    await wait(6000);
    expect(lit("g1")).toBe(true);
    expect(daemon.marked).toEqual([]);
  });

  it("does nothing when the daemon does not say what is new", async () => {
    daemon.news.g1 = undefined;
    await show("g1", ["m1"]);
    await touch();
    await wait(6000);
    expect(daemon.marked).toEqual([]);
    expect(lit("g1")).toBe(false);
  });
});
