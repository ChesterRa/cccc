// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { useTaskViewStore } from "../features/taskView/taskViewStore";
import * as api from "../services/api";
import { useComposerStore, useGroupStore, useUIStore } from "../stores";
import { useChatOutboxStore } from "../stores/chatOutboxStore";
import {
  completeCanonicalOutboxReconciliation,
  reconcileCanonicalOutboxEvent,
} from "../utils/chatOutboxReconciliation";
import { useChatTab } from "./useChatTab";
import type { Actor } from "../types";

// Boundary: the HTTP helpers; the hook's own send state runs for real.
vi.mock("../services/api", () => ({
  sendMessage: vi.fn(),
  replyMessage: vi.fn(),
  sendCrossGroupMessage: vi.fn(),
  searchChatMessages: vi.fn(),
  fetchTasksByIds: vi.fn(),
  fetchMessageWindow: vi.fn(),
}));
vi.mock("./useSlashCommandState", () => ({
  useSlashCommandState: () => ({ items: [], loading: false }),
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
// A runtime that gets queued reply placeholders, so a replayed send can be checked for them.
const actors = [{ id: "codex-1", runtime: "codex", role: "foreman", enabled: true } as Actor];
let root: Root;
let host: HTMLDivElement;
let chat: ReturnType<typeof useChatTab>;
function Harness() {
  const selectedGroupId = useGroupStore((s) => s.selectedGroupId);
  chat = useChatTab({
    selectedGroupId,
    selectedGroupRunning: false,
    actors,
    recipientActors: actors,
  });
  return null;
}

const lost = { ok: false as const, error: { code: "NETWORK_ERROR", message: "connection reset" } };
const accepted = (clientId: string) => ({
  ok: true as const,
  result: {
    event: {
      id: "event-1",
      kind: "chat.message",
      ts: "2026-11-04T00:00:00Z",
      by: "user",
      group_id: "g-a",
      data: { text: "ship it", client_id: clientId },
    },
  },
});
const clientIds = () => vi.mocked(api.sendMessage).mock.calls.map((call) => call[5]);
function confirm(clientId: string, group = "g-a", by = "user") {
  const event = { ...accepted(clientId).result.event, group_id: group, by };
  useGroupStore.getState().appendEvent(event, group);
  completeCanonicalOutboxReconciliation(group, reconcileCanonicalOutboxEvent(event, group));
}
async function send(text?: string) {
  if (text !== undefined) await act(async () => useComposerStore.getState().setComposerText(text));
  await act(async () => {
    await chat.sendMessage();
  });
}

beforeEach(async () => {
  vi.clearAllMocks();
  vi.mocked(api.searchChatMessages).mockResolvedValue({
    ok: true,
    result: { events: [], count: 0, has_more: false },
  });
  vi.mocked(api.fetchTasksByIds).mockResolvedValue({
    ok: true,
    result: { tasks: [], tasksVersion: "fixture" },
  });
  useTaskViewStore.getState().close();
  useComposerStore.setState({ ...useComposerStore.getInitialState() });
  useGroupStore.setState({
    selectedGroupId: "g-a",
    groups: [],
    groupDoc: null,
    groupSettings: null,
    groupContext: null,
    chatByGroup: {},
  });
  useUIStore.setState({
    chatSessions: {},
    busy: "",
    errorMsg: "",
    notice: null,
    errorOrigin: null,
  });
  useComposerStore.getState().switchGroup(null, "g-a");
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => {
    root.render(<Harness />);
  });
});
afterEach(async () => {
  await act(async () => {
    root.unmount();
  });
  host.remove();
  useTaskViewStore.getState().close();
});

const acceptedText =
  (text: string) =>
  (...args: unknown[]) =>
    Promise.resolve({
      ok: true as const,
      result: {
        event: {
          id: `event-${text}`,
          kind: "chat.message",
          ts: "2026-11-04T00:00:00Z",
          by: "user",
          group_id: "g-a",
          data: { text, client_id: String(args[5]) },
        },
      },
    });

it.each(["before", "after", "hidden"])(
  "accepts the ledger %s a lost send response",
  async (order) => {
    vi.mocked(api.sendMessage).mockImplementationOnce(async (...args) => {
      if (order === "hidden") useChatOutboxStore.getState().clearAll();
      if (order !== "after") confirm(String(args[5]));
      return lost;
    });
    await send("ship it");
    if (order === "after") {
      const id = String(clientIds()[0]);
      act(() => {
        confirm(id, "g-b");
        confirm(id, "g-a", "codex-1");
        confirm("another");
      });
      expect(useUIStore.getState().errorMsg).toBe("sendResultUnknown");
      expect(useComposerStore.getState().composerText).toBe("ship it");
      act(() => confirm(id));
    }
    expect(useUIStore.getState().errorMsg).toBe("");
    expect(useComposerStore.getState().composerText).toBe("");
    expect(useComposerStore.getState().retryCandidate).toBeNull();
  },
);

it.each([
  ["HTTP_ERROR", 504, true],
  // A proxy's 4xx page reads like a lost answer, but the page does not look for the event.
  ["HTTP_ERROR", 413, false],
  ["PARSE_ERROR", undefined, true],
  ["permission_denied", 403, false],
] as const)(
  "reconciles an ambiguous gateway failure but respects a refusal (%s)",
  async (code, httpStatus, confirmed) => {
    const failed = { ok: false as const, error: { code, httpStatus, message: "failed" } };
    vi.mocked(api.sendMessage).mockResolvedValueOnce(failed);
    await send("ship it");
    act(() => confirm(String(clientIds()[0])));
    expect(useComposerStore.getState().composerText).toBe(confirmed ? "" : "ship it");
    expect(!!useUIStore.getState().errorMsg).toBe(!confirmed);
  },
);

it("keeps an offline draft when the page hides and the outbox empties", async () => {
  vi.mocked(api.sendMessage).mockImplementationOnce(async () => {
    useChatOutboxStore.getState().clearAll();
    return lost;
  });
  await send("ship it");
  expect(useUIStore.getState().errorMsg).toBe("sendResultUnknown");
  expect(useComposerStore.getState().composerText).toBe("ship it");
});

it.each(["body", "recipient"])(
  "keeps a changed %s and an unrelated later warning",
  async (edit) => {
    vi.mocked(api.sendMessage).mockResolvedValueOnce(lost);
    await send("ship it");
    act(() => {
      const composer = useComposerStore.getState();
      composer.switchGroup("g-a", "g-b");
      composer.switchGroup("g-b", "g-a");
      if (edit === "body") composer.setComposerText("draft B");
      else composer.setToText("codex-1");
      useUIStore.getState().showError("sendResultUnknown");
      confirm(String(clientIds()[0]));
    });
    const current = useComposerStore.getState();
    expect(current.composerText).toBe(edit === "body" ? "draft B" : "ship it");
    if (edit === "recipient") expect(current.toText).toBe("codex-1");
    expect(current.retryCandidate).toBeNull();
    expect(useUIStore.getState().errorMsg).toBe("sendResultUnknown");
  },
);

it("settles an untouched saved draft without clearing the current Group", async () => {
  vi.mocked(api.sendMessage).mockResolvedValueOnce(lost);
  await send("ship it");
  act(() => {
    useComposerStore.getState().switchGroup("g-a", "g-b");
    useComposerStore.getState().setComposerText("draft B");
    confirm(String(clientIds()[0]));
  });
  expect(useComposerStore.getState().composerText).toBe("draft B");
  expect(useComposerStore.getState().drafts["g-a"]).toBeUndefined();
  expect(useUIStore.getState().errorMsg).toBe("");
});

it("removes only the confirmed send from the failed queue behind a new draft", async () => {
  vi.mocked(api.sendMessage).mockImplementationOnce(async () => {
    useComposerStore.getState().setComposerText("draft B");
    return lost;
  });
  await send("ship it");
  expect(useComposerStore.getState().failedSendsByGroup["g-a"]).toHaveLength(1);
  act(() => confirm(String(clientIds()[0])));
  expect(useComposerStore.getState().failedSendsByGroup["g-a"]).toBeUndefined();
  expect(useComposerStore.getState().composerText).toBe("draft B");
});

it("sends from a task's view without adding a task reference, then starts the next draft", async () => {
  vi.mocked(api.sendMessage).mockImplementation(acceptedText("T7 from the task"));
  await act(async () => useTaskViewStore.getState().open("g-a", "T7", "Ship it"));
  expect(useComposerStore.getState().composerText).toBe("taskViewPrefill");
  expect(chat.prefixOnlyDraft).toBe(true);

  await send("T7 from the task");
  expect(vi.mocked(api.sendMessage).mock.calls[0][6]).toEqual([]);
  expect(useComposerStore.getState().composerText).toBe("taskViewPrefill");
  expect(useUIStore.getState().notice).toBeFalsy();
});

it("keeps an edited prefix and clears an untouched one when the view ends", async () => {
  await act(async () => useTaskViewStore.getState().open("g-a", "T7"));
  expect(useComposerStore.getState().composerText).toBe("taskViewPrefill");
  await act(async () => useTaskViewStore.getState().close());
  expect(useComposerStore.getState().composerText).toBe("");

  await act(async () => useTaskViewStore.getState().open("g-a", "T7"));
  // Deleting the prefix and typing it again still makes the draft the user's.
  await act(async () => useComposerStore.getState().setComposerText(""));
  await act(async () => useComposerStore.getState().setComposerText("taskViewPrefill"));
  expect(chat.prefixOnlyDraft).toBe(false);
  await act(async () => useTaskViewStore.getState().close());
  expect(useComposerStore.getState().composerText).toBe("taskViewPrefill");
});

it("keeps a failed attachment draft's untouched prefix owned by the task", async () => {
  const file = new File(["notes"], "notes.txt", { type: "text/plain" });
  vi.mocked(api.sendMessage).mockResolvedValueOnce(lost);
  await act(async () => useTaskViewStore.getState().open("g-a", "T7"));
  await act(async () => useComposerStore.getState().setComposerFiles([file]));

  await send();

  expect(useComposerStore.getState().composerFiles).toEqual([file]);
  expect(useComposerStore.getState().composerText).toBe("taskViewPrefill");
  expect(chat.prefixOnlyDraft).toBe(true);
  await act(async () => useComposerStore.getState().setComposerFiles([]));
  await send();
  expect(clientIds()).toHaveLength(1);
  await act(async () => useTaskViewStore.getState().close());
  expect(useComposerStore.getState().composerText).toBe("");
});

it("reuses the failed attachment send's ID when the task draft has stayed untouched", async () => {
  const file = new File(["notes"], "notes.txt", { type: "text/plain" });
  vi.mocked(api.sendMessage)
    .mockResolvedValueOnce(lost)
    .mockImplementationOnce(async (...args) => accepted(String(args[5])));
  await act(async () => useTaskViewStore.getState().open("g-a", "T7"));
  await act(async () => useComposerStore.getState().setComposerFiles([file]));

  await send();
  await send();

  const [first, retry] = clientIds();
  expect(first).toMatch(/^local_/);
  expect(retry).toBe(first);
  expect(vi.mocked(api.sendMessage).mock.calls.map((call) => call[3])).toEqual([[file], [file]]);
});

it("keeps a real edit to the prefix after an attachment send fails and the view ends", async () => {
  const file = new File(["notes"], "notes.txt", { type: "text/plain" });
  vi.mocked(api.sendMessage).mockResolvedValueOnce(lost);
  await act(async () => useTaskViewStore.getState().open("g-a", "T7"));
  await act(async () => useComposerStore.getState().setComposerFiles([file]));

  await send("taskViewPrefill my notes");
  await act(async () => useTaskViewStore.getState().close());

  expect(chat.prefixOnlyDraft).toBe(false);
  expect(useComposerStore.getState().composerText).toBe("taskViewPrefill my notes");
  expect(useComposerStore.getState().composerFiles).toEqual([file]);
});

it.each(["ordinary chat", "another task"])(
  "restores files to %s after leaving the original task",
  async (target) => {
    const file = new File(["notes"], "notes.txt", { type: "text/plain" });
    let finish!: (response: typeof lost) => void;
    vi.mocked(api.sendMessage).mockImplementationOnce(
      () => new Promise((resolve) => (finish = resolve)),
    );
    await act(async () => useTaskViewStore.getState().open("g-a", "T7"));
    await act(async () => useComposerStore.getState().setComposerFiles([file]));
    let sending!: Promise<void>;
    await act(async () => {
      sending = chat.sendMessage();
    });
    await act(async () => {
      useGroupStore.setState({ selectedGroupId: "g-b" });
      useComposerStore.getState().switchGroup("g-a", "g-b");
      useComposerStore.getState().setComposerText("a draft in Group B");
    });
    await act(async () => {
      finish(lost);
      await sending;
    });
    expect(useComposerStore.getState().composerText).toBe("a draft in Group B");
    const failed = useComposerStore.getState().failedSendsByGroup["g-a"][0];
    expect(failed.taskPrefillId).toBe("T7");

    await act(async () => {
      useGroupStore.setState({ selectedGroupId: "g-a" });
      useComposerStore.getState().switchGroup("g-b", "g-a");
    });
    if (target === "another task") {
      await act(async () => useTaskViewStore.getState().open("g-a", "T8"));
      await act(async () => useComposerStore.getState().setComposerText(""));
    }
    await act(async () => {
      expect(useComposerStore.getState().restoreFailedSend("g-a", failed.id)).toBe(true);
    });
    expect(useComposerStore.getState().composerText).toBe("");
    expect(useComposerStore.getState().composerFiles).toEqual([file]);
    expect(useComposerStore.getState().retryCandidate).toBeNull();
    expect(useComposerStore.getState().drafts["g-b"]?.composerText).toBe("a draft in Group B");
  },
);

// A context window shows once its messages are read; until then the task's view stays.
const unrelatedWindow = () =>
  vi
    .mocked(api.fetchMessageWindow)
    .mockResolvedValue({
      ok: true,
      result: {
        center_id: "unrelated-event",
        center_index: 0,
        events: [
          {
            id: "unrelated-event",
            kind: "chat.message",
            by: "peer",
            group_id: "g-a",
            ts: "2026-01-01T00:00:00Z",
            data: { text: "elsewhere", to: ["user"] },
          },
        ],
        has_more_before: false,
        has_more_after: false,
      },
    } as Awaited<ReturnType<typeof api.fetchMessageWindow>>);

it("takes back an untouched prefix when a message's context window covers the task's view", async () => {
  unrelatedWindow();
  vi.mocked(api.sendMessage).mockImplementation(acceptedText("from the window"));
  await act(async () => useTaskViewStore.getState().open("g-a", "T7"));
  expect(useComposerStore.getState().composerText).toBe("taskViewPrefill");
  await act(async () => {
    void useGroupStore.getState().openChatWindow("g-a", "unrelated-event");
  });
  expect(useComposerStore.getState().composerText).toBe("");
  expect(chat.prefixOnlyDraft).toBe(false);

  // What the user types there is sent as written. Sending closes the window, which shows the
  // task's view again, so the next empty draft starts with the task's number once more.
  await send("from the window");
  expect(vi.mocked(api.sendMessage).mock.calls[0][1]).toBe("from the window");
  expect(useGroupStore.getState().chatByGroup["g-a"]?.chatWindow).toBeFalsy();
  expect(useComposerStore.getState().composerText).toBe("taskViewPrefill");
});

// The send closes only the window it was sent from: a message asked for meanwhile, or the same
// message opened again, belongs to that later request.
it("leaves a message asked for during a send from a window to its own request", async () => {
  unrelatedWindow();
  await act(async () => {
    await useGroupStore.getState().openChatWindow("g-a", "unrelated-event");
  });
  const opened = useGroupStore.getState().chatByGroup["g-a"]?.chatWindow;
  expect(opened?.landing).toBeTypeOf("number");
  const sendThrough = async (during: () => void) => {
    let finish!: (response: unknown) => void;
    vi.mocked(api.sendMessage).mockImplementationOnce(
      (...args: unknown[]) =>
        new Promise((resolve) => {
          finish = () => resolve(acceptedText(String(args[1]))(...args));
        }) as ReturnType<typeof api.sendMessage>,
    );
    await act(async () => useComposerStore.getState().setComposerText("from the window"));
    let sending!: Promise<void>;
    await act(async () => {
      sending = chat.sendMessage();
    });
    await act(async () => during());
    await act(async () => {
      finish(undefined);
      await sending;
    });
  };
  const bucket = () => useGroupStore.getState().chatByGroup["g-a"]!;

  await sendThrough(() =>
    useGroupStore.setState((state) => ({
      chatByGroup: {
        ...state.chatByGroup,
        "g-a": {
          ...state.chatByGroup["g-a"]!,
          chatWindowPending: { requestId: 99, centerEventId: "later", mode: "go", local: false },
        },
      },
    })),
  );
  expect(bucket().chatWindow?.centerEventId).toBe("unrelated-event");
  expect(bucket().chatWindowPending?.requestId).toBe(99);

  await act(async () => useGroupStore.getState().settleChatWindowPending("g-a"));
  await sendThrough(() =>
    useGroupStore
      .getState()
      .setChatWindow({ ...opened!, landing: (opened!.landing ?? 0) + 50 }, "g-a"),
  );
  expect(bucket().chatWindow?.landing).toBe((opened!.landing ?? 0) + 50);
});

it("keeps an edited draft when a message's context window covers the task's view", async () => {
  unrelatedWindow();
  await act(async () => useTaskViewStore.getState().open("g-a", "T7"));
  await act(async () => useComposerStore.getState().setComposerText("taskViewPrefill and more"));
  await act(async () => {
    void useGroupStore.getState().openChatWindow("g-a", "unrelated-event");
  });
  expect(useComposerStore.getState().composerText).toBe("taskViewPrefill and more");
});

it("leaves a draft the user already started untouched on entering the view", async () => {
  await act(async () => useComposerStore.getState().setComposerText("half written"));
  await act(async () => useTaskViewStore.getState().open("g-a", "T7"));
  expect(useComposerStore.getState().composerText).toBe("half written");
  expect(chat.prefixOnlyDraft).toBe(false);
});

it.each([
  { eventId: "connect-event", by: "another peer", text: "", connectInstanceId: "remote" },
  { eventId: "cross-group-event", by: "g-other::peer", text: "" },
])("takes back an untouched prefix when a reply to $eventId starts", async (target) => {
  await act(async () => useTaskViewStore.getState().open("g-a", "T7"));
  expect(useComposerStore.getState().composerText).toBe("taskViewPrefill");
  await act(async () => useComposerStore.getState().setReplyTarget(target));
  expect(useComposerStore.getState().composerText).toBe("");
  expect(chat.prefixOnlyDraft).toBe(false);
});

it("tells the user when a message sent in a task's view is not part of it", async () => {
  vi.mocked(api.sendMessage).mockImplementation(acceptedText("about something else"));
  await act(async () => useTaskViewStore.getState().open("g-a", "T7"));
  await send("about something else");
  expect(useUIStore.getState().notice?.message).toBe("sentOutsideTaskView");
});

it.each([
  { eventId: "connect-event", by: "another peer", text: "", connectInstanceId: "remote" },
  { eventId: "cross-group-event", by: "g-other::peer", text: "" },
])("adds no task reference to a reply to $eventId from a task's view", async (target) => {
  vi.mocked(api.replyMessage).mockResolvedValueOnce(lost);
  await act(async () => {
    useTaskViewStore.getState().open("g-a", "T7");
    useComposerStore.getState().setReplyToText("");
    useComposerStore.getState().setReplyTarget(target);
  });
  await send("reply to the source");
  expect(vi.mocked(api.replyMessage).mock.calls[0][6]).toEqual([]);
});

it("resends an unchanged draft after a lost response under the same client ID", async () => {
  vi.mocked(api.sendMessage)
    .mockResolvedValueOnce(lost)
    .mockImplementationOnce(async (...args) => accepted(String(args[5])));
  await send("ship it");
  expect(useComposerStore.getState().composerText).toBe("ship it");
  await send();
  const [first, retry] = clientIds();
  expect(first).toMatch(/^local_/);
  // The daemon returns the message it already accepted under this ID instead of a second one.
  expect(retry).toBe(first);
  expect(useComposerStore.getState().composerText).toBe("");
});

it("treats an edited draft or a later message as new", async () => {
  vi.mocked(api.sendMessage)
    .mockResolvedValueOnce(lost)
    .mockImplementation(async (...args) => accepted(String(args[5])));
  await send("ship it");
  await send("ship it today");
  await send("ship it today");
  const [failed, edited, later] = clientIds();
  expect(edited).not.toBe(failed);
  expect(later).not.toBe(edited);
});

it("does not reuse the ID once the restored draft was edited, even back to the same text", async () => {
  vi.mocked(api.sendMessage)
    .mockResolvedValueOnce(lost)
    .mockImplementation(async (...args) => accepted(String(args[5])));
  await send("ship it");
  await act(async () => useComposerStore.getState().setComposerText(""));
  await send("ship it");
  const [failed, retyped] = clientIds();
  // The first attempt may have been accepted; the retyped message must not be taken for it.
  expect(retyped).not.toBe(failed);
});

it("treats a different file with the same name, size, type and time as a new message", async () => {
  const lastModified = Date.parse("2026-11-04T00:00:00Z");
  const first = new File(["first"], "notes.txt", { type: "text/plain", lastModified });
  const other = new File(["other"], "notes.txt", { type: "text/plain", lastModified });
  vi.mocked(api.sendMessage)
    .mockResolvedValueOnce(lost)
    .mockImplementation(async (...args) => accepted(String(args[5])));
  await act(async () => useComposerStore.getState().setComposerFiles([first]));
  await send("see notes");
  expect(useComposerStore.getState().composerFiles).toEqual([first]);
  await act(async () => useComposerStore.getState().setComposerFiles([other]));
  await send();
  const [failed, replaced] = clientIds();
  expect(replaced).not.toBe(failed);
});

it("keeps the ID for a long draft that is sent as a time-named attachment", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  try {
    vi.setSystemTime(Date.parse("2026-11-04T00:00:00Z"));
    vi.mocked(api.sendMessage)
      .mockResolvedValueOnce(lost)
      .mockImplementation(async (...args) => accepted(String(args[5])));
    await send("x".repeat(70_000));
    vi.setSystemTime(Date.parse("2026-11-04T00:00:03Z"));
    await send();
    const [failed, retried] = clientIds();
    const names = vi
      .mocked(api.sendMessage)
      .mock.calls.map((call) => (call[3] as File[] | undefined)?.[0]?.name);
    // The generated file name changes with the clock; the retry identity must not.
    expect(names[0]).not.toBe(names[1]);
    expect(retried).toBe(failed);
  } finally {
    vi.useRealTimers();
  }
});

it("retries the same thread without importing the destination copy into this Group", async () => {
  vi.mocked(api.sendCrossGroupMessage)
    .mockResolvedValueOnce(lost)
    .mockResolvedValueOnce({
      ok: true,
      result: {
        event: {
          id: "other-event",
          kind: "chat.message",
          group_id: "g-b",
          by: "g-a::user",
          data: { text: "answer" },
        },
        source_event: {
          id: "source-event",
          kind: "chat.message",
          group_id: "g-a",
          by: "user",
          data: { text: "answer" },
        },
      },
    });
  await act(async () =>
    useComposerStore
      .getState()
      .setReplyTarget({
        eventId: "parent",
        by: "user",
        text: "question",
        crossGroup: { direction: "outgoing", groupId: "g-b", to: ["peer-x"] },
      }),
  );
  await send("answer");
  // A local selection that would resolve on the second attempt cannot retarget a pinned reply.
  await act(async () => useComposerStore.getState().setToText("codex-1"));
  await send();
  const calls = vi.mocked(api.sendCrossGroupMessage).mock.calls;
  expect(calls.map((c) => [c[1], c[3]])).toEqual([
    ["g-b", ["peer-x"]],
    ["g-b", ["peer-x"]],
  ]);
  expect(calls[0][6]?.clientId).toBeTruthy();
  expect(calls[1][6]?.clientId).toBe(calls[0][6]?.clientId);
  expect(
    useGroupStore.getState().chatByGroup["g-a"]?.events?.some((e) => e.id === "other-event"),
  ).toBeFalsy();
});

it("does not reuse the ID when a remote reply changes its parent", async () => {
  const target = {
    eventId: "event-0",
    by: "peer-1",
    text: "question",
    crossGroup: { direction: "outgoing" as const, groupId: "g-remote", to: ["peer-x"] },
  };
  vi.mocked(api.sendCrossGroupMessage)
    .mockResolvedValueOnce(lost)
    .mockResolvedValue({ ok: true, result: {} });
  await act(async () => useComposerStore.getState().setReplyTarget(target));
  await send("answer");
  await act(async () =>
    useComposerStore.getState().setReplyTarget({ ...target, eventId: "event-1" }),
  );
  await send();
  const [failed, retried] = vi
    .mocked(api.sendCrossGroupMessage)
    .mock.calls.map((call) => (call[6] as { clientId?: string } | undefined)?.clientId);
  expect(failed).toMatch(/^local_/);
  expect(retried).not.toBe(failed);
});

it("adds no queued reply placeholder when the daemon returns the accepted message", async () => {
  vi.mocked(api.sendMessage)
    .mockResolvedValueOnce(lost)
    .mockImplementationOnce(async (...args) => ({
      ...accepted(String(args[5])),
      result: { ...accepted(String(args[5])).result, duplicate: true },
    }));
  await send("ship it");
  await send();
  const streaming = useGroupStore.getState().chatByGroup["g-a"]?.streamingEvents ?? [];
  // The replay starts no new work, so nothing may stay queued for it.
  expect(streaming.filter((event) => event.by === "codex-1")).toEqual([]);
});

it("keeps the queued reply placeholder for an ordinary accepted send", async () => {
  // Control for the replay case above: this harness does create placeholders.
  vi.mocked(api.sendMessage).mockImplementationOnce(async (...args) => accepted(String(args[5])));
  await send("ship it");
  const streaming = useGroupStore.getState().chatByGroup["g-a"]?.streamingEvents ?? [];
  expect(streaming.some((event) => event.by === "codex-1")).toBe(true);
});

it("keeps a real stream that arrives before the duplicate response", async () => {
  let finish!: (value: ReturnType<typeof accepted> & { result: { duplicate: boolean } }) => void;
  vi.mocked(api.sendMessage)
    .mockResolvedValueOnce(lost)
    .mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
  await send("ship it");
  let pending!: Promise<void>;
  await act(async () => {
    pending = chat.sendMessage();
    await Promise.resolve();
  });
  await act(async () =>
    useGroupStore
      .getState()
      .promoteStreamingEventToStream("codex-1", "event-1", "real-stream", "g-a"),
  );
  const response = accepted(String(clientIds()[0]));
  await act(async () => {
    finish({ ...response, result: { ...response.result, duplicate: true } });
    await pending;
  });
  const streaming = useGroupStore.getState().chatByGroup["g-a"]?.streamingEvents ?? [];
  expect(
    streaming.some((event) => (event.data as { stream_id?: string })?.stream_id === "real-stream"),
  ).toBe(true);
});

it.each([
  ["T7", null],
  ["T8", "sentOutsideTaskView"],
])(
  "judges a reply to a traced message against %s, the view shown when it completes",
  async (shownAtCompletion, notice) => {
    // T7's view holds a later version the daemon traced to the task; its parent is not loaded.
    const traced = {
      id: "traced",
      kind: "chat.message",
      by: "peer",
      group_id: "g-a",
      ts: "2026-11-04T00:00:00Z",
      data: { text: "second version", reply_to: "task-message" },
    };
    vi.mocked(api.searchChatMessages).mockImplementation(async (_group, _q, opts) => ({
      ok: true,
      result: {
        events: opts?.taskId === "T7" ? [traced] : [],
        has_more: false,
        count: opts?.taskId === "T7" ? 1 : 0,
        include_task_replies: true,
      },
    }));
    type Replied = Awaited<ReturnType<typeof api.replyMessage>>;
    let finish!: (value: Replied) => void;
    vi.mocked(api.replyMessage).mockImplementationOnce(
      () => new Promise((resolve) => (finish = resolve)) as ReturnType<typeof api.replyMessage>,
    );
    await act(async () => useTaskViewStore.getState().open("g-a", "T7"));
    await act(async () =>
      useComposerStore
        .getState()
        .setReplyTarget({ eventId: "traced", by: "peer", text: "second version" }),
    );
    await act(async () => useComposerStore.getState().setComposerText("thanks"));
    let sending!: Promise<void>;
    await act(async () => {
      sending = chat.sendMessage();
    });
    if (shownAtCompletion !== "T7") {
      await act(async () => useTaskViewStore.getState().open("g-a", shownAtCompletion));
    }
    await act(async () => {
      finish({
        ok: true,
        result: {
          event: {
            id: "sent",
            kind: "chat.message",
            by: "user",
            group_id: "g-a",
            ts: "2026-11-04T00:00:01Z",
            data: { text: "thanks", reply_to: "traced" },
          },
        },
      });
      await sending;
    });
    expect(useUIStore.getState().notice?.message ?? null).toBe(notice);
  },
);
