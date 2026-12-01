import { beforeEach, describe, expect, it, vi } from "vite-plus/test";

import * as api from "../../../services/api";
import {
  canStartIMBridge,
  imSecretDestination,
  isIMSecretSaved,
  isValidMattermostUrl,
  saveAndStartIMBridge,
  type IMConfigSaveRequest,
} from "./imBridgeConfig";

vi.mock("../../../services/api", () => ({ setIMConfig: vi.fn(), startIMBridge: vi.fn() }));

describe("canStartIMBridge", () => {
  it("requires Weixin login before starting", () => {
    expect(canStartIMBridge("weixin", false)).toBe(false);
    expect(canStartIMBridge("weixin", true)).toBe(true);
  });

  it("does not apply the Weixin login gate to other platforms", () => {
    expect(canStartIMBridge("dingtalk", false)).toBe(true);
    expect(canStartIMBridge("telegram", false)).toBe(true);
    expect(canStartIMBridge("mattermost", false)).toBe(true);
  });
});

describe("Mattermost site URL validation", () => {
  it.each([
    "https://mm.example.test",
    " https://mm.example.test/sub/ ",
    "http://127.0.0.1:8065",
    "https://[::1]:8065/sub",
    "HTTPS://mm.example.test",
  ])("accepts site URLs supported by the backend: %s", (url) => {
    expect(isValidMattermostUrl(url)).toBe(true);
  });

  it.each([
    "",
    "  ",
    "not-a-url",
    "/chat",
    "ftp://mm.example.test",
    "https://",
    "https://user:password@mm.example.test",
    "https://user@mm.example.test",
    "https://mm.example.test?key=value",
    "https://mm.example.test?",
    "https://mm.example.test#section",
    "https://mm.example.test#",
    "https://mm.example.test/api/v4",
    "https://mm.example.test/sub/api/v4///",
  ])("rejects URLs rejected by the backend: %s", (url) => {
    expect(isValidMattermostUrl(url)).toBe(false);
  });
});

describe("Mattermost configuration draft", () => {
  const draft: IMConfigSaveRequest = {
    groupId: "g_test",
    platform: "mattermost",
    botTokenEnv: "MATTERMOST_BOT_TOKEN",
    appTokenEnv: "",
    mattermostUrl: "https://mm.example.test/chat",
    feishuDomain: "",
    feishuAppId: "",
    feishuAppSecret: "",
    dingtalkAppKey: "",
    dingtalkAppSecret: "",
    dingtalkRobotCode: "",
    wecomBotId: "",
    wecomSecret: "",
    weixinAccountId: "",
  };

  beforeEach(() => vi.resetAllMocks());

  it("saves the site and token before starting the worker", async () => {
    vi.mocked(api.setIMConfig).mockResolvedValue({ ok: true, result: {} });
    vi.mocked(api.startIMBridge).mockResolvedValue({ ok: true, result: {} });
    await saveAndStartIMBridge(draft);

    expect(api.setIMConfig).toHaveBeenCalledWith(
      "g_test",
      "mattermost",
      "MATTERMOST_BOT_TOKEN",
      "",
      expect.objectContaining({ mattermost_url: draft.mattermostUrl }),
    );
    expect(api.startIMBridge).toHaveBeenCalledWith("g_test");
    expect(vi.mocked(api.setIMConfig).mock.invocationCallOrder[0]).toBeLessThan(
      vi.mocked(api.startIMBridge).mock.invocationCallOrder[0],
    );
  });

  it("does not start when configuration validation fails", async () => {
    const failure = { ok: false as const, error: { code: "invalid", message: "invalid site" } };
    vi.mocked(api.setIMConfig).mockResolvedValue(failure);
    expect(await saveAndStartIMBridge(draft)).toEqual(failure);
    expect(api.startIMBridge).not.toHaveBeenCalled();
  });
});

describe("saved IM credentials", () => {
  const saved = {
    platform: "mattermost" as const,
    destination: imSecretDestination("mattermost", "https://mm.example.test/team", ""),
    slots: ["bot_token"],
  };
  const draft = (mattermostUrl: string, platform: "mattermost" | "slack" = "mattermost") => ({
    platform,
    mattermostUrl,
    feishuDomain: "",
  });

  it("treats the same Mattermost site in another spelling as the same destination", () => {
    expect(isIMSecretSaved(saved, draft(" https://MM.example.test/team/ "), "bot_token")).toBe(
      true,
    );
  });

  it("asks again after the site, its subpath or the platform changes", () => {
    expect(isIMSecretSaved(saved, draft("https://mm.example.test/other"), "bot_token")).toBe(false);
    expect(isIMSecretSaved(saved, draft("https://other.example.test/team"), "bot_token")).toBe(
      false,
    );
    expect(
      isIMSecretSaved(saved, draft("https://mm.example.test/team", "slack"), "bot_token"),
    ).toBe(false);
    expect(isIMSecretSaved(saved, draft("https://mm.example.test/team"), "app_token")).toBe(false);
    expect(isIMSecretSaved(null, draft("https://mm.example.test/team"), "bot_token")).toBe(false);
  });

  it("compares the effective Feishu domain and ignores hosts on fixed-host platforms", () => {
    expect(imSecretDestination("feishu", "", "")).toBe("https://open.feishu.cn");
    expect(imSecretDestination("feishu", "", "https://open.larkoffice.com")).toBe(
      "https://open.larkoffice.com",
    );
    expect(imSecretDestination("telegram", "https://ignored.example.test", "ignored")).toBe("");
  });
});
