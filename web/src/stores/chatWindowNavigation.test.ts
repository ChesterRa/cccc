// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import * as api from "../services/api";
import type { LedgerEvent } from "../types";
import { EMPTY_CHAT_BUCKET } from "./groupStoreCore";
import { useGroupStore } from "./useGroupStore";
import { useResourcePanelStore } from "./useResourcePanelStore";
import { getChatSession, useUIStore } from "./useUIStore";

vi.mock("../services/api", () => ({ fetchMessageWindow: vi.fn() }));

const message = (id: string): LedgerEvent => ({
  id,
  kind: "chat.message",
  by: "worker",
  group_id: "g",
  ts: "2026-01-01T00:00:00Z",
  data: { text: id },
});
const oldWindow = {
  groupId: "g",
  centerEventId: "old",
  centerIndex: 0,
  events: [message("old")],
  hasMoreBefore: true,
  hasMoreAfter: false,
};
const windowAt = (id: string, events: LedgerEvent[] = [message(id)]) => ({
  ok: true as const,
  result: {
    center_id: id,
    center_index: 0,
    events,
    count: events.length,
    has_more_before: true,
    has_more_after: false,
  },
});
const unavailable = { ok: false as const, error: { code: "not_found", message: "Unavailable" } };
const bucket = () => useGroupStore.getState().chatByGroup.g;
const urlCenter = () => new URLSearchParams(window.location.search).get("event");
const readWindow = vi.mocked(api.fetchMessageWindow);

beforeEach(() => {
  readWindow.mockReset();
  window.history.replaceState({}, "", "/?group=g&event=old&tab=chat");
  useGroupStore.setState({
    selectedGroupId: "g",
    chatByGroup: { g: { ...EMPTY_CHAT_BUCKET, chatWindow: oldWindow } },
  });
  useUIStore.getState().setChatFilter("g", "user");
  useUIStore.getState().setChatSenderFilter("g", ["worker"]);
});

afterEach(() => {
  useGroupStore.getState().settleChatWindowPending("g");
  useUIStore.getState().dismissNotice();
  useUIStore.getState().setSmallScreen(false);
  vi.useRealTimers();
  window.history.replaceState({}, "", "/");
});

it("registers a message already in the live list without fetching or replacing the visible window", async () => {
  const ui = useUIStore.getState();
  ui.setSmallScreen(true);
  ui.setSidebarOpen(true);
  ui.setChatMobileSurface("g", "files");
  ui.setGroupWorkView("g", "terminals");
  useGroupStore.getState().setEvents([message("live")], "g");
  expect(await useGroupStore.getState().openChatWindow("g", "live", { mode: "go" })).toBe(true);
  expect(bucket().chatWindowPending).toMatchObject({ centerEventId: "live", local: true });
  expect(readWindow).not.toHaveBeenCalled();
  expect(bucket().chatWindow).toBe(oldWindow);
  expect(urlCenter()).toBe("old");
  expect(useUIStore.getState().sidebarOpen).toBe(false);
  expect(getChatSession("g", useUIStore.getState().chatSessions)).toMatchObject({
    mobileSurface: "messages",
    workView: "messages",
  });
});

it("leaves the empty desktop resource panel open when it is out of the chat's way", async () => {
  const resources = useResourcePanelStore.getState();
  resources.setDock("left");
  resources.setOpen("g", true);
  readWindow.mockResolvedValue(windowAt("target"));
  try {
    expect(await useGroupStore.getState().openChatWindow("g", "target", { mode: "go" })).toBe(true);
    expect(useResourcePanelStore.getState().groups.g).toMatchObject({ tabs: [], open: true });
  } finally {
    resources.setOpen("g", false);
    resources.setDock(resources.dock);
  }
});

it("commits the exact visible center and updates the address and filter only on success", async () => {
  let finish!: (result: ReturnType<typeof windowAt>) => void;
  readWindow.mockReturnValue(new Promise((resolve) => (finish = resolve)));
  const opening = useGroupStore.getState().openChatWindow("g", "target", { mode: "go" });
  expect(bucket().chatWindow).toBe(oldWindow);
  expect(urlCenter()).toBe("old");
  expect(getChatSession("g", useUIStore.getState().chatSessions).chatFilter).toBe("user");

  finish(windowAt("target", [message("neighbor"), message("target")]));
  expect(await opening).toBe(true);
  expect(bucket().chatWindow).toMatchObject({
    centerEventId: "target",
    centerIndex: 1,
    mode: "go",
    highlight: true,
  });
  expect(bucket().chatWindowPending).toBeNull();
  expect(urlCenter()).toBe("target");
  expect(getChatSession("g", useUIStore.getState().chatSessions)).toMatchObject({
    chatFilter: "all",
    chatSenderFilter: [],
  });
});

it.each([
  windowAt("different"),
  windowAt("target", [message("neighbor")]),
  windowAt("target", [{ ...message("target"), data: { text: "hidden", hidden: true } }]),
  unavailable,
])(
  "preserves the previous window, address, and filter if the new center cannot be shown",
  async (response) => {
    readWindow.mockResolvedValue(response);
    expect(await useGroupStore.getState().openChatWindow("g", "target", { mode: "go" })).toBe(
      false,
    );
    expect(bucket().chatWindow).toBe(oldWindow);
    expect(bucket().chatWindowPending).toBeNull();
    expect(bucket().isChatWindowLoading).toBe(false);
    expect(urlCenter()).toBe("old");
    expect(getChatSession("g", useUIStore.getState().chatSessions).chatFilter).toBe("user");
  },
);

it("can land locally when the live list gets the message before a failed reply", async () => {
  let finish!: (result: typeof unavailable) => void;
  readWindow.mockReturnValue(new Promise((resolve) => (finish = resolve)));
  const opening = useGroupStore.getState().openChatWindow("g", "target", { mode: "go" });
  const requestId = bucket().chatWindowPending?.requestId;
  useGroupStore.getState().setEvents([message("target")], "g");
  finish(unavailable);
  expect(await opening).toBe(true);
  expect(bucket().chatWindowPending).toMatchObject({ requestId, local: true });
  expect(bucket().chatWindow).toBe(oldWindow);
  expect(urlCenter()).toBe("old");
});

it("retires the previous read and rejects attempts to settle the new request with the old identity", async () => {
  let finishOld!: (result: ReturnType<typeof windowAt>) => void;
  readWindow
    .mockReturnValueOnce(new Promise((resolve) => (finishOld = resolve)))
    .mockResolvedValueOnce(windowAt("second"));
  const { openChatWindow, settleChatWindowPending } = useGroupStore.getState();
  const first = openChatWindow("g", "first", { mode: "go" });
  const oldId = bucket().chatWindowPending!.requestId;
  const firstSignal = readWindow.mock.calls[0][2]?.signal;
  const second = openChatWindow("g", "second", { mode: "peek", restore: true });
  settleChatWindowPending("g", oldId);
  expect(firstSignal?.aborted).toBe(true);
  expect(bucket().chatWindowPending?.centerEventId).toBe("second");
  expect(await first).toBe(true);
  expect(await second).toBe(true);
  finishOld(windowAt("first"));
  await Promise.resolve();
  expect(bucket().chatWindow).toMatchObject({
    centerEventId: "second",
    mode: "peek",
    highlight: false,
  });
  expect(urlCenter()).toBe("second");
  expect(getChatSession("g", useUIStore.getState().chatSessions).chatFilter).toBe("user");
});

it("bounds the request to ten seconds and leaves a notice posted by another action intact", async () => {
  vi.useFakeTimers();
  readWindow.mockReturnValue(new Promise(() => {}));
  const opening = useGroupStore.getState().openChatWindow("g", "target", { mode: "go" });
  await vi.advanceTimersByTimeAsync(399);
  expect(useUIStore.getState().notice).toBeNull();
  await vi.advanceTimersByTimeAsync(1);
  expect(useUIStore.getState().notice).not.toBeNull();
  const otherNotice = { message: "Different action", durationMs: 30_000 };
  useUIStore.getState().showNotice(otherNotice);
  await vi.advanceTimersByTimeAsync(9600);
  expect(await opening).toBe(false);
  expect(readWindow.mock.calls[0][2]?.signal?.aborted).toBe(true);
  expect(useUIStore.getState().notice).toBe(otherNotice);
  expect(bucket().chatWindow).toBe(oldWindow);
  expect(urlCenter()).toBe("old");
});

it("abandons the read when the user switches Groups and does not open it on returning", async () => {
  let finish!: (result: ReturnType<typeof windowAt>) => void;
  readWindow.mockReturnValue(new Promise((resolve) => (finish = resolve)));
  const store = useGroupStore.getState();
  const opening = store.openChatWindow("g", "target", { mode: "go" });
  store.setSelectedGroupId("other");
  store.setSelectedGroupId("g");
  finish(windowAt("target"));
  expect(await opening).toBe(true);
  expect(readWindow.mock.calls[0][2]?.signal?.aborted).toBe(true);
  expect(bucket().chatWindowPending).toBeNull();
  expect(bucket().chatWindow).toBe(oldWindow);
  expect(urlCenter()).toBe("old");
});
