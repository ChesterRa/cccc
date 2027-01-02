// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import { PendingSummaryContext } from "./context";
import { pendingReplyView } from "./model";
import {
  createPendingReplyStore,
  hasUnsentReplyDraft,
  PendingReplyStoreContext,
  replyKey,
} from "./store";
import { usePendingPages } from "./usePendingPages";
import type { LedgerEvent } from "../../types";

const mocks = vi.hoisted(() => ({ page: vi.fn(), statuses: vi.fn() }));
vi.mock("../../services/api/pendingReplies", () => ({ fetchPendingReplies: mocks.page }));
vi.mock("../../services/api", () => ({ fetchLedgerStatuses: mocks.statuses }));

const request = (id: string, group = "g"): LedgerEvent => ({
  id,
  group_id: group,
  kind: "chat.message",
  by: "peer",
  data: { to: ["user"], message_mode: "request_reply", text: id },
});
const status = (closed = false) => ({
  obligation_status: {
    user: { reply_requested: true, replied: closed, cancelled: false, delivery_state: "" },
  },
  user_request: { question: "none", requester: "available" },
});
const page = (ids: string[], next: string | null, group = "g") => ({
  ok: true,
  result: {
    events: ids.map((id) => request(id, group)),
    statuses: Object.fromEntries(ids.map((id) => [id, status()])),
    has_more: !!next,
    before: next,
    total: ids.length,
  },
});
type Result = ReturnType<typeof usePendingPages>;

function Harness({ group, update }: { group: string; update: (value: Result) => void }) {
  const value = usePendingPages(group, true);
  update(value);
  return null;
}
function Wrapper({
  group,
  revision,
  update,
}: {
  group: string;
  revision?: string;
  update: (value: Result) => void;
}) {
  return (
    <PendingSummaryContext.Provider
      value={{
        summaries: { [group]: { state: "fresh", pending: 1, revision } },
        refresh: () => {},
      }}
    >
      <Harness group={group} update={update} />
    </PendingSummaryContext.Provider>
  );
}

it("uses the full paged projection, retains a newly closed row, and rebases an invalid cursor", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.page.mockReset();
  mocks.statuses.mockReset();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest!: Result;
  const update = (value: Result) => {
    latest = value;
  };
  mocks.page.mockResolvedValueOnce(page(["new"], "cursor-1"));
  try {
    await act(async () => root.render(<Wrapper group="g" update={update} />));
    expect(latest.events.map((event) => event.id)).toEqual(["new"]);
    mocks.page.mockResolvedValueOnce(page(["old"], null));
    await act(async () => latest.loadMore());
    expect(latest.events.map((event) => event.id)).toEqual(["old", "new"]);
    expect(await latest.loadMore()).toBe(false);

    mocks.page.mockResolvedValueOnce(page(["newer"], "cursor-2"));
    mocks.statuses.mockResolvedValueOnce({
      ok: true,
      result: { statuses: { old: status(true), new: status() } },
    });
    await act(async () => root.render(<Wrapper group="g" revision="changed" update={update} />));
    expect(latest.events.map((event) => event.id)).toEqual(["old", "new", "newer"]);
    expect(pendingReplyView(latest.events[0])?.state).toBe("answered");
    expect(latest.hasMore).toBe(true);

    mocks.page.mockResolvedValueOnce({ ok: false, error: { code: "cursor_stale" } });
    mocks.page.mockResolvedValueOnce(page(["newer"], "cursor-3"));
    mocks.statuses.mockResolvedValueOnce({
      ok: true,
      result: { statuses: { old: status(true), new: status() } },
    });
    await act(async () => latest.loadMore());
    expect(latest.events.map((event) => event.id)).toEqual(["old", "new", "newer"]);
    expect(latest.before).toBe("cursor-3");
    expect(pendingReplyView(latest.events[0])?.state).toBe("answered");
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("releases an answered draft even when the inbox no longer renders its card", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.page
    .mockReset()
    .mockResolvedValueOnce(page(["r"], null))
    .mockResolvedValueOnce(page([], null));
  mocks.statuses
    .mockReset()
    .mockResolvedValueOnce({ ok: true, result: { statuses: { r: status(true) } } });
  const store = createPendingReplyStore();
  const key = replyKey("g", "r");
  const host = document.createElement("div");
  const root = createRoot(host);
  const render = async (revision: string) => {
    await act(async () =>
      root.render(
        <PendingReplyStoreContext.Provider value={store}>
          <Wrapper group="g" revision={revision} update={() => {}} />
        </PendingReplyStoreContext.Provider>,
      ),
    );
  };
  try {
    await render("v1");
    store.getState().setDraft(key, { selection: null, text: "retained" });
    expect(hasUnsentReplyDraft(store.getState().entries)).toBe(true);
    await render("v2");
    expect(hasUnsentReplyDraft(store.getState().entries)).toBe(false);
    expect(store.getState().entries[key].draft.text).toBe("retained");
  } finally {
    await act(async () => root.unmount());
  }
});

it("does not leak late data from a previous Group, or claim a failed status is current", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.page.mockReset();
  mocks.statuses.mockReset();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest!: Result;
  const update = (value: Result) => {
    latest = value;
  };
  let finish!: (response: unknown) => void;
  mocks.page.mockReturnValueOnce(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  mocks.page.mockResolvedValueOnce(page(["b1"], null, "b"));
  try {
    await act(async () => root.render(<Wrapper group="a" update={update} />));
    await act(async () => root.render(<Wrapper group="b" update={update} />));
    await act(async () => finish(page(["a1"], null, "a")));
    expect(latest.events.map((event) => event.id)).toEqual(["b1"]);
    mocks.page.mockResolvedValueOnce({ ok: false, error: { code: "network_error" } });
    await act(async () => latest.refresh());
    expect(latest.error).toBe(true);
    expect(latest.daemonUnsupported).toBe(false);
    expect(pendingReplyView(latest.events[0])?.state).toBe("unknown");
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("reports a daemon without the operation apart from other failures, until a read succeeds", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.page.mockReset();
  mocks.statuses.mockReset();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest!: Result;
  const update = (value: Result) => {
    latest = value;
  };
  mocks.page.mockResolvedValueOnce({
    ok: false,
    error: { code: "unknown_op", message: "unknown operation: user_reply_requests" },
  });
  try {
    await act(async () => root.render(<Wrapper group="g" update={update} />));
    expect(latest.error).toBe(true);
    expect(latest.daemonUnsupported).toBe(true);
    expect(latest.events).toEqual([]);

    mocks.page.mockResolvedValueOnce(page(["r1"], null));
    await act(async () => latest.refresh());
    expect(latest.error).toBe(false);
    expect(latest.daemonUnsupported).toBe(false);
    expect(latest.events.map((event) => event.id)).toEqual(["r1"]);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("fills a gap between retained older rows and a newer head in ledger order", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.page.mockReset();
  mocks.statuses.mockReset();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest!: Result;
  const update = (value: Result) => (latest = value);
  mocks.page.mockResolvedValueOnce(page(["a", "b"], null));
  try {
    await act(async () => root.render(<Wrapper group="g" update={update} />));
    mocks.page.mockResolvedValueOnce(page(["f", "g"], "cursor-1"));
    mocks.statuses.mockResolvedValueOnce({
      ok: true,
      result: { statuses: { a: status(), b: status() } },
    });
    await act(async () => root.render(<Wrapper group="g" revision="new" update={update} />));
    expect(latest.events.map((event) => event.id)).toEqual(["a", "b", "f", "g"]);

    mocks.page.mockResolvedValueOnce(page(["d", "e"], "cursor-2"));
    await act(async () => latest.loadMore());
    expect(latest.events.map((event) => event.id)).toEqual(["a", "b", "d", "e", "f", "g"]);

    mocks.page.mockResolvedValueOnce(page(["b", "c"], null));
    await act(async () => latest.loadMore());
    expect(latest.events.map((event) => event.id)).toEqual(["a", "b", "c", "d", "e", "f", "g"]);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("reads a Group once when it opens with a revision already known", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.page.mockReset();
  mocks.statuses.mockReset();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest!: Result;
  const update = (value: Result) => (latest = value);
  mocks.page.mockResolvedValue(page(["r1"], null));
  try {
    await act(async () => root.render(<Wrapper group="g" revision="r1" update={update} />));
    expect(latest.events.map((event) => event.id)).toEqual(["r1"]);
    expect(mocks.page).toHaveBeenCalledTimes(1);
    // A later revision is still read.
    await act(async () => root.render(<Wrapper group="g" revision="r2" update={update} />));
    expect(mocks.page).toHaveBeenCalledTimes(2);
  } finally {
    mocks.page.mockReset();
    await act(async () => root.unmount());
    host.remove();
  }
});

it("keeps rows from a failed read unverified through a retry, until a head read succeeds", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.page.mockReset();
  mocks.statuses.mockReset();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest!: Result;
  const update = (value: Result) => (latest = value);
  mocks.page.mockResolvedValueOnce(page(["r1"], "cursor-1"));
  try {
    await act(async () => root.render(<Wrapper group="g" revision="r1" update={update} />));
    expect(latest.unverified).toBe(false);

    mocks.page.mockResolvedValueOnce({ ok: false, error: { code: "network_error" } });
    await act(async () => latest.refresh());
    expect(latest.error).toBe(true);
    expect(latest.unverified).toBe(true);

    // While the retry is on its way the error is cleared, but the kept rows are not verified.
    let finish!: (response: unknown) => void;
    mocks.page.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
    await act(async () => latest.refresh());
    expect(latest.loading).toBe(true);
    expect(latest.error).toBe(false);
    expect(latest.unverified).toBe(true);
    await act(async () => finish(page(["r1"], "cursor-1")));
    expect(latest.unverified).toBe(false);
    expect(pendingReplyView(latest.events[0])?.state).toBe("pending");

    // An older page adds rows without rechecking the kept ones.
    mocks.page.mockResolvedValueOnce({ ok: false, error: { code: "network_error" } });
    await act(async () => latest.refresh());
    mocks.page.mockResolvedValueOnce(page(["r0"], null));
    await act(async () => latest.loadMore());
    expect(latest.events.map((event) => event.id)).toEqual(["r0", "r1"]);
    expect(latest.error).toBe(false);
    expect(latest.unverified).toBe(true);
    mocks.page.mockResolvedValueOnce(page(["r1"], null));
    mocks.statuses.mockResolvedValueOnce({ ok: true, result: { statuses: { r0: status() } } });
    await act(async () => latest.refresh());
    expect(latest.unverified).toBe(false);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("drops the rows on screen when the Group refuses the page or status read", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.page.mockReset();
  mocks.statuses.mockReset();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest!: Result;
  const update = (value: Result) => (latest = value);
  mocks.page.mockResolvedValueOnce(page(["r1"], null));
  try {
    await act(async () => root.render(<Wrapper group="g" revision="r1" update={update} />));
    mocks.page.mockResolvedValueOnce({ ok: false, error: { code: "permission_denied" } });
    await act(async () => latest.refresh());
    expect(latest.accessDenied).toBe(true);
    expect(latest.events).toEqual([]);

    mocks.page.mockResolvedValueOnce(page(["r1", "r2"], null));
    await act(async () => latest.refresh());
    expect(latest.accessDenied).toBe(false);
    expect(latest.events.map((event) => event.id)).toEqual(["r1", "r2"]);
    // The kept row r1 needs a status read, and that read is refused.
    mocks.page.mockResolvedValueOnce(page(["r2"], null));
    mocks.statuses.mockResolvedValueOnce({ ok: false, error: { code: "forbidden" } });
    await act(async () => latest.refresh());
    expect(latest.accessDenied).toBe(true);
    expect(latest.events).toEqual([]);

    // Other failures keep the rows for context.
    mocks.page.mockResolvedValueOnce(page(["r2"], null));
    await act(async () => latest.refresh());
    mocks.page.mockResolvedValueOnce({ ok: false, error: { code: "network_error" } });
    await act(async () => latest.refresh());
    expect(latest.accessDenied).toBe(false);
    expect(latest.events.map((event) => event.id)).toEqual(["r2"]);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("keeps a restart asked for during a read, so a request woken elsewhere can be reached", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.page.mockReset();
  mocks.statuses.mockReset();
  const host = document.createElement("div");
  const root = createRoot(host);
  let latest!: Result;
  const newest = Array.from({ length: 50 }, (_, index) => `r${index + 2}`);
  function Now({ snoozed, revision }: { snoozed: string; revision: string }) {
    return (
      <PendingSummaryContext.Provider
        value={{ summaries: { g: { state: "fresh", pending: 51, revision } }, refresh: () => {} }}
      >
        <NowHarness snoozed={snoozed} />
      </PendingSummaryContext.Provider>
    );
  }
  function NowHarness({ snoozed }: { snoozed: string }) {
    latest = usePendingPages("g", true, "now", snoozed);
    return null;
  }
  // The oldest of 51 is snoozed: Now holds the 50 others and nothing older.
  mocks.page.mockResolvedValueOnce(page(newest, null));
  try {
    await act(async () => root.render(<Now snoozed='["r1"]' revision="v1" />));
    expect(mocks.page.mock.calls[0][3]).toBe("now");
    expect(latest.hasMore).toBe(false);

    // A refresh is on its way when another device wakes the oldest one.
    let release!: (value: unknown) => void;
    mocks.page.mockImplementationOnce(() => new Promise((resolve) => (release = resolve)));
    await act(async () => root.render(<Now snoozed='["r1"]' revision="v2" />));
    await act(async () => root.render(<Now snoozed="[]" revision="v2" />));
    mocks.page.mockResolvedValueOnce(page(newest, "cursor-1"));
    await act(async () => release(page(newest, null)));
    // The queued read starts over from the first page, so the oldest one is a page away.
    expect(latest.hasMore).toBe(true);
    expect(latest.before).toBe("cursor-1");
    mocks.page.mockResolvedValueOnce(page(["r1"], null));
    await act(async () => latest.loadMore());
    expect(latest.events.map((event) => event.id)).toEqual(["r1", ...newest]);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});
