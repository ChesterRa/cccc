// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { PendingSummaryContext } from "./context";
import { PendingInbox } from "./PendingInbox";
import {
  createPendingReplyStore,
  PendingReplyStoreContext,
  stepKey,
  type PendingReplyStoreApi,
} from "./store";
import type { Summary, UserTaskItem } from "./usePendingSummary";
import { FOLLOW_UP_LIMIT, followUpEvents, followUpNames } from "./userTaskFollowUp";
import { setComposerSendKey } from "../../stores/composerSendKey";
import { useUIStore } from "../../stores/useUIStore";
import type { GroupMeta, LedgerEvent } from "../../types";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: { name?: string }) =>
      options?.name ? `${key}:${options.name}` : key,
    i18n: { language: "en" },
  }),
}));
// Network boundaries: reading an instruction, the task's messages, sending, marking done.
const mocks = vi.hoisted(() => ({
  window: vi.fn(),
  search: vi.fn(),
  send: vi.fn(),
  done: vi.fn(),
}));
vi.mock("../../services/api/pendingReplies", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/pendingReplies")>()),
  markUserStepDone: mocks.done,
}));
vi.mock("../../services/api/messaging", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/messaging")>()),
  fetchMessageWindow: mocks.window,
}));
vi.mock("../../services/api/context", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/context")>()),
  sendMessage: mocks.send,
}));
vi.mock("../../services/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api")>()),
  searchChatMessages: mocks.search,
}));

const M1 = "1".repeat(32);
const TASK_REF = [{ kind: "task_ref", task_id: "T5" }];
let clock = Date.UTC(2027, 0, 1, 10);
const chat = (
  id: string,
  by: string,
  to: string[],
  extra: Record<string, unknown> = {},
): LedgerEvent => ({
  id,
  group_id: "g1",
  kind: "chat.message",
  by,
  ts: new Date((clock += 1000)).toISOString(),
  data: { to, message_mode: "send", text: `text ${id}`, ...extra },
});
const found = (id: string) => ({
  ok: true,
  result: {
    center_id: id,
    center_index: 0,
    events: [chat(id, "peer", ["user"], { text: "Push the SDK", refs: TASK_REF })],
    has_more_before: false,
    has_more_after: false,
    count: 1,
  },
});
const searched = (events: LedgerEvent[]) => ({
  ok: true,
  result: { events, has_more: false, count: events.length, include_task_replies: true },
});
const sentOk = async (
  groupId: string,
  text: string,
  to: string[],
  _files: File[] | undefined,
  _mode: string,
  clientId: string,
) => ({
  ok: true,
  result: {
    event: {
      id: `sent-${clientId}`,
      group_id: groupId,
      kind: "chat.message",
      by: "user",
      data: { text, to, client_id: clientId, refs: TASK_REF },
    },
  },
});

type Target = UserTaskItem["replyTarget"];
const WRITER: Target = { id: "peer", name: "Writer" };
const summaryWith = (replyTarget: Target = WRITER): Summary => ({
  state: "fresh",
  pending: 0,
  revision: "r1",
  tasks: {
    state: "fresh",
    count: 1,
    items: [
      {
        taskId: "T5",
        title: "Push the SDK",
        assignee: "peer",
        assigneeName: "Writer",
        rev: 3,
        instructions: [M1],
        replyTarget,
      },
    ],
  },
});

let host: HTMLDivElement;
let root: Root;
let store: PendingReplyStoreApi;
const refresh = vi.fn();
const view = vi.fn();

async function render(summary: Summary, state: GroupMeta["state"] = "active") {
  const groups = [{ group_id: "g1", title: "Work", state } as GroupMeta];
  await act(async () =>
    root.render(
      <PendingReplyStoreContext.Provider value={store}>
        <PendingSummaryContext.Provider value={{ summaries: { g1: summary }, refresh }}>
          <PendingInbox
            orderedGroups={groups}
            archivedGroupIds={[]}
            isDark={false}
            groupLabelById={{}}
            onOpenSidebar={() => {}}
            onOpenGroup={() => {}}
            onOpenMessage={() => {}}
            onOpenTaskDetails={() => {}}
            onViewTaskConversation={view}
          />
        </PendingSummaryContext.Provider>
      </PendingReplyStoreContext.Provider>,
    ),
  );
}

const row = () =>
  host.querySelector<HTMLButtonElement>('[data-user-task="T5"] button[aria-expanded]');
const box = () => host.querySelector<HTMLTextAreaElement>('[data-user-task-reply="T5"] textarea');
const sendButton = () => host.querySelector<HTMLButtonElement>('[data-user-task-send="T5"]');
const retryButton = () => host.querySelector<HTMLButtonElement>('[data-user-task-retry="T5"]');
const doneButton = () => host.querySelector<HTMLButtonElement>('[data-user-task-done="T5"]');
const heldHint = () => host.querySelector('[data-user-task-held="T5"]');
const toLine = () => host.querySelector("[data-user-task-reply-to]");
const alertText = () =>
  host.querySelector('[data-user-task-reply="T5"] [role="alert"]')?.textContent ?? "";
const click = async (node: HTMLElement | null | undefined) => {
  expect(node).toBeTruthy();
  await act(async () => node!.click());
};
const type = async (value: string) => {
  const input = box()!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
      input,
      value,
    );
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
};
const pressEnter = (init: KeyboardEventInit) =>
  act(async () => {
    box()!.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...init }),
    );
  });
const sentCall = (index = 0) => {
  const [groupId, text, to, files, mode, clientId, refs] = mocks.send.mock.calls[index];
  return { groupId, text, to, files, mode, clientId, refs };
};

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  for (const mock of Object.values(mocks)) mock.mockReset();
  refresh.mockReset();
  view.mockReset();
  mocks.window.mockImplementation(async (_group: string, id: string) => found(id));
  mocks.search.mockResolvedValue(searched([]));
  mocks.send.mockImplementation(sentOk);
  setComposerSendKey("mod_enter");
  useUIStore.setState({ showPendingPrompts: true, notice: null });
  store = createPendingReplyStore();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

it("keeps the follow-up to the user's thread after the instructions: the task's messages and replies down from them", () => {
  // Replaced by the instruction now listed, and answered before it.
  const replaced = chat("a0", "peer", ["user"], { refs: TASK_REF, text: "Old command" });
  const early = chat("a1", "peer", ["user"], { reply_to: "a0" });
  const instruction = chat(M1, "peer", ["user"], { text: "New command" });
  const ask = chat("a2", "user", ["peer"], { refs: TASK_REF });
  const answer = chat("a3", "peer", ["user"], { reply_to: "a2" });
  const onInstruction = chat("a4", "peer", ["user"], { reply_to: M1 });
  const between = chat("a5", "peer", ["lead"], { refs: TASK_REF });
  const relayed = chat("a6", "lead", ["user"], { reply_to: "a5" });
  // Only the text names the task: no thread starts there, not even for a reply to it.
  const mention = chat("a7", "lead", ["user"], { text: "Status: T5 and T6 wait for you" });
  const onMention = chat("a8", "lead", ["user"], { reply_to: "a7", text: "T5 T6 progress" });
  const other = chat("a9", "user", ["peer"], { refs: [{ kind: "task_ref", task_id: "T6" }] });
  const late = chat("b0", "peer", ["user"], { reply_to: "a0", text: "Use the new one" });
  const events = [replaced, early, instruction, ask, answer, onInstruction, between, relayed];
  events.push(mention, onMention, other, late, ask);
  expect(
    followUpEvents(events, "T5", [M1], Date.parse(instruction.ts!)).map((event) => event.id),
  ).toEqual(["a2", "a3", "a4", "a6", "b0"]);

  // A long thread shows its most recent messages; the conversation holds the rest.
  const many = Array.from({ length: FOLLOW_UP_LIMIT + 5 }, (_, index) =>
    chat(`m${index}`, "user", ["peer"], { refs: TASK_REF }),
  );
  const shown = followUpEvents(many, "T5", [], Date.parse(many[0].ts!) - 1);
  expect(shown).toHaveLength(FOLLOW_UP_LIMIT);
  expect(shown[0].id).toBe("m5");
  expect(shown.at(-1)?.id).toBe(`m${FOLLOW_UP_LIMIT + 4}`);
});

it("explains the step action after the instructions, before the follow-up and reply box", async () => {
  await render(summaryWith());
  await click(row());
  const sections = ["instruction", "done", "follow-up", "reply"].map(
    (part) => `[data-user-task-${part}]`,
  );
  const order = host.querySelectorAll(sections.join(","));
  expect(order).toHaveLength(sections.length);
  sections.forEach((selector, index) => expect(order[index].matches(selector)).toBe(true));
  const effect = document.getElementById(doneButton()!.getAttribute("aria-describedby")!);
  expect(effect?.textContent).toBe("userTaskMarkEffect");
});

it("starts the follow-up after the latest instruction, and lists none without one read", async () => {
  // Sent before the instruction now listed, which replaced it.
  mocks.search.mockResolvedValue(
    searched([chat("old", "peer", ["user"], { refs: TASK_REF, text: "Old command" })]),
  );
  await render(summaryWith());
  await click(row());
  expect(host.querySelector("[data-user-task-follow-up-message]")).toBeNull();
  expect(host.textContent).toContain("userTaskFollowUpNone");

  // Without an instruction read, nothing says where the follow-up begins.
  await click(row());
  mocks.window.mockResolvedValue({ ok: false, error: { code: "event_not_found", message: "" } });
  await click(row());
  expect(host.querySelector("[data-user-task-follow-up-message]")).toBeNull();
  expect(host.textContent).toContain("userTaskFollowUpUnavailable");
  expect(host.textContent).not.toContain("userTaskFollowUpNone");
});

it("names members by what they signed in the conversation, and by the summary's current names first", () => {
  const events = [
    chat("a1", "peer", ["user"], { sender_title: "Old name" }),
    chat("a2", "lead", ["user"], { sender_title: "  Lead  " }),
    chat("a3", "user", ["peer"], { sender_title: "Me" }),
    chat("a4", "other", ["user"]),
  ];
  const names = followUpNames(events, [
    { id: "peer", name: "Writer" },
    null,
    { id: "user", name: "X" },
  ]);
  expect([...names.entries()]).toEqual([
    ["peer", "Writer"],
    ["lead", "Lead"],
  ]);
});

it("sends a reply to the named member with the task's reference, keeps the step, and reads the follow-up again", async () => {
  await render(summaryWith());
  expect(mocks.search).not.toHaveBeenCalled();
  await click(row());
  expect(mocks.search).toHaveBeenCalledTimes(1);
  expect(mocks.search.mock.calls[0].slice(0, 3)).toEqual([
    "g1",
    "",
    expect.objectContaining({ taskId: "T5", includeTaskReplies: true }),
  ]);
  expect(host.textContent).toContain("userTaskFollowUpNone");
  expect(toLine()?.textContent).toBe("userTaskReplyTo:Writer");
  expect(toLine()?.getAttribute("title")).toBe("peer");
  expect(sendButton()?.disabled).toBe(true);
  expect(doneButton()?.disabled).toBe(false);

  // Words in the box hold the step: marking done now would pass them by.
  await type("What does step 2 mean?");
  expect(sendButton()?.disabled).toBe(false);
  expect(doneButton()?.disabled).toBe(true);
  expect(heldHint()?.textContent).toBe("userTaskReplyHeld");

  mocks.search.mockResolvedValue(
    searched([
      chat("b1", "user", ["peer"], { text: "What does step 2 mean?", refs: TASK_REF }),
      chat("b2", "peer", ["user"], { text: "Run the push", reply_to: "b1" }),
    ]),
  );
  await click(sendButton());
  expect(mocks.send).toHaveBeenCalledTimes(1);
  const sent = sentCall();
  expect(sent).toMatchObject({
    groupId: "g1",
    text: "What does step 2 mean?",
    to: ["peer"],
    files: undefined,
    mode: "send",
    refs: TASK_REF,
  });
  expect(sent.clientId).toMatch(/^[0-9a-f-]{36}$/);
  expect(mocks.done).not.toHaveBeenCalled();
  // Sent: the box is empty, the step stays, and the thread is read again.
  expect(box()?.value).toBe("");
  expect(store.getState().steps).toEqual({});
  expect(doneButton()?.disabled).toBe(false);
  expect(heldHint()).toBeNull();
  expect(mocks.search).toHaveBeenCalledTimes(2);
  expect(
    [...host.querySelectorAll("[data-user-task-follow-up-message]")].map((node) =>
      node.getAttribute("data-user-task-follow-up-message"),
    ),
  ).toEqual(["b1", "b2"]);
  expect(host.textContent).not.toContain("userTaskFollowUpNone");
  // Your message names the member as the line above the box does, not by its ID.
  const yours = host.querySelector('[data-user-task-follow-up-message="b1"]');
  expect(yours?.textContent).toContain("Writer");
  expect(yours?.textContent).not.toContain("peer");

  // Read again only on request: a summary refresh does not.
  await render(summaryWith());
  expect(mocks.search).toHaveBeenCalledTimes(2);
  await click(host.querySelector<HTMLButtonElement>('[data-user-task-follow-up-refresh="T5"]'));
  expect(mocks.search).toHaveBeenCalledTimes(3);
});

it("sends again exactly what an unconfirmed send carried, and frees the box after a refusal", async () => {
  await render(summaryWith());
  await click(row());
  await type("Done on my side");
  mocks.send.mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR", message: "" } });
  await click(sendButton());
  expect(alertText()).toBe("sendResultUnknown");
  expect(box()?.readOnly).toBe(true);
  expect(box()?.value).toBe("Done on my side");
  expect(sendButton()).toBeNull();
  expect(host.querySelector('[data-user-task-reply="T5"] [data-attach-files]')).toBeNull();
  expect(doneButton()?.disabled).toBe(true);
  // The thread is read so the user can see whether it arrived.
  expect(mocks.search).toHaveBeenCalledTimes(2);

  // While it is unconfirmed the box names the member it went to, whoever the step is for now,
  // and asks for no confirmation: a retry goes to that member.
  await render(summaryWith(null));
  expect(toLine()?.textContent).toBe("userTaskReplyTo:Writer");
  expect(toLine()?.getAttribute("data-user-task-reply-to")).toBe("peer");
  await render(summaryWith({ id: "lead", name: "Lead" }));
  expect(toLine()?.textContent).toBe("userTaskReplyTo:Writer");
  expect(host.querySelector("[data-user-task-reply-changed]")).toBeNull();

  // Retried under the same ID, to the same member, by the send key as by the button.
  mocks.send.mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR", message: "" } });
  await pressEnter({ ctrlKey: true });
  await click(retryButton());
  expect(mocks.send).toHaveBeenCalledTimes(3);
  for (const index of [1, 2]) {
    expect(sentCall(index)).toMatchObject({
      text: "Done on my side",
      to: ["peer"],
      clientId: sentCall(0).clientId,
    });
  }
  expect(box()?.value).toBe("");
  expect(box()?.readOnly).toBe(false);
  // Confirmed: the next message is for the member the step is for now.
  expect(toLine()?.textContent).toBe("userTaskReplyTo:Lead");

  // A refusal wrote nothing: the draft stays to change, and the next send is a new one.
  await render(summaryWith());
  await type("Second try");
  mocks.send.mockResolvedValueOnce({
    ok: false,
    error: { code: "permission_denied", message: "not allowed" },
  });
  await click(sendButton());
  expect(alertText()).not.toBe("");
  expect(alertText()).not.toBe("sendResultUnknown");
  expect(box()?.readOnly).toBe(false);
  expect(box()?.value).toBe("Second try");
  expect(retryButton()).toBeNull();
  expect(doneButton()?.disabled).toBe(true);
  await click(sendButton());
  expect(mocks.send).toHaveBeenCalledTimes(5);
  expect(sentCall(4).clientId).not.toBe(sentCall(3).clientId);
});

it("keeps the ID when the daemon cannot say whether it recorded the message", async () => {
  await render(summaryWith());
  await click(row());
  await type("Attached the log");
  // The Web reports a connection the daemon dropped after the request as unavailable, and a
  // retry whose ID could not be checked did not write, but says nothing of the first try.
  mocks.send.mockResolvedValueOnce({
    ok: false,
    error: { code: "daemon_unavailable", message: "" },
  });
  mocks.send.mockResolvedValueOnce({
    ok: false,
    error: { code: "idempotency_unavailable", message: "" },
  });
  await click(sendButton());
  expect(alertText()).toBe("sendResultUnknown");
  await click(retryButton());
  expect(alertText()).toBe("sendResultUnknown");
  expect(box()?.value).toBe("Attached the log");
  expect(doneButton()?.disabled).toBe(true);
  await click(retryButton());
  expect(mocks.send).toHaveBeenCalledTimes(3);
  expect(new Set(mocks.send.mock.calls.map((call) => call[5])).size).toBe(1);
  expect(box()?.value).toBe("");
});

it("reads the follow-up again in a row opened while its send was on the way", async () => {
  await render(summaryWith());
  await click(row());
  await type("Pushed");
  let finish: (value: unknown) => void = () => {};
  mocks.send.mockImplementationOnce(
    (...args: Parameters<typeof sentOk>) =>
      new Promise((resolve) => {
        finish = () => resolve(sentOk(...args));
      }),
  );
  await click(sendButton());
  // Closed and opened again: a new row, which reads the list before the message is in it.
  await click(row());
  expect(box()).toBeNull();
  await click(row());
  expect(mocks.search).toHaveBeenCalledTimes(2);
  expect(box()?.readOnly).toBe(true);
  mocks.search.mockResolvedValue(
    searched([chat("b1", "user", ["peer"], { text: "Pushed", refs: TASK_REF })]),
  );
  await act(async () => finish(undefined));
  expect(box()?.value).toBe("");
  expect(mocks.search).toHaveBeenCalledTimes(3);
  expect(
    [...host.querySelectorAll("[data-user-task-follow-up-message]")].map((node) =>
      node.getAttribute("data-user-task-follow-up-message"),
    ),
  ).toEqual(["b1"]);
});

it("keeps the box focusable, not disabled, while a send is out, so the keyboard stays in it", async () => {
  await render(summaryWith());
  await click(row());
  await type("Checking now");
  let finish: (value: unknown) => void = () => {};
  mocks.send.mockImplementationOnce(
    (...args: Parameters<typeof sentOk>) =>
      new Promise((resolve) => {
        finish = () => resolve(sentOk(...args));
      }),
  );
  await act(async () => box()!.focus());
  await pressEnter({ ctrlKey: true });
  // A disabled box would drop the focus, and the list would move it to the whole row.
  expect(box()?.disabled).toBe(false);
  expect(box()?.readOnly).toBe(true);
  expect(sendButton()?.disabled).toBe(true);
  expect(document.activeElement).toBe(box());
  await act(async () => finish(undefined));
  expect(box()?.value).toBe("");
  expect(box()?.readOnly).toBe(false);
  expect(document.activeElement).toBe(box());
});

it("takes nothing new while Mark this step done is on its way or confirmed, and gives the box back when refused", async () => {
  await render(summaryWith());
  await click(row());
  const attach = () =>
    host.querySelector<HTMLButtonElement>('[data-user-task-reply="T5"] [data-attach-files]');
  expect(box()?.readOnly).toBe(false);
  let answer: (value: unknown) => void = () => {};
  mocks.done.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        answer = resolve;
      }),
  );
  await click(doneButton());
  // Words typed now would leave with the row.
  expect(box()?.readOnly).toBe(true);
  expect(attach()?.disabled).toBe(true);
  await act(async () =>
    answer({ ok: false, error: { code: "task_conflict", message: "changed" } }),
  );
  expect(box()?.readOnly).toBe(false);
  expect(attach()?.disabled).toBe(false);

  mocks.done.mockResolvedValueOnce({
    ok: true,
    result: { task_id: "T5", rev: 4, notification: "recorded" },
  });
  await click(doneButton());
  // Marked: closed until the list read again drops the row.
  expect(box()?.readOnly).toBe(true);
  expect(attach()?.disabled).toBe(true);
});

it("gives words alone a deadline for their answer, and an upload as long as it needs", async () => {
  await render(summaryWith());
  await click(row());
  await type("Pushed");
  await click(sendButton());
  expect(mocks.send.mock.calls[0][7]).toBeInstanceOf(AbortSignal);

  const picker = host.querySelector<HTMLInputElement>(
    '[data-user-task-reply="T5"] [data-attach-files-input]',
  )!;
  const shot = new File(["png"], "screen.png", { type: "image/png" });
  await act(async () => {
    Object.defineProperty(picker, "files", { value: [shot], configurable: true });
    picker.dispatchEvent(new Event("change", { bubbles: true }));
  });
  await click(sendButton());
  expect(mocks.send.mock.calls[1][3]).toEqual([shot]);
  expect(mocks.send.mock.calls[1][7]).toBeUndefined();
});

it("keeps a draft when its recipient changes and sends only after the new one is confirmed", async () => {
  await render(summaryWith());
  await click(row());
  await type("Which token?");
  await render(summaryWith({ id: "lead", name: "Lead" }));
  expect(box()?.value).toBe("Which token?");
  expect(host.querySelector('[data-user-task-reply-changed="lead"]')?.textContent).toContain(
    "userTaskReplyTargetChanged:Lead",
  );
  expect(sendButton()?.disabled).toBe(true);
  await pressEnter({ ctrlKey: true });
  expect(mocks.send).not.toHaveBeenCalled();

  await click(host.querySelector<HTMLButtonElement>('[data-user-task-reply-confirm="lead"]'));
  expect(host.querySelector("[data-user-task-reply-changed]")).toBeNull();
  expect(toLine()?.textContent).toBe("userTaskReplyTo:Lead");
  await click(sendButton());
  expect(sentCall()).toMatchObject({ text: "Which token?", to: ["lead"] });
});

it("says why nothing can be sent without a recipient, and keeps the draft for when one appears", async () => {
  await render(summaryWith(null));
  await click(row());
  expect(toLine()?.textContent).toBe("userTaskReplyNoTarget");
  await type("Anyone?");
  expect(sendButton()?.disabled).toBe(true);
  expect(doneButton()?.disabled).toBe(true);
  await pressEnter({ ctrlKey: true });
  expect(mocks.send).not.toHaveBeenCalled();

  // Written while no one could take it: the first recipient is confirmed too.
  await render(summaryWith());
  expect(box()?.value).toBe("Anyone?");
  expect(sendButton()?.disabled).toBe(true);
  await click(host.querySelector<HTMLButtonElement>('[data-user-task-reply-confirm="peer"]'));
  await click(sendButton());
  expect(sentCall()).toMatchObject({ text: "Anyone?", to: ["peer"] });
});

it("sends with the composer's send key, never while an input method composes, and never marks done", async () => {
  await render(summaryWith());
  await click(row());
  await type("ok");
  await pressEnter({});
  await pressEnter({ ctrlKey: true, isComposing: true });
  await pressEnter({ ctrlKey: true, keyCode: 229 } as KeyboardEventInit);
  expect(mocks.send).not.toHaveBeenCalled();
  await pressEnter({ ctrlKey: true });
  expect(mocks.send).toHaveBeenCalledTimes(1);
  expect(mocks.done).not.toHaveBeenCalled();

  // With the Enter preference a bare Enter sends, and Shift+Enter stays a new line.
  setComposerSendKey("enter");
  await type("second");
  await pressEnter({ shiftKey: true });
  expect(mocks.send).toHaveBeenCalledTimes(1);
  await pressEnter({});
  expect(mocks.send).toHaveBeenCalledTimes(2);
  expect(mocks.done).not.toHaveBeenCalled();
});

it("attaches files from the picker and sends them, with or without words", async () => {
  await render(summaryWith());
  await click(row());
  const picker = host.querySelector<HTMLInputElement>(
    '[data-user-task-reply="T5"] [data-attach-files-input]',
  )!;
  const opened = vi.spyOn(picker, "click").mockImplementation(() => {});
  await click(
    host.querySelector<HTMLButtonElement>('[data-user-task-reply="T5"] [data-attach-files]'),
  );
  expect(opened).toHaveBeenCalledTimes(1);

  const shot = new File(["png"], "screen.png", { type: "image/png" });
  await act(async () => {
    Object.defineProperty(picker, "files", { value: [shot], configurable: true });
    picker.dispatchEvent(new Event("change", { bubbles: true }));
  });
  expect(host.querySelector('[data-user-task-reply="T5"] [data-composer-file-tray]')).toBeTruthy();
  expect(doneButton()?.disabled).toBe(true);
  expect(sendButton()?.disabled).toBe(false);
  await click(sendButton());
  expect(sentCall()).toMatchObject({ text: "", to: ["peer"], files: [shot] });
  expect(host.querySelector('[data-user-task-reply="T5"] [data-composer-file-tray]')).toBeNull();
});

it("keeps a draft through a collapse and a summary refresh, and says nothing of waking: a message wakes the Group", async () => {
  await render(summaryWith(), "paused");
  await click(row());
  await type("Half written");
  await click(row());
  await render(summaryWith(), "paused");
  await click(row());
  expect(box()?.value).toBe("Half written");
  expect(store.getState().steps[stepKey("g1", "T5")]?.draft.to).toBe("peer");
  await click(sendButton());
  expect(mocks.send).toHaveBeenCalledTimes(1);
  expect(box()?.value).toBe("");
  expect(useUIStore.getState().notice).toBeNull();
});

it("opens the task's conversation, addressed to the member a reply would go to", async () => {
  await render(summaryWith({ id: "lead", name: "Lead" }));
  await click(row());
  await click(host.querySelector<HTMLButtonElement>('[data-user-task-view-conversation="T5"]'));
  expect(view).toHaveBeenCalledExactlyOnceWith("g1", "T5", "Push the SDK", "lead");
});

it("shows no box where the user cannot write", async () => {
  const groups = [{ group_id: "g1", title: "Work", state: "active" } as GroupMeta];
  await act(async () =>
    root.render(
      <PendingSummaryContext.Provider value={{ summaries: { g1: summaryWith() }, refresh }}>
        <PendingInbox
          orderedGroups={groups}
          archivedGroupIds={[]}
          isDark={false}
          groupLabelById={{}}
          onOpenSidebar={() => {}}
          onOpenGroup={() => {}}
          onOpenMessage={() => {}}
          onOpenTaskDetails={() => {}}
          onViewTaskConversation={view}
        />
      </PendingSummaryContext.Provider>,
    ),
  );
  await click(row());
  expect(box()).toBeNull();
  expect(mocks.search).not.toHaveBeenCalled();
  expect(doneButton()?.disabled).toBe(false);
});
