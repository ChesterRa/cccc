// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import { IMBridgeTab } from "./IMBridgeTab";
import * as api from "../../../services/api";

vi.mock("react-i18next", () => {
  const t = (key: string, fallback?: string | { defaultValue?: string }) =>
    typeof fallback === "string" ? fallback : fallback?.defaultValue || key;
  return {
    Trans: ({ children }: { children?: unknown }) => children,
    useTranslation: () => ({ t }),
  };
});

vi.mock("../../../services/api", async (importOriginal) => {
  const original = await importOriginal<typeof import("../../../services/api")>();
  return {
    ...original,
    fetchIMAuthorized: vi.fn(),
    fetchIMPending: vi.fn(),
    revokeIMChat: vi.fn(),
    setIMVerbose: vi.fn(),
    setIMPaused: vi.fn(),
    setIMChatManagement: vi.fn(),
  };
});

const chats: api.IMAuthorizedChat[] = [
  { platform: "dingtalk", chat_id: "same-chat", thread_id: 0, verbose: false, authorized_at: 1 },
  { platform: "weixin", chat_id: "same-chat", thread_id: 1, verbose: false, authorized_at: 1 },
];

describe("IMBridgeTab revoke loading identity", () => {
  let container: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

  beforeEach(async () => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    vi.mocked(api.fetchIMAuthorized).mockResolvedValue({ ok: true, result: { authorized: chats } });
    vi.mocked(api.fetchIMPending).mockResolvedValue({ ok: true, result: { pending: [] } });
    container = document.createElement("div");
    document.body.append(container);
    root = createRoot(container);
    await act(async () => {
      root.render(<IMBridgeTab {...props()} />);
    });
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    container.remove();
    vi.clearAllMocks();
  });

  it("disables only the matching chat thread and clears after success", async () => {
    let resolve!: (value: Awaited<ReturnType<typeof api.revokeIMChat>>) => void;
    vi.mocked(api.revokeIMChat).mockReturnValue(new Promise((done) => (resolve = done)));
    const buttons = revokeButtons();

    await act(async () => buttons[0].click());
    expect(api.revokeIMChat).toHaveBeenCalledWith("group-a", "same-chat", 0);
    expect(buttons[0].disabled).toBe(true);
    expect(buttons[1].disabled).toBe(false);

    await act(async () => resolve({ ok: true, result: { revoked: true } }));
    expect(revokeButtons()[0].disabled).toBe(false);
  });

  it("clears the matching loading state after failure", async () => {
    let reject!: (error: Error) => void;
    vi.mocked(api.revokeIMChat).mockReturnValue(new Promise((_, fail) => (reject = fail)));
    const buttons = revokeButtons();

    await act(async () => buttons[1].click());
    expect(buttons[0].disabled).toBe(false);
    expect(buttons[1].disabled).toBe(true);

    await act(async () => reject(new Error("network")));
    expect(revokeButtons()[1].disabled).toBe(false);
  });

  it("offers each chat's relay setting as a labelled choice and saves only a change", async () => {
    vi.mocked(api.setIMVerbose).mockResolvedValue({
      ok: true,
      result: { chat_id: "same-chat", thread_id: 0, verbose: true },
    });
    const relay = () =>
      container.querySelectorAll<HTMLButtonElement>(
        'button[role="combobox"][aria-label="Messages forwarded to this chat"]',
      )[0];
    const option = (label: string) =>
      [...document.querySelectorAll<HTMLElement>('[role="option"]')].find((node) =>
        node.textContent?.includes(label),
      )!;
    expect(relay().textContent).toContain("User only");

    await act(async () => relay().click());
    expect(option("All messages").textContent).toContain("Includes messages between agents");
    await act(async () => option("User only").click());
    expect(api.setIMVerbose).not.toHaveBeenCalled();

    await act(async () => relay().click());
    await act(async () => option("All messages").click());
    expect(api.setIMVerbose).toHaveBeenCalledWith("group-a", "same-chat", true, 0);
    expect(relay().textContent).toContain("All messages");
  });

  it("lets the owner turn off settings commands in chats for the whole bridge", async () => {
    vi.mocked(api.setIMChatManagement).mockResolvedValue({
      ok: true,
      result: { allow_chat_management: false },
    });
    const toggle = () =>
      container.querySelector<HTMLInputElement>(
        'input[role="switch"][aria-labelledby="im-chat-management-label"]',
      )!;
    expect(toggle().checked).toBe(true);
    expect(container.textContent).toContain("Allow bridge settings commands in chats");

    await act(async () => toggle().click());
    expect(api.setIMChatManagement).toHaveBeenCalledWith("group-a", false);
    expect(toggle().checked).toBe(false);
  });

  it("keeps the settings-commands switch focused while its change saves", async () => {
    let resolve!: (value: Awaited<ReturnType<typeof api.setIMChatManagement>>) => void;
    vi.mocked(api.setIMChatManagement).mockReturnValue(new Promise((done) => (resolve = done)));
    const toggle = () =>
      container.querySelector<HTMLInputElement>(
        'input[role="switch"][aria-labelledby="im-chat-management-label"]',
      )!;
    toggle().focus();
    await act(async () => toggle().click());
    expect(toggle().disabled).toBe(false);
    expect(toggle().getAttribute("aria-disabled")).toBe("true");
    expect(document.activeElement).toBe(toggle());

    await act(async () => toggle().click());
    expect(api.setIMChatManagement).toHaveBeenCalledOnce();

    await act(async () => resolve({ ok: true, result: { allow_chat_management: false } }));
    expect(toggle().getAttribute("aria-disabled")).toBeNull();
    expect(toggle().checked).toBe(false);
    expect(document.activeElement).toBe(toggle());
  });

  it("keeps a pause button focused while a pause saves and ignores repeats", async () => {
    let resolve!: (value: Awaited<ReturnType<typeof api.setIMPaused>>) => void;
    vi.mocked(api.setIMPaused).mockReturnValue(new Promise((done) => (resolve = done)));
    const pauseButtons = () =>
      [...container.querySelectorAll("button")].filter((button) =>
        ["Pause", "Resume", "..."].includes(button.textContent ?? ""),
      );
    const first = pauseButtons()[0];
    first.focus();
    await act(async () => first.click());
    expect(first.disabled).toBe(false);
    expect(first.getAttribute("aria-disabled")).toBe("true");
    expect(document.activeElement).toBe(first);

    await act(async () => pauseButtons()[1].click());
    expect(api.setIMPaused).toHaveBeenCalledOnce();

    await act(async () =>
      resolve({ ok: true, result: { chat_id: "same-chat", thread_id: 0, paused: true } }),
    );
    expect(first.getAttribute("aria-disabled")).toBeNull();
    expect(first.textContent).toBe("Resume");
    expect(document.activeElement).toBe(first);
  });

  it("keeps a saved token out of the form and counts it as filled", async () => {
    const saveButton = () =>
      [...container.querySelectorAll("button")].find(
        (button) => button.textContent === "imBridge.saveConfig",
      )!;
    const saved = '[placeholder="assistants.externalAsr.keepSecret"]';
    const discord = {
      ...props(),
      imPlatform: "discord" as const,
      imSecretSaved: (slot: string) => slot === "bot_token",
    };
    await act(async () => root.render(<IMBridgeTab {...discord} />));
    expect(container.querySelector<HTMLInputElement>(saved)?.value).toBe("");
    expect(saveButton().disabled).toBe(false);

    await act(async () => root.render(<IMBridgeTab {...discord} imSecretSaved={() => false} />));
    expect(container.querySelector(saved)).toBeNull();
    expect(saveButton().disabled).toBe(true);

    const feishu = {
      ...props(),
      imPlatform: "feishu" as const,
      imFeishuAppId: "cli_fixture",
      imSecretSaved: (slot: string) => slot === "feishu_app_secret",
    };
    await act(async () => root.render(<IMBridgeTab {...feishu} />));
    expect(container.querySelector<HTMLInputElement>(saved)?.type).toBe("password");
    expect(saveButton().disabled).toBe(false);
  });

  it("pauses and resumes one chat from its row", async () => {
    vi.mocked(api.setIMPaused).mockResolvedValue({
      ok: true,
      result: { chat_id: "same-chat", thread_id: 0, paused: true },
    });
    const pauseButtons = () =>
      [...container.querySelectorAll<HTMLButtonElement>("button")].filter((button) =>
        ["Pause", "Resume"].includes(button.textContent ?? ""),
      );
    expect(pauseButtons().map((button) => button.textContent)).toEqual(["Pause", "Pause"]);

    await act(async () => pauseButtons()[0].click());
    expect(api.setIMPaused).toHaveBeenCalledWith("group-a", "same-chat", true, 0);
    expect(pauseButtons().map((button) => button.textContent)).toEqual(["Resume", "Pause"]);

    vi.mocked(api.setIMPaused).mockResolvedValue({
      ok: true,
      result: { chat_id: "same-chat", thread_id: 0, paused: false },
    });
    await act(async () => pauseButtons()[0].click());
    expect(api.setIMPaused).toHaveBeenLastCalledWith("group-a", "same-chat", false, 0);
    expect(pauseButtons().map((button) => button.textContent)).toEqual(["Pause", "Pause"]);
  });

  it("keeps the Weixin QR-login flow free of pairing controls", async () => {
    vi.clearAllMocks();
    const weixinProps = props();
    weixinProps.imPlatform = "weixin";
    weixinProps.imStatus = { ...weixinProps.imStatus!, platform: "weixin", subscribers: 1 };
    weixinProps.weixinLoginStatus = {
      status: "logged_in",
      logged_in: true,
      auto_subscribed: true,
      running: false,
    };
    vi.mocked(api.fetchIMAuthorized).mockResolvedValue({
      ok: true,
      result: {
        authorized: [
          {
            platform: "weixin",
            chat_id: "wx-user",
            thread_id: 0,
            verbose: false,
            authorized_at: 1,
            authorization_source: "weixin_login",
          },
        ],
      },
    });

    await act(async () => {
      root.render(<IMBridgeTab {...weixinProps} />);
    });

    expect(api.fetchIMPending).not.toHaveBeenCalled();
    expect(container.textContent).not.toContain("/subscribe");
    expect(container.textContent).not.toContain("Request Key");
    expect(container.textContent).not.toContain("Pending Requests");
    expect(container.textContent).not.toContain("Revoke");
  });

  it("requires a Mattermost site and token using the existing configuration controls", async () => {
    const mattermostProps = props();
    mattermostProps.imPlatform = "mattermost";
    mattermostProps.imBotTokenEnv = "MATTERMOST_BOT_TOKEN";
    mattermostProps.onSaveConfig = vi.fn();
    await act(async () => root.render(<IMBridgeTab {...mattermostProps} />));
    const saveButton = () =>
      [...container.querySelectorAll("button")].find(
        (button) => button.textContent === "imBridge.saveConfig",
      )!;
    expect(saveButton().disabled).toBe(true);
    expect(container.querySelector('input[type="url"]')?.id).toBe("im-mattermost-url");
    expect(container.textContent).toContain("imBridge.mattermostUsageHint");

    mattermostProps.imMattermostUrl = "https://mm.example.test/chat";
    await act(async () => root.render(<IMBridgeTab {...mattermostProps} />));
    expect(saveButton().disabled).toBe(false);
    await act(async () => saveButton().click());
    expect(mattermostProps.onSaveConfig).toHaveBeenCalledOnce();

    mattermostProps.imBotTokenEnv = "";
    await act(async () => root.render(<IMBridgeTab {...mattermostProps} />));
    expect(saveButton().disabled).toBe(true);
  });

  function revokeButtons(): HTMLButtonElement[] {
    return [...container.querySelectorAll("button")].filter(
      (button) => button.textContent === "Revoke" || button.textContent === "...",
    ) as HTMLButtonElement[];
  }

  it("blocks invalid Mattermost save and start, then recovers after correction", async () => {
    const draft = { ...props(), imPlatform: "mattermost" as const, imBotTokenEnv: "MM_TEST_TOKEN" };
    draft.imStatus = { ...draft.imStatus!, running: false };
    const button = (key: string) =>
      [...container.querySelectorAll("button")].find((item) => item.textContent === key)!;
    for (const url of [
      "not-a-url",
      "ftp://example.test",
      "https://example.test/api/v4",
      "https://example.test?",
    ]) {
      draft.imMattermostUrl = url;
      await act(async () => root.render(<IMBridgeTab {...draft} />));
      expect(button("imBridge.saveConfig").disabled).toBe(true);
      expect(button("imBridge.startBridge").disabled).toBe(true);
      expect(container.querySelector("#im-mattermost-url")?.getAttribute("aria-invalid")).toBe(
        "true",
      );
      expect(container.querySelector('[role="alert"]')?.textContent).toBe(
        "imBridge.mattermostUrlInvalid",
      );
    }
    draft.imMattermostUrl = "https://example.test/sub/";
    await act(async () => root.render(<IMBridgeTab {...draft} />));
    expect(button("imBridge.saveConfig").disabled).toBe(false);
    expect(button("imBridge.startBridge").disabled).toBe(false);
    expect(container.querySelector("#im-mattermost-url-error")).toBeNull();
    expect(container.textContent).toContain("imBridge.mattermostBotIsolationHint");
  });

  it.each([
    "telegram",
    "slack",
    "discord",
    "mattermost",
    "feishu",
    "dingtalk",
    "wecom",
    "weixin",
  ] as const)(
    "displays configuration errors on %s and clears resolved errors",
    async (imPlatform) => {
      const draft = { ...props(), imPlatform, imConfigError: "Test save failure" };
      await act(async () => root.render(<IMBridgeTab {...draft} />));
      expect(container.querySelector('[role="alert"]')?.textContent).toBe("Test save failure");
      await act(async () => root.render(<IMBridgeTab {...draft} imConfigError="" />));
      expect(container.querySelector('[role="alert"]')).toBeNull();
      expect(container.textContent).not.toContain("Test save failure");
    },
  );
});

function props(): ComponentProps<typeof IMBridgeTab> {
  const noop = () => undefined;
  return {
    isDark: false,
    groupId: "group-a",
    imStatus: {
      group_id: "group-a",
      enabled: true,
      configured: true,
      running: true,
      platform: "dingtalk",
      subscribers: 2,
    },
    imPlatform: "dingtalk",
    onPlatformChange: noop,
    imBotTokenEnv: "",
    setImBotTokenEnv: noop,
    imAppTokenEnv: "",
    setImAppTokenEnv: noop,
    imMattermostUrl: "",
    setImMattermostUrl: noop,
    imFeishuDomain: "",
    setImFeishuDomain: noop,
    imFeishuAppId: "",
    setImFeishuAppId: noop,
    imFeishuAppSecret: "",
    setImFeishuAppSecret: noop,
    imDingtalkAppKey: "key",
    setImDingtalkAppKey: noop,
    imDingtalkAppSecret: "secret",
    setImDingtalkAppSecret: noop,
    imDingtalkRobotCode: "",
    setImDingtalkRobotCode: noop,
    imWecomBotId: "",
    setImWecomBotId: noop,
    imWecomSecret: "",
    setImWecomSecret: noop,
    imWeixinAccountId: "",
    setImWeixinAccountId: noop,
    imSecretSaved: () => false,
    weixinLoginStatus: null,
    onStartWeixinLogin: noop,
    onVerifyWeixin: noop,
    onLogoutWeixin: noop,
    imBusy: false,
    onSaveConfig: noop,
    onRemoveConfig: noop,
    onStartBridge: noop,
    onStopBridge: noop,
  };
}
