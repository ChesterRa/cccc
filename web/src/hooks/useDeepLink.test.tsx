// @vitest-environment happy-dom
import { act, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { useDeepLink } from "./useDeepLink";
import { PendingJumpNotice } from "../components/modals/PendingJumpNotice";
import type { Actor, GroupMeta } from "../types";
import { apiJson } from "../services/api/base";
import {
  finishWorkspaceNavigation,
  requestWorkspaceNavigation,
  setWorkspaceDirty,
  useWorkspaceNavigation,
} from "../stores/workspaceNavigation";
import { useUIStore } from "../stores/useUIStore";
import { setRefreshGroupsInFlight } from "../stores/groupStoreCore";
import { useModalStore } from "../stores/useModalStore";
import { receivePushTargets } from "../features/pushNotifications/navigation";
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
const translate = vi.hoisted(
  () => (key: string, values?: { groupId?: string }) =>
    key === "notifications.groupNotFound" ? `Group not found: ${values?.groupId}` : key,
);
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: translate }) }));
vi.mock("../services/api/base", () => ({ apiJson: vi.fn() }));
let root: ReturnType<typeof createRoot>;
const serviceWorkerDescriptor = Object.getOwnPropertyDescriptor(navigator, "serviceWorker");
afterEach(async () => {
  await act(async () => root.unmount());
  vi.mocked(apiJson).mockReset();
  setRefreshGroupsInFlight(null);
  window.history.replaceState({}, "", "/");
  useWorkspaceNavigation.setState({ owners: new Set(), pending: null });
  useModalStore.setState(useModalStore.getInitialState(), true);
  useUIStore.setState({ notice: null });
  if (serviceWorkerDescriptor)
    Object.defineProperty(navigator, "serviceWorker", serviceWorkerDescriptor);
  else Reflect.deleteProperty(navigator, "serviceWorker");
});

function pushMessage(
  container: EventTarget,
  data: unknown,
  scriptUrl = "/ui/push/sw.js",
  deadline = Date.now() + 5000,
) {
  const postMessage = vi.fn();
  const event = new MessageEvent("message", {
    data: { ...(data as object), deadline_ms: deadline },
  });
  Object.defineProperty(event, "source", {
    value: { scriptURL: new URL(scriptUrl, window.location.href).href },
  });
  Object.defineProperty(event, "ports", { value: [{ postMessage }] });
  container.dispatchEvent(event);
  return postMessage;
}
it.each(["", "event=message&"])(
  "returns to an authorized Group with %s without inventing a message",
  async (event) => {
    window.history.replaceState({}, "", `/?${event}group=b&lang=ja`);
    let parse!: () => void,
      selected = "";
    const message = vi.fn().mockResolvedValue(undefined),
      error = vi.fn(),
      tab = vi.fn();
    const groups = [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[];
    function Probe({ loaded = false }: { loaded?: boolean }) {
      const [id, setId] = useState("a");
      selected = id;
      parse = useDeepLink({
        groups: loaded ? groups : [],
        groupsLoaded: loaded,
        selectedGroupId: id,
        setSelectedGroupId: setId,
        setActiveTab: tab,
        openChatWindow: message,
        showError: error,
      }).parseUrlDeepLink;
      return null;
    }
    root = createRoot(document.createElement("div"));
    await act(async () => root.render(<Probe />));
    await act(async () => {
      parse();
      root.render(<Probe loaded />);
    });
    expect(selected).toBe("b");
    expect(error).not.toHaveBeenCalled();
    if (event) expect(message).toHaveBeenCalledWith("b", "message", { mode: "go" });
    else expect(message).not.toHaveBeenCalled();
  },
);

it.each([
  ["while the remote Group is still shown", true],
  ["after returning to a local Group", false],
])("drops a link still waiting for its Group once a remote Group opens, %s", async (_, stay) => {
  window.history.replaceState({}, "", "/?group=b&event=message");
  const message = vi.fn().mockResolvedValue(undefined);
  const select = vi.fn();
  const groups = [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[];
  let parse!: () => void;
  function Probe({ loaded = false, remote = false }: { loaded?: boolean; remote?: boolean }) {
    parse = useDeepLink({
      groups: loaded ? groups : [],
      groupsLoaded: loaded,
      selectedGroupId: remote ? "" : "a",
      setSelectedGroupId: select,
      localWorkspaceHidden: remote,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: vi.fn(),
    }).parseUrlDeepLink;
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () => parse());
  // A remote Group opens before the Group list arrives.
  await act(async () => root.render(<Probe remote />));
  if (!stay) await act(async () => root.render(<Probe />));
  await act(async () => root.render(<Probe remote={stay} loaded />));
  expect(select).not.toHaveBeenCalled();
  expect(message).not.toHaveBeenCalled();
  if (stay) {
    await act(async () => root.render(<Probe loaded />));
    expect(select).not.toHaveBeenCalled();
    expect(message).not.toHaveBeenCalled();
  }
});

it("keeps a message link until it is applied, then follows manual Group selection", async () => {
  window.history.replaceState(
    { retained: true },
    "",
    "/?group=b&event=message&tab=chat&lang=ja#notes",
  );
  const message = vi.fn().mockResolvedValue(undefined);
  const error = vi.fn();
  const groups = [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[];
  let parse!: () => void;
  let select!: (id: string) => void;
  function Probe({ loaded = false }: { loaded?: boolean }) {
    const [id, setId] = useState("a");
    select = setId;
    parse = useDeepLink({
      groups: loaded ? groups : [],
      groupsLoaded: loaded,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: error,
    }).parseUrlDeepLink;
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () => {
    parse();
    root.render(<Probe loaded />);
  });
  expect(message).toHaveBeenCalledExactlyOnceWith("b", "message", { mode: "go" });
  expect(new URLSearchParams(location.search).get("event")).toBe("message");

  setWorkspaceDirty(Symbol("unsaved editor"), true);
  await act(async () => requestWorkspaceNavigation(() => select("a")));
  expect(new URLSearchParams(location.search).get("group")).toBe("b");
  await act(async () => finishWorkspaceNavigation(false));
  expect(new URLSearchParams(location.search).get("event")).toBe("message");
  await act(async () => {
    requestWorkspaceNavigation(() => select("a"));
    finishWorkspaceNavigation(true);
  });
  const params = new URLSearchParams(location.search);
  expect(params.get("group")).toBe("a");
  expect(params.has("event")).toBe(false);
  expect(params.has("tab")).toBe(false);
  expect(params.get("lang")).toBe("ja");
  expect(location.hash).toBe("#notes");
  expect(history.state).toEqual({ retained: true });
  expect(message).toHaveBeenCalledTimes(1);
  expect(error).not.toHaveBeenCalled();
});

it("repairs an invalid Group link to the selected fallback without replaying its message", async () => {
  window.history.replaceState({}, "", "/?group=missing&event=old&tab=chat&lang=zh");
  const message = vi.fn().mockResolvedValue(undefined);
  const error = vi.fn();
  const groups = [{ group_id: "a" }] as GroupMeta[];
  let parse!: () => void;
  function Probe({ loaded = false }: { loaded?: boolean }) {
    parse = useDeepLink({
      groups: loaded ? groups : [],
      groupsLoaded: loaded,
      selectedGroupId: "a",
      setSelectedGroupId: vi.fn(),
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: error,
    }).parseUrlDeepLink;
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () => {
    parse();
    root.render(<Probe loaded />);
  });
  expect(error).toHaveBeenCalledExactlyOnceWith("Group not found: missing");
  expect(message).not.toHaveBeenCalled();
  expect(location.search).toBe("?group=a&lang=zh");
});

it("opens a worker notification without discarding unsaved work", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  window.history.replaceState({}, "", "/?group=a");
  const message = vi.fn().mockResolvedValue(undefined);
  const error = vi.fn();
  const groups = [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[];
  const owner = Symbol("unsaved editor");
  function Probe() {
    const [id, setId] = useState("a");
    useDeepLink({
      groups,
      groupsLoaded: true,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: error,
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  setWorkspaceDirty(owner, true);
  useUIStore.getState().setSidebarOpen(true);
  const data = { type: "cccc:push:open", v: 1, group_id: "a", event_id: "message-1" };
  // The second click is a later one; equal deadlines would make it a stale duplicate.
  const deadline = Date.now() + 5000;
  let ack!: ReturnType<typeof vi.fn>;
  await act(async () => {
    ack = pushMessage(container, data, undefined, deadline);
  });
  expect(ack).toHaveBeenCalledExactlyOnceWith({ handled: true });
  expect(message).not.toHaveBeenCalled();
  expect(location.search).toBe("?group=a");
  expect(useWorkspaceNavigation.getState().pending).not.toBeNull();
  // Nothing moves until the reader lets the unsaved work go: the phone's Group list stays open.
  expect(useUIStore.getState().sidebarOpen).toBe(true);
  await act(async () => finishWorkspaceNavigation(false));
  expect(message).not.toHaveBeenCalled();
  expect(useUIStore.getState().sidebarOpen).toBe(true);

  await act(async () => pushMessage(container, data, undefined, deadline + 1));
  await act(async () => finishWorkspaceNavigation(true));
  expect(message).toHaveBeenCalledExactlyOnceWith("a", "message-1", { mode: "go" });
  expect(useUIStore.getState().sidebarOpen).toBe(false);
  expect(new URLSearchParams(location.search).has("event")).toBe(false);
  expect(error).not.toHaveBeenCalled();
});

async function mountEditingPage() {
  const dialog = document.createElement("div");
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  window.history.replaceState({}, "", "/?group=a");
  const message = vi.fn().mockResolvedValue(true);
  const error = vi.fn();
  const groups = [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[];
  let selected = "";
  let select!: (id: string) => void;
  function Probe() {
    const [id, setId] = useState("a");
    selected = id;
    select = setId;
    useDeepLink({
      groups,
      groupsLoaded: true,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      openChatWindow: message,
      showError: error,
      setActiveTab: vi.fn(),
    });
    return <PendingJumpNotice />;
  }
  root = createRoot(dialog);
  await act(async () => root.render(<Probe />));
  let deadline = Date.now() + 1000;
  const click = async (groupId = "b", eventId = "target") => {
    await act(async () => {
      expect(
        pushMessage(
          container,
          { type: "cccc:push:open", v: 1, group_id: groupId, event_id: eventId },
          undefined,
          ++deadline,
        ),
      ).toHaveBeenCalledExactlyOnceWith({ handled: true });
    });
  };
  return { click, selected: () => selected, select, groups, message, error, dialog };
}

it.each(["settings", "groupEdit", "addActor", "editActor"] as const)(
  "keeps Save in its original Group until %s closes, then opens the notification",
  async (editor) => {
    const modal = useModalStore.getState();
    if (editor === "editActor") modal.setEditingActor({ id: "helper" } as Actor);
    else modal.openModal(editor);
    const page = await mountEditingPage();
    await page.click();
    expect(page.selected()).toBe("a");
    expect(location.search).toBe("?group=a");
    expect(page.message).not.toHaveBeenCalled();
    expect(page.dialog.querySelector("button")?.textContent).toBe("notifications.cancelJump");
    await act(async () => {
      if (editor === "editActor") modal.setEditingActor(null);
      else modal.closeModal(editor);
    });
    expect(page.selected()).toBe("b");
    expect(page.message).toHaveBeenCalledExactlyOnceWith("b", "target", { mode: "go" });
    expect(page.dialog.querySelector("button")).toBeNull();
  },
);

it("waits for the last editor and still asks about unsaved files for the latest click", async () => {
  const modal = useModalStore.getState();
  modal.openModal("settings");
  modal.openModal("groupEdit");
  const page = await mountEditingPage();
  setWorkspaceDirty(Symbol("file"), true);
  await page.click();
  await act(async () => modal.closeModal("groupEdit"));
  await page.click("a", "new");
  expect(useWorkspaceNavigation.getState().pending).toBeNull();
  expect(page.message).not.toHaveBeenCalled();
  await act(async () => modal.closeModal("settings"));
  expect(useWorkspaceNavigation.getState().pending).not.toBeNull();
  expect(page.message).not.toHaveBeenCalled();
  await act(async () => finishWorkspaceNavigation(true));
  expect(page.message).toHaveBeenCalledExactlyOnceWith("a", "new", { mode: "go" });
});

it("does not switch behind an editor opened during a pending discard confirmation", async () => {
  const page = await mountEditingPage();
  const owner = Symbol("file");
  setWorkspaceDirty(owner, true);
  await page.click();
  expect(useWorkspaceNavigation.getState().pending).not.toBeNull();
  await act(async () => {
    useModalStore.getState().openModal("addActor");
    finishWorkspaceNavigation(true);
    setWorkspaceDirty(owner, false);
  });
  expect(page.selected()).toBe("a");
  expect(page.message).not.toHaveBeenCalled();
  await act(async () => useModalStore.getState().closeModal("addActor"));
  expect(page.message).toHaveBeenCalledExactlyOnceWith("b", "target", { mode: "go" });
});

it.each(["cancel", "expired", "forced switch", "access lost"])(
  "does not follow a held notification after %s",
  async (reason) => {
    const modal = useModalStore.getState();
    modal.openModal("settings");
    const page = await mountEditingPage();
    await page.click();
    const clock = vi.spyOn(Date, "now");
    try {
      if (reason === "expired") clock.mockReturnValue(Date.now() + 65_000);
      if (reason === "access lost") page.groups.pop();
      useUIStore
        .getState()
        .showNotice({ message: "Other notice", actionLabel: "OK", onAction: vi.fn() });
      if (reason === "cancel") await act(async () => page.dialog.querySelector("button")!.click());
      await act(async () => {
        if (reason === "forced switch") page.select("other");
        modal.closeModal("settings");
      });
      expect(page.selected()).toBe(reason === "forced switch" ? "other" : "a");
      expect(page.message).not.toHaveBeenCalled();
      if (reason === "access lost") expect(page.error).toHaveBeenCalledWith("Group not found: b");
      expect(useUIStore.getState().notice?.message).toBe("Other notice");
    } finally {
      clock.mockRestore();
    }
  },
);

it("offers a manual retry when opening a notification's message fails", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  window.history.replaceState({}, "", "/?group=a&event=old");
  let finish!: (opened: boolean) => void;
  let stay!: (groupId: string) => void;
  const message = vi
    .fn()
    .mockReturnValueOnce(new Promise<boolean>((resolve) => (finish = resolve)))
    .mockResolvedValueOnce(true);
  function Probe() {
    const [id, setId] = useState("a");
    stay = useDeepLink({
      groups: [{ group_id: "a" }] as GroupMeta[],
      groupsLoaded: true,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: vi.fn(),
    }).selectGroup;
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () => {
    pushMessage(container, { type: "cccc:push:open", v: 1, group_id: "a", event_id: "message-1" });
  });
  expect(new URLSearchParams(location.search).get("event")).toBe("old");
  // Choosing this same Group is not a request to leave the message.
  await act(async () => stay("a"));
  await act(async () => finish(false));
  expect(new URLSearchParams(location.search).get("event")).toBe("old");
  const notice = useUIStore.getState().notice;
  expect(notice?.message).toBe("notifications.messageUnavailable");
  expect(notice?.actionLabel).toBe("notifications.retryMessage");
  await act(async () => notice?.onAction?.());
  expect(message).toHaveBeenCalledTimes(2);
  expect(message).toHaveBeenLastCalledWith("a", "message-1", { mode: "go" });
});

it("does not report an old failure after a newer notification takes over", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  window.history.replaceState({}, "", "/?group=a");
  let failOld!: (result: boolean) => void;
  const message = vi
    .fn()
    .mockReturnValueOnce(new Promise<boolean>((resolve) => (failOld = resolve)))
    .mockResolvedValueOnce(true);
  function Probe() {
    const [id, setId] = useState("a");
    useDeepLink({
      groups: [{ group_id: "a" }] as GroupMeta[],
      groupsLoaded: true,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: vi.fn(),
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  const first = { type: "cccc:push:open", v: 1, group_id: "a", event_id: "old" };
  const second = { ...first, event_id: "new" };
  await act(async () => pushMessage(container, first, undefined, Date.now() + 5000));
  await act(async () => pushMessage(container, second, undefined, Date.now() + 5001));
  await act(async () => failOld(false));
  expect(message).toHaveBeenCalledTimes(2);
  expect(useUIStore.getState().notice).toBeNull();
});

it("does not report a failure after the reader has switched Groups", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  window.history.replaceState({}, "", "/?group=a");
  let fail!: (result: boolean) => void;
  let select!: (id: string) => void;
  const message = vi.fn().mockReturnValue(new Promise<boolean>((resolve) => (fail = resolve)));
  function Probe() {
    const [id, setId] = useState("a");
    select = setId;
    useDeepLink({
      groups: [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[],
      groupsLoaded: true,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: vi.fn(),
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () =>
    pushMessage(container, { type: "cccc:push:open", v: 1, group_id: "a", event_id: "old" }),
  );
  await act(async () => select("b"));
  await act(async () => fail(false));
  expect(useUIStore.getState().notice).toBeNull();
});

it("dismisses a message retry notice when the reader leaves its Group", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  window.history.replaceState({}, "", "/?group=a");
  let select!: (id: string) => void;
  function Probe() {
    const [id, setId] = useState("a");
    select = setId;
    useDeepLink({
      groups: [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[],
      groupsLoaded: true,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: vi.fn().mockResolvedValue(false),
      showError: vi.fn(),
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () =>
    pushMessage(container, { type: "cccc:push:open", v: 1, group_id: "a", event_id: "old" }),
  );
  expect(useUIStore.getState().notice?.message).toBe("notifications.messageUnavailable");
  await act(async () => select("b"));
  expect(useUIStore.getState().notice).toBeNull();
});

it("closes the phone's Group list when a notification opens a message in an open page", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  window.history.replaceState({}, "", "/?group=a");
  useUIStore.getState().setSidebarOpen(true);
  const message = vi.fn().mockResolvedValue(undefined);
  function Probe() {
    const [id, setId] = useState("a");
    useDeepLink({
      groups: [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[],
      groupsLoaded: true,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: vi.fn(),
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () =>
    pushMessage(container, { type: "cccc:push:open", v: 1, group_id: "a", event_id: "m-1" }),
  );
  expect(message).toHaveBeenCalledExactlyOnceWith("a", "m-1", { mode: "go" });
  expect(useUIStore.getState().sidebarOpen).toBe(false);
});

it("accepts only the dedicated worker and rechecks Group access before navigation", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  const message = vi.fn().mockResolvedValue(undefined);
  const error = vi.fn();
  const owner = Symbol("unsaved editor");
  const both = [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[];
  const onlyA = [{ group_id: "a" }] as GroupMeta[];
  function Probe({ groups }: { groups: GroupMeta[] }) {
    const [id, setId] = useState("a");
    useDeepLink({
      groups,
      groupsLoaded: true,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: error,
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe groups={both} />));
  const data = { type: "cccc:push:open", v: 1, group_id: "b", event_id: "message-2" };
  const wrongSource = pushMessage(container, data, "/another/sw.js");
  expect(wrongSource).not.toHaveBeenCalled();
  expect(message).not.toHaveBeenCalled();

  setWorkspaceDirty(owner, true);
  let ack!: ReturnType<typeof vi.fn>;
  await act(async () => {
    ack = pushMessage(container, data);
  });
  expect(ack).toHaveBeenCalledExactlyOnceWith({ handled: true });
  await act(async () => root.render(<Probe groups={onlyA} />));
  await act(async () => finishWorkspaceNavigation(true));
  expect(message).not.toHaveBeenCalled();
  expect(error).toHaveBeenCalledExactlyOnceWith("Group not found: b");
});

it("keeps a notification until an earlier navigation confirmation is resolved", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  const message = vi.fn().mockResolvedValue(undefined);
  function Probe() {
    useDeepLink({
      groups: [{ group_id: "a" }] as GroupMeta[],
      groupsLoaded: true,
      selectedGroupId: "a",
      setSelectedGroupId: vi.fn(),
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: vi.fn(),
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  setWorkspaceDirty(Symbol("unsaved editor"), true);
  await act(async () => requestWorkspaceNavigation(vi.fn()));
  const previous = useWorkspaceNavigation.getState().pending;
  let ack!: ReturnType<typeof vi.fn>;
  await act(async () => {
    ack = pushMessage(container, {
      type: "cccc:push:open",
      v: 1,
      group_id: "a",
      event_id: "message-3",
    });
  });
  expect(ack).toHaveBeenCalledExactlyOnceWith({ handled: true });
  expect(useWorkspaceNavigation.getState().pending).toBe(previous);
  expect(message).not.toHaveBeenCalled();
  await act(async () => finishWorkspaceNavigation(false));
  expect(useWorkspaceNavigation.getState().pending).not.toBeNull();
  expect(useWorkspaceNavigation.getState().pending).not.toBe(previous);
  await act(async () => finishWorkspaceNavigation(true));
  expect(message).toHaveBeenCalledExactlyOnceWith("a", "message-3", { mode: "go" });
});

it("loads a notification's group when the page has not loaded its initial list yet", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  const groups = [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[];
  vi.mocked(apiJson).mockResolvedValueOnce({ ok: true, result: { groups } });
  const message = vi.fn().mockResolvedValue(undefined);
  const error = vi.fn();
  function Probe() {
    const [list, setList] = useState<GroupMeta[]>([]);
    const [id, setId] = useState("a");
    useDeepLink({
      groups: list,
      groupsLoaded: false,
      setGroups: setList,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: error,
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () =>
    pushMessage(container, { type: "cccc:push:open", v: 1, group_id: "b", event_id: "message" }),
  );
  expect(apiJson).toHaveBeenCalledWith("/api/v1/groups", {
    cache: "no-store",
    signal: expect.any(AbortSignal),
  });
  expect(message).toHaveBeenCalledExactlyOnceWith("b", "message", { mode: "go" });
  expect(error).not.toHaveBeenCalled();
});

it.each(["worker", "URL"])(
  "refreshes a nonempty group list before rejecting a new %s target",
  async (source) => {
    const container = new EventTarget();
    Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
    window.history.replaceState({}, "", source === "URL" ? "/?group=b&event=message" : "/?group=a");
    const first = [{ group_id: "a" }] as GroupMeta[];
    const current = [...first, { group_id: "b" }] as GroupMeta[];
    vi.mocked(apiJson).mockResolvedValueOnce({ ok: true, result: { groups: current } });
    const message = vi.fn().mockResolvedValue(undefined);
    const error = vi.fn();
    let parse!: () => void;
    function Probe() {
      const [list, setList] = useState(first);
      const [id, setId] = useState("a");
      parse = useDeepLink({
        groups: list,
        groupsLoaded: true,
        setGroups: setList,
        selectedGroupId: id,
        setSelectedGroupId: setId,
        setActiveTab: vi.fn(),
        openChatWindow: message,
        showError: error,
      }).parseUrlDeepLink;
      return null;
    }
    root = createRoot(document.createElement("div"));
    await act(async () => root.render(<Probe />));
    await act(async () => {
      if (source === "URL") parse();
      else
        pushMessage(container, {
          type: "cccc:push:open",
          v: 1,
          group_id: "b",
          event_id: "message",
        });
    });
    expect(apiJson).toHaveBeenCalledWith("/api/v1/groups", {
      cache: "no-store",
      signal: expect.any(AbortSignal),
    });
    expect(error).not.toHaveBeenCalled();
    expect(message).toHaveBeenCalledExactlyOnceWith("b", "message", { mode: "go" });
  },
);

it("refreshes the list for an ordinary message link to a newly visible Group", async () => {
  const first = [{ group_id: "a" }] as GroupMeta[];
  const current = [...first, { group_id: "b" }] as GroupMeta[];
  vi.mocked(apiJson).mockResolvedValueOnce({ ok: true, result: { groups: current } });
  const message = vi.fn().mockResolvedValue(undefined);
  const error = vi.fn();
  let open!: (groupId: string, eventId: string) => void;
  function Probe() {
    const [groups, setGroups] = useState(first);
    const [id, setId] = useState("a");
    open = useDeepLink({
      groups,
      groupsLoaded: true,
      setGroups,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: error,
    }).openMessageWindow;
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () => open("b", "message"));
  expect(apiJson).toHaveBeenCalledOnce();
  expect(error).not.toHaveBeenCalled();
  expect(message).toHaveBeenCalledExactlyOnceWith("b", "message", { mode: "go" });
});

it.each([
  [{ ok: true, result: { groups: [] } }, "Group not found: b"],
  [
    { ok: false, error: { code: "NETWORK_ERROR", message: "offline" } },
    "notifications.groupsUnavailable",
  ],
] as const)(
  "reports a missing group or an unreadable list without guessing",
  async (result, expected) => {
    const container = new EventTarget();
    Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
    vi.mocked(apiJson).mockResolvedValueOnce(result);
    const error = vi.fn();
    function Probe() {
      useDeepLink({
        groups: [],
        groupsLoaded: true,
        setGroups: vi.fn(),
        selectedGroupId: "",
        setSelectedGroupId: vi.fn(),
        setActiveTab: vi.fn(),
        openChatWindow: vi.fn(),
        showError: error,
      });

      return null;
    }
    root = createRoot(document.createElement("div"));
    await act(async () => root.render(<Probe />));
    await act(async () =>
      pushMessage(container, { type: "cccc:push:open", v: 1, group_id: "b", event_id: "message" }),
    );
    if (result.ok) {
      expect(error).toHaveBeenCalledExactlyOnceWith(expected);
      expect(useUIStore.getState().notice).toBeNull();
    } else {
      expect(error).not.toHaveBeenCalled();
      expect(useUIStore.getState().notice).toMatchObject({
        message: expected,
        actionLabel: "notifications.retryMessage",
      });
    }
  },
);

it.each(["worker", "URL"])(
  "reports an unavailable %s target only after checking a nonempty list",
  async (source) => {
    const container = new EventTarget();
    Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
    window.history.replaceState({}, "", source === "URL" ? "/?group=b&event=message" : "/?group=a");
    const groups = [{ group_id: "a" }] as GroupMeta[];
    vi.mocked(apiJson).mockResolvedValueOnce({ ok: true, result: { groups } });
    const error = vi.fn();
    let parse!: () => void;
    function Probe() {
      parse = useDeepLink({
        groups,
        groupsLoaded: true,
        setGroups: vi.fn(),
        selectedGroupId: "a",
        setSelectedGroupId: vi.fn(),
        setActiveTab: vi.fn(),
        openChatWindow: vi.fn(),
        showError: error,
      }).parseUrlDeepLink;
      return null;
    }
    root = createRoot(document.createElement("div"));
    await act(async () => root.render(<Probe />));
    await act(async () => {
      if (source === "URL") parse();
      else
        pushMessage(container, {
          type: "cccc:push:open",
          v: 1,
          group_id: "b",
          event_id: "message",
        });
    });
    expect(apiJson).toHaveBeenCalledOnce();
    expect(error).toHaveBeenCalledExactlyOnceWith("Group not found: b");
  },
);

it("waits for the page's first group list before resolving a URL target", async () => {
  window.history.replaceState({}, "", "/?group=b&event=message");
  const error = vi.fn();
  const message = vi.fn().mockResolvedValue(undefined);
  let parse!: () => void;
  function Probe({ list, loaded }: { list: GroupMeta[]; loaded: boolean }) {
    const [id, setId] = useState("");
    parse = useDeepLink({
      groups: list,
      groupsLoaded: loaded,
      setGroups: vi.fn(),
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: error,
    }).parseUrlDeepLink;
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe list={[]} loaded={false} />));
  await act(async () => parse());
  // Every reload carries the open Group: no lookup of its own, no error.
  expect(apiJson).not.toHaveBeenCalled();
  expect(error).not.toHaveBeenCalled();
  const groups = [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[];
  await act(async () => root.render(<Probe list={groups} loaded />));
  expect(apiJson).not.toHaveBeenCalled();
  expect(error).not.toHaveBeenCalled();
  expect(message).toHaveBeenCalledExactlyOnceWith("b", "message", { mode: "go" });
});

it("reports a URL target missing from a loaded list that is empty", async () => {
  window.history.replaceState({}, "", "/?group=b&event=message");
  vi.mocked(apiJson).mockResolvedValueOnce({ ok: true, result: { groups: [] } });
  let parse!: () => void;
  const error = vi.fn();
  function Probe() {
    parse = useDeepLink({
      groups: [],
      groupsLoaded: true,
      setGroups: vi.fn(),
      selectedGroupId: "",
      setSelectedGroupId: vi.fn(),
      setActiveTab: vi.fn(),
      openChatWindow: vi.fn(),
      showError: error,
    }).parseUrlDeepLink;
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () => parse());
  expect(apiJson).toHaveBeenCalledOnce();
  expect(error).toHaveBeenCalledExactlyOnceWith("Group not found: b");
});

it("reports a link whose Group list cannot be read without mentioning notifications", async () => {
  window.history.replaceState({}, "", "/?group=b&event=message");
  vi.mocked(apiJson).mockResolvedValueOnce({
    ok: false,
    error: { code: "NETWORK_ERROR", message: "offline" },
  });
  let parse!: () => void;
  const error = vi.fn();
  function Probe() {
    parse = useDeepLink({
      groups: [{ group_id: "a" }] as GroupMeta[],
      groupsLoaded: true,
      setGroups: vi.fn(),
      selectedGroupId: "a",
      setSelectedGroupId: vi.fn(),
      setActiveTab: vi.fn(),
      openChatWindow: vi.fn(),
      showError: error,
    }).parseUrlDeepLink;
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () => parse());
  expect(apiJson).toHaveBeenCalledOnce();
  expect(error).toHaveBeenCalledExactlyOnceWith("notifications.groupsUnavailableForLink");
});

it("acts on a click that reaches the page late, but not on a stale or older one", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  const groups = [{ group_id: "a" }, { group_id: "b" }, { group_id: "c" }] as GroupMeta[];
  const message = vi.fn().mockResolvedValue(undefined);
  function Probe() {
    const [id, setId] = useState("a");
    useDeepLink({
      groups,
      groupsLoaded: true,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: vi.fn(),
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  const open = (group: string, deadline: number) =>
    act(async () =>
      pushMessage(
        container,
        { type: "cccc:push:open", v: 1, group_id: group, event_id: `in-${group}` },
        "/ui/push/sw.js",
        deadline,
      ),
    );
  // Half a minute past the worker's own deadline, as when the page or browser was slow to
  // respond after the click: still taken.
  await open("b", Date.now() - 30000);
  expect(message).toHaveBeenLastCalledWith("b", "in-b", { mode: "go" });
  // Over a minute past it: ignored.
  await open("c", Date.now() - 61000);
  // Older than the click already taken: ignored.
  await open("c", Date.now() - 35000);
  expect(message).toHaveBeenCalledOnce();
});

it("does not replace a newer group list with an older empty response", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  let finish!: (result: { ok: true; result: { groups: GroupMeta[] } }) => void;
  vi.mocked(apiJson).mockReturnValueOnce(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  let latest: GroupMeta[] = [];
  const snapshot = () => latest;
  const setGroups = vi.fn();
  const error = vi.fn();
  const message = vi.fn().mockResolvedValue(undefined);
  function Probe({ list }: { list: GroupMeta[] }) {
    const [id, setId] = useState("a");
    useDeepLink({
      groups: list,
      groupsLoaded: true,
      setGroups,
      getGroupsSnapshot: snapshot,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: error,
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe list={[]} />));
  await act(async () =>
    pushMessage(container, { type: "cccc:push:open", v: 1, group_id: "a", event_id: "message" }),
  );
  latest = [{ group_id: "a" }] as GroupMeta[];
  await act(async () => finish({ ok: true, result: { groups: [] } }));
  expect(setGroups).not.toHaveBeenCalled();
  expect(error).not.toHaveBeenCalled();
  await act(async () => root.render(<Probe list={latest} />));
  expect(message).toHaveBeenCalledExactlyOnceWith("a", "message", { mode: "go" });
});

const offline = { ok: false, error: { code: "NETWORK_ERROR", message: "offline" } } as const;
const visibleGroups = (...ids: string[]) => ids.map((group_id) => ({ group_id })) as GroupMeta[];

async function pendingGroupClick(initial: GroupMeta[] = []) {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  const message = vi.fn().mockResolvedValue(true);
  const error = vi.fn();
  let current = initial;
  const snapshot = () => current;
  let publish!: (groups: GroupMeta[]) => void;
  let actions!: ReturnType<typeof useDeepLink>;
  let selected = "";
  function Probe() {
    const [list, setList] = useState(initial);
    const [id, setId] = useState("a");
    selected = id;
    publish = useCallback((groups: GroupMeta[]) => {
      current = groups;
      setList(groups);
    }, []);
    actions = useDeepLink({
      groups: list,
      groupsLoaded: list.length > 0,
      setGroups: publish,
      getGroupsSnapshot: snapshot,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: error,
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  let next = Date.now() + 1000;
  const click = (group: string) =>
    act(async () => {
      pushMessage(
        container,
        { type: "cccc:push:open", v: 1, group_id: group, event_id: "m" },
        undefined,
        ++next,
      );
    });
  await click("b");
  return {
    message,
    error,
    click,
    publish,
    select: actions.selectGroup,
    open: actions.openMessageWindow,
    selected: () => selected,
  };
}

it("accepts the workbench list when the notification lookup fails first", async () => {
  let finish!: () => void;
  setRefreshGroupsInFlight(new Promise<void>((resolve) => (finish = resolve)));
  vi.mocked(apiJson).mockResolvedValueOnce(offline);
  const page = await pendingGroupClick();
  expect(useUIStore.getState().notice).toBeNull();
  await act(async () => {
    page.publish(visibleGroups("a", "b"));
    finish();
  });
  expect(page.selected()).toBe("b");
  expect(page.message).toHaveBeenCalledExactlyOnceWith("b", "m", { mode: "go" });
  expect(page.error).not.toHaveBeenCalled();
  expect(useUIStore.getState().notice).toBeNull();
  expect(apiJson).toHaveBeenCalledOnce();
});

it("lets the click succeed independently of a stalled workbench read", async () => {
  setRefreshGroupsInFlight(new Promise(() => {}));
  vi.mocked(apiJson).mockResolvedValueOnce({ ok: true, result: { groups: visibleGroups("b") } });
  const page = await pendingGroupClick();
  expect(page.message).toHaveBeenCalledExactlyOnceWith("b", "m", { mode: "go" });
});

it("does not wait for a workbench list after the lookup is denied", async () => {
  setRefreshGroupsInFlight(new Promise(() => {}));
  vi.mocked(apiJson).mockResolvedValueOnce({
    ok: false,
    error: { code: "FORBIDDEN", message: "denied", httpStatus: 403 },
  });
  const page = await pendingGroupClick();
  expect(useUIStore.getState().notice?.message).toBe("notifications.groupsUnavailable");
  await act(async () => page.publish(visibleGroups("a", "b")));
  expect(page.message).not.toHaveBeenCalled();
});

it("allows another retry after a failure but consumes each button only once", async () => {
  vi.mocked(apiJson)
    .mockResolvedValueOnce(offline)
    .mockResolvedValueOnce(offline)
    .mockResolvedValueOnce({ ok: true, result: { groups: visibleGroups("a", "b") } });
  const page = await pendingGroupClick(visibleGroups("a"));
  const first = useUIStore.getState().notice?.onAction;
  expect(first).toBeTypeOf("function");
  await act(async () => first?.());
  expect(apiJson).toHaveBeenCalledTimes(2);
  expect(page.message).not.toHaveBeenCalled();
  const second = useUIStore.getState().notice?.onAction;
  expect(second).toBeTypeOf("function");
  expect(second).not.toBe(first);
  await act(async () => {
    first?.();
    second?.();
    second?.();
  });
  expect(apiJson).toHaveBeenCalledTimes(3);
  expect(page.message).toHaveBeenCalledExactlyOnceWith("b", "m", { mode: "go" });
  expect(useUIStore.getState().notice).toBeNull();
});

it("bounds the wait for the ordinary list and checks access again on explicit retry", async () => {
  vi.useFakeTimers();
  try {
    let finish!: () => void;
    setRefreshGroupsInFlight(new Promise<void>((resolve) => (finish = resolve)));
    vi.mocked(apiJson)
      .mockResolvedValueOnce(offline)
      .mockResolvedValueOnce({ ok: true, result: { groups: visibleGroups("a") } });
    const page = await pendingGroupClick();
    await act(async () => vi.advanceTimersByTimeAsync(10_000));
    const retry = useUIStore.getState().notice?.onAction;
    expect(retry).toBeTypeOf("function");
    await act(async () => {
      page.publish(visibleGroups("a", "b"));
      finish();
    });
    expect(page.message).not.toHaveBeenCalled();
    expect(apiJson).toHaveBeenCalledOnce();
    await act(async () => retry?.());
    expect(apiJson).toHaveBeenCalledTimes(2);
    expect(page.error).toHaveBeenCalledExactlyOnceWith("Group not found: b");
    expect(page.selected()).toBe("a");
    expect(page.message).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

it("keeps the target for retry and observes the current editor before leaving", async () => {
  vi.mocked(apiJson)
    .mockResolvedValueOnce(offline)
    .mockResolvedValueOnce({ ok: true, result: { groups: visibleGroups("a", "b") } });
  const page = await pendingGroupClick(visibleGroups("a"));
  const retry = useUIStore.getState().notice?.onAction;
  setWorkspaceDirty(Symbol("draft"), true);
  await act(async () => retry?.());
  expect(page.selected()).toBe("a");
  expect(page.message).not.toHaveBeenCalled();
  expect(useWorkspaceNavigation.getState().pending).not.toBeNull();
  await act(async () => finishWorkspaceNavigation(true));
  expect(apiJson).toHaveBeenCalledTimes(2);
  expect(page.message).toHaveBeenCalledExactlyOnceWith("b", "m", { mode: "go" });
});

it("gives a later ordinary message link its own lookup and preserves its refresh timeout", async () => {
  vi.useFakeTimers();
  try {
    let finish!: () => void;
    vi.mocked(apiJson)
      .mockReturnValueOnce(new Promise(() => {}))
      .mockReturnValueOnce(new Promise(() => {}))
      .mockReturnValueOnce(
        new Promise((resolve) => {
          finish = () => resolve({ ok: true, result: { groups: visibleGroups("a", "c") } });
        }),
      );
    const page = await pendingGroupClick(visibleGroups("a"));
    await act(async () => page.open("c", "link"));
    expect(apiJson).toHaveBeenCalledTimes(2);
    expect(vi.mocked(apiJson).mock.calls[0][1]?.signal?.aborted).toBe(true);
    await act(async () => vi.advanceTimersByTimeAsync(5000));
    await act(async () => page.publish(visibleGroups("a")));
    await act(async () => vi.advanceTimersByTimeAsync(7000));
    await act(async () => finish());
    expect(page.error).not.toHaveBeenCalled();
    expect(page.message).toHaveBeenCalledExactlyOnceWith("c", "link", { mode: "go" });
  } finally {
    vi.useRealTimers();
  }
});

it("keeps the latest notification when an older message link is awaiting confirmation", async () => {
  vi.mocked(apiJson).mockReturnValueOnce(new Promise(() => {}));
  const page = await pendingGroupClick(visibleGroups("a", "d"));
  setWorkspaceDirty(Symbol("editor"), true);
  await act(async () => page.open("c", "older"));
  expect(useWorkspaceNavigation.getState().pending).not.toBeNull();
  await page.click("d");
  await act(async () => finishWorkspaceNavigation(true));
  expect(page.message).not.toHaveBeenCalled();
  expect(useWorkspaceNavigation.getState().pending).not.toBeNull();
  await act(async () => finishWorkspaceNavigation(true));
  expect(page.message).toHaveBeenCalledExactlyOnceWith("d", "m", { mode: "go" });
  expect(apiJson).toHaveBeenCalledOnce();
});

it.each(["a", "c"])("a manual choice of %s supersedes an outstanding lookup", async (choice) => {
  let complete!: () => void;
  vi.mocked(apiJson).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        complete = () => resolve({ ok: true, result: { groups: visibleGroups("a", "b", "c") } });
      }),
  );
  const page = await pendingGroupClick(visibleGroups("a", "c"));
  await act(async () => page.select(choice));
  await act(async () => complete());
  expect(page.selected()).toBe(choice);
  expect(page.message).not.toHaveBeenCalled();
  expect(page.error).not.toHaveBeenCalled();
  expect(useUIStore.getState().notice).toBeNull();
});

it("cannot retry an old target after a newer click", async () => {
  vi.mocked(apiJson).mockResolvedValueOnce(offline);
  const page = await pendingGroupClick(visibleGroups("a", "c"));
  const retry = useUIStore.getState().notice?.onAction;
  expect(retry).toBeTypeOf("function");
  await page.click("c");
  await act(async () => retry?.());
  expect(apiJson).toHaveBeenCalledOnce();
  expect(page.message).toHaveBeenCalledExactlyOnceWith("c", "m", { mode: "go" });
  expect(useUIStore.getState().notice).toBeNull();
});

it("does not renew a stalled notification's deadline on a list refresh", async () => {
  vi.useFakeTimers();
  try {
    vi.mocked(apiJson).mockImplementation(
      async (_path, options) =>
        new Promise((resolve) => {
          options?.signal?.addEventListener("abort", () =>
            resolve({ ok: false, error: { code: "NETWORK_ERROR", message: "timed out" } }),
          );
        }),
    );
    const page = await pendingGroupClick(visibleGroups("a"));
    await act(async () => vi.advanceTimersByTimeAsync(5000));
    await act(async () => page.publish(visibleGroups("a", "c")));
    expect(useUIStore.getState().notice).toBeNull();
    await act(async () => vi.advanceTimersByTimeAsync(5000));
    expect(useUIStore.getState().notice?.message).toBe("notifications.groupsUnavailable");
    expect(page.error).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

it("does not restore a Group removed while a notification lookup is in flight", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  let finishOld!: (result: { ok: true; result: { groups: GroupMeta[] } }) => void;
  const first = [{ group_id: "a" }] as GroupMeta[];
  const latest = [{ group_id: "a" }, { group_id: "c" }] as GroupMeta[];
  vi.mocked(apiJson)
    .mockReturnValueOnce(new Promise((resolve) => (finishOld = resolve)))
    .mockResolvedValueOnce({ ok: true, result: { groups: latest } });
  let snapshot = first;
  const setGroups = vi.fn();
  const error = vi.fn();
  function Probe({ list }: { list: GroupMeta[] }) {
    useDeepLink({
      groups: list,
      groupsLoaded: true,
      setGroups,
      getGroupsSnapshot: () => snapshot,
      selectedGroupId: "a",
      setSelectedGroupId: vi.fn(),
      setActiveTab: vi.fn(),
      openChatWindow: vi.fn(),
      showError: error,
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe list={first} />));
  await act(async () =>
    pushMessage(container, { type: "cccc:push:open", v: 1, group_id: "b", event_id: "message" }),
  );
  snapshot = latest;
  await act(async () => root.render(<Probe list={latest} />));
  await act(async () =>
    finishOld({ ok: true, result: { groups: [...first, { group_id: "b" }] as GroupMeta[] } }),
  );
  expect(setGroups).not.toHaveBeenCalled();
  expect(error).toHaveBeenCalledExactlyOnceWith("Group not found: b");
});

it("checks the current group store before following a URL from a stale render", async () => {
  window.history.replaceState({}, "", "/?group=b&event=message");
  const visible = [{ group_id: "a" }] as GroupMeta[];
  const rendered = [...visible, { group_id: "b" }] as GroupMeta[];
  vi.mocked(apiJson).mockResolvedValueOnce({ ok: true, result: { groups: visible } });
  const select = vi.fn();
  const error = vi.fn();
  let parse!: () => void;
  function Probe() {
    parse = useDeepLink({
      groups: rendered,
      groupsLoaded: true,
      getGroupsSnapshot: () => visible,
      setGroups: vi.fn(),
      selectedGroupId: "a",
      setSelectedGroupId: select,
      setActiveTab: vi.fn(),
      openChatWindow: vi.fn(),
      showError: error,
    }).parseUrlDeepLink;
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () => parse());
  expect(select).not.toHaveBeenCalled();
  expect(error).toHaveBeenCalledExactlyOnceWith("Group not found: b");
});

it("lets a new notification supersede an unresolved URL lookup", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  window.history.replaceState({}, "", "/?group=a&event=older");
  let finishOld!: (result: { ok: true; result: { groups: GroupMeta[] } }) => void;
  vi.mocked(apiJson)
    .mockReturnValueOnce(new Promise((resolve) => (finishOld = resolve)))
    .mockResolvedValueOnce({ ok: true, result: { groups: [{ group_id: "b" }] } });
  let parse!: () => void;
  const error = vi.fn();
  const message = vi.fn().mockResolvedValue(undefined);
  function Probe() {
    // A loaded list without the link's Group, so its lookup is in flight.
    const [groups, setGroups] = useState<GroupMeta[]>([{ group_id: "c" }] as GroupMeta[]);
    const [id, setId] = useState("");
    parse = useDeepLink({
      groups,
      groupsLoaded: true,
      setGroups,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: error,
    }).parseUrlDeepLink;
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () => parse());
  await act(async () =>
    pushMessage(container, { type: "cccc:push:open", v: 1, group_id: "b", event_id: "newer" }),
  );
  expect(message).toHaveBeenCalledExactlyOnceWith("b", "newer", { mode: "go" });
  await act(async () => finishOld({ ok: true, result: { groups: [] } }));
  expect(error).not.toHaveBeenCalled();
  expect(message).toHaveBeenCalledTimes(1);
});

it.each([
  ["the open Group", "a"],
  ["another Group", "b"],
])(
  "opens a notification clicked while the page was starting, not its address's link to %s",
  async (_, linkGroup) => {
    const container = new EventTarget();
    Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
    window.history.replaceState({}, "", `/?group=${linkGroup}&event=older`);
    // main.tsx starts receiving before anything renders; the click comes before the app.
    receivePushTargets();
    const ack = pushMessage(container, {
      type: "cccc:push:open",
      v: 1,
      group_id: "a",
      event_id: "newer",
    });
    expect(ack).toHaveBeenCalledExactlyOnceWith({ handled: true });
    const message = vi.fn().mockResolvedValue(undefined);
    const error = vi.fn();
    const select = vi.fn();
    // Both Groups are there from the first frame, so the address could act at once.
    const groups = [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[];
    function Probe() {
      const [id, setId] = useState("a");
      const parse = useRef(() => {});
      // As in App, where useAppChrome reads the address in an effect declared first.
      useEffect(() => {
        parse.current();
      }, []);
      parse.current = useDeepLink({
        groups,
        groupsLoaded: true,
        getGroupsSnapshot: () => groups,
        selectedGroupId: id,
        setSelectedGroupId: (gid) => {
          select(gid);
          setId(gid);
        },
        setActiveTab: vi.fn(),
        openChatWindow: message,
        showError: error,
      }).parseUrlDeepLink;
      return null;
    }
    root = createRoot(document.createElement("div"));
    await act(async () => root.render(<Probe />));
    expect(message).toHaveBeenCalledExactlyOnceWith("a", "newer", { mode: "go" });
    expect(select).not.toHaveBeenCalledWith("b");
    expect(error).not.toHaveBeenCalled();
  },
);

it("lets a new same-Group message link supersede an unresolved URL lookup", async () => {
  window.history.replaceState({}, "", "/?group=b&event=older");
  let finishOld!: (result: { ok: true; result: { groups: GroupMeta[] } }) => void;
  vi.mocked(apiJson).mockReturnValueOnce(new Promise((resolve) => (finishOld = resolve)));
  const groups = [{ group_id: "a" }] as GroupMeta[];
  const error = vi.fn();
  const message = vi.fn().mockResolvedValue(undefined);
  let parse!: () => void;
  let open!: (groupId: string, eventId: string) => void;
  function Probe() {
    const link = useDeepLink({
      groups,
      groupsLoaded: true,
      setGroups: vi.fn(),
      selectedGroupId: "a",
      setSelectedGroupId: vi.fn(),
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: error,
    });
    parse = link.parseUrlDeepLink;
    open = link.openMessageWindow;
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  await act(async () => parse());
  await act(async () => {
    open("a", "newer");
    finishOld({ ok: true, result: { groups } });
  });
  expect(message).toHaveBeenCalledExactlyOnceWith("a", "newer", { mode: "go" });
  expect(error).not.toHaveBeenCalled();
});

it("uses the current group when a pending navigation is confirmed", async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
  const groups = [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[];
  const message = vi.fn().mockResolvedValue(undefined);
  let forceSelect!: (groupId: string) => void;
  function Probe() {
    const [id, setId] = useState("a");
    forceSelect = setId;
    useDeepLink({
      groups,
      groupsLoaded: true,
      selectedGroupId: id,
      setSelectedGroupId: setId,
      setActiveTab: vi.fn(),
      openChatWindow: message,
      showError: vi.fn(),
    });
    return null;
  }
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe />));
  setWorkspaceDirty(Symbol("unsaved editor"), true);
  await act(async () =>
    pushMessage(container, { type: "cccc:push:open", v: 1, group_id: "a", event_id: "message" }),
  );
  await act(async () => forceSelect("b"));
  await act(async () => finishWorkspaceNavigation(true));
  expect(message).toHaveBeenCalledExactlyOnceWith("a", "message", { mode: "go" });
});

it.each(["a", "b"])(
  "keeps the newer click for Group %s when it arrives before the first click settles",
  async (nextGroup) => {
    const container = new EventTarget();
    Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: container });
    const groups = [{ group_id: "a" }, { group_id: "b" }] as GroupMeta[];
    const open = vi.fn().mockResolvedValue(true);
    const deadline = Date.now() + 5000;
    const notify = (groupId: string, eventId: string, time: number) =>
      pushMessage(
        container,
        { type: "cccc:push:open", v: 1, group_id: groupId, event_id: eventId },
        "/ui/push/sw.js",
        time,
      );
    let queued = false;
    function Probe() {
      const [id, setId] = useState("a");
      useDeepLink({
        groups,
        groupsLoaded: true,
        selectedGroupId: id,
        setSelectedGroupId: setId,
        setActiveTab: vi.fn(),
        openChatWindow: open,
        showError: vi.fn(),
      });
      // Deliver the next target after rendering the first but before its effect consumes it.
      useLayoutEffect(() => {
        if (!queued) return;
        queued = false;
        expect(notify(nextGroup, "new", deadline + 1)).toHaveBeenCalledWith({ handled: true });
      });
      return null;
    }
    root = createRoot(document.createElement("div"));
    await act(async () => root.render(<Probe />));
    queued = true;
    await act(async () => {
      notify("a", "old", deadline);
    });
    expect(open).toHaveBeenLastCalledWith(nextGroup, "new", { mode: "go" });
  },
);
