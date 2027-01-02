import { afterEach, expect, it, vi } from "vite-plus/test";
import {
  answerPendingReply,
  fetchPendingReplies,
  fetchPendingReplySummary,
  markUserStepDone,
} from "./pendingReplies";

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("passes an opaque cursor and an exact answer without changing either", async () => {
  vi.stubGlobal("window", { location: { search: "" } });
  const fetch = vi
    .spyOn(globalThis, "fetch")
    .mockResolvedValue(new Response(JSON.stringify({ ok: true, result: {} }), { status: 200 }));
  await fetchPendingReplies("g/1", "opaque/+?=");
  const page = new URL(String(fetch.mock.calls[0]![0]), "http://localhost");
  expect(page.pathname).toBe("/api/v1/groups/g%2F1/reply-requests/pending");
  expect(page.searchParams.get("before")).toBe("opaque/+?=");
  expect(page.searchParams.get("limit")).toBe("50");

  await answerPendingReply("g/1", "event/1", "stable-id", { v: 1, text: "  🌸\n答复  " });
  const [path, init] = fetch.mock.calls[1]!;
  expect(path).toBe("/api/v1/groups/g%2F1/messages/event%2F1/reply-request/answer");
  expect(init?.method).toBe("POST");
  expect(JSON.parse(String(init?.body))).toEqual({
    client_id: "stable-id",
    answer: { v: 1, text: "  🌸\n答复  " },
  });
});

it("sends an answer with files as one upload, and refuses an oversized one before it starts", async () => {
  vi.stubGlobal("window", { location: { search: "" } });
  const fetch = vi
    .spyOn(globalThis, "fetch")
    .mockResolvedValue(new Response(JSON.stringify({ ok: true, result: {} }), { status: 200 }));
  const file = new File(["plan"], "plan.txt", { type: "text/plain" });
  await answerPendingReply("g/1", "event/1", "stable-id", { v: 2, option_id: "A", note: "n" }, [
    file,
  ]);
  const [path, init] = fetch.mock.calls[0]!;
  expect(path).toBe("/api/v1/groups/g%2F1/messages/event%2F1/reply-request/answer_upload");
  expect(init?.method).toBe("POST");
  const form = init?.body as FormData;
  expect([...form.keys()]).toEqual(["client_id", "answer", "files"]);
  expect(form.get("client_id")).toBe("stable-id");
  expect(JSON.parse(String(form.get("answer")))).toEqual({ v: 2, option_id: "A", note: "n" });
  expect((form.getAll("files") as File[]).map((item) => item.name)).toEqual(["plan.txt"]);

  fetch.mockClear();
  const huge = { name: "huge.bin", size: 101 * 1024 * 1024 } as File;
  const refused = await answerPendingReply("g", "e", "id-2", { v: 1, option_id: "A" }, [huge]);
  expect(refused).toMatchObject({ ok: false, error: { code: "attachment_too_large" } });
  expect(fetch).not.toHaveBeenCalled();
});

it("reads a fresh principal-filtered summary without browser caching", async () => {
  vi.stubGlobal("window", { location: { search: "" } });
  const fetch = vi
    .spyOn(globalThis, "fetch")
    .mockResolvedValue(
      new Response(JSON.stringify({ ok: true, result: { groups: [] } }), { status: 200 }),
    );
  await fetchPendingReplySummary();
  expect(fetch.mock.calls[0]![0]).toBe("/api/v1/reply-requests/summary");
  expect(fetch.mock.calls[0]![1]?.cache).toBe("no-store");
});

it("counts a step as marked only from its own receipt, never from an empty or foreign answer", async () => {
  vi.stubGlobal("window", { location: { search: "" } });
  const answer = (body: string, status = 200) =>
    vi.spyOn(globalThis, "fetch").mockResolvedValueOnce(new Response(body, { status }));
  const receipt = { task_id: "T5", rev: 4, notification: "recorded" };
  const result = (value: unknown) => JSON.stringify({ ok: true, result: value });

  answer(result(receipt));
  const marked = await markUserStepDone("g/1", "T5", 3);
  expect(marked).toEqual({ ok: true, result: receipt });
  const [path, init] = vi.mocked(globalThis.fetch).mock.calls[0]!;
  expect(path).toBe("/api/v1/groups/g%2F1/tasks/T5/user-step-done");
  expect(JSON.parse(String(init?.body))).toEqual({ if_task_rev: 3 });
  // A mark that never answers gives the row back: the list read again decides.
  expect(init?.signal).toBeInstanceOf(AbortSignal);
  answer(result({ ...receipt, notification: "failed" }));
  expect((await markUserStepDone("g/1", "T5", 3)).ok).toBe(true);

  // An empty 200, no result, another task, no later revision, or an unknown notice result.
  for (const body of [
    "",
    result(null),
    result("done"),
    result({ ...receipt, task_id: "T6" }),
    result({ ...receipt, rev: 3 }),
    result({ ...receipt, rev: "4" }),
    result({ ...receipt, notification: "skipped" }),
    result({ task_id: "T5", rev: 4 }),
  ]) {
    answer(body);
    expect(await markUserStepDone("g/1", "T5", 3), body).toMatchObject({
      ok: false,
      error: { code: "unconfirmed_receipt" },
    });
  }

  // A refusal keeps its own code: the page reads the list again either way.
  answer(JSON.stringify({ ok: false, error: { code: "task_conflict", message: "stale" } }), 409);
  expect(await markUserStepDone("g/1", "T5", 3)).toMatchObject({
    ok: false,
    error: { code: "task_conflict" },
  });
});
