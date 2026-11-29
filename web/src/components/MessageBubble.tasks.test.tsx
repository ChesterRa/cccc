// @vitest-environment happy-dom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import * as tasksApi from "../services/api/tasks";
import { useGroupStore } from "../stores";
import type { LedgerEvent, Task, TaskMessageRef } from "../types";

type OpenTaskRefMock = (ref: TaskMessageRef, event: LedgerEvent) => void;
import { resetGroupTaskIndexStoreForTests } from "../hooks/chat/useGroupTaskIndex";
import { MessageBubble } from "./MessageBubble";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { defaultValue?: string }) => opts?.defaultValue || key,
  }),
}));
vi.mock("../services/api/tasks", () => ({ fetchTaskPages: vi.fn() }));
vi.mock("./MarkdownRenderer", async () => {
  const actual = await vi.importActual<typeof import("./MarkdownRenderer")>("./MarkdownRenderer");
  return actual;
});

const emptyFacets = {
  statusCounts: {},
  blocked: 0,
  waitingUser: 0,
  pendingHandoffs: 0,
  unassigned: 0,
  assignees: [],
};

function makeEvent(overrides: Partial<LedgerEvent> = {}): LedgerEvent {
  return {
    id: "ev-1",
    kind: "chat.message",
    by: "peer-1",
    ts: "2026-11-28T06:00:00Z",
    data: { text: "Check T042", to: ["@all"] },
    ...overrides,
  };
}

describe("MessageBubble inline tasks and task cards", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;
  const fetchTaskPages = vi.mocked(tasksApi.fetchTaskPages);

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    resetGroupTaskIndexStoreForTests();
    useGroupStore.setState({ selectedGroupId: "g1", groupContext: { tasks_version: "tasksv:1" } });
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    fetchTaskPages.mockReset();
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    resetGroupTaskIndexStoreForTests();
    host.remove();
  });

  async function renderBubble(props: {
    event: LedgerEvent;
    taskById?: Map<string, Task>;
    readOnly?: boolean;
    onOpenTaskRef?: OpenTaskRefMock;
  }) {
    const onOpenTaskRef: OpenTaskRefMock =
      props.onOpenTaskRef ?? vi.fn<(ref: TaskMessageRef, event: LedgerEvent) => void>();
    await act(async () => {
      root.render(
        <MessageBubble
          event={props.event}
          actorById={new Map()}
          actors={[]}
          displayNameMap={new Map()}
          agentState={null}
          taskById={props.taskById ?? new Map()}
          isDark={false}
          readOnly={props.readOnly}
          groupId="g1"
          groupLabelById={{}}
          onReply={vi.fn()}
          onShowRecipients={vi.fn()}
          onOpenTaskRef={onOpenTaskRef}
        />,
      );
      await Promise.resolve();
    });
    return onOpenTaskRef;
  }

  it("keeps card as the sole clickable entry when card and body share the same ID, while highlighting other IDs", async () => {
    fetchTaskPages.mockResolvedValueOnce({
      ok: true,
      result: {
        pages: {},
        tasksVersion: "tasksv:1",
        facets: emptyFacets,
        taskIndex: [
          { id: "T042", title: "Main task", status: "active" },
          { id: "T040", title: "Other task", status: "planned" },
        ],
      },
    });
    const ev = makeEvent({
      data: {
        text: "Following T042 and comparing T040",
        refs: [{ kind: "task_ref", task_id: "T042", title: "Main task", status: "active" }],
      },
    });
    const onOpenTaskRef = await renderBubble({ event: ev });

    expect(host.querySelector('[data-message-task="T042"]')).toBeNull();
    const otherSpan = host.querySelector<HTMLElement>('[data-message-task="T040"]');
    expect(otherSpan).toBeTruthy();

    const cardBtn = Array.from(host.querySelectorAll("button")).find((btn) =>
      btn.textContent?.includes("T042"),
    );
    expect(cardBtn).toBeTruthy();
    await act(async () => cardBtn!.click());
    expect(onOpenTaskRef).toHaveBeenCalledWith(expect.objectContaining({ task_id: "T042" }), ev);

    await act(async () => otherSpan!.click());
    expect(onOpenTaskRef).toHaveBeenCalledWith(expect.objectContaining({ task_id: "T040" }), ev);
  });

  it("renders foreign-copy cards as non-clickable snapshot-only chips and never highlights body IDs", async () => {
    fetchTaskPages.mockResolvedValue({
      ok: true,
      result: {
        pages: {},
        tasksVersion: "tasksv:1",
        facets: emptyFacets,
        taskIndex: [{ id: "T042", title: "Local Group T042", status: "active" }],
      },
    });
    const ev = makeEvent({
      data: {
        src_group_id: "g-remote",
        text: "Forwarded message about T042",
        refs: [{ kind: "task_ref", task_id: "T042", title: "Remote Snapshot", status: "planned" }],
      },
    });
    const localMap = new Map<string, Task>([
      ["T042", { id: "T042", title: "Local Group T042", status: "done" }],
    ]);
    const onOpenTaskRef = await renderBubble({ event: ev, taskById: localMap });

    expect(host.querySelector('[data-message-task="T042"]')).toBeNull();
    const foreignChip = host.querySelector<HTMLElement>('[data-foreign-task-ref="T042"]');
    expect(foreignChip).toBeTruthy();
    expect(foreignChip?.tagName).toBe("DIV");
    expect(foreignChip?.textContent).toContain("Remote Snapshot");
    expect(foreignChip?.textContent).not.toContain("Local Group T042");
    await act(async () => foreignChip!.click());
    expect(onOpenTaskRef).not.toHaveBeenCalled();
  });

  it("uses raw data.text as upper bound so _T042_ and T&#55; do not highlight, and supports archived fallback + readOnly click", async () => {
    fetchTaskPages.mockResolvedValue({
      ok: true,
      result: {
        pages: {},
        tasksVersion: "tasksv:1",
        facets: emptyFacets,
        taskIndex: [
          { id: "T042", title: "Main", status: "active" },
          { id: "T7", title: "Seven", status: "active" },
        ],
      },
    });

    // _T042_ and T&#55; must not highlight.
    const rawBoundEv = makeEvent({ data: { text: "Check _T042_ and T&#55; **bold**" } });
    await renderBubble({ event: rawBoundEv });
    await vi.waitFor(() => expect(host.querySelector("strong")?.textContent).toBe("bold"));
    expect(host.querySelector("[data-message-task]")).toBeNull();

    // Archived task T100 from taskById fallback highlights muted and opens in readOnly exhibit.
    const archivedEv = makeEvent({ id: "ev-2", data: { text: "See archived t100" } });
    const archivedMap = new Map<string, Task>([
      ["T100", { id: "T100", title: "Old archived", status: "archived" }],
    ]);
    const onOpenTaskRef = await renderBubble({
      event: archivedEv,
      taskById: archivedMap,
      readOnly: true,
    });
    const archivedSpan = host.querySelector<HTMLElement>('[data-message-task="T100"]');
    expect(archivedSpan).toBeTruthy();
    expect(archivedSpan?.getAttribute("data-status-tone")).toBe("muted");
    await act(async () => {
      archivedSpan!.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
    });
    expect(archivedSpan?.title).toBe("T100 · Old archived · Archived");
    await act(async () => archivedSpan!.click());
    expect(onOpenTaskRef).toHaveBeenCalledWith(
      expect.objectContaining({ task_id: "T100" }),
      archivedEv,
    );
  });

  it("preserves Markdown/Mermaid DOM across title changes and recomputes once when status becomes done", async () => {
    fetchTaskPages
      .mockResolvedValueOnce({
        ok: true,
        result: {
          pages: {},
          tasksVersion: "tasksv:1",
          facets: emptyFacets,
          taskIndex: [{ id: "T042", title: "Initial title", status: "active" }],
        },
      })
      .mockResolvedValueOnce({
        ok: true,
        result: {
          pages: {},
          tasksVersion: "tasksv:2",
          facets: emptyFacets,
          taskIndex: [{ id: "T042", title: "Renamed title", status: "active" }],
        },
      })
      .mockResolvedValueOnce({
        ok: true,
        result: {
          pages: {},
          tasksVersion: "tasksv:3",
          facets: emptyFacets,
          taskIndex: [{ id: "T042", title: "Renamed title", status: "done" }],
        },
      });

    const ev = makeEvent({ data: { text: "See **T042**\n\n```mermaid\ngraph TD\nA-->B\n```" } });
    await renderBubble({ event: ev });
    await vi.waitFor(() => expect(host.querySelector('[data-message-task="T042"]')).toBeTruthy());

    const mermaidBefore = host.querySelector("[data-mermaid-block]");
    expect(mermaidBefore).toBeTruthy();

    // Title changes while still active: DOM subtree and Mermaid node must remain identical (no recompute).
    await act(async () => {
      useGroupStore.setState({
        selectedGroupId: "g1",
        groupContext: { tasks_version: "tasksv:2" },
      });
      await Promise.resolve();
    });
    expect(host.querySelector("[data-mermaid-block]")).toBe(mermaidBefore);

    // Hover picks up the new title without re-rendering Markdown.
    const taskSpan = host.querySelector<HTMLElement>('[data-message-task="T042"]')!;
    await act(async () => {
      taskSpan.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
    });
    expect(taskSpan.title).toBe("T042 · Renamed title · Active");

    // Status transitions to done: recomputes once to apply muted tone.
    await act(async () => {
      useGroupStore.setState({
        selectedGroupId: "g1",
        groupContext: { tasks_version: "tasksv:3" },
      });
      await Promise.resolve();
    });
    expect(host.querySelector('[data-message-task="T042"]')?.getAttribute("data-status-tone")).toBe(
      "muted",
    );
  });
});
