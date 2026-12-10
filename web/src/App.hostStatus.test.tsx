// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { useGroupStore, useModalStore, useUIStore } from "./stores";
import { clearAuthToken } from "./services/api/base";
import { resetStatusBarPrefsForTests } from "./features/hostStatus/statusBarPrefs";
import { resetHostStatusForTests } from "./features/hostStatus/useHostStatus";
import i18n, { i18nReady } from "./i18n";

const noop = vi.hoisted(() => () => {});
// Settings access without a confirmed administrator: what a remote Web grants while it
// still waits for its first administrator.
vi.mock("./hooks/useAppChrome", () => ({
  useAppChrome: () => ({
    canManageGroups: true,
    webModeKnown: true,
    ccccHome: "",
    fetchDirSuggestions: noop,
    refreshWebAccessSession: async () => true,
  }),
}));
vi.mock("./features/connect/useConnectWorkbench", () => ({
  useConnectWorkbench: () => ({ selected: null, selectLocal: noop, accountLabel: null }),
}));
vi.mock("./features/connect/GroupConnectionsControl", () => ({
  GroupConnectionsControl: () => null,
}));
vi.mock("./hooks/useSSE", () => ({
  useSSE: () => ({ connectStream: noop, fetchContext: noop, cleanup: noop }),
}));
vi.mock("./hooks/useGlobalEvents", () => ({ useGlobalEvents: noop }));
vi.mock("./features/codexVoice/useCodexVoiceShell", () => ({
  useCodexVoiceShell: () => ({ controller: { isEngaged: false }, chet: { status: null } }),
}));
vi.mock("./features/codexVoice/VoiceMenuKey", () => ({ VoiceMenuKey: () => null }));
vi.mock("./features/codexVoice/CodexVoiceShellSurfaces", () => ({
  CodexVoiceOverlays: () => null,
}));
vi.mock("./features/codexVoice/useVoiceViewedMessages", () => ({ useVoiceViewedMessages: noop }));
// The sidebar reduced to the footer the shell gives it, where the readings sit.
vi.mock("./components/layout/GroupSidebar", () => ({
  GroupSidebar: ({ footer }: { footer?: React.ReactNode }) => <aside>{footer}</aside>,
}));
vi.mock("./components/layout/AppHeader", () => ({ AppHeader: () => null }));
vi.mock("./pages/chat", () => ({ ChatTab: () => null }));
vi.mock("@xterm/xterm", () => ({ Terminal: class {} }));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class {} }));
vi.mock("./components/headless/HeadlessRuntimePanel", () => ({ HeadlessRuntimePanel: () => null }));
vi.mock("./components/headless/ActorAcpControls", () => ({ ActorAcpControls: () => null }));

import App from "./App";

let host: HTMLDivElement;
let root: Root;
let fetchMock: ReturnType<typeof vi.fn>;

function hostReads() {
  return fetchMock.mock.calls.filter(([input]) => String(input).includes("/api/v1/host-status"))
    .length;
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
  resetStatusBarPrefsForTests();
  clearAuthToken();
  useGroupStore.setState(useGroupStore.getInitialState(), true);
  useUIStore.setState(useUIStore.getInitialState(), true);
  useModalStore.setState(useModalStore.getInitialState(), true);
  fetchMock = vi.fn(async (input: RequestInfo | URL) => {
    const result = String(input).includes("/api/v1/host-status")
      ? { memory: { total_bytes: 8 * 1024 ** 3, available_bytes: 4 * 1024 ** 3 } }
      : { groups: [] };
    return new Response(JSON.stringify({ ok: true, result }), {
      headers: { "Content-Type": "application/json" },
    });
  });
  vi.stubGlobal("fetch", fetchMock);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.unstubAllGlobals();
  resetHostStatusForTests();
  resetStatusBarPrefsForTests();
  localStorage.clear();
});

it("asks for the host reading only once the viewer is a confirmed administrator", async () => {
  useUIStore.setState({ isWebAdmin: false });
  await act(async () => root.render(<App />));
  await settle();
  expect(hostReads()).toBe(0);
  expect(host.querySelector("[data-host-status]")).toBeNull();

  await act(async () => useUIStore.setState({ isWebAdmin: true }));
  await settle();
  expect(hostReads()).toBe(1);
  expect(host.querySelector("[data-host-status]")?.textContent).toContain("4.0 GiB");
});
