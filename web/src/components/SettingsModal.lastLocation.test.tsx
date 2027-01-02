// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { SettingsModal } from "./SettingsModal";
import { useModalStore } from "../stores";
import { writeSettingsLastLocation } from "./modals/settings/settingsLastLocation";

// These tests follow navigation only; the two pages they land on most are stubbed.
vi.mock("./modals/settings/VoiceSettingsTab", () => ({
  VoiceSettingsTab: () => <div data-voice-settings />,
}));
vi.mock("./modals/settings/GuidanceTab", () => ({
  GuidanceTab: () => <div data-guidance-settings />,
}));
vi.mock("./modals/settings/WebAccessTab", () => ({
  WebAccessTab: ({ focus, groupId }: { focus?: string | null; groupId?: string }) => (
    <div data-web-access={focus || "overview"} data-web-access-group={groupId} />
  ),
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
const adminSession = () =>
  Promise.resolve({
    ok: true,
    result: { web_access_session: { can_access_global_settings: true } },
  });
const access = vi.hoisted(() => ({ session: null as null | (() => Promise<unknown>) }));
vi.mock("../services/api", async (original) => ({
  ...(await original<typeof import("../services/api")>()),
  fetchWebAccessSession: () => (access.session ?? adminSession)(),
  fetchObservability: async () => ({
    ok: true,
    result: { observability: { developer_mode: false } },
  }),
}));

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  HTMLElement.prototype.scrollIntoView = vi.fn();
  access.session = null;
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  window.localStorage.clear();
  useModalStore.setState({ settingsTarget: null });
});

// The app mounts the modal only while it is open, so each opening starts from storage.
async function open(groupId?: string) {
  await act(async () =>
    root.render(
      <SettingsModal
        codexVoice={{ setAnalystSettingsActive: vi.fn() } as never}
        isOpen
        onClose={() => {}}
        settings={null}
        onUpdateSettings={async () => {}}
        busy={false}
        isDark={false}
        groupId={groupId}
      />,
    ),
  );
}

async function close() {
  await act(async () => root.render(null));
}

const nav = () => host.querySelector("[data-settings-nav]");
const pressedScope = () =>
  nav()?.querySelector('[data-settings-scope-switch] button[aria-pressed="true"]')?.textContent;
const currentTab = () => nav()?.querySelector('nav button[aria-current="page"]')?.textContent;

async function click(selector: string, text: string) {
  const button = [...(nav()?.querySelectorAll<HTMLButtonElement>(selector) ?? [])].find(
    (candidate) => candidate.textContent === text,
  );
  expect(button).toBeDefined();
  await act(async () => button?.click());
}

it("reopens on the global tab viewed last while a Group is selected", async () => {
  writeSettingsLastLocation({ scope: "global", globalTab: "voice", groupTab: "delivery" });

  await open("g1");

  await vi.waitFor(() => expect(currentTab()).toBe("tabs.voice"));
  expect(pressedScope()).toBe("navigation.global");
});

it("starts on the first tab, then reopens where the last visit ended", async () => {
  await open("g1");
  await vi.waitFor(() => expect(currentTab()).toBe("tabs.guidance"));
  expect(pressedScope()).toBe("navigation.thisGroup");

  await click("[data-settings-scope-switch] button", "navigation.global");
  await vi.waitFor(() => expect(currentTab()).toBe("tabs.account"));
  await click("nav button", "tabs.voice");
  await vi.waitFor(() => expect(currentTab()).toBe("tabs.voice"));
  await close();

  await open("g1");
  await vi.waitFor(() => expect(currentTab()).toBe("tabs.voice"));
  expect(pressedScope()).toBe("navigation.global");
});

it("keeps the Group tab viewed last when the last visit ended in the Group scope", async () => {
  writeSettingsLastLocation({ scope: "group", globalTab: "voice", groupTab: "delivery" });

  await open("g1");

  await vi.waitFor(() => expect(currentTab()).toBe("tabs.delivery"));
  expect(pressedScope()).toBe("navigation.thisGroup");
});

it("opens the global scope when no Group is selected", async () => {
  writeSettingsLastLocation({ scope: "group", globalTab: "voice", groupTab: "delivery" });

  await open();

  await vi.waitFor(() => expect(currentTab()).toBe("tabs.voice"));
  expect(pressedScope()).toBe("navigation.global");
});

it("lets an entry with its own target open that page and remember it", async () => {
  writeSettingsLastLocation({ scope: "group", globalTab: "voice", groupTab: "delivery" });

  // An entry such as Manage in the reply templates sets its page before Settings mounts.
  useModalStore.getState().openSettingsTarget({ scope: "global", tab: "quickReplies" });
  await open("g1");
  await vi.waitFor(() => expect(currentTab()).toBe("tabs.quickReplies"));
  expect(useModalStore.getState().settingsTarget).toBeNull();
  await close();

  await open("g1");
  await vi.waitFor(() => expect(currentTab()).toBe("tabs.quickReplies"));
  expect(pressedScope()).toBe("navigation.global");
});

const webAccessStart = () =>
  host.querySelector("[data-web-access]")?.getAttribute("data-web-access");

it("starts at the phone guide for a direct entry, and at the overview from the list", async () => {
  useModalStore.getState().openSettingsTarget({ scope: "global", tab: "webAccess" });
  await open("g1");
  await vi.waitFor(() => expect(webAccessStart()).toBe("phone"));
  // The guide offers a one-group token for the group open behind Settings.
  expect(host.querySelector("[data-web-access]")?.getAttribute("data-web-access-group")).toBe("g1");

  await click("nav button", "tabs.voice");
  await click("nav button", "tabs.webAccess");
  await vi.waitFor(() => expect(webAccessStart()).toBe("overview"));
});

const lockedNotice = () => host.querySelector("[data-settings-global-locked]");

it("shows nothing in the global scope until access is known", async () => {
  access.session = () => new Promise(() => {});
  writeSettingsLastLocation({ scope: "global", globalTab: "voice", groupTab: "delivery" });

  await open();

  expect(pressedScope()).toBe("navigation.global");
  expect(currentTab()).toBeUndefined();
  expect(lockedNotice()).toBeNull();
});

it("explains a locked global scope once access says so", async () => {
  access.session = () =>
    Promise.resolve({
      ok: true,
      result: {
        web_access_session: {
          can_access_global_settings: false,
          login_active: true,
          current_browser_signed_in: false,
        },
      },
    });

  await open();

  await vi.waitFor(() => expect(lockedNotice()).not.toBeNull());
  expect(pressedScope()).toBe("navigation.global");
});
