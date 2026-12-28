// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { SettingsModal } from "./SettingsModal";
import type { VoiceSettingsTab } from "./modals/settings/VoiceSettingsTab";
import { useModalStore } from "../stores";
import {
  readSettingsLastLocation,
  writeSettingsLastLocation,
} from "./modals/settings/settingsLastLocation";

const voice = vi.hoisted(() => ({ props: null as ComponentProps<typeof VoiceSettingsTab> | null }));
const setAnalystSettingsActive = vi.fn();
vi.mock("./modals/settings/VoiceSettingsTab", () => ({
  VoiceSettingsTab: (props: ComponentProps<typeof VoiceSettingsTab>) => {
    voice.props = props;
    return <div data-voice-settings={props.section} />;
  },
}));
// The page the settings start on may show before the asked one; it reads its own texts.
vi.mock("./modals/settings/GuidanceTab", () => ({ GuidanceTab: () => null }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../services/api", async (original) => ({
  ...(await original<typeof import("../services/api")>()),
  fetchWebAccessSession: async () => ({
    ok: true,
    result: { web_access_session: { can_access_global_settings: true } },
  }),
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
  voice.props = null;
  setAnalystSettingsActive.mockClear();
  writeSettingsLastLocation({ scope: "global", globalTab: "voice", groupTab: "guidance" });
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  window.localStorage.clear();
  useModalStore.setState({ settingsTarget: null });
});

async function render(groupId?: string) {
  await act(async () =>
    root.render(
      <SettingsModal
        codexVoice={{ setAnalystSettingsActive } as never}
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

it("uses Voice for a realtime call problem and has no Chet page", async () => {
  await render("g1");
  await act(async () =>
    useModalStore
      .getState()
      .openSettingsTarget({ scope: "global", tab: "voice", voiceSection: "realtime" }),
  );
  await vi.waitFor(() =>
    expect(host.querySelector('[data-voice-settings="realtime"]')).not.toBeNull(),
  );
  expect(host.textContent).not.toContain("tabs.chet");
  expect(setAnalystSettingsActive).not.toHaveBeenCalled();
});

it("opens Account for a Chet page saved by an older Web and keeps the Voice Secretary audio deep link", async () => {
  // Chet is edited from its own panel now; a stored "chet" location falls back.
  window.localStorage.setItem(
    "cccc.settings.lastLocation.v1",
    JSON.stringify({ scope: "global", globalTab: "chet", groupTab: "guidance" }),
  );
  expect(readSettingsLastLocation(true).globalTab).toBe("account");
  await render();

  await act(async () =>
    useModalStore
      .getState()
      .openSettingsTarget({
        scope: "global",
        tab: "voice",
        voiceSection: "secretary",
        voiceAudio: true,
      }),
  );
  await vi.waitFor(() => expect(voice.props?.section).toBe("secretary"));
  expect(voice.props?.audioRequest).toBeGreaterThan(0);
  expect(voice.props?.featureRequest).toBe(0);
});
