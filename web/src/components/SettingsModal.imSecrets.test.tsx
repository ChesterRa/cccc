// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import { SettingsModal } from "./SettingsModal";
import type { IMBridgeTab } from "./modals/settings/IMBridgeTab";
import { writeSettingsLastLocation } from "./modals/settings/settingsLastLocation";
import * as api from "../services/api";
import type { IMConfig } from "../types";

const bridge = vi.hoisted(() => ({ props: null as ComponentProps<typeof IMBridgeTab> | null }));
vi.mock("./modals/settings/IMBridgeTab", () => ({
  IMBridgeTab: (props: ComponentProps<typeof IMBridgeTab>) => {
    bridge.props = props;
    return <div data-testid="bridge">{props.groupId}</div>;
  },
}));
vi.mock("react-i18next", () => {
  const t = (key: string) => key;
  return { useTranslation: () => ({ t }) };
});
vi.mock("../services/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../services/api")>()),
  fetchIMStatus: vi.fn(),
  fetchIMConfig: vi.fn(),
  fetchWebAccessSession: vi.fn(),
  fetchObservability: vi.fn(),
  fetchActors: vi.fn(),
  setIMConfig: vi.fn(),
  startIMBridge: vi.fn(),
}));

describe("SettingsModal saved IM credentials", () => {
  let container: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;
  let configs: Record<string, IMConfig>;

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    writeSettingsLastLocation({ scope: "group", groupTab: "im", globalTab: "account" });
    const unavailable = {
      ok: false as const,
      error: { code: "unavailable", message: "Unavailable in fixture" },
    };
    vi.mocked(api.fetchWebAccessSession).mockResolvedValue(unavailable);
    vi.mocked(api.fetchObservability).mockResolvedValue(unavailable);
    vi.mocked(api.fetchActors).mockResolvedValue({ ok: true, result: { actors: [] } });
    vi.mocked(api.setIMConfig).mockResolvedValue({ ok: true, result: {} });
    vi.mocked(api.startIMBridge).mockResolvedValue({ ok: true, result: {} });
    configs = {};
    vi.mocked(api.fetchIMStatus).mockImplementation(async (group_id) => ({
      ok: true,
      result: {
        group_id,
        configured: true,
        running: false,
        enabled: false,
        platform: configs[group_id]?.platform ?? "",
        subscribers: 0,
      },
    }));
    vi.mocked(api.fetchIMConfig).mockImplementation(async (group_id) => ({
      ok: true,
      result: { im: configs[group_id] ?? null },
    }));
    container = document.createElement("div");
    document.body.append(container);
    root = createRoot(container);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    container.remove();
    window.localStorage.clear();
    bridge.props = null;
    vi.clearAllMocks();
  });

  const props = () => {
    if (!bridge.props) throw new Error("IM Bridge not rendered");
    return bridge.props;
  };

  const renderWith = async (im: IMConfig, groupId = "g-secrets") => {
    configs[groupId] = im;
    await act(async () => {
      root.render(
        <SettingsModal
          codexVoice={
            {} as import("../features/codexVoice/useCodexVoiceShell").CodexVoiceShellState
          }
          isOpen
          onClose={() => {}}
          settings={null}
          onUpdateSettings={async () => {}}
          busy={false}
          isDark={false}
          groupId={groupId}
        />,
      );
    });
    await vi.waitFor(() => {
      expect(props().groupId).toBe(groupId);
      expect(props().imPlatform).toBe(im.platform);
    });
  };

  const lastSave = () => {
    const call = vi.mocked(api.setIMConfig).mock.calls.at(-1);
    if (!call) throw new Error("IM config not saved");
    const [, platform, botTokenEnv, , extra] = call;
    return { platform, botTokenEnv, ...extra };
  };

  it("leaves a saved token blank and asks again on another platform", async () => {
    await renderWith({ platform: "discord", saved_secrets: ["bot_token"] });
    expect(props().imBotTokenEnv).toBe("");
    expect(props().imSecretSaved("bot_token")).toBe(true);

    await act(async () => props().onPlatformChange("telegram"));
    expect(props().imSecretSaved("bot_token")).toBe(false);
  });

  it("asks again when the Mattermost site changes, not when only its spelling does", async () => {
    await renderWith({
      platform: "mattermost",
      mattermost_url: "https://mm.example.test/team",
      saved_secrets: ["bot_token"],
    });
    expect(props().imSecretSaved("bot_token")).toBe(true);

    await act(async () => props().setImMattermostUrl("https://MM.example.test/team/"));
    expect(props().imSecretSaved("bot_token")).toBe(true);

    await act(async () => props().setImMattermostUrl("https://mm.example.test/other"));
    expect(props().imSecretSaved("bot_token")).toBe(false);
  });

  it("keeps a prefilled variable name away from another Mattermost site", async () => {
    await renderWith({
      platform: "mattermost",
      mattermost_url: "https://mm.example.test",
      bot_token_env: "MM_BOT_TOKEN",
    });
    expect(props().imBotTokenEnv).toBe("MM_BOT_TOKEN");

    await act(async () => props().setImMattermostUrl("https://mm.example.test/x"));
    expect(props().imBotTokenEnv).toBe("");
    // Typing back to the saved site restores the name; a name the user typed stays.
    await act(async () => props().setImMattermostUrl("https://MM.example.test/"));
    expect(props().imBotTokenEnv).toBe("MM_BOT_TOKEN");
    await act(async () => props().setImMattermostUrl("https://mm.other.test"));
    await act(async () => props().setImBotTokenEnv("OTHER_MM_TOKEN"));
    await act(async () => props().setImMattermostUrl("https://mm.next.test"));
    expect(props().imBotTokenEnv).toBe("OTHER_MM_TOKEN");

    await act(async () => props().setImBotTokenEnv(""));
    await act(async () => props().onSaveConfig());
    expect(lastSave()).toMatchObject({ botTokenEnv: "", mattermost_url: "https://mm.next.test" });
  });

  it("keeps prefilled Feishu variable names away from another region", async () => {
    await renderWith({
      platform: "feishu",
      feishu_app_id_env: "FEISHU_APP_ID",
      feishu_app_secret_env: "FEISHU_APP_SECRET",
    });
    expect(props().imFeishuAppId).toBe("FEISHU_APP_ID");
    expect(props().imFeishuAppSecret).toBe("FEISHU_APP_SECRET");

    await act(async () => props().setImFeishuDomain("https://open.larkoffice.com"));
    expect(props().imFeishuAppId).toBe("");
    expect(props().imFeishuAppSecret).toBe("");
    await act(async () => props().setImFeishuDomain("https://open.feishu.cn"));
    expect(props().imFeishuAppId).toBe("FEISHU_APP_ID");
    expect(props().imFeishuAppSecret).toBe("FEISHU_APP_SECRET");

    await act(async () => props().setImFeishuDomain("https://open.larkoffice.com"));
    await act(async () => props().onSaveConfig());
    expect(lastSave()).toMatchObject({
      feishu_domain: "https://open.larkoffice.com",
      feishu_app_id: "",
      feishu_app_secret: "",
    });
  });

  it("forgets unsaved credentials when the Group changes", async () => {
    await renderWith({ platform: "telegram", bot_token_env: "TELEGRAM_BOT_TOKEN" }, "g-one");
    await act(async () => props().setImBotTokenEnv("123456:typed-for-g-one"));
    await act(async () => props().onPlatformChange("slack"));

    await renderWith({ platform: "discord", saved_secrets: ["bot_token"] }, "g-two");
    await act(async () => props().onPlatformChange("telegram"));
    expect(props().imBotTokenEnv).toBe("");
  });

  it("ignores a save that finishes after the Group changed", async () => {
    await renderWith({ platform: "telegram", bot_token_env: "A_BOT_TOKEN" }, "g-a");
    let finishSave: (resp: { ok: true; result: object }) => void = () => {};
    vi.mocked(api.setIMConfig).mockImplementationOnce(
      () => new Promise((resolve) => (finishSave = resolve)),
    );
    await act(async () => void props().onSaveConfig());

    await renderWith({ platform: "discord", bot_token_env: "B_BOT_TOKEN" }, "g-b");
    vi.mocked(api.fetchIMConfig).mockClear();
    await act(async () => finishSave({ ok: true, result: {} }));
    expect(api.fetchIMConfig).not.toHaveBeenCalled();
    expect(props().imPlatform).toBe("discord");
    expect(props().imBotTokenEnv).toBe("B_BOT_TOKEN");
  });

  it("drops platform drafts when the saved configuration reloads", async () => {
    await renderWith({
      platform: "mattermost",
      mattermost_url: "https://mm.example.test",
      bot_token_env: "MM_BOT_TOKEN",
    });
    await act(async () => props().onPlatformChange("slack"));
    await act(async () => props().setImBotTokenEnv("SLACK_BOT_TOKEN"));
    await act(async () => props().setImAppTokenEnv("SLACK_APP_TOKEN"));
    configs["g-secrets"] = {
      platform: "slack",
      bot_token_env: "SLACK_BOT_TOKEN",
      app_token_env: "SLACK_APP_TOKEN",
    };
    await act(async () => props().onSaveConfig());
    expect(props().imPlatform).toBe("slack");

    await act(async () => props().onPlatformChange("mattermost"));
    expect(props().imBotTokenEnv).toBe("");
    expect(props().imMattermostUrl).toBe("");
  });

  it("shows saved environment variable names, including WeCom's", async () => {
    await renderWith({
      platform: "wecom",
      wecom_bot_id_env: "WECOM_BOT_ID",
      wecom_secret_env: "WECOM_SECRET",
    });
    expect(props().imWecomBotId).toBe("WECOM_BOT_ID");
    expect(props().imWecomSecret).toBe("WECOM_SECRET");
    expect(props().imSecretSaved("wecom_secret")).toBe(false);
  });

  it("shows refused saves and starts on platforms other than Mattermost", async () => {
    await renderWith({ platform: "telegram", bot_token_env: "TELEGRAM_BOT_TOKEN" });
    vi.mocked(api.setIMConfig).mockResolvedValueOnce({
      ok: false,
      error: { code: "forbidden", message: "Ask an administrator" },
    });
    await act(async () => props().onSaveConfig());
    expect(props().imConfigError).toBe("Ask an administrator");

    vi.mocked(api.setIMConfig).mockRejectedValueOnce(new Error("offline"));
    await act(async () => props().onStartBridge());
    expect(props().imConfigError).toBe("imBridge.configFailed");
  });
});
