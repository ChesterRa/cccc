// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { beforeEach, expect, it, vi } from "vite-plus/test";
import type { LedgerEvent } from "../../types";

// Network boundary: the Group's message search.
const api = vi.hoisted(() => ({ searchChatMessages: vi.fn() }));
vi.mock("../../services/api", () => api);

import { MAX_TASK_SEARCH_PAGES, useTaskConversation } from "./useTaskConversation";
import { collectTaskConversation } from "./taskConversationModel";

type View = ReturnType<typeof useTaskConversation>;
let view: View;
function Probe({ taskId, instructions }: { taskId: string; instructions?: string }) {
  view = useTaskConversation("g1", taskId, instructions);
  return null;
}

const message = (id: string): LedgerEvent => ({
  id,
  kind: "chat.message",
  group_id: "g1",
  by: "worker",
  data: { text: `T98 ${id}` },
});
const page = (events: LedgerEvent[], hasMore: boolean) => ({
  ok: true,
  result: { events, has_more: hasMore, count: events.length },
});

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.clearAllMocks();
});

async function mount(taskId: string) {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const rerender = (next: string, instructions?: string) =>
    act(async () => root.render(<Probe taskId={next} instructions={instructions} />));
  await rerender(taskId);
  return { rerender };
}

it("reads nothing while no task is open", async () => {
  await mount("");
  expect(view.active).toBe(false);
  expect(api.searchChatMessages).not.toHaveBeenCalled();
});

it("reads every page of the history, oldest first", async () => {
  api.searchChatMessages
    .mockResolvedValueOnce(page([message("c"), message("d")], true))
    .mockResolvedValueOnce(page([message("a"), message("b")], false));
  await mount("T98");
  expect(api.searchChatMessages).toHaveBeenNthCalledWith(
    1,
    "g1",
    "",
    { taskId: "T98", includeTaskReplies: true, limit: 200, before: undefined },
    { signal: expect.any(AbortSignal) },
  );
  // The next page ends before the oldest message already read.
  expect(api.searchChatMessages).toHaveBeenNthCalledWith(
    2,
    "g1",
    "",
    { taskId: "T98", includeTaskReplies: true, limit: 200, before: "c" },
    { signal: expect.any(AbortSignal) },
  );
  expect(view.events.map((event) => event.id)).toEqual(["a", "b", "c", "d"]);
  expect(view).toMatchObject({ loaded: true, loading: false, error: false, truncated: false });
});

it("trusts replies only on pages the daemon marked as including them", async () => {
  // Neither reply's parent is loaded. The daemon was replaced between the two requests: the
  // newer page came from one that ignored the option, the older page from one that applied it.
  const reply = (id: string, parent: string): LedgerEvent => ({
    ...message(id),
    data: { text: "new file", reply_to: parent },
  });
  api.searchChatMessages
    .mockResolvedValueOnce(page([reply("unvouched", "elsewhere")], true))
    .mockResolvedValueOnce({
      ok: true,
      result: { events: [reply("traced", "task")], has_more: false, include_task_replies: true },
    });
  await mount("T98");
  expect(view.events.map((event) => event.id)).toEqual(["traced", "unvouched"]);
  expect([...view.serverMemberIds]).toEqual(["traced"]);
});

it("starts a live thread at an unnumbered instruction only on a confirmed page", async () => {
  const instruction = { ...message("root"), data: { text: "review this" } };
  api.searchChatMessages
    .mockResolvedValueOnce(page([{ ...instruction, id: "other" }], true))
    .mockResolvedValueOnce({
      ok: true,
      result: { events: [instruction], has_more: false, include_task_replies: true },
    });
  await mount("T98");
  const live = ["root", "other"].map((parent) => ({
    ...message(`reply-${parent}`),
    data: { reply_to: parent, text: "wait" },
  }));
  const thread = collectTaskConversation(view.events, live, "T98", view.serverMemberIds);
  expect([...thread.memberIds]).toEqual(["root", "reply-root"]);
});

it("reloads the same task when the listed instructions change", async () => {
  api.searchChatMessages
    .mockResolvedValueOnce(page([message("old")], false))
    .mockResolvedValueOnce(page([message("new")], false));
  const mounted = await mount("T98");
  await mounted.rerender("T98", "replacement");
  await mounted.rerender("T98", "replacement");
  expect(api.searchChatMessages).toHaveBeenCalledTimes(2);
  expect(view.events.map((event) => event.id)).toEqual(["new"]);
});

it("stops at the page limit and says the view is partial", async () => {
  let n = 0;
  api.searchChatMessages.mockImplementation(async () => page([message(`m${(n += 1)}`)], true));
  await mount("T98");
  expect(api.searchChatMessages).toHaveBeenCalledTimes(MAX_TASK_SEARCH_PAGES);
  expect(view.truncated).toBe(true);
  expect(view.loaded).toBe(true);
});

it("reports a failed read and reads again on retry", async () => {
  api.searchChatMessages.mockResolvedValueOnce({ ok: false, error: { message: "down" } });
  await mount("T98");
  expect(view).toMatchObject({ error: true, loading: false, loaded: false });
  api.searchChatMessages.mockResolvedValueOnce(page([message("a")], false));
  await act(async () => view.refresh());
  expect(view).toMatchObject({ error: false, loaded: true });
  expect(view.events.map((event) => event.id)).toEqual(["a"]);
});

it("drops a slow answer for a task the view has left", async () => {
  let release!: (value: unknown) => void;
  api.searchChatMessages.mockImplementationOnce(
    () => new Promise((resolve) => (release = resolve)),
  );
  const mounted = await mount("T98");
  const firstSignal = api.searchChatMessages.mock.calls[0][3].signal as AbortSignal;
  api.searchChatMessages.mockResolvedValueOnce(page([message("other")], false));
  await mounted.rerender("T99");
  expect(firstSignal.aborted).toBe(true);
  await act(async () => release(page([message("stale")], true)));
  expect(api.searchChatMessages).toHaveBeenCalledTimes(2);
  expect(view.events.map((event) => event.id)).toEqual(["other"]);
});
