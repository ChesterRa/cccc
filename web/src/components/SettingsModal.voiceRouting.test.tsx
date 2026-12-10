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
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("./modals/settings/ChetSettingsTab", () => ({
  ChetSettingsTab: () => <div data-chet-settings />,
}));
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

it("opens Chet's own settings and uses Voice for a realtime call problem", async () => {
  useModalStore.getState().openSettingsTarget({ scope: "global", tab: "chet" });
  await render("g1");
  await vi.waitFor(() => expect(host.querySelector("[data-chet-settings]")).not.toBeNull());
  expect(host.querySelector("[data-voice-settings]")).toBeNull();
  expect(setAnalystSettingsActive).toHaveBeenLastCalledWith(true);

  await act(async () =>
    useModalStore
      .getState()
      .openSettingsTarget({ scope: "global", tab: "voice", voiceSection: "realtime" }),
  );
  await vi.waitFor(() =>
    expect(host.querySelector('[data-voice-settings="realtime"]')).not.toBeNull(),
  );
  expect(host.querySelector("[data-chet-settings]")).toBeNull();
  expect(setAnalystSettingsActive).toHaveBeenLastCalledWith(false);
});

it("restores Chet's settings and keeps the Voice Secretary audio deep link", async () => {
  writeSettingsLastLocation({ scope: "global", globalTab: "chet", groupTab: "guidance" });
  expect(readSettingsLastLocation(true).globalTab).toBe("chet");
  await render();
  await vi.waitFor(() => expect(host.querySelector("[data-chet-settings]")).not.toBeNull());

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
