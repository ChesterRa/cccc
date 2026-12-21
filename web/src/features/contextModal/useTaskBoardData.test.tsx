// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import * as api from "../../services/api";
import type { TaskPageResult, TaskPagesResult, TaskPageStatus } from "../../services/api";
import { useTaskBoardData } from "./useTaskBoardData";
import type { UseTaskBoardDataOptions } from "./taskBoardData";

vi.mock("../../services/api", () => ({
  fetchTaskPage: vi.fn(),
  fetchTaskPages: vi.fn(),
  fetchTaskById: vi.fn(),
}));

type PagesResponse = Awaited<ReturnType<typeof api.fetchTaskPages>>;

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

function pages(counts: Partial<Record<TaskPageStatus, number>>): PagesResponse {
  const facets: TaskPagesResult["facets"] = {
    statusCounts: {},
    blocked: 0,
    waitingUser: 0,
    pendingHandoffs: 0,
    unassigned: 0,
    assignees: [],
  };
  const result: TaskPagesResult = { pages: {}, tasksVersion: "tasksv:1", facets, taskIndex: [] };
  for (const status of ["planned", "active", "done", "archived"] as const) {
    result.pages[status] = {
      tasks: [],
      count: 0,
      totalCount: counts[status] || 0,
      totalCountKnown: true,
      offset: 0,
      limit: 30,
      hasMore: false,
      tasksVersion: result.tasksVersion,
      facets,
    } satisfies TaskPageResult;
  }
  return { ok: true, result };
}

let board: ReturnType<typeof useTaskBoardData> | null = null;
function Probe({ options }: { options: UseTaskBoardDataOptions }) {
  board = useTaskBoardData(options);
  return <div>{board.matchingCount ?? "unknown"}</div>;
}

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  vi.mocked(api.fetchTaskPages).mockReset();
  vi.mocked(api.fetchTaskPage).mockReset();
  vi.mocked(api.fetchTaskById).mockReset();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  board = null;
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.useRealTimers();
});

it("shows only counts for the currently completed query, without retained tasks inflating them", async () => {
  const next = deferred<PagesResponse>();
  const archived = deferred<PagesResponse>();
  vi.mocked(api.fetchTaskPages)
    .mockResolvedValueOnce(pages({ planned: 1, done: 2 }))
    .mockReturnValueOnce(next.promise)
    .mockReturnValueOnce(archived.promise);
  const options: UseTaskBoardDataOptions = {
    groupId: "g-test",
    isOpen: true,
    query: "needle",
    assignee: "__all__",
    filter: "all",
    includeArchived: false,
    selectedTaskId: "T99",
  };
  const render = async (changes: Partial<UseTaskBoardDataOptions> = {}) =>
    act(async () => root.render(<Probe options={{ ...options, ...changes }} />));

  await render();
  expect(board?.matchingCount).toBe(3);
  expect(board?.searchQuery).toBe("needle");
  await render({ query: "new query" });
  // The old result is hidden immediately, before the 250ms search debounce.
  expect(board?.matchingCount).toBeNull();
  // The search being requested, which cards quote, waits for typing to pause.
  expect(board?.searchQuery).toBe("needle");
  await act(async () => vi.advanceTimersByTimeAsync(250));
  expect(board?.searchQuery).toBe("new query");
  expect(board?.matchingCount).toBeNull();
  await act(async () => next.resolve(pages({})));
  expect(board?.matchingCount).toBe(0);

  vi.mocked(api.fetchTaskById).mockResolvedValueOnce({
    ok: true,
    result: {
      task: { id: "T99", title: "Open but not a match", status: "active" },
      tasksVersion: "tasksv:1",
      deleteInfo: { allowed: true, total: 1, reason: "" },
    },
  });
  await act(async () => {
    await board?.loadTaskDetail("T99");
  });
  expect(board?.board.active.map((task) => task.id)).toEqual(["T99"]);
  expect(board?.columns.active).toMatchObject({ totalCount: 0, items: [] });
  expect(board?.matchingCount).toBe(0);

  await render({ query: "new query", includeArchived: true });
  expect(board?.matchingCount).toBeNull();
  await act(async () => archived.resolve(pages({ active: 2, archived: 4 })));
  expect(board?.matchingCount).toBe(6);
});

it("does not present an old count after a new request fails or the group changes", async () => {
  vi.mocked(api.fetchTaskPages)
    .mockResolvedValueOnce(pages({ active: 2 }))
    .mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR", message: "offline" } });
  const options: UseTaskBoardDataOptions = {
    groupId: "g-one",
    isOpen: true,
    query: "",
    assignee: "__all__",
    filter: "blocked",
    includeArchived: false,
  };
  await act(async () => root.render(<Probe options={options} />));
  expect(board?.matchingCount).toBe(2);
  await act(async () => root.render(<Probe options={{ ...options, groupId: "g-two" }} />));
  expect(board?.error).toBe("offline");
  expect(board?.matchingCount).toBeNull();
});

it("does not present a precise count if a page's count was not supplied", async () => {
  const response = pages({ active: 2 });
  if (!response.ok || !response.result.pages.done) throw new Error("test fixture");
  response.result.pages.done.totalCountKnown = false;
  vi.mocked(api.fetchTaskPages).mockResolvedValueOnce(response);
  await act(async () =>
    root.render(
      <Probe
        options={{
          groupId: "g-one",
          isOpen: true,
          query: "test",
          assignee: "__all__",
          filter: "all",
          includeArchived: false,
        }}
      />,
    ),
  );
  expect(board?.error).toBe("");
  expect(board?.matchingCount).toBeNull();
});

it("does not attribute a filtered response for the old debounced search to new input", async () => {
  const oldQueryWithFilter = deferred<PagesResponse>();
  const newQueryWithFilter = deferred<PagesResponse>();
  vi.mocked(api.fetchTaskPages)
    .mockResolvedValueOnce(pages({ planned: 1 }))
    .mockReturnValueOnce(oldQueryWithFilter.promise)
    .mockReturnValueOnce(newQueryWithFilter.promise);
  const options: UseTaskBoardDataOptions = {
    groupId: "g-one",
    isOpen: true,
    query: "old",
    assignee: "__all__",
    filter: "all",
    includeArchived: false,
  };
  await act(async () => root.render(<Probe options={options} />));
  expect(board?.matchingCount).toBe(1);
  await act(async () =>
    root.render(<Probe options={{ ...options, query: "new", filter: "blocked" }} />),
  );
  await act(async () => oldQueryWithFilter.resolve(pages({ planned: 2 })));
  expect(board?.matchingCount).toBeNull();
  await act(async () => vi.advanceTimersByTimeAsync(250));
  await act(async () => newQueryWithFilter.resolve(pages({ active: 4 })));
  expect(board?.matchingCount).toBe(4);
});

function plannedPage(ids: string[], total = ids.length, version = "tasksv:1") {
  const response = pages({ planned: total });
  if (!response.ok || !response.result.pages.planned) throw new Error("missing planned page");
  response.result.tasksVersion = version;
  for (const page of Object.values(response.result.pages)) page.tasksVersion = version;
  const page = response.result.pages.planned;
  page.tasks = ids.map((id) => ({ id, title: id, status: "planned", rev: 1 }));
  page.count = ids.length;
  page.hasMore = page.count < total;
  return response;
}

function detail(id: string, rev = 1) {
  return {
    ok: true as const,
    result: {
      task: { id, title: id, status: "planned", rev },
      tasksVersion: `tasksv:${rev}`,
      deleteInfo: { allowed: true, total: 1, reason: "" },
    },
  };
}

async function select(selectedTaskId: string, changes: Partial<UseTaskBoardDataOptions> = {}) {
  const options: UseTaskBoardDataOptions = {
    groupId: "g-test",
    isOpen: true,
    query: "",
    assignee: "__all__",
    filter: "all",
    includeArchived: false,
    selectedTaskId,
    ...changes,
  };
  await act(async () => root.render(<Probe options={options} />));
}

it("refreshes an off-page selection once when filtering sees the change before context", async () => {
  const page = plannedPage(["B"], 1, "tasksv:2");
  vi.mocked(api.fetchTaskPages)
    .mockResolvedValueOnce(plannedPage(["A"]))
    .mockResolvedValue(page);
  vi.mocked(api.fetchTaskById).mockResolvedValueOnce(detail("A", 2));
  await select("A");
  await select("A", { assignee: "user" });
  expect(board!.taskMap.get("A")?.rev).toBe(2);
  expect(board!.columns.planned.items.map((task) => task.id)).toEqual(["B"]);
  expect(board!.matchingCount).toBe(1);
  await select("A", { assignee: "user", contextTasksVersion: "tasksv:2" });
  await select("A", { assignee: "writer", contextTasksVersion: "tasksv:2" });
  expect(api.fetchTaskPages).toHaveBeenCalledTimes(3);
  expect(api.fetchTaskById).toHaveBeenCalledTimes(1);
});

it("refreshes a link target read before the first page if that page is newer", async () => {
  const first = deferred<PagesResponse>();
  vi.mocked(api.fetchTaskPages).mockReturnValueOnce(first.promise);
  vi.mocked(api.fetchTaskById)
    .mockResolvedValueOnce(detail("A"))
    .mockResolvedValueOnce(detail("A", 2));
  await select("");
  await act(async () => {
    await board!.loadTaskDetail("A");
  });
  await select("A");
  await act(async () => first.resolve(plannedPage(["B"], 1, "tasksv:2")));
  expect(board!.taskMap.get("A")?.rev).toBe(2);
});

it("shares the in-flight read with a write check and rejects a superseded reply", async () => {
  const pending = deferred<Awaited<ReturnType<typeof api.fetchTaskById>>>();
  vi.mocked(api.fetchTaskPages)
    .mockResolvedValueOnce(plannedPage(["A"]))
    .mockResolvedValueOnce(plannedPage([], 0, "tasksv:2"))
    .mockResolvedValueOnce(plannedPage([], 0, "tasksv:3"));
  vi.mocked(api.fetchTaskById)
    .mockReturnValueOnce(pending.promise)
    .mockResolvedValueOnce(detail("A", 3));
  await select("A");
  await act(async () => board!.refresh("A"));
  expect(api.fetchTaskById).toHaveBeenCalledTimes(1);
  const read = board!.loadTaskDetail("A");
  expect(api.fetchTaskById).toHaveBeenCalledTimes(1);
  await select("A", { contextTasksVersion: "tasksv:3" });
  pending.resolve(detail("A", 2));
  expect(await read).toBeNull();
  expect(board!.taskMap.get("A")?.rev).toBe(3);
  expect(api.fetchTaskById).toHaveBeenCalledTimes(2);
});

it("does not read a selection closed while a newer page was in flight", async () => {
  const next = deferred<PagesResponse>();
  vi.mocked(api.fetchTaskPages)
    .mockResolvedValueOnce(plannedPage(["A"]))
    .mockReturnValueOnce(next.promise);
  await select("A");
  await select("A", { assignee: "user" });
  await select("", { assignee: "user" });
  await act(async () => next.resolve(plannedPage([], 0, "tasksv:2")));
  expect(api.fetchTaskById).not.toHaveBeenCalled();
  expect(board!.board.planned).toEqual([]);
});

it("discards reads started before a write or a removal even when the page fails", async () => {
  const old = deferred<Awaited<ReturnType<typeof api.fetchTaskById>>>();
  const current = deferred<Awaited<ReturnType<typeof api.fetchTaskById>>>();
  vi.mocked(api.fetchTaskPages)
    .mockResolvedValueOnce(plannedPage(["A"]))
    .mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR", message: "offline" } });
  vi.mocked(api.fetchTaskById)
    .mockReturnValueOnce(old.promise)
    .mockReturnValueOnce(current.promise);
  await select("A");
  const before = board!.loadTaskDetail("A");
  await act(async () => board!.refresh("A"));
  const after = board!.loadTaskDetail("A");
  expect(api.fetchTaskById).toHaveBeenCalledTimes(2);
  old.resolve(detail("A"));
  expect(await before).toBeNull();
  expect(board!.loadTaskDetail("A")).toBe(after);
  await act(async () => board!.forgetTask("A"));
  current.resolve(detail("A"));
  expect(await after).toBeNull();
  expect(board!.taskMap.has("A")).toBe(false);
  expect(board!.deleteInfoById.A).toBeUndefined();
});

it("keeps the editor source across a filter change but never inserts a late detail into a page", async () => {
  const filtered = deferred<PagesResponse>();
  const pending = deferred<Awaited<ReturnType<typeof api.fetchTaskById>>>();
  vi.mocked(api.fetchTaskPages)
    .mockResolvedValueOnce(plannedPage(["A", "B"]))
    .mockReturnValueOnce(filtered.promise);
  vi.mocked(api.fetchTaskById).mockReturnValueOnce(pending.promise);
  await select("A");
  const loading = board!.loadTaskDetail("A");
  const filter = { assignee: "user" };
  await select("A", filter);
  expect(board!.taskMap.get("A")?.title).toBe("A");
  expect(board!.board.planned.map((t) => t.id)).toEqual(["A"]);
  await act(async () => filtered.resolve(plannedPage(["B"])));
  expect(board!.board.planned.map((t) => t.id)).toEqual(["B", "A"]);
  expect(board!.columns.planned.totalCount).toBe(1);
  await select("B", filter);
  expect(board!.board.planned.map((t) => t.id)).toEqual(["B"]);
  await select("", filter);
  await act(async () => {
    pending.resolve(detail("A"));
    await loading;
  });
  expect(board!.board.planned.map((t) => t.id)).toEqual(["B"]);
  expect(board!.matchingCount).toBe(1);
  expect(api.fetchTaskPages).toHaveBeenCalledTimes(2);
});

it("keeps a link target only while open and appends it in server order when its page arrives", async () => {
  const first = Array.from({ length: 30 }, (_, i) => String(i + 1));
  vi.mocked(api.fetchTaskPages).mockResolvedValueOnce(plannedPage(first, 32));
  vi.mocked(api.fetchTaskById).mockResolvedValueOnce(detail("32"));
  await select("");
  await act(async () => {
    await board!.loadTaskDetail("32");
  });
  expect(board!.board.planned).toHaveLength(30);
  await select("32");
  expect(board!.board.planned.at(-1)?.id).toBe("32");
  expect(board!.columns.planned.nextOffset).toBe(30);
  await select("");
  expect(board!.board.planned).toHaveLength(30);
  await select("32");
  const page = plannedPage(["31", "32"], 32).result.pages.planned!;
  vi.mocked(api.fetchTaskPage).mockResolvedValueOnce({
    ok: true,
    result: { ...page, offset: 30, hasMore: false },
  });
  await act(async () => board!.loadMore("planned"));
  expect(api.fetchTaskPage).toHaveBeenCalledWith("g-test", expect.objectContaining({ offset: 30 }));
  const rows = board!.board.planned;
  expect(rows.map((t) => t.id)).toEqual([...first, "31", "32"]);
  await select("");
  expect(board!.board.planned).toBe(rows);
  expect(api.fetchTaskPages).toHaveBeenCalledTimes(1);
  expect(api.fetchTaskPage).toHaveBeenCalledTimes(1);
});

it("does not retain a deleted task on an immediate refresh or carry it to another group", async () => {
  vi.mocked(api.fetchTaskPages)
    .mockResolvedValueOnce(plannedPage(["A"]))
    .mockResolvedValueOnce(plannedPage([]))
    .mockResolvedValueOnce(plannedPage(["A"]))
    .mockResolvedValueOnce(plannedPage([]));
  await select("A");
  await act(async () => {
    board!.forgetTask("A");
    await board!.refresh();
  });
  expect(board!.taskMap.has("A")).toBe(false);
  await act(async () => board!.refresh());
  expect(board!.taskMap.has("A")).toBe(true);
  await select("A", { groupId: "g-elsewhere" });
  expect(board!.taskMap.has("A")).toBe(false);
  expect(board!.board.planned).toEqual([]);
});

it("keeps the latest dependency state even when the selected task revision did not change", async () => {
  const listed = plannedPage(["A"]);
  listed.result.pages.planned!.tasks[0].open_blocked_by = [];
  const old = detail("A");
  vi.mocked(api.fetchTaskPages)
    .mockResolvedValueOnce(plannedPage(["A"]))
    .mockResolvedValueOnce(listed)
    .mockResolvedValueOnce(plannedPage([]));
  vi.mocked(api.fetchTaskById).mockResolvedValueOnce({
    ...old,
    result: { ...old.result, task: { ...old.result.task, open_blocked_by: ["B"] } },
  });
  await select("A");
  await act(async () => {
    await board!.loadTaskDetail("A");
  });
  await act(async () => board!.refresh());
  await select("A", { filter: "blocked" });
  expect(board!.board.planned[0].open_blocked_by).toEqual([]);
  expect(board!.matchingCount).toBe(0);
});

it("ignores an earlier group's refresh and selection while a newer group's first page loads", async () => {
  const pending = deferred<PagesResponse>();
  vi.mocked(api.fetchTaskPages)
    .mockResolvedValueOnce(plannedPage(["A"]))
    .mockReturnValueOnce(pending.promise);
  await select("A");
  const oldRefresh = board!.refresh;
  await select("A", { groupId: "another", contextTasksVersion: "tasksv:2" });
  expect(board!.taskMap.has("A")).toBe(false);
  await act(async () => oldRefresh());
  expect(api.fetchTaskPages).toHaveBeenCalledTimes(2);
  const next = plannedPage(["B"]);
  next.result.tasksVersion = "tasksv:2";
  await act(async () => pending.resolve(next));
  expect(board!.board.planned.map((t) => t.id)).toEqual(["B"]);
  expect(board!.taskMap.has("A")).toBe(false);
  // Opening the same ID by link must read this group's task.
  const linked = detail("A");
  vi.mocked(api.fetchTaskById).mockResolvedValueOnce({
    ...linked,
    result: {
      ...linked.result,
      tasksVersion: "tasksv:2",
      task: { ...linked.result.task, title: "Another group's A" },
    },
  });
  await act(async () => {
    await board!.loadTaskDetail("A");
  });
  expect(api.fetchTaskById).toHaveBeenCalledWith("another", "A");
  expect(board!.taskMap.get("A")?.title).toBe("Another group's A");
});
