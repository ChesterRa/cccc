// @vitest-environment happy-dom
import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vite-plus/test";
import type { GroupMeta } from "./types";
import type { ChatTab } from "./pages/chat";
import {
  useComposerStore,
  useFormStore,
  useGroupStore,
  useModalStore,
  useObservabilityStore,
  useUIStore,
} from "./stores";
import { groupViewCache } from "./stores/groupStoreCore";
import { groupMessagesVisible } from "./stores/useUIStore";
import { useWorkspaceNavigation } from "./stores/workspaceNavigation";
import { clearAuthToken } from "./services/api/base";
import i18n, { i18nReady } from "./i18n";

const noop = vi.hoisted(() => () => {});
const sse = vi.hoisted(() => ({ connect: vi.fn(), cleanup: vi.fn() }));
type RemoteSelection = { instanceId: string; groupId: string; epoch: number; revision: number };
const remote = vi.hoisted(() => ({
  select: (() => {}) as (selection: RemoteSelection | null) => void,
  instances: [] as object[],
}));
const voice = vi.hoisted(() => ({
  controller: { isEngaged: false, analystError: "" },
  chet: { status: null },
  openCallPanel: vi.fn(),
}));
// App, AppShell, the deep-link and drag-drop hooks, the pending-reply provider and the stores
// are real. The list itself and the sidebar are reduced to the calls they make.
vi.mock("./features/connect/useConnectWorkbench", async () => {
  const { useCallback, useState } = await import("react");
  return {
    useConnectWorkbench: () => {
      const [selected, setSelected] = useState<RemoteSelection | null>(null);
      remote.select = setSelected;
      const selectLocal = useCallback(() => setSelected(null), []);
      return { selected, selectLocal, accountLabel: null, instances: remote.instances };
    },
  };
});
vi.mock("./features/connect/ConnectRemotePanel", () => ({
  ConnectRemotePanel: (props: {
    voiceMenuKey?: ReactNode;
    voiceStatusBar?: ReactNode;
    chetAttention?: boolean;
  }) => (
    <section aria-label="Remote Group">
      {props.voiceMenuKey}
      {props.voiceStatusBar}
      {props.chetAttention && <span data-chet-attention />}
    </section>
  ),
}));
vi.mock("./features/connect/GroupConnectionsControl", () => ({
  GroupConnectionsControl: () => null,
}));
vi.mock("./hooks/useAppChrome", () => ({
  useAppChrome: () => ({
    canManageGroups: true,
    webModeKnown: true,
    ccccHome: "",
    fetchDirSuggestions: noop,
    refreshWebAccessSession: async () => true,
  }),
}));
vi.mock("./hooks/useSSE", () => ({
  useSSE: () => ({ connectStream: sse.connect, fetchContext: noop, cleanup: sse.cleanup }),
}));
vi.mock("./hooks/useGlobalEvents", () => ({ useGlobalEvents: noop }));
vi.mock("./features/codexVoice/useCodexVoiceShell", () => ({ useCodexVoiceShell: () => voice }));
vi.mock("./features/codexVoice/VoiceMenuKey", () => ({
  VoiceMenuKey: ({ onOpenPanel }: { onOpenPanel: () => void }) => (
    <button onClick={onOpenPanel}>Open call panel</button>
  ),
}));
vi.mock("./features/codexVoice/VoiceStatusBar", () => ({
  VoiceStatusBar: () => <div data-active-call />,
}));
vi.mock("./features/codexVoice/CodexVoiceShellSurfaces", () => ({
  CodexVoiceOverlays: () => null,
}));
vi.mock("./features/codexVoice/useVoiceViewedMessages", () => ({ useVoiceViewedMessages: noop }));
vi.mock("./components/layout/GroupSidebar", () => ({
  GroupSidebar: (props: {
    selectedGroupId: string;
    onSelectGroup: (groupId: string) => void;
    onCreateGroup?: () => void;
    pendingInbox?: { active: boolean; onOpen: () => void };
  }) => (
    <nav data-sidebar-selected={props.selectedGroupId}>
      {props.pendingInbox ? (
        <button
          aria-current={props.pendingInbox.active || undefined}
          onClick={props.pendingInbox.onOpen}
        >
          Waiting list
        </button>
      ) : null}
      <button onClick={() => props.onSelectGroup("g_inbox_alpha")}>Select alpha</button>
      <button onClick={() => props.onCreateGroup?.()}>New group</button>
    </nav>
  ),
}));
vi.mock("./features/pendingReplies/PendingInbox", () => ({
  PendingInbox: (props: {
    otherInstances?: boolean;
    onBack?: () => void;
    voiceMenuKey?: ReactNode;
    voiceStatusBar?: ReactNode;
    chetAttention?: boolean;
    onOpenGroup: (groupId: string) => void;
    onOpenMessage: (groupId: string, eventId: string) => void;
  }) => (
    <section data-waiting-list data-other-instances={props.otherInstances}>
      {props.onBack && <button onClick={props.onBack}>Back to remote chat</button>}
      {props.voiceMenuKey}
      {props.voiceStatusBar}
      {props.chetAttention && <span data-chet-attention />}
      <button onClick={() => props.onOpenMessage("g_inbox_alpha", "evt_target")}>
        Open alpha request
      </button>
      <button onClick={() => props.onOpenMessage("g_inbox_beta", "evt_target")}>
        Open beta request
      </button>
      <button onClick={() => props.onOpenGroup("g_inbox_alpha")}>Go to alpha</button>
    </section>
  ),
}));
vi.mock("./components/modals/CreateGroupModal", () => ({
  CreateGroupModal: (props: { isOpen: boolean; onCreateGroup: () => void }) =>
    props.isOpen ? <button onClick={() => props.onCreateGroup()}>Create group</button> : null,
}));
vi.mock("./components/layout/AppHeader", () => ({
  AppHeader: ({
    voiceKey,
    chetAttention,
    onOpenPendingInbox,
  }: {
    voiceKey?: ReactNode;
    chetAttention?: boolean;
    onOpenPendingInbox?: () => void;
  }) => (
    <header>
      {onOpenPendingInbox && <button onClick={onOpenPendingInbox}>Remote inbox</button>}
      {voiceKey}
      {chetAttention && <span data-chet-attention />}
    </header>
  ),
}));
vi.mock("./pages/chat", () => ({
  ChatTab: ({ selectedGroupId }: ComponentProps<typeof ChatTab>) => (
    <section data-local-workspace={selectedGroupId} />
  ),
}));
vi.mock("@xterm/xterm", () => ({ Terminal: class {} }));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class {} }));
vi.mock("./components/headless/HeadlessRuntimePanel", () => ({ HeadlessRuntimePanel: () => null }));
vi.mock("./components/headless/ActorAcpControls", () => ({ ActorAcpControls: () => null }));
import App from "./App";

const GROUP_A = "g_inbox_alpha";
const GROUP_B = "g_inbox_beta";
const NEW_GROUP = "g_inbox_new";
const serviceWorkerDescriptor = Object.getOwnPropertyDescriptor(navigator, "serviceWorker");
let host: HTMLDivElement;
let root: Root;
let worker: EventTarget;
let opened: { groupId: string; eventId: string; local: string | null }[];

function group(groupId: string): GroupMeta {
  return { group_id: groupId, title: groupId, state: "active", running: false } as GroupMeta;
}

function jsonResponse(result: unknown): Response {
  return new Response(JSON.stringify({ ok: true, result }), {
    headers: { "Content-Type": "application/json" },
  });
}

const waitingList = () => host.querySelector("[data-waiting-list]");
const remotePanel = () => host.querySelector('[aria-label="Remote Group"]');
function localWorkspace() {
  const chat = host.querySelector("[data-local-workspace]");
  return chat ? `Local ${chat.getAttribute("data-local-workspace")}` : null;
}
const sidebarSelection = () =>
  host.querySelector("[data-sidebar-selected]")?.getAttribute("data-sidebar-selected");
const button = (text: string) =>
  [...host.querySelectorAll("button")].find((node) => node.textContent?.trim() === text);
async function click(text: string) {
  // App loads its dialogs on first use.
  for (let round = 0; round < 100 && !button(text); round += 1)
    await act(async () => new Promise((resolve) => window.setTimeout(resolve, 20)));
  const target = button(text);
  expect(target, text).toBeDefined();
  await act(async () => target!.click());
  await settle();
}

function clickNotification(groupId: string, eventId: string) {
  const event = new MessageEvent("message", {
    data: {
      type: "cccc:push:open",
      v: 1,
      group_id: groupId,
      event_id: eventId,
      deadline_ms: Date.now() + 5000,
    },
  });
  Object.defineProperty(event, "source", {
    value: { scriptURL: new URL("/ui/push/sw.js", window.location.href).href },
  });
  Object.defineProperty(event, "ports", { value: [{ postMessage: vi.fn() }] });
  worker.dispatchEvent(event);
}

function dragFile(type: "dragenter" | "drop") {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", {
    value: { types: ["Files"], files: [new File(["fixture"], "notes.txt")] },
  });
  window.dispatchEvent(event);
}
const dropFile = () => dragFile("drop");
const dropOverlay = () =>
  document.querySelector(`[role="dialog"][aria-label="${i18n.t("layout:dropFilesToAttach")}"]`);

async function settle() {
  for (let round = 0; round < 5; round += 1)
    await act(async () => new Promise((resolve) => window.setTimeout(resolve, 0)));
}

async function start(selected = GROUP_A) {
  useGroupStore.getState().setGroups([group(GROUP_A), group(GROUP_B)]);
  useGroupStore.getState().setSelectedGroupId(selected);
  await act(async () => root.render(<App />));
  await settle();
  expect(localWorkspace()).toBe(`Local ${selected}`);
}

beforeAll(async () => {
  // Loading the lazy dialog bundle can take longer than the click itself on a cold worker.
  await import("./components/AppModals");
});

beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  await i18nReady;
  await i18n.changeLanguage("en");
  localStorage.clear();
  clearAuthToken();
  groupViewCache.clear();
  useGroupStore.setState(useGroupStore.getInitialState(), true);
  useUIStore.setState(useUIStore.getInitialState(), true);
  useUIStore.setState({ showPendingPrompts: true });
  useModalStore.setState(useModalStore.getInitialState(), true);
  useComposerStore.setState(useComposerStore.getInitialState(), true);
  useFormStore.setState(useFormStore.getInitialState(), true);
  useObservabilityStore.setState({ loaded: true });
  useWorkspaceNavigation.setState({ owners: new Set(), pending: null });
  sse.connect.mockReset();
  remote.instances = [];
  sse.cleanup.mockReset();
  voice.controller.isEngaged = false;
  voice.controller.analystError = "";
  voice.openCallPanel.mockClear();
  opened = [];
  useGroupStore.setState({
    loadGroup: vi.fn(async () => {}),
    closeChatWindow: vi.fn(),
    openChatWindow: vi.fn(async (groupId: string, eventId: string) => {
      opened.push({ groupId, eventId, local: localWorkspace() });
      return true;
    }),
  });
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) =>
      String(input).endsWith("/api/v1/groups") && init?.method === "POST"
        ? jsonResponse({ group_id: NEW_GROUP })
        : jsonResponse({ groups: [] }),
    ),
  );
  worker = new EventTarget();
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: worker });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  groupViewCache.clear();
  vi.unstubAllGlobals();
  if (serviceWorkerDescriptor)
    Object.defineProperty(navigator, "serviceWorker", serviceWorkerDescriptor);
  else Reflect.deleteProperty(navigator, "serviceWorker");
});

it("offers a guarded refresh when the list failed and the drawer is closed", async () => {
  useUIStore.setState({ isSmallScreen: true, sidebarOpen: false });
  useGroupStore.setState({ initialGroupsFailed: true, selectedGroupId: GROUP_A });
  const confirm = vi.fn(() => false);
  vi.stubGlobal("confirm", confirm);
  await act(async () => root.render(<App />));
  await settle();
  expect(host.textContent).toContain("Could not load groups.");
  await act(async () => useComposerStore.getState().setComposerText("Still writing"));
  await click("Refresh Page");
  expect(confirm).toHaveBeenCalledOnce();
  expect(useComposerStore.getState().composerText).toBe("Still writing");
  await act(async () => useGroupStore.getState().setGroups([group(GROUP_A)]));
  expect(button("Refresh Page")).toBeUndefined();
});

it("keeps the notification retry as the only way to reload a missing list while it holds a target", async () => {
  useUIStore.setState({ isSmallScreen: true, sidebarOpen: false });
  useGroupStore.setState({ initialGroupsFailed: true });
  await act(async () => root.render(<App />));
  await settle();
  expect(button("Refresh Page")).toBeDefined();
  vi.mocked(fetch).mockRejectedValueOnce(new Error("offline"));
  await act(async () => clickNotification(GROUP_B, "evt_waiting"));
  await settle();
  expect(button("Try again")).toBeDefined();
  expect(button("Refresh Page")).toBeUndefined();
  vi.mocked(fetch).mockResolvedValueOnce(jsonResponse({ groups: [group(GROUP_B)] }));
  await click("Try again");
  expect(opened).toEqual([{ groupId: GROUP_B, eventId: "evt_waiting", local: `Local ${GROUP_B}` }]);
  expect(button("Refresh Page")).toBeUndefined();
});

it("opens and leaves the target's inbox without navigating the entry or mounting its sidebar", async () => {
  useGroupStore.getState().setGroups([group(GROUP_A), group(GROUP_B)]);
  useGroupStore.getState().setSelectedGroupId(GROUP_A);
  const parentSidebar = vi.fn();
  await act(async () => root.render(<App connectEmbedded onOpenParentSidebar={parentSidebar} />));
  await settle();
  expect(button("Waiting list")).toBeUndefined();
  await click("Remote inbox");
  expect(waitingList()).not.toBeNull();
  await click("Back to remote chat");
  expect(localWorkspace()).toBe(`Local ${GROUP_A}`);
  await click("Remote inbox");
  await click("Go to alpha");
  expect(waitingList()).toBeNull();
  expect(parentSidebar).not.toHaveBeenCalled();
  await act(async () => useUIStore.setState({ showPendingPrompts: false }));
  expect(button("Remote inbox")).toBeUndefined();
});

it.each([false, true])(
  "tells the list whether other instances are connected: %s",
  async (other) => {
    if (other) remote.instances = [{ instance_id: "desk_b" }];
    await start();
    await click("Waiting list");
    expect(waitingList()!.getAttribute("data-other-instances")).toBe(String(other));
  },
);

it("keeps the Group behind the list loaded, its messages unread, and shows it again on return", async () => {
  await start();
  const { loadGroup, closeChatWindow } = useGroupStore.getState();
  const loads = vi.mocked(loadGroup).mock.calls.length;
  const streams = sse.connect.mock.calls.length;
  expect(groupMessagesVisible(GROUP_A, useUIStore.getState())).toBe(true);

  await click("Waiting list");
  expect(waitingList()).not.toBeNull();
  expect(localWorkspace()).toBeNull();
  expect(sidebarSelection()).toBe("");
  expect(button("Waiting list")!.getAttribute("aria-current")).toBe("true");
  // Messages arriving behind the list are not seen.
  expect(groupMessagesVisible(GROUP_A, useUIStore.getState())).toBe(false);
  expect(vi.mocked(loadGroup).mock.calls.length).toBe(loads);
  expect(sse.connect.mock.calls.length).toBe(streams);
  expect(sse.cleanup).not.toHaveBeenCalled();
  expect(closeChatWindow).not.toHaveBeenCalled();

  await click("Select alpha");
  expect(waitingList()).toBeNull();
  expect(localWorkspace()).toBe(`Local ${GROUP_A}`);
  expect(sidebarSelection()).toBe(GROUP_A);
  expect(groupMessagesVisible(GROUP_A, useUIStore.getState())).toBe(true);
  expect(vi.mocked(loadGroup).mock.calls.length).toBe(loads);
  expect(sse.cleanup).not.toHaveBeenCalled();
  expect(closeChatWindow).not.toHaveBeenCalled();

  // A Group's title in the list returns the same way.
  await click("Waiting list");
  await click("Go to alpha");
  expect(waitingList()).toBeNull();
  expect(localWorkspace()).toBe(`Local ${GROUP_A}`);
  expect(closeChatWindow).not.toHaveBeenCalled();
});

it("keeps one phone call entry and status through the local, waiting and remote workspaces", async () => {
  voice.controller.isEngaged = true;
  voice.controller.analystError = "An approval needs attention";
  await start();
  const expectOneCall = async () => {
    const entries = [...host.querySelectorAll("button")].filter(
      (node) => node.textContent === "Open call panel",
    );
    expect(entries).toHaveLength(1);
    expect(host.querySelectorAll("[data-active-call]")).toHaveLength(1);
    expect(host.querySelectorAll("[data-chet-attention]")).toHaveLength(1);
    await act(async () => entries[0].click());
  };
  await expectOneCall();
  await click("Waiting list");
  expect(waitingList()).not.toBeNull();
  await expectOneCall();
  await act(async () =>
    remote.select({ instanceId: "remote", groupId: "group", epoch: 1, revision: 1 }),
  );
  expect(remotePanel()).not.toBeNull();
  await expectOneCall();
  expect(voice.openCallPanel).toHaveBeenCalledTimes(3);
});

it.each(
  ["the list's button", "a notification click"].flatMap((trigger) =>
    [GROUP_A, GROUP_B].map((target) => ({ trigger, target })),
  ),
)(
  "$trigger opens the message for $target in its Group once that Group is shown",
  async ({ trigger, target }) => {
    await start(GROUP_A);
    await click("Waiting list");
    if (trigger === "a notification click") {
      await act(async () => clickNotification(target, "evt_target"));
      await settle();
    } else await click(target === GROUP_A ? "Open alpha request" : "Open beta request");

    expect(waitingList()).toBeNull();
    expect(useGroupStore.getState().selectedGroupId).toBe(target);
    expect(opened).toEqual([{ groupId: target, eventId: "evt_target", local: `Local ${target}` }]);
  },
);

it("ends the visit when the list cannot show", async () => {
  await start();
  await click("Waiting list");
  await act(async () => useUIStore.getState().setShowPendingPrompts(false));
  await settle();
  expect(waitingList()).toBeNull();
  expect(useUIStore.getState().pendingInboxOpen).toBe(false);
  expect(localWorkspace()).toBe(`Local ${GROUP_A}`);
  // Turning the indicators back on does not reopen it.
  await act(async () => useUIStore.getState().setShowPendingPrompts(true));
  await settle();
  expect(waitingList()).toBeNull();

  await click("Waiting list");
  await act(async () =>
    remote.select({ instanceId: "instance-remote", groupId: "g_remote", epoch: 1, revision: 1 }),
  );
  await settle();
  expect(remotePanel()).not.toBeNull();
  expect(waitingList()).toBeNull();
  expect(useUIStore.getState().pendingInboxOpen).toBe(false);
  await click("Select alpha");
  expect(remotePanel()).toBeNull();
  expect(localWorkspace()).toBe(`Local ${GROUP_A}`);
});

it("does not add a dropped file to the Group behind the list or a remote Group", async () => {
  await start();
  await click("Waiting list");
  // Nothing invites a drop that only asks for a Group.
  await act(async () => dragFile("dragenter"));
  expect(dropOverlay()).toBeNull();
  await act(async () => dropFile());
  expect(useUIStore.getState().errorMsg).toBe(i18n.t("chat:selectGroupFirst"));
  expect(useComposerStore.getState().composerFiles).toEqual([]);

  await act(async () => useUIStore.getState().dismissError());
  await act(async () =>
    remote.select({ instanceId: "instance-remote", groupId: "g_remote", epoch: 1, revision: 1 }),
  );
  await settle();
  expect(remotePanel()).not.toBeNull();
  await act(async () => dragFile("dragenter"));
  expect(dropOverlay()).toBeNull();
  await act(async () => dropFile());
  expect(useUIStore.getState().errorMsg).toBe(i18n.t("chat:selectGroupFirst"));
  expect(useComposerStore.getState().composerFiles).toEqual([]);

  await click("Select alpha");
  await act(async () => dragFile("dragenter"));
  expect(dropOverlay()).not.toBeNull();
  await act(async () => dropFile());
  expect(dropOverlay()).toBeNull();
  expect(useComposerStore.getState().composerFiles.map((file) => file.name)).toEqual(["notes.txt"]);
});

it("shows a Group created while the list is open", async () => {
  await start();
  useGroupStore.setState({
    refreshGroups: vi.fn(async () => {
      useGroupStore.getState().setGroups([group(GROUP_A), group(GROUP_B), group(NEW_GROUP)]);
    }),
  });
  useFormStore.setState({ createGroupPath: "/fixture/new-group" });
  await click("Waiting list");
  await click("New group");
  await click("Create group");
  expect(waitingList()).toBeNull();
  expect(useGroupStore.getState().selectedGroupId).toBe(NEW_GROUP);
  expect(localWorkspace()).toBe(`Local ${NEW_GROUP}`);
});
