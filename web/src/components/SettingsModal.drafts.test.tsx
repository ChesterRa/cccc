// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { SettingsModal } from "./SettingsModal";
import type { MessagingTab } from "./modals/settings/MessagingTab";
import type { DeliveryTab } from "./modals/settings/DeliveryTab";
import type { TranscriptTab } from "./modals/settings/TranscriptTab";
import type { GroupSettings } from "../types";
import { useModalStore } from "../stores";
import { writeSettingsLastLocation } from "./modals/settings/settingsLastLocation";

const tabs = vi.hoisted(() => ({
  messaging: null as ComponentProps<typeof MessagingTab> | null,
  delivery: null as ComponentProps<typeof DeliveryTab> | null,
  transcript: null as ComponentProps<typeof TranscriptTab> | null,
}));
vi.mock("./modals/settings/MessagingTab", () => ({
  MessagingTab: (props: ComponentProps<typeof MessagingTab>) => {
    tabs.messaging = props;
    return <button onClick={() => void props.onSave()}>Save messaging</button>;
  },
}));
vi.mock("./modals/settings/DeliveryTab", () => ({
  DeliveryTab: (props: ComponentProps<typeof DeliveryTab>) => {
    tabs.delivery = props;
    return <button onClick={() => void props.onSave()}>Save delivery</button>;
  },
}));
vi.mock("./modals/settings/TranscriptTab", () => ({
  TranscriptTab: (props: ComponentProps<typeof TranscriptTab>) => {
    tabs.transcript = props;
    return <button onClick={() => void props.onSaveTranscriptSettings()}>Save transcript</button>;
  },
}));
// The page the settings start on may show before the asked one; it reads its own texts.
vi.mock("./modals/settings/GuidanceTab", () => ({ GuidanceTab: () => null }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../services/api", async (original) => ({
  ...(await original<typeof import("../services/api")>()),
  fetchWebAccessSession: async () => ({ ok: true, result: { can_access_global_settings: true } }),
  fetchIMStatus: async () => ({ ok: true, result: {} }),
  fetchActors: async () => ({ ok: true, result: { actors: [] } }),
  fetchIMConfig: async () => ({ ok: true, result: { im: null } }),
  fetchObservability: async () => ({
    ok: false,
    error: { code: "fixture", message: "Unavailable" },
  }),
}));

const settings: GroupSettings = {
  default_send_to: "foreman",
  mail_notice_after_seconds: 1800,
  mail_notice_idle_after_seconds: 60,
  reply_notice_after_seconds: 900,
  terminal_transcript_visibility: "foreman",
};

describe("settings draft and save continuity", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;
  const save = vi.fn<(patch: Partial<GroupSettings>) => Promise<boolean>>();
  beforeEach(() => {
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    save.mockReset().mockResolvedValue(true);
    writeSettingsLastLocation({ scope: "group", groupTab: "messaging", globalTab: "account" });
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    window.localStorage.clear();
    useModalStore.setState({ settingsTarget: null });
  });
  const render = async (value: GroupSettings | null = settings, groupId = "g1") => {
    await act(async () =>
      root.render(
        <SettingsModal
          codexVoice={
            {} as import("../features/codexVoice/useCodexVoiceShell").CodexVoiceShellState
          }
          isOpen
          onClose={() => {}}
          settings={value}
          onUpdateSettings={save}
          busy={false}
          isDark={false}
          groupId={groupId}
        />,
      ),
    );
    await vi.waitFor(() => expect(host.textContent).toContain("Save messaging"));
  };
  it("cannot save a previous Group's draft while the new settings are loading", async () => {
    await render();
    await act(async () => tabs.messaging!.setDefaultSendTo("broadcast"));
    expect(tabs.messaging!.dirty).toBe(true);
    await render(null, "g2");
    expect(tabs.messaging!.dirty).toBe(false);
    await act(async () => tabs.messaging!.onSave());
    expect(save).not.toHaveBeenCalled();
    await render(settings, "g2");
    expect(tabs.messaging!.defaultSendTo).toBe("foreman");
  });
  it("keeps dirty fields through refresh while accepting changes to clean fields", async () => {
    await render();
    await act(async () => tabs.messaging!.setDefaultSendTo("broadcast"));
    await render({
      ...settings,
      mail_notice_after_seconds: 300,
      mail_notice_idle_after_seconds: 45,
    });
    expect(tabs.messaging!.defaultSendTo).toBe("broadcast");
    await act(async () =>
      useModalStore.getState().openSettingsTarget({ scope: "group", tab: "delivery" }),
    );
    await vi.waitFor(() => expect(host.textContent).toContain("Save delivery"));
    expect(tabs.delivery!.mailNoticeAfterSeconds).toBe(300);
    expect(tabs.delivery!.mailNoticeIdleAfterSeconds).toBe(45);
    await act(async () => tabs.delivery!.onSave());
    expect(save).toHaveBeenCalledWith({
      mail_notice_after_seconds: 300,
      mail_notice_idle_after_seconds: 45,
      reply_notice_after_seconds: 900,
    });
    await act(async () =>
      useModalStore.getState().openSettingsTarget({ scope: "group", tab: "messaging" }),
    );
    await vi.waitFor(() => expect(host.textContent).toContain("Save messaging"));
    expect(tabs.messaging!.defaultSendTo).toBe("broadcast");
    await render(settings, "g2");
    expect(tabs.messaging!.defaultSendTo).toBe("foreman");
  });
  it("reports confirmed save and failure locally without moving focus or losing the draft", async () => {
    await render();
    await act(async () => tabs.messaging!.setDefaultSendTo("broadcast"));
    const button = host.querySelector<HTMLButtonElement>("button:last-child")!;
    button.focus();
    await act(async () => tabs.messaging!.onSave());
    expect(host.querySelector('[role="status"]')?.textContent).toBe("saveFeedback.saved");
    expect(document.activeElement).toBe(button);
    save.mockResolvedValueOnce(false);
    await act(async () => tabs.messaging!.onSave());
    expect(host.querySelector('[role="alert"]')?.textContent).toBe("saveFeedback.failed");
    expect(host.querySelector('[role="status"]')).toBeNull();
    expect(tabs.messaging!.defaultSendTo).toBe("broadcast");
  });

  it("saves only transcript visibility while keeping another tab's draft", async () => {
    await render();
    await act(async () => tabs.messaging!.setDefaultSendTo("broadcast"));
    await act(async () =>
      useModalStore.getState().openSettingsTarget({ scope: "group", tab: "transcript" }),
    );
    await vi.waitFor(() => expect(host.textContent).toContain("Save transcript"));
    await act(async () => tabs.transcript!.setTerminalVisibility("all"));
    await act(async () => tabs.transcript!.onSaveTranscriptSettings());
    expect(save).toHaveBeenCalledWith({ terminal_transcript_visibility: "all" });
    await act(async () =>
      useModalStore.getState().openSettingsTarget({ scope: "group", tab: "messaging" }),
    );
    await vi.waitFor(() => expect(host.textContent).toContain("Save messaging"));
    expect(tabs.messaging!.defaultSendTo).toBe("broadcast");
    await act(async () =>
      useModalStore.getState().openSettingsTarget({ scope: "group", tab: "transcript" }),
    );
    await vi.waitFor(() => expect(host.textContent).toContain("Save transcript"));
    expect(tabs.transcript!.terminalVisibility).toBe("all");
  });

  it("retains server errors for retry and ignores a previous Group's late result", async () => {
    await render();
    save.mockRejectedValueOnce(new Error("Permission changed. Sign in again."));
    await act(async () => tabs.messaging!.onSave());
    expect(host.querySelector('[role="alert"]')?.textContent).toBe(
      "Permission changed. Sign in again.",
    );
    let complete!: (value: boolean) => void;
    save.mockImplementationOnce(
      () =>
        new Promise<boolean>((resolve) => {
          complete = resolve;
        }),
    );
    let pending!: void | Promise<void>;
    await act(async () => {
      pending = tabs.messaging!.onSave();
    });
    await render(settings, "g2");
    await act(async () => {
      complete(true);
      await pending;
    });
    expect(host.querySelector('[role="status"], [role="alert"]')).toBeNull();
  });
});
