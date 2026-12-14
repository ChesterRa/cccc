// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import type { LedgerEvent } from "../../types";
import { PendingSummaryContext } from "./context";
import {
  createPendingReplyStore,
  hasUnsentReplyDraft,
  PendingReplyStoreContext,
  replyKey,
} from "./store";
import { useLivePendingStatuses } from "./useLivePendingStatuses";
import type { Summary } from "./usePendingSummary";

const fetchStatuses = vi.hoisted(() => vi.fn());
vi.mock("../../services/api", () => ({ fetchLedgerStatuses: fetchStatuses }));

const event = (group: string): LedgerEvent => ({
  id: "request",
  group_id: group,
  kind: "chat.message",
  by: "peer",
  data: { to: ["user"], message_mode: "request_reply", text: "Question" },
});
type Statuses = ReturnType<typeof useLivePendingStatuses>;
function Harness({
  group,
  revision,
  state,
  update,
  events,
}: {
  group: string;
  revision: string;
  state: "fresh" | "stale";
  update: (result: Statuses) => void;
  events?: LedgerEvent[];
}) {
  return (
    <PendingSummaryContext.Provider
      value={{ summaries: { [group]: { state, pending: 1, revision } }, refresh: () => {} }}
    >
      <Consumer group={group} update={update} events={events} />
    </PendingSummaryContext.Provider>
  );
}
function Consumer({
  group,
  update,
  events,
}: {
  group: string;
  update: (result: Statuses) => void;
  events?: LedgerEvent[];
}) {
  update(useLivePendingStatuses(group, events ?? [event(group)], true));
  return null;
}

it("keeps a virtualized draft until its own outcome is known and protects an unconfirmed submission", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  fetchStatuses.mockReset();
  const host = document.createElement("div");
  const root = createRoot(host);
  const store = createPendingReplyStore();
  const held = () => hasUnsentReplyDraft(store.getState().entries);
  const key = replyKey("g", "request");
  const file = new File(["draft"], "answer.txt");
  const draft = { text: "in progress", selection: null, files: [file] };
  store.getState().setDraft(key, draft);
  const render = async (revision: string, events = [event("g")]) => {
    await act(async () =>
      root.render(
        <PendingReplyStoreContext.Provider value={store}>
          <Harness group="g" state="fresh" revision={revision} events={events} update={() => {}} />
        </PendingReplyStoreContext.Provider>,
      ),
    );
  };
  const status = (replied: boolean, cancelled: boolean) => ({
    user_request: { question: "none", requester: "available" },
    obligation_status: { user: { reply_requested: true, replied, cancelled, delivery_state: "" } },
  });
  const answer = (request: unknown) =>
    fetchStatuses.mockResolvedValueOnce({ ok: true, result: { statuses: { request } } });
  try {
    await render("v0", []);
    expect(held()).toBe(true);
    answer(undefined);
    await render("v1", [
      {
        ...event("g"),
        _user_request: { question: "none", requester: "available" },
        _obligation_status: status(true, false).obligation_status,
      },
    ]);
    expect(held()).toBe(true);
    answer(status(false, true));
    await render("v2");
    expect(held()).toBe(false);
    expect(store.getState().entries[key].draft.files).toEqual([file]);
    store.getState().setDraft(key, draft);
    store.getState().begin(key, { v: 1, text: draft.text }, [file], () => "same-id");
    store.getState().fail(key, "same-id", "unknown", true);
    answer(status(true, false));
    await render("v3");
    expect(held()).toBe(true);
    expect(store.getState().entries[key].attempt?.clientId).toBe("same-id");
    store.getState().complete(key, "same-id");
    expect(held()).toBe(false);
  } finally {
    await act(async () => root.unmount());
  }
});

it("keeps verified rows usable during a revision refresh but waits for new rows", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  fetchStatuses.mockReset();
  fetchStatuses.mockResolvedValueOnce({
    ok: true,
    result: {
      statuses: { request: { user_request: { question: "none", requester: "available" } } },
    },
  });
  let finish!: (response: unknown) => void;
  fetchStatuses.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest!: Statuses;
  const update = (result: Statuses) => (latest = result);
  try {
    await act(async () =>
      root.render(<Harness group="g" revision="v1" state="fresh" update={update} />),
    );
    expect(latest.request?.checking).toBe(false);
    await act(async () =>
      root.render(
        <Harness
          group="g"
          revision="v2"
          state="fresh"
          events={[
            event("g"),
            { ...event("g"), id: "new" },
            {
              ...event("g"),
              id: "outgoing",
              data: {
                to: ["user"],
                message_mode: "send",
                dst_group_id: "other",
                dst_message_mode: "request_reply",
                dst_to: ["someone"],
              },
            },
          ]}
          update={update}
        />,
      ),
    );
    expect(latest.request?.checking).toBe(false);
    expect(latest.new?.checking).toBe(true);
    expect(fetchStatuses.mock.calls[1][1]).toEqual(["new", "request"]);
    await act(async () =>
      finish({
        ok: true,
        result: {
          statuses: {
            request: { user_request: { question: "none", requester: "unavailable" } },
            new: { user_request: { question: "none", requester: "available" } },
          },
        },
      }),
    );
    expect(latest.request?.status?.user_request?.requester).toBe("unavailable");
    expect(latest.request?.checking).toBe(false);
    expect(latest.new?.checking).toBe(false);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("loads new messages in one batch and invalidates old-group or stale status", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  fetchStatuses.mockReset();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest!: Statuses;
  const update = (result: Statuses) => {
    latest = result;
  };
  let finishOld!: (response: unknown) => void;
  fetchStatuses.mockReturnValueOnce(
    new Promise((resolve) => {
      finishOld = resolve;
    }),
  );
  fetchStatuses.mockResolvedValueOnce({
    ok: true,
    result: {
      statuses: { request: { user_request: { question: "none", requester: "available" } } },
    },
  });
  try {
    await act(async () =>
      root.render(<Harness group="a" revision="v1" state="fresh" update={update} />),
    );
    // The first read has not finished: the request is not known to be unavailable yet.
    expect(latest.request).toEqual({ status: null, checking: true, settled: false });
    await act(async () =>
      root.render(<Harness group="b" revision="v2" state="fresh" update={update} />),
    );
    expect(latest.request?.status?.user_request?.requester).toBe("available");
    expect(latest.request?.checking).toBe(false);
    await act(async () =>
      finishOld({
        ok: true,
        result: {
          statuses: { request: { user_request: { question: "none", requester: "unsupported" } } },
        },
      }),
    );
    expect(latest.request?.status?.user_request?.requester).toBe("available");
    await act(async () =>
      root.render(<Harness group="b" revision="v2" state="stale" update={update} />),
    );
    expect(latest.request?.status?.user_request?.requester).toBe("available");
    expect(latest.request?.checking).toBe(true);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("retries a failed status read without requiring another ledger event", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  fetchStatuses.mockReset();
  fetchStatuses.mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR" } });
  fetchStatuses.mockResolvedValueOnce({
    ok: true,
    result: {
      statuses: { request: { user_request: { question: "none", requester: "available" } } },
    },
  });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest!: Statuses;
  try {
    await act(async () =>
      root.render(
        <Harness
          group="g"
          revision="v1"
          state="fresh"
          update={(value) => {
            latest = value;
          }}
        />,
      ),
    );
    // A failed read has finished: from now on a missing status reads as unavailable.
    expect(latest.request).toEqual({ status: null, checking: true, settled: true });
    await act(async () => vi.advanceTimersByTimeAsync(5000));
    expect(latest.request?.status?.user_request?.requester).toBe("available");
    expect(latest.request?.checking).toBe(false);
    expect(fetchStatuses).toHaveBeenCalledTimes(2);
  } finally {
    await act(async () => root.unmount());
    host.remove();
    vi.useRealTimers();
  }
});

it("waits for the first summary read; a failed, missing or uncovered one leaves requests unavailable", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  fetchStatuses.mockReset();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest!: Statuses;
  const render = (summary: Summary | undefined) =>
    act(async () =>
      root.render(
        <PendingSummaryContext.Provider
          value={{ summaries: summary ? { g: summary } : {}, refresh: () => {} }}
        >
          <Consumer group="g" update={(value) => (latest = value)} />
        </PendingSummaryContext.Provider>,
      ),
    );
  try {
    // A Group the summary does not cover is never read: no wait, the old reading applies.
    await render(undefined);
    expect(latest.request?.settled).toBeUndefined();
    // While its first summary read is out: still reading.
    await render({ state: "unknown", pending: null, unread: true });
    expect(latest.request?.settled).toBe(false);
    // The first read failed or left this Group out: no status read will come.
    await render({ state: "unknown", pending: null });
    expect(latest.request).toEqual({ status: null, checking: true, settled: true });
    await render({ state: "unknown", pending: null, accessDenied: true });
    expect(latest.request?.settled).toBe(true);
    expect(fetchStatuses).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});
