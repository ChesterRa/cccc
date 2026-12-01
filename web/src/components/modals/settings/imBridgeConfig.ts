import type { IMPlatform } from "../../../types";
import type { ApiResponse } from "../../../services/api";
import * as api from "../../../services/api";

export type IMConfigDraft = {
  botTokenEnv: string;
  appTokenEnv: string;
  mattermostUrl: string;
  feishuDomain: string;
  feishuAppId: string;
  feishuAppSecret: string;
  dingtalkAppKey: string;
  dingtalkAppSecret: string;
  dingtalkRobotCode: string;
  wecomBotId: string;
  wecomSecret: string;
  weixinAccountId: string;
};

export type IMConfigSaveRequest = IMConfigDraft & { groupId: string; platform: IMPlatform };

export function isValidMattermostUrl(value: string): boolean {
  // Server-side im_state::normalize_mattermost_url is authoritative; local validation only provides immediate feedback.
  try {
    const url = new URL(value.trim());
    return (
      (url.protocol === "http:" || url.protocol === "https:") &&
      !!url.hostname &&
      !url.username &&
      !url.password &&
      !url.href.includes("?") &&
      !url.href.includes("#") &&
      !url.pathname.replace(/\/+$/, "").endsWith("/api/v4")
    );
  } catch {
    return false;
  }
}

/** Credential fields the server keeps when they are left empty. */
export type IMSecretSlot =
  | "bot_token"
  | "app_token"
  | "feishu_app_secret"
  | "dingtalk_app_secret"
  | "wecom_secret";

/** Literal credentials the server reported as saved, and where the bridge sends them. */
export type IMSavedSecrets = {
  platform: IMPlatform;
  destination: string;
  slots: readonly string[];
};

const FEISHU_DEFAULT_DOMAIN = "https://open.feishu.cn";

/** The Mattermost site or Feishu domain that receives the credentials; other platforms use fixed hosts. */
export function imSecretDestination(
  platform: IMPlatform,
  mattermostUrl: string,
  feishuDomain: string,
): string {
  if (platform === "mattermost") {
    // Mirrors im_state::normalize_mattermost_url; the server decides whether a saved token is kept.
    try {
      return new URL(mattermostUrl.trim()).href.replace(/\/+$/, "");
    } catch {
      return mattermostUrl.trim();
    }
  }
  if (platform === "feishu") return feishuDomain.trim() || FEISHU_DEFAULT_DOMAIN;
  return "";
}

/** A saved credential may stay empty only while the platform and destination are unchanged. */
export function isIMSecretSaved(
  saved: IMSavedSecrets | null,
  draft: { platform: IMPlatform; mattermostUrl: string; feishuDomain: string },
  slot: IMSecretSlot,
): boolean {
  return (
    !!saved &&
    saved.platform === draft.platform &&
    saved.slots.includes(slot) &&
    saved.destination ===
      imSecretDestination(draft.platform, draft.mattermostUrl, draft.feishuDomain)
  );
}

export function canStartIMBridge(platform: IMPlatform, weixinLoggedIn: boolean): boolean {
  return platform !== "weixin" || weixinLoggedIn;
}

function toIMConfigExtra(config: IMConfigDraft) {
  return {
    mattermost_url: config.mattermostUrl,
    feishu_domain: config.feishuDomain,
    feishu_app_id: config.feishuAppId,
    feishu_app_secret: config.feishuAppSecret,
    dingtalk_app_key: config.dingtalkAppKey,
    dingtalk_app_secret: config.dingtalkAppSecret,
    dingtalk_robot_code: config.dingtalkRobotCode,
    wecom_bot_id: config.wecomBotId,
    wecom_secret: config.wecomSecret,
    weixin_account_id: config.weixinAccountId,
  };
}

export function saveIMConfigDraft(config: IMConfigSaveRequest) {
  return api.setIMConfig(
    config.groupId,
    config.platform,
    config.botTokenEnv,
    config.appTokenEnv,
    toIMConfigExtra(config),
  );
}

export async function saveAndStartIMBridge(
  config: IMConfigSaveRequest,
): Promise<ApiResponse<unknown>> {
  const saveResp = await saveIMConfigDraft(config);
  if (!saveResp.ok) return saveResp;
  return api.startIMBridge(config.groupId);
}
