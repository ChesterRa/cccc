// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { MessageSearch } from "./MessageSearch";
import { apiJson } from "../services/api";
import { clearAuthToken } from "../services/api/base";
import type { Actor } from "../types";
import { capturedActors, capturedSenderEvents } from "./senderEvents.fixture";
vi.mock("../services/api", () => ({ apiJson: vi.fn() }));
vi.mock("../hooks/chat/useGroupTaskIndex", () => {
  const entries = [
    { id: "T12", title: "Ship search", status: "active" },
    { id: "T13", title: "Fix layout", status: "active" },
    { id: "T14", title: "Fix layout", status: "done" },
  ];
  const byId = new Map(entries.map((entry) => [entry.id, entry]));
  return { useGroupTaskIndex: () => ({ ready: true, entries, byId }) };
});
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, string>) =>
      values?.query ? `${key}: ${values.query}` : values?.name ? `${key}: ${values.name}` : key,
  }),
}));
let root: ReturnType<typeof createRoot>, host: HTMLDivElement;
// A closed search is kept per Group for the page session, so each test uses its own Group.
let testCount = 0;
let gid = "g1";
const response = (text: string, hasMore = false) => ({
  ok: true as const,
  result: {
    events: [
      { id: text, kind: "chat.message", ts: "2026-09-17T00:00:00Z", by: "worker", data: { text } },
    ],
    has_more: hasMore,
    count: 1,
  },
});
const render = (groupId = gid, isOpen = true) =>
  act(async () =>
    root.render(
      isOpen ? (
        <MessageSearch
          groupId={groupId}
          actors={[{ id: "worker", title: "Review lead" } as Actor]}
          onClose={() => {}}
          onReply={() => {}}
          onJumpToMessage={() => {}}
        />
      ) : null,
    ),
  );
const renderWith = (actors: Actor[] = [{ id: "worker", title: "Review lead" } as Actor]) =>
  act(async () =>
    root.render(
      <MessageSearch
        groupId={gid}
        actors={actors}
        onClose={() => {}}
        onReply={() => {}}
        onJumpToMessage={() => {}}
      />,
    ),
  );
const trigger = (filter: string) =>
  host.querySelector<HTMLButtonElement>(`[data-search-filter="${filter}"]`)!;
const menuLabels = async (filter: string) => {
  await act(async () => trigger(filter).click());
  const labels = [...document.querySelectorAll('[role="menuitemradio"]')].map(
    (item) => item.textContent,
  );
  await act(async () => trigger(filter).click());
  return labels;
};
const choose = async (filter: string, label: string) => {
  await act(async () => trigger(filter).click());
  await act(async () => {
    [...document.querySelectorAll<HTMLElement>('[role="menuitemradio"]')]
      .find((item) => item.textContent?.replace("✓", "") === label)!
      .click();
  });
};
async function query(value: string) {
  await act(async () => {
    const input = host.querySelector("input")!;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
const submit = () =>
  act(async () => {
    host
      .querySelector("form")!
      .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  });
const click = (text: string) =>
  act(async () => {
    [...host.querySelectorAll("button")].find((button) => button.textContent === text)!.click();
  });
beforeEach(() => {
  gid = `g${++testCount}`;
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.mocked(apiJson).mockReset();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});
it("starts with guidance, a readable Group and Actor names, without querying", async () => {
  await render();
  expect(host.textContent).toContain("searchStart");
  expect(host.textContent).not.toContain("noResults");
  expect(await menuLabels("by")).toContain("Review lead");
  expect(apiJson).not.toHaveBeenCalled();
});
it("distinguishes an empty result from a network failure", async () => {
  await render();
  vi.mocked(apiJson).mockResolvedValueOnce({ ok: true, result: { events: [], has_more: false } });
  await submit();
  expect(host.textContent).toContain("noResults");
  vi.mocked(apiJson).mockRejectedValueOnce(new Error("offline"));
  await submit();
  expect(host.querySelector('[role="alert"]')!.textContent).toBe("searchFailed");
  expect(host.textContent).not.toContain("noResults");
});
it("uses a localized reply label for the sender, including the user and an unknown sender", async () => {
  await renderWith();
  const labels = [
    { by: "worker", expected: "replyToSender: Review lead" },
    { by: "user", expected: "replyToSender: messageAuthorYou" },
    { by: "", expected: "reply" },
  ];
  for (const { by, expected } of labels) {
    const result = response("example");
    result.result.events[0].by = by;
    vi.mocked(apiJson).mockResolvedValueOnce(result);
    await submit();
    expect(host.querySelector(`button[aria-label="${expected}"]`)).not.toBeNull();
  }
});
it("uses the submitted query for highlighting, filters and pagination while a new draft is typed", async () => {
  await render();
  await query("alpha");
  vi.mocked(apiJson).mockResolvedValue(response("alpha found", true));
  await submit();
  await query("beta");
  expect(host.querySelector("mark")!.textContent).toBe("alpha");
  await click("loadOlderResults");
  expect(String(vi.mocked(apiJson).mock.lastCall?.[0])).toContain("q=alpha");
  expect(String(vi.mocked(apiJson).mock.lastCall?.[0])).toContain("before=alpha");
  await click("kindNotify");
  expect(String(vi.mocked(apiJson).mock.lastCall?.[0])).toContain("q=alpha&kind=notify");
  expect(String(vi.mocked(apiJson).mock.lastCall?.[0])).not.toContain("before=");
});
it("ignores an older response after a filter changes", async () => {
  let resolve!: (value: ReturnType<typeof response>) => void;
  vi.mocked(apiJson).mockImplementationOnce(
    () =>
      new Promise((done) => {
        resolve = done;
      }),
  );
  await render();
  await query("alpha");
  await submit();
  vi.mocked(apiJson).mockResolvedValueOnce(response("new result"));
  await click("kindChat");
  await act(async () => resolve(response("old result")));
  expect(host.textContent).toContain("new result");
  expect(host.textContent).not.toContain("old result");
});
it("ignores pending results in another Group and starts that Group's search fresh", async () => {
  let resolve!: (value: ReturnType<typeof response>) => void;
  vi.mocked(apiJson).mockImplementationOnce(
    () =>
      new Promise((done) => {
        resolve = done;
      }),
  );
  await render("g-pending");
  await submit();
  await render("g-other");
  await act(async () => resolve(response("previous Group")));
  expect(host.textContent).not.toContain("previous Group");
  expect(host.textContent).toContain("searchStart");
});
it("drops a response that arrives after closing and runs that search again on reopening", async () => {
  let resolve!: (value: ReturnType<typeof response>) => void;
  vi.mocked(apiJson).mockImplementationOnce(
    () =>
      new Promise((done) => {
        resolve = done;
      }),
  );
  await render("g-reopen");
  await query("alpha");
  await submit();
  await render("g-reopen", false);
  await act(async () => resolve(response("stale answer")));
  vi.mocked(apiJson).mockResolvedValueOnce(response("fresh answer"));
  await render("g-reopen");
  expect(host.textContent).not.toContain("stale answer");
  expect(host.textContent).toContain("fresh answer");
  expect(String(vi.mocked(apiJson).mock.lastCall?.[0])).toContain("q=alpha");
});
it("keeps the words, filters and results of a Group after closing", async () => {
  vi.mocked(apiJson).mockResolvedValue(response("kept result"));
  await render("g-kept");
  await query("kept");
  await click("kindChat");
  await submit();
  const calls = vi.mocked(apiJson).mock.calls.length;
  await render("g-kept", false);
  await render("g-kept");
  expect(host.querySelector<HTMLInputElement>("#message-search-query")!.value).toBe("kept");
  expect(
    [...host.querySelectorAll('[role="radio"]')]
      .find((button) => button.textContent === "kindChat")!
      .getAttribute("aria-checked"),
  ).toBe("true");
  expect(host.textContent).toContain("kept result");
  expect(vi.mocked(apiJson).mock.calls.length).toBe(calls);
});
it("forgets a closed search when browser credentials change", async () => {
  vi.mocked(apiJson).mockResolvedValueOnce(response("cached fixture"));
  await render();
  await query("fixture");
  await click("kindChat");
  expect(host.textContent).toContain("cached fixture");
  await render(gid, false);

  await act(async () => clearAuthToken());
  await render();
  expect(host.querySelector<HTMLInputElement>("#message-search-query")!.value).toBe("");
  expect(host.querySelector('[role="radio"][aria-checked="true"]')?.textContent).toBe("kindAll");
  expect(host.textContent).not.toContain("cached fixture");
  expect(apiJson).toHaveBeenCalledTimes(1);
});
it("resets an open search on an auth change and discards outstanding work", async () => {
  vi.mocked(apiJson).mockResolvedValueOnce(response("first fixture", true));
  let resolve!: (value: ReturnType<typeof response>) => void;
  vi.mocked(apiJson).mockImplementationOnce(
    () =>
      new Promise((done) => {
        resolve = done;
      }),
  );
  await render();
  await query("fixture");
  await submit();
  expect(host.textContent).toContain("first fixture");
  await click("loadOlderResults");

  await act(async () => clearAuthToken());
  expect(host.querySelector<HTMLInputElement>("#message-search-query")!.value).toBe("");
  expect(host.textContent).not.toContain("first fixture");
  await act(async () => resolve(response("late fixture")));
  expect(host.textContent).not.toContain("late fixture");

  await render(gid, false);
  await render();
  expect(host.textContent).toContain("searchStart");
  expect(apiJson).toHaveBeenCalledTimes(2);
});
it("runs a filtered search immediately when a kind filter is selected before submitting a query", async () => {
  vi.mocked(apiJson).mockResolvedValueOnce(response("notify result"));
  await render();
  const filter = (label: string) =>
    [...host.querySelectorAll('[role="radio"]')].find((button) => button.textContent === label)!;
  expect(filter("kindAll").getAttribute("aria-checked")).toBe("true");
  expect(filter("kindNotify").getAttribute("aria-checked")).toBe("false");
  await click("kindNotify");
  expect(filter("kindAll").getAttribute("aria-checked")).toBe("false");
  expect(filter("kindNotify").getAttribute("aria-checked")).toBe("true");
  expect(String(vi.mocked(apiJson).mock.lastCall?.[0])).toContain("q=&kind=notify");
  expect(host.textContent).toContain("notify result");
});
it("names result senders from the actor list and keeps its fallback for user, unknown, special and empty ids", async () => {
  await renderWith(capturedActors);
  expect(await menuLabels("by")).toContain("bare");
  vi.mocked(apiJson).mockResolvedValueOnce({
    ok: true,
    result: { events: capturedSenderEvents, has_more: false, count: capturedSenderEvents.length },
  });
  await query("note");
  await submit();
  // Newest first: the list shows the page in reverse of the ledger order.
  const names = [...host.querySelectorAll("[data-search-row] span.font-semibold")].map(
    (el) => el.textContent,
  );
  expect(names).toEqual(
    [
      "Review lead",
      "bare",
      "messageAuthorYou",
      "ghost",
      "svc:chet",
      "@all",
      "—",
      "searchSenderSystem",
    ].reverse(),
  );
});
it("marks each submitted word and shows the attachment names and linked tasks it also searched", async () => {
  await render();
  await query("Roadmap  t42");
  vi.mocked(apiJson).mockResolvedValueOnce({
    ok: true,
    result: {
      events: [
        {
          id: "e1",
          kind: "chat.message",
          ts: "2026-09-17T00:00:00Z",
          by: "worker",
          data: {
            text: "Notes for T42 are in the roadmap.",
            attachments: [
              { kind: "file", path: "state/blobs/abc_q3-plan.pdf", title: "" },
              { kind: "file", path: "state/blobs/def", title: "Roadmap draft" },
            ],
            refs: [{ kind: "task_ref", task_id: "T42", title: "Ship search" }],
          },
        },
      ],
      has_more: false,
      count: 1,
    },
  });
  await submit();
  const article = host.querySelector("[data-search-result]")!;
  expect([...article.querySelectorAll("mark")].map((mark) => mark.textContent)).toEqual([
    "T42",
    "roadmap",
    "Roadmap",
    "T42",
  ]);
  expect(article.querySelector("[data-search-extras]")!.textContent).toBe(
    "abc_q3-plan.pdf  ·  Roadmap draft  ·  T42 · Ship search",
  );
});

const lastUrl = () => new URL(String(vi.mocked(apiJson).mock.lastCall?.[0]), "http://x");
const taskField = () => host.querySelector<HTMLInputElement>('input[aria-label="searchTask"]')!;
async function setValue(element: HTMLInputElement, value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(element, value);
    element.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
const dateInput = (label: string) =>
  host.querySelector(`input[aria-label="${label}"]`) as HTMLInputElement;
it("searches only what a reader sees when every kind is selected", async () => {
  vi.mocked(apiJson).mockResolvedValue(response("latest"));
  await render();
  await submit();
  expect(lastUrl().searchParams.get("kind")).toBe("messages");
  await click("kindChat");
  expect(lastUrl().searchParams.get("kind")).toBe("chat");
});
it("sends whole local days for custom dates and keeps the same bounds for older pages", async () => {
  vi.mocked(apiJson).mockResolvedValue(response("dated", true));
  await render();
  await choose("time", "searchTimeCustom");
  expect(apiJson).not.toHaveBeenCalled();
  await setValue(dateInput("searchDateFrom"), "2026-11-02");
  await setValue(dateInput("searchDateTo"), "2026-11-03");
  const since = new Date(2026, 10, 2).toISOString();
  const lastSecond = new Date(new Date(2026, 10, 4).getTime() - 1000).toISOString();
  const until = lastSecond.replace(/\.000Z$/, ".999999999Z");
  expect(lastUrl().searchParams.get("since_ts")).toBe(since);
  expect(lastUrl().searchParams.get("until_ts")).toBe(until);
  await click("loadOlderResults");
  expect(lastUrl().searchParams.get("before")).toBe("dated");
  expect(lastUrl().searchParams.get("since_ts")).toBe(since);
  expect(lastUrl().searchParams.get("until_ts")).toBe(until);
});
it("starts today at local midnight with no upper bound", async () => {
  vi.mocked(apiJson).mockResolvedValue(response("today"));
  await render();
  await choose("time", "searchTimeToday");
  const now = new Date();
  const midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate()).toISOString();
  expect(lastUrl().searchParams.get("since_ts")).toBe(midnight);
  expect(lastUrl().searchParams.has("until_ts")).toBe(false);
});
it("does not search when the start date is after the end date", async () => {
  vi.mocked(apiJson).mockResolvedValue(response("dated"));
  await render();
  await choose("time", "searchTimeCustom");
  await setValue(dateInput("searchDateTo"), "2026-11-01");
  const calls = vi.mocked(apiJson).mock.calls.length;
  await setValue(dateInput("searchDateFrom"), "2026-11-05");
  expect(vi.mocked(apiJson).mock.calls.length).toBe(calls);
  expect(host.querySelector('[role="alert"]')!.textContent).toBe("searchDateOrder");
});
it("filters by a typed task ID or a unique title, and refuses a task it cannot name", async () => {
  vi.mocked(apiJson).mockResolvedValue(response("task"));
  await render();
  const task = taskField();
  await setValue(task, "t12");
  expect(apiJson).not.toHaveBeenCalled();
  expect(host.textContent).toContain("searchTaskChatOnly");
  await submit();
  expect(lastUrl().searchParams.get("task_id")).toBe("T12");
  await setValue(task, "ship SEARCH");
  await submit();
  expect(lastUrl().searchParams.get("task_id")).toBe("T12");
  const calls = vi.mocked(apiJson).mock.calls.length;
  await setValue(task, "Fix layout");
  await submit();
  expect(vi.mocked(apiJson).mock.calls.length).toBe(calls);
  expect(host.querySelector('[role="alert"]')!.textContent).toBe("searchTaskNotFound");
  await setValue(task, "T13");
  expect(lastUrl().searchParams.get("task_id")).toBe("T13");
  expect(host.querySelector('[role="alert"]')).toBeNull();
});
it("filters by recipient, then clears every filter but keeps the searched words", async () => {
  vi.mocked(apiJson).mockResolvedValue(response("alpha"));
  await render();
  expect(host.textContent).not.toContain("searchClearFilters");
  await query("alpha");
  await submit();
  await choose("to", "Review lead");
  expect(lastUrl().searchParams.get("to")).toBe("worker");
  await click("kindChat");
  await click("searchClearFilters");
  expect(lastUrl().searchParams.get("q")).toBe("alpha");
  expect(lastUrl().searchParams.get("kind")).toBe("messages");
  expect(lastUrl().searchParams.has("to")).toBe(false);
  expect(trigger("to").dataset.value).toBe("");
  expect(host.textContent).not.toContain("searchClearFilters");
});
it("counts the results shown and marks when older ones exist", async () => {
  vi.mocked(apiJson).mockResolvedValueOnce(response("one", true));
  await render();
  await submit();
  expect(host.querySelector('[role="status"]')!.textContent).toBe(
    "searchFilteredResults · searchResultCountMore",
  );
  vi.mocked(apiJson).mockResolvedValueOnce(response("one"));
  await submit();
  expect(host.querySelector('[role="status"]')!.textContent).toBe(
    "searchFilteredResults · searchResultCount",
  );
});
it("applies an emptied task field at once and marks a typed task that is not yet applied", async () => {
  vi.mocked(apiJson).mockResolvedValue(response("task"));
  await render();
  const task = taskField();
  await setValue(task, "T12");
  expect(lastUrl().searchParams.get("task_id")).toBe("T12");
  expect(host.textContent).not.toContain("searchTaskPending");
  await setValue(task, "T1");
  expect(lastUrl().searchParams.get("task_id")).toBe("T12");
  expect(host.textContent).toContain("searchTaskPending");
  await setValue(task, "");
  expect(lastUrl().searchParams.has("task_id")).toBe(false);
  expect(host.textContent).not.toContain("searchTaskPending");
  expect(host.textContent).not.toContain("searchClearFilters");
});
it("reports when its results cover the messages and gives the bar focus after opening a result", async () => {
  vi.mocked(apiJson).mockResolvedValueOnce(response("hit"));
  const opened: string[] = [];
  const shown: boolean[] = [];
  const onShown = (value: boolean) => shown.push(value);
  await act(async () =>
    root.render(
      <MessageSearch
        groupId={gid}
        actors={[]}
        onClose={() => {}}
        onReply={() => {}}
        onJumpToMessage={(eventId) => opened.push(eventId)}
        onResultsShownChange={onShown}
      />,
    ),
  );
  await query("hit");
  await submit();
  expect(shown.at(-1)).toBe(true);
  await act(async () => host.querySelector<HTMLButtonElement>("button[data-search-row]")!.click());
  expect(opened).toEqual(["hit"]);
  expect(host.querySelector('[data-message-search="bar"]')).not.toBeNull();
  expect(shown.at(-1)).toBe(false);
  expect(document.activeElement?.getAttribute("aria-label")).toBe("searchShowResults");
});
