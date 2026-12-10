// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { GroupMeta } from "./types";
import type { ChatTab } from "./pages/chat";
import {
  useComposerStore,
  useGroupStore,
  useModalStore,
  useObservabilityStore,
  useUIStore,
} from "./stores";
import { groupViewCache } from "./stores/groupStoreCore";
import { useWorkspaceNavigation } from "./stores/workspaceNavigation";
import { clearAuthToken } from "./services/api/base";
import i18n, { i18nReady } from "./i18n";

const noop = vi.hoisted(() => () => {});
const remote = vi.hoisted(() => ({
  initial: null as null | { instanceId: string; groupId: string; epoch: number; revision: number },
}));
// Keep App, AppShell, the deep-link hook and the stores real. Connect keeps
// its remote selection in React state until selectLocal, as the real hook does.
vi.mock("./features/connect/useConnectWorkbench", async () => {
  const { useCallback, useState } = await import("react");
  return {
    useConnectWorkbench: () => {
      const [selected, setSelected] = useState(remote.initial);
      const selectLocal = useCallback(() => setSelected(null), []);
      return { selected, selectLocal, accountLabel: null };
    },
  };
});
vi.mock("./features/connect/ConnectRemotePanel", () => ({
  ConnectRemotePanel: () => <section aria-label="Remote Group" />,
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
  useSSE: () => ({ connectStream: noop, fetchContext: noop, cleanup: noop }),
}));
vi.mock("./hooks/useGlobalEvents", () => ({ useGlobalEvents: noop }));
vi.mock("./features/codexVoice/useCodexVoiceShell", () => ({
  useCodexVoiceShell: (
    _enabled: boolean,
    options: { openMessage: (groupId: string, eventId: string) => void },
  ) => ({
    controller: { isEngaged: false },
    chet: { status: null },
    openSourceMessage: options.openMessage,
  }),
}));
vi.mock("./features/codexVoice/VoiceMenuKey", () => ({ VoiceMenuKey: () => null }));
// The voice details list of message sources, reduced to one source link.
vi.mock("./features/codexVoice/CodexVoiceShellSurfaces", () => ({
  CodexVoiceOverlays: ({
    voice,
  }: {
    voice: { openSourceMessage?: (groupId: string, eventId: string) => void };
  }) => (
    <button onClick={() => voice.openSourceMessage?.("g_notify_alpha", "evt_target")}>
      Open voice source
    </button>
  ),
}));
vi.mock("./features/codexVoice/useVoiceViewedMessages", () => ({ useVoiceViewedMessages: noop }));
vi.mock("./components/layout/GroupSidebar", () => ({ GroupSidebar: () => null }));
vi.mock("./components/layout/AppHeader", () => ({ AppHeader: () => null }));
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

const GROUP_A = "g_notify_alpha";
const GROUP_B = "g_notify_beta";
const serviceWorkerDescriptor = Object.getOwnPropertyDescriptor(navigator, "serviceWorker");
let host: HTMLDivElement;
let root: Root;
let worker: EventTarget;
let opened: { groupId: string; eventId: string; remoteShown: boolean; local: string | null }[];

function group(groupId: string): GroupMeta {
  return { group_id: groupId, title: groupId, state: "active", running: false } as GroupMeta;
}

function jsonResponse(result: unknown): Response {
  return new Response(JSON.stringify({ ok: true, result }), {
    headers: { "Content-Type": "application/json" },
  });
}

function remotePanel() {
  return host.querySelector('[aria-label="Remote Group"]');
}

function localWorkspace() {
  const chat = host.querySelector("[data-local-workspace]");
  return chat ? `Local ${chat.getAttribute("data-local-workspace")}` : null;
}

// The page side of a notification click: the push worker posts the target.
function clickNotification(groupId: string, eventId: string) {
  const postMessage = vi.fn();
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
  Object.defineProperty(event, "ports", { value: [{ postMessage }] });
  worker.dispatchEvent(event);
  return postMessage;
}

async function settle() {
  for (let round = 0; round < 5; round += 1)
    await act(async () => new Promise((resolve) => window.setTimeout(resolve, 0)));
}

beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  await i18nReady;
  await i18n.changeLanguage("en");
  localStorage.clear();
  clearAuthToken();
  groupViewCache.clear();
  useGroupStore.setState(useGroupStore.getInitialState(), true);
  useUIStore.setState(useUIStore.getInitialState(), true);
  useModalStore.setState(useModalStore.getInitialState(), true);
  useComposerStore.setState(useComposerStore.getInitialState(), true);
  useObservabilityStore.setState({ loaded: true });
  useWorkspaceNavigation.setState({ owners: new Set(), pending: null });
  opened = [];
  useGroupStore.setState({
    loadGroup: vi.fn(async () => {}),
    openChatWindow: vi.fn(async (groupId: string, eventId: string) => {
      opened.push({ groupId, eventId, remoteShown: !!remotePanel(), local: localWorkspace() });
      return true;
    }),
  });
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => jsonResponse({ groups: [] })),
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
  remote.initial = null;
  vi.unstubAllGlobals();
  if (serviceWorkerDescriptor)
    Object.defineProperty(navigator, "serviceWorker", serviceWorkerDescriptor);
  else Reflect.deleteProperty(navigator, "serviceWorker");
});

const starts = [
  { shown: "a remote Group", underneath: GROUP_A, remoteShown: true },
  { shown: "a remote Group", underneath: GROUP_B, remoteShown: true },
  { shown: "another local Group", underneath: GROUP_B, remoteShown: false },
];

it.each(
  ["a notification click", "a voice message source"].flatMap((trigger) =>
    starts.map((start) => ({ trigger, ...start })),
  ),
)(
  "$trigger on $shown ($underneath selected locally) opens the message in its local Group",
  async ({ trigger, underneath, remoteShown }) => {
    remote.initial = remoteShown
      ? { instanceId: "instance-remote", groupId: "g_remote", epoch: 1, revision: 1 }
      : null;
    useGroupStore.getState().setGroups([group(GROUP_A), group(GROUP_B)]);
    useGroupStore.getState().setSelectedGroupId(underneath);
    await act(async () => root.render(<App />));
    await settle();
    expect(!!remotePanel()).toBe(remoteShown);
    expect(localWorkspace()).toBe(remoteShown ? null : `Local ${underneath}`);

    if (trigger === "a notification click") {
      let ack!: ReturnType<typeof vi.fn>;
      await act(async () => {
        ack = clickNotification(GROUP_A, "evt_target");
      });
      expect(ack).toHaveBeenCalledWith({ handled: true });
    } else {
      const source = [...host.querySelectorAll("button")].find(
        (node) => node.textContent === "Open voice source",
      );
      expect(source).toBeDefined();
      await act(async () => source!.click());
    }
    await settle();

    expect(remotePanel()).toBeNull();
    expect(useGroupStore.getState().selectedGroupId).toBe(GROUP_A);
    // The jump starts only once the local workspace for the target is shown.
    expect(opened).toEqual([
      { groupId: GROUP_A, eventId: "evt_target", remoteShown: false, local: `Local ${GROUP_A}` },
    ]);
  },
);
