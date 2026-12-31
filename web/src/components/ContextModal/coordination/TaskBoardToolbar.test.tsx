// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import { createContextModalUi } from "../ui";
import { TaskBoardToolbar } from "./TaskBoardToolbar";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

it("offers Clear filters only when a filter is active and retains its existing action", () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const props: ComponentProps<typeof TaskBoardToolbar> = {
    tr: (key, fallback) => fallback || key,
    ui: createContextModalUi(false),
    syncBusy: false,
    taskQuery: "",
    assigneeFilter: "__all__",
    assigneeOptions: ["worker"],
    taskFilter: "all",
    tasksSummary: { total: 5 },
    attentionCounts: { blocked: 1, waitingUser: 1, pendingHandoffs: 0 },
    unassignedCount: 1,
    hasArchivedTasks: false,
    archivedExpanded: false,
    onTaskQueryChange: vi.fn(),
    onAssigneeFilterChange: vi.fn(),
    onTaskFilterChange: vi.fn(),
    onClearFilters: vi.fn(),
    onArchivedExpandedChange: vi.fn(),
  };
  const clear = () =>
    [...host.querySelectorAll("button")].find((b) => b.textContent === "Clear filters");
  try {
    act(() => root.render(<TaskBoardToolbar {...props} />));
    expect(clear()).toBeUndefined();
    for (const filter of [
      { taskQuery: "report" },
      { assigneeFilter: "worker" },
      { taskFilter: "blocked" as const },
    ]) {
      act(() => root.render(<TaskBoardToolbar {...props} {...filter} />));
      expect(clear()?.disabled).toBe(false);
      act(() => clear()!.click());
    }
    expect(props.onClearFilters).toHaveBeenCalledTimes(3);
    act(() => root.render(<TaskBoardToolbar {...props} />));
    expect(clear()).toBeUndefined();
  } finally {
    act(() => root.unmount());
    host.remove();
  }
});

it("keeps a selected empty filter and exposes the archive key to keyboard users", () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const onFilter = vi.fn();
  const onArchived = vi.fn();
  const props: ComponentProps<typeof TaskBoardToolbar> = {
    tr: (key, fallback) => fallback || key,
    ui: createContextModalUi(false),
    syncBusy: false,
    taskQuery: "",
    assigneeFilter: "__all__",
    assigneeOptions: [],
    taskFilter: "handoff",
    tasksSummary: { total: 0 },
    attentionCounts: { blocked: 0, waitingUser: 0, pendingHandoffs: 0 },
    unassignedCount: 0,
    hasArchivedTasks: true,
    archivedExpanded: false,
    onTaskQueryChange: vi.fn(),
    onAssigneeFilterChange: vi.fn(),
    onTaskFilterChange: onFilter,
    onClearFilters: vi.fn(),
    onArchivedExpandedChange: onArchived,
  };
  try {
    act(() => root.render(<TaskBoardToolbar {...props} />));
    const filters = [
      ...host.querySelectorAll<HTMLButtonElement>("[data-taskboard-filters] button[aria-pressed]"),
    ];
    expect(filters.map((button) => button.textContent)).toEqual([
      "All · 0",
      "Pending handoffs · 0",
    ]);
    expect(filters[1].getAttribute("aria-pressed")).toBe("true");
    const toggle = host.querySelector<HTMLButtonElement>("[data-taskboard-archive]")!;
    expect(toggle.getAttribute("aria-pressed")).toBe("false");
    act(() => toggle.click());
    expect(onArchived).toHaveBeenCalledWith(true);
  } finally {
    act(() => root.unmount());
    host.remove();
  }
});

it("drops the board-wide counts from the filters while a search or assignee narrows the board", () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const props: ComponentProps<typeof TaskBoardToolbar> = {
    tr: (key, fallback) => fallback || key,
    ui: createContextModalUi(false),
    syncBusy: false,
    taskQuery: "",
    assigneeFilter: "__all__",
    assigneeOptions: ["worker"],
    taskFilter: "all",
    tasksSummary: { total: 9 },
    attentionCounts: { blocked: 2, waitingUser: 0, pendingHandoffs: 1 },
    unassignedCount: 3,
    hasArchivedTasks: false,
    archivedExpanded: false,
    matchingCount: 1,
    onTaskQueryChange: vi.fn(),
    onAssigneeFilterChange: vi.fn(),
    onTaskFilterChange: vi.fn(),
    onClearFilters: vi.fn(),
    onArchivedExpandedChange: vi.fn(),
  };
  const filters = () =>
    [...host.querySelectorAll<HTMLButtonElement>("button[aria-pressed]")].map(
      (button) => button.textContent,
    );
  try {
    act(() => root.render(<TaskBoardToolbar {...props} />));
    expect(filters()).toEqual(["All · 9", "Blocked · 2", "Pending handoffs · 1", "Unassigned · 3"]);
    for (const narrowing of [{ taskQuery: "report" }, { assigneeFilter: "worker" }]) {
      act(() => root.render(<TaskBoardToolbar {...props} {...narrowing} />));
      // A filter without tasks anywhere stays hidden; the others lose their numbers.
      expect(filters()).toEqual(["All", "Blocked", "Pending handoffs", "Unassigned"]);
      expect(host.querySelector('[role="status"]')?.textContent).toContain("matching tasks");
    }
    // Whitespace is not a search, as on the server.
    act(() => root.render(<TaskBoardToolbar {...props} taskQuery="  " />));
    expect(filters()[0]).toBe("All · 9");
  } finally {
    act(() => root.unmount());
    host.remove();
  }
});

it("clears the search on the first Escape and leaves an empty box's Escape to the panel", () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const onTaskQueryChange = vi.fn();
  const props: ComponentProps<typeof TaskBoardToolbar> = {
    tr: (key, fallback) => fallback || key,
    ui: createContextModalUi(false),
    syncBusy: false,
    taskQuery: "report",
    assigneeFilter: "__all__",
    assigneeOptions: [],
    taskFilter: "all",
    tasksSummary: { total: 5 },
    attentionCounts: { blocked: 0, waitingUser: 0, pendingHandoffs: 0 },
    unassignedCount: 0,
    hasArchivedTasks: false,
    archivedExpanded: false,
    onTaskQueryChange,
    onAssigneeFilterChange: vi.fn(),
    onTaskFilterChange: vi.fn(),
    onClearFilters: vi.fn(),
    onArchivedExpandedChange: vi.fn(),
  };
  // What the panel's own Escape handling sees: it closes unless the key was taken.
  const reached: boolean[] = [];
  const panel = (event: KeyboardEvent) => reached.push(event.defaultPrevented);
  document.addEventListener("keydown", panel);
  const escape = (init: KeyboardEventInit = {}) =>
    act(() => {
      host
        .querySelector<HTMLInputElement>('input[aria-label^="Search tasks"]')!
        .dispatchEvent(
          new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true, ...init }),
        );
    });
  try {
    act(() => root.render(<TaskBoardToolbar {...props} />));
    escape();
    expect(onTaskQueryChange).toHaveBeenCalledExactlyOnceWith("");
    expect(reached).toEqual([]);

    // Cancelling an input method's composition neither clears nor closes.
    escape({ isComposing: true });
    expect(onTaskQueryChange).toHaveBeenCalledOnce();
    expect(reached).toEqual([]);

    act(() => root.render(<TaskBoardToolbar {...props} taskQuery="" />));
    // The first word is still being composed, so the box is empty: the panel stays open.
    escape({ isComposing: true });
    expect(reached).toEqual([]);
    escape();
    expect(onTaskQueryChange).toHaveBeenCalledOnce();
    expect(reached).toEqual([false]);
  } finally {
    document.removeEventListener("keydown", panel);
    act(() => root.unmount());
    host.remove();
  }
});
