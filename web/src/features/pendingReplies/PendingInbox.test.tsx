// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { PendingSummaryContext } from "./context";
import { PendingInbox } from "./PendingInbox";
import { createPendingReplyStore, PendingReplyStoreContext, replyKey } from "./store";
import type { Summary } from "./usePendingSummary";
import { useAttachmentPreviewStore } from "../../stores/useAttachmentPreviewStore";
import { useGroupStore } from "../../stores";
import { useUIStore } from "../../stores/useUIStore";
import type { GroupMeta, LedgerEvent } from "../../types";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: { group?: string }) =>
      options?.group ? `${key}:${options.group}` : key,
    i18n: { language: "en" },
  }),
}));
const mocks = vi.hoisted(() => ({ page: vi.fn(), statuses: vi.fn(), snooze: vi.fn() }));
vi.mock("../../services/api/pendingReplies", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/pendingReplies")>()),
  fetchPendingReplies: mocks.page,
  setSnooze: mocks.snooze,
}));
vi.mock("../../services/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api")>()),
  fetchLedgerStatuses: mocks.statuses,
}));

type RowState = "open" | "answered" | "withdrawn" | "unknown";

// One request also goes to a member, so its footer has a status to show.
const ALSO_TO_MEMBER = new Set(["a1"]);
const request = (id: string, group: string): LedgerEvent => ({
  id,
  group_id: group,
  kind: "chat.message",
  by: "peer",
  ts: "2026-12-03T10:00:00Z",
  data: {
    to: ALSO_TO_MEMBER.has(id) ? ["user", "worker"] : ["user"],
    message_mode: "request_reply",
    text: `Question ${id}`,
  },
});
const obligation = (replied: boolean, cancelled: boolean) => ({
  reply_requested: true,
  replied,
  cancelled,
  delivery_state: "",
});
const status = (state: RowState, id = "") => ({
  obligation_status: {
    user: obligation(state === "answered", state === "withdrawn"),
    ...(ALSO_TO_MEMBER.has(id) ? { worker: obligation(false, false) } : {}),
  },
  ...(state === "unknown" ? {} : { user_request: { question: "none", requester: "available" } }),
});
const page = (rows: [string, RowState][], group: string, before: string | null = null) => ({
  ok: true,
  result: {
    events: rows.map(([id]) => request(id, group)),
    statuses: Object.fromEntries(rows.map(([id, state]) => [id, status(state, id)])),
    has_more: !!before,
    before,
    total: rows.length,
  },
});
const groups = (...ids: [string, string][]) =>
  ids.map(([group_id, title]) => ({ group_id, title }) as GroupMeta);

let host: HTMLDivElement;
let root: Root;
let pages: Record<string, unknown>;
const opened: [string, string][] = [];
const openedGroups: string[] = [];

async function render(
  orderedGroups: GroupMeta[],
  summaries: Record<string, Summary>,
  options: {
    archived?: string[];
    store?: ReturnType<typeof createPendingReplyStore>;
    otherInstances?: boolean;
  } = {},
) {
  await act(async () =>
    root.render(
      <PendingReplyStoreContext.Provider value={options.store ?? null}>
        <PendingSummaryContext.Provider value={{ summaries, refresh: () => {} }}>
          <PendingInbox
            orderedGroups={orderedGroups}
            archivedGroupIds={options.archived ?? []}
            otherInstances={options.otherInstances}
            isDark={false}
            groupLabelById={{}}
            onOpenSidebar={() => {}}
            onOpenGroup={(groupId) => openedGroups.push(groupId)}
            onOpenMessage={(groupId, eventId) => opened.push([groupId, eventId])}
            onOpenTaskDetails={() => {}}
            onViewTaskConversation={() => {}}
          />
        </PendingSummaryContext.Provider>
      </PendingReplyStoreContext.Provider>,
    ),
  );
}

const sections = () =>
  [...host.querySelectorAll("[data-pending-inbox-group]")].map((node) =>
    node.getAttribute("data-pending-inbox-group"),
  );
const cards = (group?: string) =>
  [
    ...host.querySelectorAll(
      group
        ? `[data-pending-inbox-group="${group}"] [data-pending-inbox-card]`
        : "[data-pending-inbox-card]",
    ),
  ].map((node) => node.getAttribute("data-pending-inbox-card"));
const button = (scope: ParentNode, text: string) =>
  [...scope.querySelectorAll("button")].find((node) => node.textContent === text);
// The Group's filtered views offer the same way into the conversation, after the time.
const showInChat = (scope: ParentNode) => scope.querySelector<HTMLButtonElement>(".lcd-row-jump");

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  mocks.page.mockReset();
  mocks.statuses.mockReset();
  mocks.snooze.mockReset();
  pages = {};
  mocks.page.mockImplementation(async (groupId: string) => pages[groupId]);
  opened.length = 0;
  openedGroups.length = 0;
  useUIStore.setState({ showPendingPrompts: true, notice: null });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

it("lists open requests by Group, working Groups first, and reads only Groups with a count", async () => {
  pages = {
    g_alpha: page(
      [
        ["a1", "open"],
        ["a2", "answered"],
        ["a3", "unknown"],
        ["a4", "withdrawn"],
      ],
      "g_alpha",
    ),
    g_delta: page([["d1", "open"]], "g_delta"),
    g_eps: page([["e1", "open"]], "g_eps"),
  };
  await render(
    groups(
      ["g_delta", "Delta"],
      ["g_alpha", "Alpha"],
      ["g_beta", "Beta"],
      ["g_gamma", "Gamma"],
      ["g_eps", "Epsilon"],
    ),
    {
      g_delta: { state: "fresh", pending: 1, revision: "d" },
      g_alpha: { state: "fresh", pending: 2, revision: "a" },
      g_beta: { state: "fresh", pending: 0, revision: "b" },
      g_gamma: { state: "unknown", pending: null },
      // A failed refresh keeps the last count; the list keeps the Group.
      g_eps: { state: "stale", pending: 1, revision: "e" },
    },
    { archived: ["g_delta"] },
  );

  expect(sections()).toEqual(["g_alpha", "g_eps", "g_delta"]);
  // Confirmed answers and withdrawals leave; a row whose state cannot be confirmed stays.
  expect(cards("g_alpha")).toEqual(["a1", "a3"]);
  expect(mocks.page.mock.calls.map(([groupId]) => groupId).sort()).toEqual([
    "g_alpha",
    "g_delta",
    "g_eps",
  ]);
  const unknown = [...host.querySelectorAll("[data-pending-inbox-unknown]")];
  expect(unknown.map((node) => node.getAttribute("data-pending-inbox-unknown"))).toEqual([
    "g_gamma",
  ]);
  expect(unknown[0].textContent).toContain("pendingInboxGroupUnavailable");
  expect(host.textContent).not.toContain("Beta");

  // Cards come from Groups other than the selected one: no Reply action, no recipient list.
  const card = host.querySelector('[data-pending-inbox-card="a1"]')!;
  expect(card.textContent).toContain("Question a1");
  expect(button(card, "reply")).toBeUndefined();
  expect(card.querySelector("[data-status-tone]")).not.toBeNull();
  expect(card.querySelector("button[data-status-tone]")).toBeNull();
  expect(showInChat(card)?.textContent).toBe("showInConversation");
  await act(async () => showInChat(card)!.click());
  expect(opened).toEqual([["g_alpha", "a1"]]);
  await act(async () => button(host, "Alpha")!.click());
  expect(openedGroups).toEqual(["g_alpha"]);
});

it("says once when an answer is confirmed, and hands focus on when the card leaves", async () => {
  const store = createPendingReplyStore();
  const list = groups(["g_alpha", "Alpha"]);
  pages = {
    g_alpha: page(
      [
        ["a1", "open"],
        ["a2", "open"],
      ],
      "g_alpha",
    ),
  };
  await render(list, { g_alpha: { state: "fresh", pending: 2, revision: "r1" } }, { store });
  const first = host.querySelector<HTMLElement>('[data-pending-inbox-card="a1"]')!;
  showInChat(first)!.focus();
  expect(first.contains(document.activeElement)).toBe(true);

  const key = replyKey("g_alpha", "a1");
  await act(async () => {
    const attempt = store.getState().begin(key, { v: 1, text: "Yes" }, [], () => "client-1");
    store.getState().complete(key, attempt!.clientId);
  });
  expect(useUIStore.getState().notice?.message).toBe("pendingInboxAnswered:Alpha");

  pages = {
    g_alpha: page(
      [
        ["a1", "answered"],
        ["a2", "open"],
      ],
      "g_alpha",
    ),
  };
  await render(list, { g_alpha: { state: "fresh", pending: 1, revision: "r2" } }, { store });
  expect(cards()).toEqual(["a2"]);
  expect(document.activeElement).toBe(host.querySelector('[data-pending-inbox-card="a2"]'));

  // The last card leaves with its section; focus goes to the heading.
  await render(list, { g_alpha: { state: "fresh", pending: 0, revision: "r3" } }, { store });
  expect(cards()).toEqual([]);
  expect(document.activeElement).toBe(host.querySelector("h1"));
  expect(host.textContent).toContain("pendingInboxEmpty");
});

it("does not let an empty list speak for the other instances", async () => {
  const list = groups(["g_alpha", "Alpha"]);
  const none: Record<string, Summary> = { g_alpha: { state: "fresh", pending: 0, revision: "r1" } };
  await render(list, none, { otherInstances: true });
  expect(host.querySelector("h1")!.textContent).toBe("pendingInbox");
  expect(host.querySelector("p")!.textContent).toBe("pendingInboxEmptyHere");
  await render(list, none);
  expect(host.querySelector("p")!.textContent).toBe("pendingInboxEmpty");
});

it("hands focus to the card after the one that left, also after cards above it left", async () => {
  const list = groups(["g_alpha", "Alpha"]);
  const rows = (closed: string[]): [string, RowState][] =>
    ["a1", "a2", "a3", "a4", "a5"].map((id) => [id, closed.includes(id) ? "answered" : "open"]);
  pages = { g_alpha: page(rows([]), "g_alpha") };
  await render(list, { g_alpha: { state: "fresh", pending: 5, revision: "r1" } });
  const third = host.querySelector<HTMLElement>('[data-pending-inbox-card="a3"]')!;
  showInChat(third)!.focus();

  pages = { g_alpha: page(rows(["a1"]), "g_alpha") };
  await render(list, { g_alpha: { state: "fresh", pending: 4, revision: "r2" } });
  expect(third.contains(document.activeElement)).toBe(true);
  pages = { g_alpha: page(rows(["a1", "a3"]), "g_alpha") };
  await render(list, { g_alpha: { state: "fresh", pending: 3, revision: "r3" } });
  expect(cards()).toEqual(["a2", "a4", "a5"]);
  expect(document.activeElement).toBe(host.querySelector('[data-pending-inbox-card="a4"]'));
});

it("shows a failed read as read-only until a retry succeeds, and drops a refused Group's rows", async () => {
  const list = groups(["g_alpha", "Alpha"]);
  const summaries = (revision: string): Record<string, Summary> => ({
    g_alpha: { state: "fresh", pending: 1, revision },
  });
  pages = { g_alpha: page([["a1", "open"]], "g_alpha") };
  const store = createPendingReplyStore();
  await render(list, summaries("r1"), { store });
  const answerable = () =>
    !!host.querySelector('[data-pending-inbox-card="a1"] [data-pending-reply]');
  expect(answerable()).toBe(true);
  // An answer whose fate is unknown offers to send it again, even over a row whose state
  // could not be confirmed.
  const key = replyKey("g_alpha", "a1");
  await act(async () => {
    const attempt = store.getState().begin(key, { v: 1, text: "Yes" }, [], () => "client-1");
    store.getState().fail(key, attempt!.clientId, "sendUncertain", true);
  });
  expect(answerable()).toBe(true);

  pages = { g_alpha: { ok: false, error: { code: "network_error" } } };
  await render(list, summaries("r2"), { store });
  expect(cards()).toEqual(["a1"]);
  expect(answerable()).toBe(false);
  expect(host.textContent).toContain("chat:pendingReply.loadFailed");

  let finish!: (value: unknown) => void;
  mocks.page.mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
  await act(async () => button(host, "common:retry")!.click());
  expect(answerable()).toBe(false);
  await act(async () => finish(page([["a1", "open"]], "g_alpha")));
  expect(answerable()).toBe(true);

  pages = { g_alpha: { ok: false, error: { code: "permission_denied" } } };
  await render(list, summaries("r3"), { store });
  expect(cards()).toEqual([]);
  expect(host.textContent).toContain("pendingInboxGroupUnavailable");
  expect(button(host, "common:retry")).toBeUndefined();
});

it("shows one line when no Group's count is known, or when the daemon lacks the operation", async () => {
  const list = groups(["g_alpha", "Alpha"], ["g_beta", "Beta"]);
  // Only a current zero means nothing is waiting; a zero kept from before a failed refresh does not.
  await render(list, {
    g_alpha: { state: "fresh", pending: 0, revision: "a" },
    g_beta: { state: "stale", pending: 0, revision: "b" },
  });
  expect(
    [...host.querySelectorAll("[data-pending-inbox-unknown]")].map((node) =>
      node.getAttribute("data-pending-inbox-unknown"),
    ),
  ).toEqual(["g_beta"]);
  expect(host.textContent).not.toContain("pendingInboxEmpty");
  await render(list, {
    g_alpha: { state: "fresh", pending: 0, revision: "a" },
    g_beta: { state: "fresh", pending: 0, revision: "b" },
  });
  expect(host.querySelector("[data-pending-inbox-unknown]")).toBeNull();
  expect(host.textContent).toContain("pendingInboxEmpty");

  await render(list, {
    g_alpha: { state: "unknown", pending: null },
    g_beta: { state: "unknown", pending: null },
  });
  expect(host.textContent).toContain("pendingInboxUnavailable");
  expect(host.querySelector("[data-pending-inbox-unknown]")).toBeNull();
  await render(list, {
    g_alpha: { state: "unknown", pending: null, daemonUnsupported: true },
    g_beta: { state: "unknown", pending: null, daemonUnsupported: true },
  });
  expect(host.textContent).toContain("chat:pendingReply.daemonUnsupported");
  expect(mocks.page).not.toHaveBeenCalled();
});

it("says it is loading, not that nothing can be read, until every count has been read", async () => {
  const list = groups(["g_alpha", "Alpha"], ["g_beta", "Beta"]);
  const unread = { state: "unknown" as const, pending: null, unread: true };
  await render(list, { g_alpha: unread, g_beta: unread });
  expect(host.textContent).toContain("common:loading");
  expect(host.textContent).not.toContain("pendingInboxUnavailable");
  expect(button(host, "common:retry")).toBeUndefined();
  // One Group read as empty does not yet mean that nothing is waiting.
  await render(list, { g_alpha: { state: "fresh", pending: 0, revision: "a" }, g_beta: unread });
  expect(host.textContent).toContain("common:loading");
  expect(host.textContent).not.toContain("pendingInboxEmpty");
  expect(host.querySelector("[data-pending-inbox-unknown]")).toBeNull();
});

it("does not say that nothing is waiting before the Group list has been read", async () => {
  const { groupsLoaded, initialGroupsFailed } = useGroupStore.getState();
  const state = (next: object) => act(async () => useGroupStore.setState(next));
  try {
    await state({ groupsLoaded: false, initialGroupsFailed: false });
    await render([], {});
    expect(host.textContent).toContain("common:loading");
    expect(host.textContent).not.toContain("pendingInboxEmpty");
    // The failed list has its own notice and refresh; reading the counts again would not help.
    await state({ initialGroupsFailed: true });
    expect(host.textContent).toContain("pendingInboxUnavailable");
    expect(host.textContent).not.toContain("pendingInboxEmpty");
    expect(button(host, "common:retry")).toBeUndefined();
    await state({ groupsLoaded: true, initialGroupsFailed: false });
    expect(host.textContent).toContain("pendingInboxEmpty");
  } finally {
    await state({ groupsLoaded, initialGroupsFailed });
  }
});

it("opens a pasted picture from any Group's card in the list's own viewer", async () => {
  // The list takes the place of the conversation and its viewer; a card from a Group other than
  // the one last open still shows its waiting picture at full size.
  const original = { create: URL.createObjectURL, revoke: URL.revokeObjectURL };
  Object.assign(URL, {
    createObjectURL: (item: Blob) => `blob:${(item as File).name}`,
    revokeObjectURL: () => {},
  });
  const selected = useGroupStore.getState().selectedGroupId;
  useGroupStore.setState({ selectedGroupId: "g_alpha" });
  try {
    pages = { g_beta: page([["b1", "open"]], "g_beta") };
    await render(
      groups(["g_alpha", "Alpha"], ["g_beta", "Beta"]),
      {
        g_alpha: { state: "fresh", pending: 0, revision: "a" },
        g_beta: { state: "fresh", pending: 1, revision: "b" },
      },
      { store: createPendingReplyStore() },
    );
    const box = host.querySelector('[data-pending-inbox-card="b1"] textarea')!;
    const shot = new File(["png"], "shot.png", { type: "image/png" });
    const paste = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(paste, "clipboardData", {
      value: { items: [{ kind: "file", getAsFile: () => shot }], files: [] },
    });
    await act(async () => {
      box.dispatchEvent(paste);
    });
    await act(async () =>
      host
        .querySelector<HTMLButtonElement>(
          '[data-pending-inbox-card="b1"] button[aria-label="shot.png"]',
        )!
        .click(),
    );
    expect(useAttachmentPreviewStore.getState().viewing).toMatchObject({ panelGroupId: "g_beta" });
    const dialog = document.body.querySelector('[role="dialog"]');
    expect(dialog?.getAttribute("aria-label")).toBe("documentPreviewDialog");
    expect(dialog?.querySelector('img[src="blob:shot.png"]')).not.toBeNull();
  } finally {
    Object.assign(URL, { createObjectURL: original.create, revokeObjectURL: original.revoke });
    useAttachmentPreviewStore.setState({ sets: {}, viewing: null });
    useGroupStore.setState({ selectedGroupId: selected });
  }
});

it("keeps snoozed items out of Now and lists them under Snoozed, each with its clock and Wake now", async () => {
  const task = (taskId: string) => ({
    taskId,
    title: `Task ${taskId}`,
    assignee: "worker",
    assigneeName: "Worker",
    rev: 4,
    instructions: [`m-${taskId}`],
    replyTarget: null,
  });
  const snoozed = (id: string, until: string) => ({
    kind: "request" as const,
    id,
    by: "peer",
    byName: "Peer",
    ts: "2026-12-03T10:00:00Z",
    preview: `Question ${id}`,
    until,
  });
  pages = { g_alpha: page([["a1", "open"]], "g_alpha") };
  mocks.snooze.mockResolvedValue({
    ok: true,
    result: { group_id: "g_alpha", kind: "request", id: "a1", until: "2027-01-02T08:00:00Z" },
  });
  const summary: Summary = {
    state: "fresh",
    pending: 2,
    revision: "a",
    tasks: { state: "fresh", count: 2, items: [task("T1"), task("T2")] },
    snooze: {
      state: "fresh",
      pending: 1,
      taskCount: 1,
      items: [
        snoozed("a2", "2027-01-03T08:00:00Z"),
        { kind: "task", id: "T2", until: "2027-01-02T09:00:00Z" },
      ],
    },
  };
  await render(groups(["g_alpha", "Alpha"]), { g_alpha: summary });

  // Now reads the pages without what was put off, and shows the rest.
  expect(mocks.page.mock.calls[0][3]).toBe("now");
  expect(cards()).toEqual(["a1", "task:T1"]);
  const tabs = [...host.querySelectorAll('[role="tab"]')].map((node) => node.textContent);
  expect(tabs).toEqual(["pendingInboxNow", "pendingInboxSnoozed"]);

  // The clock on a request: the five spans, then the one chosen is saved for that request.
  const clock = host.querySelector<HTMLButtonElement>(
    '[data-pending-inbox-card="a1"] [data-snooze-trigger]',
  )!;
  expect(clock.getAttribute("aria-label")).toBe("snooze");
  expect(
    host.querySelector('[data-pending-inbox-card="task:T1"] [data-snooze-trigger]'),
  ).not.toBeNull();
  await act(async () => clock.click());
  const choices = [...document.querySelectorAll("[data-snooze-duration]")].map((node) =>
    node.getAttribute("data-snooze-duration"),
  );
  expect(choices).toEqual(["10800", "86400", "172800", "259200", "604800"]);
  await act(async () =>
    document.querySelector<HTMLButtonElement>('[data-snooze-duration="10800"]')!.click(),
  );
  expect(mocks.snooze).toHaveBeenCalledWith("g_alpha", { kind: "request", id: "a1" }, 10800, null);
  expect(useUIStore.getState().notice?.message).toBe("snoozeDone");

  // Snoozed: soonest back first, each opening its own place; Wake now sends back the time it holds.
  const snoozedTab = [...host.querySelectorAll<HTMLButtonElement>('[role="tab"]')][1];
  await act(async () => snoozedTab.click());
  const rows = [...host.querySelectorAll("[data-snoozed-item]")].map((node) =>
    node.getAttribute("data-snoozed-item"),
  );
  expect(rows).toEqual(["T2", "a2"]);
  expect(host.querySelector('[data-snoozed-item="a2"]')!.textContent).toContain("Question a2");
  expect(host.querySelector('[data-snoozed-item="a2"]')!.textContent).toContain("Peer");
  expect(host.querySelector('[data-snoozed-item="T2"]')!.textContent).toContain("Task T2");
  await act(async () =>
    host.querySelector<HTMLButtonElement>('[data-snoozed-item="a2"] button')!.click(),
  );
  expect(opened).toEqual([["g_alpha", "a2"]]);
  mocks.snooze.mockResolvedValueOnce({
    ok: true,
    result: { group_id: "g_alpha", kind: "task", id: "T2", until: null },
  });
  await act(async () => host.querySelector<HTMLButtonElement>('[data-snooze-wake="T2"]')!.click());
  expect(mocks.snooze).toHaveBeenLastCalledWith(
    "g_alpha",
    { kind: "task", id: "T2", rev: 4 },
    null,
    "2027-01-02T09:00:00Z",
  );
  expect(useUIStore.getState().notice?.message).toBe("snoozeWoken");

  // Nothing snoozed any more: the tabs leave and Now is shown.
  await render(groups(["g_alpha", "Alpha"]), {
    g_alpha: { ...summary, snooze: { state: "fresh", pending: 2, taskCount: 2, items: [] } },
  });
  expect(host.querySelector('[role="tab"]')).toBeNull();
  expect(host.querySelector("[data-snoozed-list]")).toBeNull();
});

it("shows everything, without the clock, while snoozes cannot be read", async () => {
  pages = { g_alpha: page([["a1", "open"]], "g_alpha") };
  await render(groups(["g_alpha", "Alpha"]), {
    g_alpha: { state: "fresh", pending: 1, revision: "a", snooze: { state: "unknown" } },
  });
  expect(mocks.page.mock.calls[0][3]).toBeUndefined();
  expect(cards()).toEqual(["a1"]);
  expect(host.querySelector("[data-snooze-unknown]")?.textContent).toBe("snoozeUnavailable");
  expect(host.querySelector("[data-snooze-trigger]")).toBeNull();
  expect(host.querySelector('[role="tab"]')).toBeNull();
});

it("says nothing needs you now, not that nothing waits, while everything is snoozed", async () => {
  await render(groups(["g_alpha", "Alpha"]), {
    g_alpha: {
      state: "fresh",
      pending: 1,
      revision: "a",
      snooze: {
        state: "fresh",
        pending: 0,
        taskCount: 0,
        items: [
          {
            kind: "request",
            id: "a1",
            by: "peer",
            byName: "peer",
            ts: "2026-12-03T10:00:00Z",
            preview: "Question a1",
            until: "2027-01-03T08:00:00Z",
          },
        ],
      },
    },
  });
  expect(mocks.page).not.toHaveBeenCalled();
  expect(cards()).toEqual([]);
  const tabs = [...host.querySelectorAll('[role="tab"]')].map((node) => node.textContent);
  expect(tabs).toEqual(["pendingInboxNow", "pendingInboxSnoozed"]);
  expect(host.textContent).toContain("pendingInboxNowEmpty");
  expect(host.textContent).not.toContain("pendingInboxEmpty");
});
