// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { usePendingSummary } from "./usePendingSummary";

const fetchSummary = vi.hoisted(() => vi.fn());
vi.mock("../../services/api/pendingReplies", () => ({ fetchPendingReplySummary: fetchSummary }));

type Value = ReturnType<typeof usePendingSummary>;
function Harness({
  enabled,
  groups,
  update,
}: {
  enabled: boolean;
  groups: string[];
  update: (v: Value) => void;
}) {
  const value = usePendingSummary(enabled, groups);
  update(value);
  return null;
}

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  fetchSummary.mockReset();
});
afterEach(() => vi.useRealTimers());

it("shows only allowed Groups and marks a failed refresh stale, then clears on lost authorization", async () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest: Value | undefined;
  const update = (value: Value) => (latest = value);
  fetchSummary.mockResolvedValueOnce({
    ok: true,
    result: {
      groups: [
        { group_id: "a", state: "fresh", pending: 2, revision: "r1" },
        { group_id: "b", state: "unknown", pending: null },
        { group_id: "secret", state: "fresh", pending: 7, revision: "r2" },
      ],
    },
  });
  try {
    await act(async () => root.render(<Harness enabled groups={["a", "b"]} update={update} />));
    expect(latest!.summaries.a).toMatchObject({ state: "fresh", pending: 2 });
    expect(latest!.summaries.b).toEqual({ state: "unknown", pending: null });
    expect(latest!.summaries.secret).toBeUndefined();

    fetchSummary.mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR" } });
    await act(async () => latest!.refresh());
    expect(latest!.summaries.a).toMatchObject({ state: "stale", pending: 2 });
    expect(latest!.summaries.b).toEqual({ state: "unknown", pending: null });

    fetchSummary.mockResolvedValueOnce({ ok: false, error: { code: "permission_denied" } });
    await act(async () => latest!.refresh());
    expect(latest!.summaries.a).toEqual({ state: "unknown", pending: null, accessDenied: true });
    await act(async () => root.render(<Harness enabled={false} groups={["a"]} update={update} />));
    expect(latest!.summaries).toEqual({});
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("marks a stalled read stale and lets the next poll recover", async () => {
  vi.useFakeTimers();
  // AbortSignal.timeout runs on a separate clock in the test environment.
  const timeout = vi.spyOn(AbortSignal, "timeout").mockImplementation((ms) => {
    const deadline = new AbortController();
    setTimeout(() => deadline.abort(), ms);
    return deadline.signal;
  });
  const root = createRoot(document.createElement("div"));
  let latest: Value | undefined;
  const update = (value: Value) => (latest = value);
  const response = (pending: number) => ({
    ok: true,
    result: { groups: [{ group_id: "a", state: "fresh", pending, revision: "r" + pending }] },
  });
  fetchSummary.mockResolvedValueOnce(response(1));
  fetchSummary.mockImplementationOnce(
    ({ signal }: RequestInit) =>
      new Promise((_, reject) => signal?.addEventListener("abort", () => reject(signal.reason))),
  );
  let finish!: (value: unknown) => void;
  fetchSummary.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
  try {
    await act(async () => root.render(<Harness enabled groups={["a"]} update={update} />));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(14_999);
    });
    expect(fetchSummary).toHaveBeenCalledTimes(2);
    expect(latest!.summaries.a).toMatchObject({ state: "fresh", pending: 1 });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(latest!.summaries.a).toMatchObject({ state: "stale", pending: 1 });
    expect(fetchSummary).toHaveBeenCalledTimes(3);
    expect(fetchSummary.mock.calls[2][0].signal.aborted).toBe(false);
    await act(async () => finish(response(2)));
    expect(latest!.summaries.a).toMatchObject({ state: "fresh", pending: 2 });
  } finally {
    timeout.mockRestore();
    await act(async () => root.unmount());
  }
});

it("marks a Group unread until its first read finishes, even when that read fails", async () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest: Value | undefined;
  const update = (value: Value) => (latest = value);
  let fail!: (value: unknown) => void;
  fetchSummary.mockReturnValueOnce(new Promise((resolve) => (fail = resolve)));
  try {
    await act(async () => root.render(<Harness enabled groups={["a"]} update={update} />));
    expect(latest!.summaries.a).toEqual({ state: "unknown", pending: null, unread: true });
    await act(async () => fail({ ok: false, error: { code: "NETWORK_ERROR" } }));
    expect(latest!.summaries.a).toEqual({ state: "unknown", pending: null });
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("marks every Group unknown and unsupported, never zero, when the daemon lacks the summary", async () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest: Value | undefined;
  const update = (value: Value) => (latest = value);
  fetchSummary.mockResolvedValueOnce({
    ok: true,
    result: { groups: [{ group_id: "a", state: "fresh", pending: 2, revision: "r1" }] },
  });
  try {
    await act(async () => root.render(<Harness enabled groups={["a", "b"]} update={update} />));
    expect(latest!.summaries.a).toMatchObject({ state: "fresh", pending: 2 });

    fetchSummary.mockResolvedValueOnce({
      ok: false,
      error: { code: "unknown_op", message: "unknown operation: user_reply_requests_summary" },
    });
    await act(async () => latest!.refresh());
    const unsupported = { state: "unknown", pending: null, daemonUnsupported: true };
    expect(latest!.summaries.a).toEqual(unsupported);
    expect(latest!.summaries.b).toEqual(unsupported);

    fetchSummary.mockResolvedValueOnce({
      ok: true,
      result: { groups: [{ group_id: "a", state: "fresh", pending: 1, revision: "r2" }] },
    });
    await act(async () => latest!.refresh());
    expect(latest!.summaries.a).toMatchObject({ state: "fresh", pending: 1 });
    expect(latest!.summaries.a.daemonUnsupported).toBeUndefined();
    expect(latest!.summaries.b).toEqual({ state: "unknown", pending: null });
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("discards an old asynchronous response after the permitted Group set changes", async () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest: Value | undefined;
  const update = (value: Value) => (latest = value);
  let finishOld!: (value: unknown) => void;
  fetchSummary.mockReturnValueOnce(new Promise((resolve) => (finishOld = resolve)));
  fetchSummary.mockResolvedValueOnce({
    ok: true,
    result: { groups: [{ group_id: "b", state: "fresh", pending: 1, revision: "new" }] },
  });
  try {
    await act(async () => root.render(<Harness enabled groups={["a"]} update={update} />));
    await act(async () => root.render(<Harness enabled groups={["b"]} update={update} />));
    expect(latest!.summaries.b).toMatchObject({ state: "fresh", pending: 1 });
    await act(async () =>
      finishOld({
        ok: true,
        result: { groups: [{ group_id: "a", state: "fresh", pending: 9, revision: "old" }] },
      }),
    );
    expect(latest!.summaries.a).toBeUndefined();
    expect(latest!.summaries.b).toMatchObject({ state: "fresh", pending: 1 });
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("validates unattended breakdowns strictly and preserves them across stale refreshes", async () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest: Value | undefined;
  const update = (value: Value) => (latest = value);
  fetchSummary.mockResolvedValueOnce({
    ok: true,
    result: {
      groups: [
        {
          group_id: "valid",
          state: "fresh",
          pending: 3,
          revision: "r1",
          unattended: { state: "fresh", needs_user: 1, with_chet: 2, unknown: 0 },
        },
        {
          group_id: "mismatch",
          state: "fresh",
          pending: 3,
          revision: "r2",
          unattended: { state: "fresh", needs_user: 1, with_chet: 1, unknown: 0 },
        },
        {
          group_id: "unknown",
          state: "fresh",
          pending: 2,
          revision: "r3",
          unattended: { state: "unknown", needs_user: null, with_chet: null, unknown: null },
        },
      ],
    },
  });
  try {
    await act(async () =>
      root.render(<Harness enabled groups={["valid", "mismatch", "unknown"]} update={update} />),
    );
    expect(latest!.summaries.valid.unattended).toEqual({
      state: "fresh",
      needsUser: 1,
      withChet: 2,
      unknown: 0,
    });
    expect(latest!.summaries.mismatch.unattended).toEqual({
      state: "unknown",
      needsUser: null,
      withChet: null,
      unknown: null,
    });
    expect(latest!.summaries.unknown.unattended).toEqual({
      state: "unknown",
      needsUser: null,
      withChet: null,
      unknown: null,
    });

    fetchSummary.mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR" } });
    await act(async () => latest!.refresh());
    expect(latest!.summaries.valid).toMatchObject({
      state: "stale",
      pending: 3,
      unattended: { state: "fresh", needsUser: 1, withChet: 2, unknown: 0 },
    });
    expect(latest!.summaries.mismatch).toMatchObject({
      state: "stale",
      pending: 3,
      unattended: { state: "unknown", needsUser: null, withChet: null, unknown: null },
    });
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("reads the tasks handed to the user apart from the requests, and never as zero when unreadable", async () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest: Value | undefined;
  const update = (value: Value) => (latest = value);
  const id = "b".repeat(32);
  const item = { task_id: "T7", title: "Push", assignee: null, rev: 4, user_instructions: [id] };
  fetchSummary.mockResolvedValueOnce({
    ok: true,
    result: {
      groups: [
        // Requests that cannot be counted leave the tasks usable.
        {
          group_id: "a",
          state: "unknown",
          pending: null,
          user_tasks: { state: "fresh", count: 1, items: [item] },
        },
        // Tasks that cannot be read leave the requests as they are.
        {
          group_id: "b",
          state: "fresh",
          pending: 2,
          revision: "r1",
          user_tasks: { state: "fresh", count: 2, items: [item] },
        },
        {
          group_id: "c",
          state: "fresh",
          pending: 1,
          revision: "r2",
          user_tasks: { state: "unknown", count: null, items: null },
        },
        // A daemon that does not list tasks.
        { group_id: "d", state: "fresh", pending: 0, revision: "r3" },
        // A member is named by its title; without one, by its ID.
        {
          group_id: "e",
          state: "fresh",
          pending: 0,
          revision: "r4",
          user_tasks: {
            state: "fresh",
            count: 2,
            items: [
              {
                ...item,
                task_id: "T8",
                assignee: "codex-1",
                assignee_title: "Codex",
                reply_target: { id: "codex-1", title: "Codex" },
              },
              {
                ...item,
                task_id: "T9",
                assignee: "codex-2",
                assignee_title: " ",
                reply_target: { id: "lead", title: null },
              },
            ],
          },
        },
        // Only a recipient the daemon names, with an ID, is taken.
        {
          group_id: "f",
          state: "fresh",
          pending: 0,
          revision: "r5",
          user_tasks: {
            state: "fresh",
            count: 3,
            items: [
              { ...item, task_id: "T10", reply_target: null },
              { ...item, task_id: "T11", reply_target: { id: " ", title: "Blank" } },
              { ...item, task_id: "T12", reply_target: "lead" },
            ],
          },
        },
      ],
    },
  });
  try {
    await act(async () =>
      root.render(<Harness enabled groups={["a", "b", "c", "d", "e", "f"]} update={update} />),
    );
    const listed = {
      state: "fresh",
      count: 1,
      items: [
        {
          taskId: "T7",
          title: "Push",
          assignee: null,
          assigneeName: null,
          rev: 4,
          instructions: [id],
          replyTarget: null,
        },
      ],
    };
    expect(latest!.summaries.a).toEqual({ state: "unknown", pending: null, tasks: listed });
    expect(latest!.summaries.b).toMatchObject({ state: "fresh", pending: 2 });
    expect(latest!.summaries.b.tasks).toEqual({ state: "unknown", count: null, items: null });
    expect(latest!.summaries.c.tasks).toEqual({ state: "unknown", count: null, items: null });
    expect(latest!.summaries.d).not.toHaveProperty("tasks");
    expect(latest!.summaries.e.tasks?.items?.map((task) => task.assigneeName)).toEqual([
      "Codex",
      "codex-2",
    ]);
    // A reply goes to the member the daemon names, shown by title, else by ID.
    expect(latest!.summaries.e.tasks?.items?.map((task) => task.replyTarget)).toEqual([
      { id: "codex-1", name: "Codex" },
      { id: "lead", name: "lead" },
    ]);
    expect(latest!.summaries.f.tasks?.items?.map((task) => task.replyTarget)).toEqual([
      null,
      null,
      null,
    ]);

    // A failed refresh keeps the last tasks, marked stale, like the requests.
    fetchSummary.mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR" } });
    await act(async () => latest!.refresh());
    expect(latest!.summaries.a).toEqual({
      state: "unknown",
      pending: null,
      tasks: { ...listed, state: "stale" },
    });
    expect(latest!.summaries.b).toMatchObject({ state: "stale", pending: 2 });
    expect(latest!.summaries.b.tasks).toEqual({ state: "unknown", count: null, items: null });

    // Lost authorization drops them with everything else.
    fetchSummary.mockResolvedValueOnce({ ok: false, error: { code: "permission_denied" } });
    await act(async () => latest!.refresh());
    expect(latest!.summaries.a).toEqual({ state: "unknown", pending: null, accessDenied: true });
  } finally {
    act(() => root.unmount());
    host.remove();
  }
});
