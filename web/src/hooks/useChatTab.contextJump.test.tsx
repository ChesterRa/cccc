// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import * as api from "../services/api";
import { useGroupStore, useUIStore } from "../stores";
import {
  CHAT_SCROLL_SNAPSHOT_COORDINATE_VERSION,
  type ChatScrollSnapshot,
} from "../stores/useUIStore";
import { EMPTY_CHAT_BUCKET, type ChatWindowPending } from "../stores/groupStoreCore";
import type { Actor, GroupMeta, LedgerEvent } from "../types";
import { useTaskViewStore } from "../features/taskView/taskViewStore";
import { useChatTab } from "./useChatTab";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("./useSlashCommandState", () => ({
  useSlashCommandState: () => ({ items: [], loading: false }),
}));
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
const message = (id: string): LedgerEvent => ({
  id,
  by: "worker",
  kind: "chat.message",
  group_id: "a",
  ts: `2026-01-01T00:00:0${id}Z`,
  data: { text: `message ${id}`, to: ["user"], message_mode: "send" },
});
const groupWindow = () => ({
  groupId: "a",
  centerEventId: "2",
  centerIndex: 1,
  events: [message("1"), message("2"), message("3")],
  hasMoreBefore: false,
  hasMoreAfter: false,
});
let host: HTMLDivElement;
let log: HTMLDivElement;
let root: Root;
let chat: ReturnType<typeof useChatTab>;
const scrollRef: { current: HTMLDivElement | null } = { current: null };
function Harness() {
  const selectedGroupId = useGroupStore((state) => state.selectedGroupId);
  chat = useChatTab({
    selectedGroupId,
    selectedGroupRunning: false,
    actors: [] as Actor[],
    recipientActors: [] as Actor[],
    scrollRef,
  });
  return null;
}
beforeEach(async () => {
  const win = groupWindow();
  useGroupStore.setState({
    selectedGroupId: "a",
    actors: [],
    groups: [
      { group_id: "a", title: "A" },
      { group_id: "b", title: "B" },
    ] as GroupMeta[],
    groupDoc: null,
    groupSettings: null,
    groupContext: null,
    chatByGroup: {
      a: {
        ...EMPTY_CHAT_BUCKET,
        events: [message("1"), message("2"), message("3")],
        chatWindow: win,
        hasLoadedTail: true,
        isChatWindowLoading: false,
      },
    },
  });
  useUIStore.setState({
    chatSessions: {},
    activeTab: "chat",
    busy: "",
    errorMsg: "",
    notice: null,
    isSmallScreen: false,
  });
  history.replaceState({}, "", "/?group=a&event=2&tab=chat");
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  log = document.createElement("div");
  log.setAttribute("role", "log");
  log.getBoundingClientRect = () => ({ top: 100, bottom: 500 }) as DOMRect;
  const row = document.createElement("div");
  row.dataset.messageRow = "true";
  row.dataset.messageId = "2";
  row.getBoundingClientRect = () => ({ top: 240, bottom: 300 }) as DOMRect;
  log.append(row);
  document.body.append(log);
  scrollRef.current = log;
  await act(async () => root.render(<Harness />));
});
afterEach(async () => {
  await act(async () => root.unmount());
  useTaskViewStore.getState().close();
  host.remove();
  log.remove();
  scrollRef.current = null;
  history.replaceState({}, "", "/");
  vi.restoreAllMocks();
});

it("moves a loaded target to live chat at its reading top and keeps new events visible", async () => {
  expect(chat.onContextReady).toBeTypeOf("function");
  await act(async () => chat.onContextReady?.());
  expect(chat.inChatWindow).toBe(false);
  expect(chat.chatInitialScrollAnchorId).toBe("2");
  // Not the context's own height: on a phone the live list starts under the chrome.
  expect(chat.chatInitialScrollAnchorOffsetPx).toBeUndefined();
  expect(chat.chatInitialScrollHighlight).toBe(true);
  expect(new URLSearchParams(location.search).has("event")).toBe(false);
  await act(async () => useGroupStore.getState().appendEvent(message("4"), "a"));
  expect(chat.chatMessages.map((event) => event.id)).toContain("4");
});

it("keeps a window opened over a task's conversation, whose way back returns to the task", async () => {
  await act(async () => useTaskViewStore.getState().open("a", "T1"));
  expect(chat.onContextReady).toBeTypeOf("function");
  await act(async () => chat.onContextReady?.());
  expect(chat.inChatWindow).toBe(true);
  expect(useTaskViewStore.getState().view?.taskId).toBe("T1");
});

it("hands a window put back as it was to live chat without flashing its message", async () => {
  await act(async () =>
    useGroupStore
      .getState()
      .setChatWindow({ ...groupWindow(), mode: "peek", restore: true, highlight: false }, "a"),
  );
  expect(chat.chatHighlightEventId).toBeUndefined();
  expect(chat.onContextReady).toBeTypeOf("function");
  await act(async () => chat.onContextReady?.());
  expect(chat.inChatWindow).toBe(false);
  expect(chat.chatInitialScrollAnchorId).toBe("2");
  expect(chat.chatInitialScrollHighlight).toBe(false);
});

it("does not turn an older target absent from the live tail into a jump", async () => {
  await act(async () =>
    useGroupStore.setState((state) => ({
      chatByGroup: { ...state.chatByGroup, a: { ...state.chatByGroup.a, events: [message("3")] } },
    })),
  );
  expect(chat.onContextReady).toBeUndefined();
  expect(chat.inChatWindow).toBe(true);
});

it("does not close a context after its Group changes", async () => {
  const ready = chat.onContextReady!;
  await act(async () => {
    useGroupStore.getState().setSelectedGroupId("b");
    ready();
  });
  expect(useGroupStore.getState().chatByGroup.a.chatWindow?.centerEventId).toBe("2");
  expect(new URLSearchParams(location.search).get("event")).toBe("2");
});

it("does not close a context if a filter is enabled before the callback runs", async () => {
  const ready = chat.onContextReady!;
  await act(async () => {
    useUIStore.getState().setChatFilter("a", "user");
    ready();
  });
  expect(useGroupStore.getState().chatByGroup.a.chatWindow?.centerEventId).toBe("2");
  expect(new URLSearchParams(location.search).get("event")).toBe("2");
});

it("does not close a newer request when a late callback belongs to the old window", async () => {
  const ready = chat.onContextReady!;
  await act(async () => {
    useGroupStore.getState().setChatWindow({ ...groupWindow(), centerEventId: "3" }, "a");
    ready();
  });
  expect(useGroupStore.getState().chatByGroup.a.chatWindow?.centerEventId).toBe("3");
});

// A message asked for from outside (a notification, link or panel) is waited for without a
// placeholder window: the view stays as it is until the message can be shown.
const awaitMessage = (centerEventId: string, extra: Partial<ChatWindowPending> = {}) =>
  act(async () =>
    useGroupStore.setState((state) => ({
      chatByGroup: {
        ...state.chatByGroup,
        a: {
          ...state.chatByGroup.a,
          chatWindow: null,
          chatWindowPending: { requestId: 7, centerEventId, mode: "go", local: true, ...extra },
        },
      },
    })),
  );

it("lands a loaded message in place without a window and stops waiting for it", async () => {
  await awaitMessage("2");
  expect(chat.inChatWindow).toBe(false);
  expect(chat.chatInitialScrollAnchorId).toBe("2");
  expect(chat.chatInitialScrollHighlight).toBe(true);
  expect(chat.liveJumpActive).toBe(true);
  expect(useGroupStore.getState().chatByGroup.a.chatWindowPending).toBeNull();
  expect(new URLSearchParams(location.search).has("event")).toBe(false);
});

it.each(["cached", "incoming"])(
  "keeps the %s target in the address until a foreground frame can present it",
  async (source) => {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    const event = source === "cached" ? "2" : "4";
    history.replaceState({}, "", `/?group=a&event=${event}&tab=chat`);
    await awaitMessage(event, { local: source === "cached" });
    if (source === "incoming")
      await act(async () => useGroupStore.getState().appendEvent(message(event), "a"));
    expect(chat.liveJumpActive).toBe(false);
    expect(useGroupStore.getState().chatByGroup.a.chatWindowPending?.centerEventId).toBe(event);
    vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame"] });
    try {
      hidden.mockReturnValue(false);
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
      });
      expect(new URLSearchParams(location.search).get("event")).toBe(event);
      await act(async () => {
        vi.advanceTimersToNextFrame();
      });
    } finally {
      vi.useRealTimers();
    }
    expect(chat.chatInitialScrollAnchorId).toBe(event);
    expect(useGroupStore.getState().chatByGroup.a.chatWindowPending).toBeNull();
    expect(location.search).toBe("?group=a");
  },
);

it("leaves a loaded message window in place while the page is hidden", async () => {
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  await act(async () =>
    useGroupStore.getState().setChatWindow({ ...groupWindow(), mode: "go" }, "a"),
  );
  expect(chat.onContextReady).toBeUndefined();
  expect(chat.onReachedContextEnd).toBeUndefined();
  expect(chat.inChatWindow).toBe(true);
  hidden.mockReturnValue(false);
  await act(async () => {
    document.dispatchEvent(new Event("visibilitychange"));
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
  });
  expect(chat.onContextReady).toBeTypeOf("function");
  await act(async () => chat.onContextReady?.());
  expect(chat.chatInitialScrollAnchorId).toBe("2");
  expect(location.search).toBe("?group=a");
});

it("does not land an old target after the reader leaves during wake-up", async () => {
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  await awaitMessage("2");
  hidden.mockReturnValue(false);
  await act(async () => {
    document.dispatchEvent(new Event("visibilitychange"));
    useGroupStore.getState().setSelectedGroupId("b");
    history.replaceState({}, "", "/?group=b&event=new");
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
  });
  expect(location.search).toBe("?group=b&event=new");
  expect(chat.liveJumpActive).toBe(false);
});

it("opens a loaded message at the reading top, not at another place the chat saved", async () => {
  await act(async () =>
    useUIStore
      .getState()
      .setChatScrollSnapshot("a", {
        coordinateVersion: CHAT_SCROLL_SNAPSHOT_COORDINATE_VERSION,
        mode: "detached",
        anchorId: "1",
        offsetPx: 55,
        scrollTop: 400,
        updatedAt: Date.now(),
      }),
  );
  await awaitMessage("2");
  expect(chat.chatInitialScrollAnchorId).toBe("2");
  // No height of its own: the list opens it at the reading top, below any chrome over it.
  expect(chat.chatInitialScrollAnchorOffsetPx).toBeUndefined();
});

it("keeps User-related when that view shows the message", async () => {
  await act(async () => useUIStore.getState().setChatFilter("a", "user"));
  await awaitMessage("2");
  expect(chat.chatFilter).toBe("user");
  expect(chat.chatInitialScrollAnchorId).toBe("2");
  expect(chat.liveJumpActive).toBe(true);
});

// The live list on screen, with no window over it.
const showLive = () =>
  act(async () =>
    useGroupStore.setState((state) => ({
      chatByGroup: { ...state.chatByGroup, a: { ...state.chatByGroup.a, chatWindow: null } },
    })),
  );

it("marks a message the view already shows whole where it is, without a jump", async () => {
  await act(async () => useUIStore.getState().setChatFilter("a", "user"));
  await showLive();
  const viewKey = chat.chatViewKey;
  const highlight = vi.fn(() => true);
  chat.highlightVisibleMessageRef.current = highlight;
  await awaitMessage("2");
  expect(highlight).toHaveBeenCalledWith("2");
  expect(chat.liveJumpActive).toBe(false);
  expect(chat.chatViewKey).toBe(viewKey);
  expect(chat.chatFilter).toBe("user");
  expect(useGroupStore.getState().chatByGroup.a.chatWindowPending).toBeNull();
  expect(new URLSearchParams(location.search).has("event")).toBe(false);
});

it("jumps to a message the view does not show whole", async () => {
  await showLive();
  const highlight = vi.fn(() => false);
  chat.highlightVisibleMessageRef.current = highlight;
  await awaitMessage("2");
  expect(highlight).toHaveBeenCalledWith("2");
  expect(chat.liveJumpActive).toBe(true);
  expect(chat.chatInitialScrollAnchorId).toBe("2");
});

it("closes a window to land a message asked for over it, without marking it in place", async () => {
  const highlight = vi.fn(() => true);
  chat.highlightVisibleMessageRef.current = highlight;
  await act(async () =>
    useGroupStore.setState((state) => ({
      chatByGroup: {
        ...state.chatByGroup,
        a: {
          ...state.chatByGroup.a,
          chatWindowPending: { requestId: 7, centerEventId: "3", mode: "go", local: true },
        },
      },
    })),
  );
  expect(highlight).not.toHaveBeenCalled();
  expect(chat.inChatWindow).toBe(false);
  expect(chat.liveJumpActive).toBe(true);
  expect(chat.chatInitialScrollAnchorId).toBe("3");
});

it("switches to All when the filtered view cannot show the message", async () => {
  const between = { ...message("2"), data: { text: "between members", to: ["peer"] } };
  await act(async () => {
    useGroupStore.setState((state) => ({
      chatByGroup: {
        ...state.chatByGroup,
        a: { ...state.chatByGroup.a, events: [message("1"), between, message("3")] },
      },
    }));
    useUIStore.getState().setChatFilter("a", "user");
  });
  await awaitMessage("2");
  expect(chat.chatFilter).toBe("all");
  expect(chat.chatInitialScrollAnchorId).toBe("2");

  vi.spyOn(api, "searchChatMessages").mockResolvedValueOnce({
    ok: true,
    result: { events: [], has_more: false, count: 0 },
  });
  await act(async () => useUIStore.getState().setChatSenderFilter("a", ["someone-else"]));
  await awaitMessage("3", { requestId: 8 });
  expect(useUIStore.getState().chatSessions.a.chatSenderFilter).toEqual([]);
  expect(chat.chatInitialScrollAnchorId).toBe("3");
});

it("lands a message that arrives while its context is read", async () => {
  await awaitMessage("4", { local: false });
  expect(chat.liveJumpActive).toBe(false);
  expect(useGroupStore.getState().chatByGroup.a.chatWindowPending?.requestId).toBe(7);
  await act(async () => useGroupStore.getState().appendEvent(message("4"), "a"));
  expect(chat.chatInitialScrollAnchorId).toBe("4");
  expect(useGroupStore.getState().chatByGroup.a.chatWindowPending).toBeNull();
});

it("leaves a message opened for its context to the window it opens in", async () => {
  await awaitMessage("2", { mode: "peek", local: false });
  expect(chat.liveJumpActive).toBe(false);
  expect(useGroupStore.getState().chatByGroup.a.chatWindowPending?.mode).toBe("peek");
});

it("keeps an open window while another message is on its way", async () => {
  await act(async () =>
    useGroupStore.setState((state) => ({
      chatByGroup: {
        ...state.chatByGroup,
        a: {
          ...state.chatByGroup.a,
          chatWindowPending: { requestId: 7, centerEventId: "9", mode: "go", local: false },
        },
      },
    })),
  );
  expect(chat.inChatWindow).toBe(true);
  expect(chat.onContextReady).toBeUndefined();
});

it("stops waiting once the reader chooses a filter, and leaves a window opened from outside", async () => {
  await awaitMessage("9", { local: false });
  await act(async () => chat.setChatFilter("user"));
  expect(useGroupStore.getState().chatByGroup.a.chatWindowPending).toBeNull();

  await act(async () =>
    useGroupStore.getState().setChatWindow({ ...groupWindow(), mode: "go", landing: 9 }, "a"),
  );
  expect(chat.inChatWindow).toBe(true);
  await act(async () => chat.setChatFilter("all"));
  expect(chat.inChatWindow).toBe(false);
  expect(chat.chatFilter).toBe("all");
});

it("does not bring a landed message back after the filter changes and returns", async () => {
  await awaitMessage("2");
  expect(chat.liveJumpActive).toBe(true);
  await act(async () => chat.setChatFilter("user"));
  await act(async () => chat.setChatFilter("all"));
  expect(chat.liveJumpActive).toBe(false);
});

it("returns from an older context without acknowledging unread messages until live bottom", async () => {
  await act(async () => {
    useGroupStore.setState((state) => ({
      chatByGroup: {
        ...state.chatByGroup,
        a: {
          ...state.chatByGroup.a,
          events: [message("3")],
          chatWindow: { ...groupWindow(), hasMoreAfter: true },
        },
      },
    }));
    useUIStore.getState().setChatUnreadCount("a", 2);
  });
  await act(async () => chat.handleScrollChange(true));
  expect(useUIStore.getState().chatSessions.a.chatUnreadCount).toBe(2);
  expect(chat.showScrollButton).toBe(true);
  await act(async () => chat.handleScrollButtonClick());
  expect(chat.inChatWindow).toBe(false);
  expect(useUIStore.getState().chatSessions.a.chatUnreadCount).toBe(2);
  expect(useUIStore.getState().chatSessions.a.scrollSnapshot?.mode).toBe("follow");
  expect(new URLSearchParams(location.search).has("event")).toBe(false);
  await act(async () => chat.handleScrollChange(true));
  expect(useUIStore.getState().chatSessions.a.chatUnreadCount).toBe(0);
});

it("does not return a stale window after the selected Group changes", async () => {
  const back = chat.returnToLatest;
  await act(async () => {
    useGroupStore.getState().setSelectedGroupId("b");
    back();
  });
  expect(useGroupStore.getState().chatByGroup.a.chatWindow?.centerEventId).toBe("2");
  expect(new URLSearchParams(location.search).get("event")).toBe("2");
});

// A message opened from a filtered view is read and left again; the filtered view reopens at
// the place it was read, while Return to latest still opens the newest message.
it("returns to a filtered conversation at the place it was read", async () => {
  const place: ChatScrollSnapshot = {
    coordinateVersion: CHAT_SCROLL_SNAPSHOT_COORDINATE_VERSION,
    mode: "detached",
    anchorId: "1",
    offsetPx: 12,
    updatedAt: Date.now(),
  };
  await act(async () => {
    useUIStore.getState().setChatFilter("a", "user");
    useUIStore.getState().setChatScrollSnapshot("a", place);
  });
  await act(async () => chat.returnToLatest(false, true));
  expect(chat.inChatWindow).toBe(false);
  expect(useUIStore.getState().chatSessions.a.scrollSnapshot).toMatchObject({
    mode: "detached",
    anchorId: "1",
    offsetPx: 12,
  });
  expect(new URLSearchParams(location.search).has("event")).toBe(false);
});

it("returns to the same filter without acknowledging unread messages early", async () => {
  await act(async () => {
    useUIStore.getState().setChatFilter("a", "user");
    useUIStore.getState().setChatUnreadCount("a", 2);
  });
  await act(async () => chat.returnToLatest());
  expect(chat.inChatWindow).toBe(false);
  expect(chat.chatFilter).toBe("user");
  expect(useUIStore.getState().chatSessions.a.chatUnreadCount).toBe(2);
});

// Return to latest pressed while a notification's message is still being read is the reader's
// newer choice. The read ends and its late reply must not take the view back.
type WindowReply = Awaited<ReturnType<typeof api.fetchMessageWindow>>;
const windowReply = (id: string): WindowReply => ({
  ok: true,
  result: {
    center_id: id,
    center_index: 0,
    events: [message(id)],
    count: 1,
    has_more_before: true,
    has_more_after: false,
  },
});
async function readOnItsWay(eventId: string) {
  const reads: { signal?: AbortSignal; release: (reply: WindowReply) => void }[] = [];
  vi.spyOn(api, "fetchMessageWindow").mockImplementation(
    (_groupId, _eventId, opts) =>
      new Promise<WindowReply>((resolve) => {
        reads.push({ signal: opts?.signal, release: resolve });
      }),
  );
  let opened!: Promise<boolean>;
  await act(async () => {
    opened = useGroupStore.getState().openChatWindow("a", eventId, { mode: "go" });
  });
  return { reads, opened };
}
async function enterLiveChat() {
  await act(async () =>
    useGroupStore.setState((state) => ({
      chatByGroup: { ...state.chatByGroup, a: { ...state.chatByGroup.a, chatWindow: null } },
    })),
  );
  history.replaceState({}, "", "/?group=a");
}
const pendingOf = () => useGroupStore.getState().chatByGroup.a.chatWindowPending;

it("ends a message on its way when the reader presses Return to latest, and ignores its late read", async () => {
  await enterLiveChat();
  const { reads, opened } = await readOnItsWay("9");
  expect(pendingOf()?.centerEventId).toBe("9");
  expect(new URLSearchParams(location.search).get("event")).toBe("9");
  expect(reads[0].signal?.aborted).toBe(false);

  await act(async () => chat.returnToLatestByButton());
  expect(reads[0].signal?.aborted).toBe(true);
  expect(pendingOf()).toBeNull();
  expect(location.search).toBe("?group=a");
  expect(useUIStore.getState().chatSessions.a.scrollSnapshot?.mode).toBe("follow");

  await act(async () => {
    reads[0].release(windowReply("9"));
    await opened;
  });
  expect(useGroupStore.getState().chatByGroup.a.chatWindow).toBeNull();
  expect(chat.inChatWindow).toBe(false);
  expect(chat.liveJumpActive).toBe(false);
  expect(location.search).toBe("?group=a");
});

it("keeps a message on its way when the latest is reached without the button", async () => {
  await enterLiveChat();
  const { reads, opened } = await readOnItsWay("9");
  // The phone's automatic return after scrolling to the bottom uses this entry.
  await act(async () => chat.handleScrollButtonClick());
  expect(reads[0].signal?.aborted).toBe(false);
  expect(pendingOf()?.centerEventId).toBe("9");

  await act(async () => {
    reads[0].release(windowReply("9"));
    await opened;
  });
  expect(useGroupStore.getState().chatByGroup.a.chatWindow?.centerEventId).toBe("9");
});

it("does not end a newer request with a button the page rendered before it", async () => {
  await enterLiveChat();
  const { reads } = await readOnItsWay("9");
  const press = chat.returnToLatestByButton;
  await act(async () => {
    void useGroupStore.getState().openChatWindow("a", "8", { mode: "go" });
  });
  expect(pendingOf()?.centerEventId).toBe("8");

  await act(async () => press());
  expect(pendingOf()?.centerEventId).toBe("8");
  expect(reads[1].signal?.aborted).toBe(false);
  await act(async () => useGroupStore.getState().settleChatWindowPending("a"));
});

it("leaves a message opened for its context or put back as it was to its window", async () => {
  await awaitMessage("9", { mode: "peek", local: false });
  await act(async () => chat.returnToLatestByButton());
  expect(pendingOf()?.mode).toBe("peek");

  await awaitMessage("9", { local: false, restore: true });
  await act(async () => chat.returnToLatestByButton());
  expect(pendingOf()?.restore).toBe(true);
});
