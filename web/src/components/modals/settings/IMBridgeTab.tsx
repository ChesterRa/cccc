// IMBridgeTab configures IM bridge settings.
import { useState, useEffect, useCallback } from "react";
import { useTranslation, Trans } from "react-i18next";
import QRCode from "qrcode";
import { IMStatus, IMPlatform, WeixinLoginStatus } from "../../../types";
import * as api from "../../../services/api";
import { cn } from "../../../lib/utils";
import { SelectCombobox } from "../../SelectCombobox";
import { SettingsCard, SettingsNotice, SettingsSwitch } from "./SettingsKit";
import {
  dangerButtonClass,
  inputClass,
  labelClass,
  primaryButtonClass,
  secondaryButtonClass,
  settingsWorkspaceBodyClass,
  settingsWorkspaceActionBarClass,
  settingsWorkspaceHeaderClass,
  settingsWorkspacePanelClass,
  settingsWorkspaceSectionClass,
  settingsWorkspaceShellClass,
  settingsWorkspaceSoftPanelClass,
} from "./types";
import { copyTextToClipboard } from "../../../utils/copy";
import { canStartIMBridge, type IMSecretSlot, isValidMattermostUrl } from "./imBridgeConfig";
import { imRevokeKey, revokeIMChatAuthorization } from "./imBridgeRevoke";

const IM_PENDING_AUTO_REFRESH_MS = 12000;

interface IMBridgeTabProps {
  isDark: boolean;
  groupId?: string; // Reserved for future use.
  imStatus: IMStatus | null;
  imPlatform: IMPlatform;
  onPlatformChange: (v: IMPlatform) => void;
  imBotTokenEnv: string;
  setImBotTokenEnv: (v: string) => void;
  imAppTokenEnv: string;
  setImAppTokenEnv: (v: string) => void;
  imMattermostUrl: string;
  setImMattermostUrl: (v: string) => void;
  // Feishu fields
  imFeishuDomain: string;
  setImFeishuDomain: (v: string) => void;
  imFeishuAppId: string;
  setImFeishuAppId: (v: string) => void;
  imFeishuAppSecret: string;
  setImFeishuAppSecret: (v: string) => void;
  // DingTalk fields
  imDingtalkAppKey: string;
  setImDingtalkAppKey: (v: string) => void;
  imDingtalkAppSecret: string;
  setImDingtalkAppSecret: (v: string) => void;
  imDingtalkRobotCode: string;
  setImDingtalkRobotCode: (v: string) => void;
  // WeCom fields
  imWecomBotId: string;
  setImWecomBotId: (v: string) => void;
  imWecomSecret: string;
  setImWecomSecret: (v: string) => void;
  // Weixin fields
  imWeixinAccountId: string;
  setImWeixinAccountId: (v: string) => void;
  /** Whether the server keeps this credential if the field stays empty. */
  imSecretSaved: (slot: IMSecretSlot) => boolean;
  weixinLoginStatus: WeixinLoginStatus | null;
  onStartWeixinLogin: () => void;
  onVerifyWeixin: (verifyCode: string) => void;
  onLogoutWeixin: () => void;
  // Actions
  imBusy: boolean;
  imConfigError?: string;
  onSaveConfig: () => void;
  onRemoveConfig: () => void;
  onStartBridge: () => void;
  onStopBridge: () => void;
}

function WeixinQrCode({
  value,
  loadingLabel,
  errorLabel,
}: {
  value: string;
  loadingLabel: string;
  errorLabel: string;
}) {
  const [dataUrl, setDataUrl] = useState("");
  const [error, setError] = useState("");

  useEffect(() => {
    let cancelled = false;
    const content = String(value || "").trim();
    if (!content) return;

    void QRCode.toDataURL(content, {
      errorCorrectionLevel: "M",
      margin: 2,
      width: 320,
      color: { dark: "#334155", light: "#ffffff" },
    })
      .then((nextUrl) => {
        if (cancelled) return;
        setDataUrl(nextUrl);
        setError("");
      })
      .catch((nextError: unknown) => {
        if (cancelled) return;
        setDataUrl("");
        setError(nextError instanceof Error ? nextError.message : String(nextError));
      });

    return () => {
      cancelled = true;
    };
  }, [value]);

  if (error) {
    return (
      <SettingsNotice tone="error" role={null} className="mt-3 break-words">
        {errorLabel}: {error}
      </SettingsNotice>
    );
  }

  if (!dataUrl) {
    return (
      <div className="mt-3 flex h-56 w-56 items-center justify-center rounded-lg border border-black/10 bg-white p-2 text-xs text-[var(--color-text-muted)]">
        {loadingLabel}
      </div>
    );
  }

  return (
    <img
      src={dataUrl}
      alt="Weixin QR Code"
      className="h-56 w-56 rounded-lg border border-black/10 bg-white p-2"
    />
  );
}

export function IMBridgeTab({
  isDark: _isDark,
  groupId,
  imStatus,
  imPlatform,
  onPlatformChange,
  imBotTokenEnv,
  setImBotTokenEnv,
  imAppTokenEnv,
  setImAppTokenEnv,
  imMattermostUrl,
  setImMattermostUrl,
  imFeishuDomain,
  setImFeishuDomain,
  imFeishuAppId,
  setImFeishuAppId,
  imFeishuAppSecret,
  setImFeishuAppSecret,
  imDingtalkAppKey,
  setImDingtalkAppKey,
  imDingtalkAppSecret,
  setImDingtalkAppSecret,
  imDingtalkRobotCode,
  setImDingtalkRobotCode,
  imWecomBotId,
  setImWecomBotId,
  imWecomSecret,
  setImWecomSecret,
  imWeixinAccountId,
  setImWeixinAccountId,
  imSecretSaved,
  weixinLoginStatus,
  onStartWeixinLogin,
  onVerifyWeixin,
  onLogoutWeixin,
  imBusy,
  imConfigError,
  onSaveConfig,
  onRemoveConfig,
  onStartBridge,
  onStopBridge,
}: IMBridgeTabProps) {
  const { t } = useTranslation("settings");
  const [weixinQrCopyState, setWeixinQrCopyState] = useState<"idle" | "done" | "failed">("idle");
  const [weixinVerifyCode, setWeixinVerifyCode] = useState("");
  const sectionTitleClass = "text-sm font-semibold text-[var(--color-text-primary)]";
  const compactSecondaryButtonClass = secondaryButtonClass("sm");
  const compactDangerButtonClass = dangerButtonClass("sm");
  const weixinStatus = String(weixinLoginStatus?.status || "")
    .trim()
    .toLowerCase();
  const weixinErrorText = String(weixinLoginStatus?.error || "").trim();
  const weixinLoggedIn = !!weixinLoginStatus?.logged_in;
  const weixinHasQr = !!String(weixinLoginStatus?.qrcode_url || "").trim();
  const weixinHasCustomAdvanced = !!String(imWeixinAccountId || "").trim();
  const bridgeCanStart = canStartIMBridge(imPlatform, weixinLoggedIn);
  const usesAutomaticAuthorization = imPlatform === "weixin";
  const getBotTokenLabel = () => {
    switch (imPlatform) {
      case "telegram":
        return t("imBridge.botTokenTelegram");
      case "slack":
        return t("imBridge.botTokenSlack");
      case "discord":
        return t("imBridge.botTokenDiscord");
      default:
        return t("imBridge.botToken");
    }
  };

  const getBotTokenPlaceholder = () => {
    switch (imPlatform) {
      case "telegram":
        return "TELEGRAM_BOT_TOKEN (or 123456:ABC...)";
      case "slack":
        return "SLACK_BOT_TOKEN (or xoxb-...)";
      case "discord":
        return "DISCORD_BOT_TOKEN (or <token>)";
      case "mattermost":
        return "MATTERMOST_BOT_TOKEN (or <token>)";
      default:
        return "";
    }
  };

  // A saved credential counts as filled: the server keeps it while the field stays empty.
  const hasSecret = (value: string, slot: IMSecretSlot) => !!value || imSecretSaved(slot);
  // An empty field with a saved credential says so instead of showing an example value.
  const secretPlaceholder = (value: string, slot: IMSecretSlot, example: string) =>
    !value && imSecretSaved(slot) ? t("assistants.externalAsr.keepSecret") : example;

  const canSaveIM = () => {
    if (imPlatform === "feishu") {
      return !!imFeishuAppId && hasSecret(imFeishuAppSecret, "feishu_app_secret");
    }
    if (imPlatform === "dingtalk") {
      return !!imDingtalkAppKey && hasSecret(imDingtalkAppSecret, "dingtalk_app_secret");
    }
    if (imPlatform === "wecom") {
      return !!imWecomBotId && hasSecret(imWecomSecret, "wecom_secret");
    }
    if (imPlatform === "weixin") {
      return true;
    }
    if (!hasSecret(imBotTokenEnv, "bot_token")) return false;
    if (imPlatform === "mattermost" && !isValidMattermostUrl(imMattermostUrl)) return false;
    if (imPlatform === "slack" && !hasSecret(imAppTokenEnv, "app_token")) return false;
    return true;
  };

  const needsBotToken =
    imPlatform === "telegram" ||
    imPlatform === "slack" ||
    imPlatform === "discord" ||
    imPlatform === "mattermost";

  const mattermostUrlInvalid =
    imPlatform === "mattermost" &&
    !!imMattermostUrl.trim() &&
    !isValidMattermostUrl(imMattermostUrl);

  // Authorized chats state
  const [authChats, setAuthChats] = useState<api.IMAuthorizedChat[]>([]);
  const [authLoading, setAuthLoading] = useState(false);
  const [authError, setAuthError] = useState("");
  const [authInfo, setAuthInfo] = useState("");
  const [revoking, setRevoking] = useState<string | null>(null);
  const [pausing, setPausing] = useState<string | null>(null);
  // The saved answer until the next status read reports it; null follows the status.
  const [chatManagementOverride, setChatManagementOverride] = useState<boolean | null>(null);
  const [chatManagementSaving, setChatManagementSaving] = useState(false);
  const [pendingRequests, setPendingRequests] = useState<api.IMPendingRequest[]>([]);
  const [pendingLoading, setPendingLoading] = useState(false);
  const [pendingError, setPendingError] = useState("");
  const [pendingActionKey, setPendingActionKey] = useState<string | null>(null);
  const [showBindInput, setShowBindInput] = useState(false);
  const [bindKey, setBindKey] = useState("");
  const [binding, setBinding] = useState(false);
  const weixinAuthorizedChatCount = authChats.filter(
    (chat) =>
      String(chat.platform || "")
        .trim()
        .toLowerCase() === "weixin",
  ).length;

  const loadAuthorizedChats = useCallback(async () => {
    if (!groupId) return;
    setAuthLoading(true);
    setAuthError("");
    try {
      const resp = await api.fetchIMAuthorized(groupId);
      if (resp.ok) {
        setAuthChats(resp.result?.authorized ?? []);
      } else {
        setAuthError(resp.error?.message || t("imBridge.loadAuthorizedFailed"));
      }
    } catch {
      setAuthError(t("imBridge.loadAuthorizedFailed"));
    } finally {
      setAuthLoading(false);
    }
  }, [groupId, t]);

  const loadPendingRequests = useCallback(
    async (opts?: { silent?: boolean }) => {
      if (!groupId) return;
      const silent = !!opts?.silent;
      if (!silent) {
        setPendingLoading(true);
        setPendingError("");
      }
      try {
        const resp = await api.fetchIMPending(groupId);
        if (resp.ok) {
          setPendingRequests(resp.result?.pending ?? []);
        } else {
          if (!silent) {
            setPendingError(resp.error?.message || t("imBridge.loadPendingFailed"));
          }
        }
      } catch {
        if (!silent) {
          setPendingError(t("imBridge.loadPendingFailed"));
        }
      } finally {
        if (!silent) {
          setPendingLoading(false);
        }
      }
    },
    [groupId, t],
  );

  const onCopyWeixinQrLink = useCallback(async () => {
    const link = String(weixinLoginStatus?.qrcode_url || "").trim();
    if (!link) {
      setWeixinQrCopyState("failed");
      return;
    }
    const ok = await copyTextToClipboard(link);
    if (ok) {
      setWeixinQrCopyState("done");
    } else {
      setWeixinQrCopyState("failed");
    }
  }, [weixinLoginStatus?.qrcode_url]);

  useEffect(() => {
    if (weixinQrCopyState === "idle") return;
    const timer = window.setTimeout(() => setWeixinQrCopyState("idle"), 1800);
    return () => window.clearTimeout(timer);
  }, [weixinQrCopyState]);

  const getWeixinStatusLabel = () => {
    if (weixinLoggedIn) return t("imBridge.weixinStatusLoggedIn");
    if (weixinStatus === "waiting_scan") return t("imBridge.weixinStatusWaitingScan");
    if (weixinStatus === "scanned") return t("imBridge.weixinStatusScanned");
    if (weixinStatus === "need_verify_code") return t("imBridge.weixinStatusNeedVerifyCode");
    if (weixinStatus === "starting_login") return t("imBridge.weixinStatusStarting");
    if (weixinStatus === "error") return t("imBridge.weixinStatusError");
    return t("imBridge.weixinNotLoggedIn");
  };

  const getWeixinHint = () => {
    if (weixinStatus === "need_verify_code") return t("imBridge.weixinHintNeedVerifyCode");
    if (weixinStatus === "scanned") return t("imBridge.weixinHintScanned");
    if (weixinHasQr || weixinStatus === "waiting_scan") return t("imBridge.weixinHintWaitingScan");
    if (weixinLoggedIn) return t("imBridge.weixinHintLoggedIn");
    if (weixinStatus === "error") return t("imBridge.weixinHintError");
    return t("imBridge.weixinHintIdle");
  };

  const getWeixinAuthorizationBodyKey = () => {
    if (weixinAuthorizedChatCount > 0) return "imBridge.weixinSubscribeBoundBody";
    if (!imStatus?.configured) return "imBridge.weixinSubscribeNeedsConfigBody";
    if (!imStatus.running) return "imBridge.weixinSubscribeNeedsRunningBody";
    return "imBridge.weixinSubscribeNextBody";
  };

  const loadIMAuthState = useCallback(async () => {
    if (usesAutomaticAuthorization) {
      await loadAuthorizedChats();
      return;
    }
    await Promise.all([loadAuthorizedChats(), loadPendingRequests()]);
  }, [loadAuthorizedChats, loadPendingRequests, usesAutomaticAuthorization]);

  useEffect(() => {
    if (imStatus?.configured) {
      loadIMAuthState();
    }
  }, [imStatus?.configured, loadIMAuthState, weixinLoggedIn]);

  useEffect(() => {
    if (!imStatus?.configured || usesAutomaticAuthorization) return;
    const timer = window.setInterval(() => {
      if (typeof document !== "undefined" && document.visibilityState === "hidden") {
        return;
      }
      void loadPendingRequests({ silent: true });
    }, IM_PENDING_AUTO_REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [imStatus?.configured, loadPendingRequests, usesAutomaticAuthorization]);

  const handleRevoke = async (chatId: string, threadId: number | string) => {
    if (!groupId) return;
    const key = imRevokeKey(chatId, threadId);
    setRevoking(key);
    setAuthError("");
    setAuthInfo("");
    try {
      const error = await revokeIMChatAuthorization({
        request: () => api.revokeIMChat(groupId, chatId, threadId),
        refresh: loadIMAuthState,
        fallbackError: t("imBridge.revokeError", "Failed to revoke chat authorization."),
      });
      if (error) setAuthError(error);
    } finally {
      setRevoking(null);
    }
  };

  const handleApprovePending = async (request: api.IMPendingRequest) => {
    if (!groupId) return;
    setPendingActionKey(`approve:${request.key}`);
    setPendingError("");
    setAuthError("");
    setAuthInfo("");
    try {
      const resp = await api.bindIMChat(groupId, request.key);
      if (resp.ok) {
        setAuthInfo(t("imBridge.pendingApproveSuccess", "Request approved and chat bound."));
      } else {
        const code = resp.error?.code;
        setPendingError(
          code === "invalid_key"
            ? t("imBridge.bindError", "Key does not exist or has expired")
            : resp.error?.message ||
                t("imBridge.pendingApproveError", "Failed to approve request."),
        );
      }
      await loadIMAuthState();
    } catch {
      setPendingError(t("imBridge.pendingApproveError", "Failed to approve request."));
      await loadPendingRequests();
    } finally {
      setPendingActionKey(null);
    }
  };

  const handleRejectPending = async (request: api.IMPendingRequest) => {
    if (!groupId) return;
    setPendingActionKey(`reject:${request.key}`);
    setPendingError("");
    setAuthError("");
    setAuthInfo("");
    try {
      const resp = await api.rejectIMPending(groupId, request.key);
      if (resp.ok) {
        setAuthInfo(t("imBridge.pendingRejectSuccess", "Pending request rejected."));
      } else {
        setPendingError(
          resp.error?.message || t("imBridge.pendingRejectError", "Failed to reject request."),
        );
      }
      await loadPendingRequests();
    } catch {
      setPendingError(t("imBridge.pendingRejectError", "Failed to reject request."));
    } finally {
      setPendingActionKey(null);
    }
  };

  const handleSetVerbose = async (chatId: string, threadId: number | string, verbose: boolean) => {
    if (!groupId) return;
    try {
      const resp = await api.setIMVerbose(groupId, chatId, verbose, threadId);
      if (resp.ok) {
        setAuthChats((prev) =>
          prev.map((c) =>
            c.chat_id === chatId && c.thread_id === threadId ? { ...c, verbose } : c,
          ),
        );
      }
    } catch (error) {
      setAuthError(error instanceof Error ? error.message : "Failed to update verbose mode.");
    }
  };

  const handleSetPaused = async (chatId: string, threadId: number | string, paused: boolean) => {
    if (!groupId) return;
    const key = imRevokeKey(chatId, threadId);
    setPausing(key);
    try {
      const resp = await api.setIMPaused(groupId, chatId, paused, threadId);
      if (resp.ok) {
        const saved = resp.result.paused;
        setAuthChats((prev) =>
          prev.map((c) =>
            c.chat_id === chatId && c.thread_id === threadId ? { ...c, paused: saved } : c,
          ),
        );
      } else {
        setAuthError(
          resp.error?.message || t("imBridge.pauseFailed", "Couldn't pause or resume this chat."),
        );
      }
    } catch (error) {
      setAuthError(
        error instanceof Error
          ? error.message
          : t("imBridge.pauseFailed", "Couldn't pause or resume this chat."),
      );
    } finally {
      setPausing(null);
    }
  };

  // Only a status read for this Group counts; the tab is remounted for each Group.
  const statusAllowsChatManagement =
    imStatus && imStatus.group_id === groupId ? imStatus.allow_chat_management : undefined;
  const allowChatManagement = chatManagementOverride ?? statusAllowsChatManagement ?? true;

  useEffect(() => {
    setChatManagementOverride(null);
  }, [statusAllowsChatManagement]);

  const handleSetChatManagement = async (allowed: boolean) => {
    if (!groupId) return;
    setChatManagementSaving(true);
    try {
      const resp = await api.setIMChatManagement(groupId, allowed);
      if (resp.ok) {
        setChatManagementOverride(resp.result.allow_chat_management);
      } else {
        setAuthError(
          resp.error?.message ||
            t("imBridge.chatManagementSaveFailed", "Couldn't save this setting."),
        );
      }
    } catch (error) {
      setAuthError(
        error instanceof Error
          ? error.message
          : t("imBridge.chatManagementSaveFailed", "Couldn't save this setting."),
      );
    } finally {
      setChatManagementSaving(false);
    }
  };

  const maskKey = (value: string) => {
    const key = String(value || "");
    if (key.length <= 8) return key;
    return `${key.slice(0, 4)}...${key.slice(-3)}`;
  };

  return (
    <div className="space-y-5">
      <section className={settingsWorkspaceShellClass(_isDark)}>
        <div className={settingsWorkspaceHeaderClass(_isDark)}>
          <div>
            <h3 className={sectionTitleClass} data-settings-page-title>
              {t("imBridge.title")}
            </h3>
            <p className="mt-1 max-w-3xl text-xs text-[var(--color-text-muted)]">
              {t("imBridge.description")}
            </p>
          </div>
        </div>

        <div className={settingsWorkspaceBodyClass}>
          {imStatus && (
            <SettingsCard>
              <div>
                <div className="flex items-center gap-2">
                  <span
                    className={`w-2 h-2 rounded-full ${imStatus.running ? "bg-emerald-500" : "bg-gray-400"}`}
                    data-status-dot={imStatus.running ? "active" : "inactive"}
                  />
                  <span className="text-sm text-[var(--color-text-primary)]">
                    {imStatus.running ? t("imBridge.running") : t("imBridge.stopped")}
                  </span>
                  {imStatus.running && imStatus.pid && (
                    <span className="text-xs text-[var(--color-text-muted)]">
                      (PID: {imStatus.pid})
                    </span>
                  )}
                </div>
                {imStatus.configured && (
                  <div className="text-xs mt-1 text-[var(--color-text-tertiary)]">
                    {t("imBridge.platform")}: {imStatus.platform} • {t("imBridge.subscribers")}:{" "}
                    {imStatus.subscribers}
                  </div>
                )}
                {imStatus.last_error && (
                  <div
                    className="mt-2 break-words text-xs text-red-600 dark:text-red-400"
                    data-status-tone="error"
                  >
                    {imStatus.last_error}
                  </div>
                )}
              </div>
            </SettingsCard>
          )}

          {/* Configuration */}
          <div className={settingsWorkspaceSectionClass}>
            <div className="space-y-3">
              <div>
                <label className={labelClass()}>{t("imBridge.platform")}</label>
                <SelectCombobox
                  items={[
                    { value: "telegram", label: "Telegram" },
                    { value: "slack", label: "Slack" },
                    { value: "discord", label: "Discord" },
                    { value: "mattermost", label: "Mattermost" },
                    { value: "feishu", label: "Feishu/Lark" },
                    { value: "dingtalk", label: "DingTalk" },
                    { value: "wecom", label: t("imBridge.wecom") },
                    { value: "weixin", label: t("imBridge.weixin") },
                  ]}
                  value={imPlatform}
                  onChange={(value) => onPlatformChange(value as IMPlatform)}
                  ariaLabel={t("imBridge.platform")}
                  className={inputClass()}
                />
              </div>

              {imPlatform === "mattermost" && (
                <div>
                  <label htmlFor="im-mattermost-url" className={labelClass()}>
                    {t("imBridge.mattermostUrl")}
                  </label>
                  <input
                    id="im-mattermost-url"
                    type="url"
                    value={imMattermostUrl}
                    onChange={(e) => setImMattermostUrl(e.target.value)}
                    placeholder="https://mattermost.example.com"
                    aria-invalid={mattermostUrlInvalid}
                    aria-describedby={
                      mattermostUrlInvalid
                        ? "im-mattermost-url-hint im-mattermost-url-error"
                        : "im-mattermost-url-hint"
                    }
                    className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
                  />
                  <p
                    id="im-mattermost-url-hint"
                    className="text-xs mt-1 text-[var(--color-text-muted)]"
                  >
                    {t("imBridge.mattermostUrlHint")}
                  </p>
                  {mattermostUrlInvalid && (
                    <p
                      id="im-mattermost-url-error"
                      role="alert"
                      className="mt-2 break-words text-xs text-red-600 dark:text-red-400"
                      data-status-tone="error"
                    >
                      {t("imBridge.mattermostUrlInvalid")}
                    </p>
                  )}
                  <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                    {t("imBridge.mattermostUsageHint")}
                  </p>
                  <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                    {t("imBridge.mattermostBotIsolationHint")}
                  </p>
                </div>
              )}

              {/* Bot Token (Telegram/Slack/Discord/Mattermost) */}
              {needsBotToken && (
                <div>
                  <label className={labelClass()}>{getBotTokenLabel()}</label>
                  <input
                    type="text"
                    value={imBotTokenEnv}
                    onChange={(e) => setImBotTokenEnv(e.target.value)}
                    placeholder={secretPlaceholder(
                      imBotTokenEnv,
                      "bot_token",
                      getBotTokenPlaceholder(),
                    )}
                    className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
                  />
                  <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                    {imPlatform === "slack"
                      ? t("imBridge.botTokenHintSlack")
                      : t("imBridge.botTokenHint")}
                  </p>
                </div>
              )}

              {/* App Token (Slack only) */}
              {imPlatform === "slack" && (
                <div>
                  <label className={labelClass()}>{t("imBridge.appToken")}</label>
                  <input
                    type="text"
                    value={imAppTokenEnv}
                    onChange={(e) => setImAppTokenEnv(e.target.value)}
                    placeholder={secretPlaceholder(
                      imAppTokenEnv,
                      "app_token",
                      "SLACK_APP_TOKEN (or xapp-...)",
                    )}
                    className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
                  />
                  <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                    {t("imBridge.appTokenHint")}
                  </p>
                </div>
              )}

              {/* Feishu fields */}
              {imPlatform === "feishu" && (
                <>
                  <div>
                    <label className={labelClass()}>{t("imBridge.apiRegion")}</label>
                    <SelectCombobox
                      items={[
                        { value: "https://open.feishu.cn", label: t("imBridge.feishuCn") },
                        { value: "https://open.larkoffice.com", label: t("imBridge.larkGlobal") },
                      ]}
                      value={imFeishuDomain}
                      onChange={setImFeishuDomain}
                      ariaLabel={t("imBridge.apiRegion")}
                      className={inputClass()}
                    />
                    <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                      {t("imBridge.feishuRegionHint")}
                    </p>
                  </div>
                  <div>
                    <label className={labelClass()}>{t("imBridge.appId")}</label>
                    <input
                      type="text"
                      value={imFeishuAppId}
                      onChange={(e) => setImFeishuAppId(e.target.value)}
                      placeholder="FEISHU_APP_ID (or cli_xxx...)"
                      className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
                    />
                    <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                      {t("imBridge.appIdHint")}
                    </p>
                  </div>
                  <div>
                    <label className={labelClass()}>{t("imBridge.appSecret")}</label>
                    <input
                      type="password"
                      value={imFeishuAppSecret}
                      onChange={(e) => setImFeishuAppSecret(e.target.value)}
                      placeholder={secretPlaceholder(
                        imFeishuAppSecret,
                        "feishu_app_secret",
                        "FEISHU_APP_SECRET (or secret)",
                      )}
                      className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
                    />
                    <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                      {t("imBridge.appSecretHint")}
                    </p>
                  </div>
                </>
              )}

              {/* DingTalk fields */}
              {imPlatform === "dingtalk" && (
                <>
                  <div>
                    <label className={labelClass()}>{t("imBridge.appKey")}</label>
                    <input
                      type="text"
                      value={imDingtalkAppKey}
                      onChange={(e) => setImDingtalkAppKey(e.target.value)}
                      placeholder="DINGTALK_APP_KEY (or key)"
                      className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
                    />
                    <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                      {t("imBridge.appKeyHint")}
                    </p>
                  </div>
                  <div>
                    <label className={labelClass()}>{t("imBridge.appSecret")}</label>
                    <input
                      type="password"
                      value={imDingtalkAppSecret}
                      onChange={(e) => setImDingtalkAppSecret(e.target.value)}
                      placeholder={secretPlaceholder(
                        imDingtalkAppSecret,
                        "dingtalk_app_secret",
                        "DINGTALK_APP_SECRET (or secret)",
                      )}
                      className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
                    />
                    <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                      {t("imBridge.appSecretHint")}
                    </p>
                  </div>
                  <div>
                    <label className={labelClass()}>{t("imBridge.robotCode")}</label>
                    <input
                      type="text"
                      value={imDingtalkRobotCode}
                      onChange={(e) => setImDingtalkRobotCode(e.target.value)}
                      placeholder="DINGTALK_ROBOT_CODE (or robotCode)"
                      className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
                    />
                    <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                      {t("imBridge.robotCodeHint")}
                    </p>
                  </div>
                </>
              )}

              {/* WeCom fields */}
              {imPlatform === "wecom" && (
                <>
                  <div>
                    <label className={labelClass()}>{t("imBridge.wecomBotId")}</label>
                    <input
                      type="text"
                      value={imWecomBotId}
                      onChange={(e) => setImWecomBotId(e.target.value)}
                      placeholder="WECOM_BOT_ID"
                      className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
                    />
                    <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                      {t("imBridge.wecomBotIdHint")}
                    </p>
                  </div>
                  <div>
                    <label className={labelClass()}>{t("imBridge.wecomSecret")}</label>
                    <input
                      type="password"
                      value={imWecomSecret}
                      onChange={(e) => setImWecomSecret(e.target.value)}
                      placeholder={secretPlaceholder(
                        imWecomSecret,
                        "wecom_secret",
                        "WECOM_SECRET (or secret)",
                      )}
                      className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
                    />
                    <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                      {t("imBridge.wecomSecretHint")}
                    </p>
                  </div>
                </>
              )}

              {imPlatform === "weixin" && (
                <>
                  <div className={settingsWorkspaceSoftPanelClass(_isDark)}>
                    <div className="flex items-center justify-between gap-3">
                      <div>
                        <div className="text-sm font-medium text-[var(--color-text-primary)]">
                          {t("imBridge.weixinLoginTitle")}
                        </div>
                        <div
                          className="mt-2 inline-flex items-center gap-1 text-xs"
                          data-status-label
                        >
                          {t("imBridge.weixinLoginStatus")}: {getWeixinStatusLabel()}
                        </div>
                        {weixinLoginStatus?.account_id && (
                          <div className="text-xs mt-2 text-[var(--color-text-muted)]">
                            {t("imBridge.weixinCurrentAccount")}: {weixinLoginStatus.account_id}
                          </div>
                        )}
                      </div>
                      <div className="flex flex-wrap gap-2">
                        <button
                          onClick={onStartWeixinLogin}
                          disabled={imBusy || !!weixinLoginStatus?.running}
                          className={primaryButtonClass(imBusy)}
                        >
                          {weixinLoggedIn
                            ? t("imBridge.weixinRefreshQr")
                            : t("imBridge.weixinStartLogin")}
                        </button>
                        <button
                          onClick={onLogoutWeixin}
                          disabled={imBusy || !weixinLoggedIn}
                          className={dangerButtonClass()}
                        >
                          {t("imBridge.weixinLogout")}
                        </button>
                      </div>
                    </div>
                    {weixinErrorText && (
                      <SettingsNotice tone="error" role={null} className="mt-3">
                        <div className="font-medium">{t("imBridge.weixinErrorDetails")}</div>
                        <div className="mt-1 break-words">{weixinErrorText}</div>
                        {weixinLoginStatus?.updated_at && (
                          <div className="mt-2 text-[var(--color-text-secondary)]">
                            {t("imBridge.weixinLastUpdated")}: {weixinLoginStatus.updated_at}
                          </div>
                        )}
                      </SettingsNotice>
                    )}
                    {weixinLoginStatus?.qrcode_url && (
                      <div className="mt-3 flex flex-col items-start gap-2">
                        <WeixinQrCode
                          value={weixinLoginStatus.qrcode_url}
                          loadingLabel={t("imBridge.weixinQrRendering")}
                          errorLabel={t("imBridge.weixinQrRenderFailed")}
                        />
                        <div className="flex flex-wrap items-center gap-2 text-xs">
                          <button
                            type="button"
                            onClick={onCopyWeixinQrLink}
                            className={compactSecondaryButtonClass}
                          >
                            {t("imBridge.weixinCopyQrLink")}
                          </button>
                          {weixinQrCopyState === "done" && (
                            <span className="text-emerald-600" data-status-tone="ok">
                              {t("imBridge.weixinCopySuccess")}
                            </span>
                          )}
                          {weixinQrCopyState === "failed" && (
                            <span className="text-red-500" data-status-tone="error">
                              {t("imBridge.weixinCopyFailed")}
                            </span>
                          )}
                        </div>
                        <details
                          className={`w-full ${settingsWorkspaceSoftPanelClass(_isDark)} px-3 py-2`}
                        >
                          <summary className="cursor-pointer text-xs text-[var(--color-text-primary)]">
                            {t("imBridge.weixinQrLinkLabel")}
                          </summary>
                          <p className="mt-2 break-all text-xs text-[var(--color-text-muted)]">
                            {weixinLoginStatus.qrcode_url}
                          </p>
                        </details>
                      </div>
                    )}
                    {!weixinLoginStatus?.qrcode_url && weixinLoginStatus?.qr_ascii && (
                      <pre className="mt-3 overflow-auto rounded-lg bg-black/5 p-3 text-[0.625rem] leading-none text-[var(--color-text-secondary)]">
                        {weixinLoginStatus.qr_ascii}
                      </pre>
                    )}
                    {(weixinLoginStatus?.verification_required ||
                      weixinStatus === "need_verify_code") && (
                      <div className="mt-3 flex flex-wrap items-end gap-2">
                        <div className="min-w-48 flex-1">
                          <label className={labelClass()}>{t("imBridge.weixinVerifyCode")}</label>
                          <input
                            type="text"
                            inputMode="numeric"
                            autoComplete="one-time-code"
                            value={weixinVerifyCode}
                            onChange={(event) => setWeixinVerifyCode(event.target.value.trim())}
                            onKeyDown={(event) => {
                              if (event.key === "Enter" && weixinVerifyCode && !imBusy) {
                                onVerifyWeixin(weixinVerifyCode);
                              }
                            }}
                            placeholder={t("imBridge.weixinVerifyCodePlaceholder")}
                            className={inputClass()}
                          />
                        </div>
                        <button
                          type="button"
                          disabled={imBusy || !weixinVerifyCode}
                          onClick={() => onVerifyWeixin(weixinVerifyCode)}
                          className={primaryButtonClass(imBusy)}
                        >
                          {t("imBridge.weixinVerifySubmit")}
                        </button>
                      </div>
                    )}
                    <p className="text-xs mt-2 text-[var(--color-text-muted)]">{getWeixinHint()}</p>
                    {weixinLoggedIn && (
                      <div
                        className={`mt-3 ${settingsWorkspaceSoftPanelClass(_isDark)} text-xs text-[var(--color-text-muted)]`}
                      >
                        <div className="font-medium text-[var(--color-text-primary)]">
                          {t("imBridge.weixinSubscribeTitle")}
                        </div>
                        <p className="mt-1 leading-relaxed">
                          <Trans
                            i18nKey={getWeixinAuthorizationBodyKey()}
                            ns="settings"
                            values={{ count: weixinAuthorizedChatCount }}
                            components={[
                              <code
                                key="command"
                                className="rounded bg-black/5 px-1 py-0.5 font-mono text-xs text-[var(--color-text-secondary)]"
                              />,
                            ]}
                          />
                        </p>
                      </div>
                    )}
                  </div>
                  <details
                    className={settingsWorkspaceSoftPanelClass(_isDark)}
                    open={weixinHasCustomAdvanced}
                  >
                    <summary className="cursor-pointer text-sm font-medium text-[var(--color-text-primary)]">
                      {t("imBridge.weixinAdvanced")}
                    </summary>
                    <div className="mt-3 space-y-3">
                      <div>
                        <label className={labelClass()}>{t("imBridge.weixinAccountId")}</label>
                        <input
                          type="text"
                          value={imWeixinAccountId}
                          onChange={(e) => setImWeixinAccountId(e.target.value)}
                          placeholder={t("imBridge.weixinAccountIdPlaceholder")}
                          className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
                        />
                        <p className="text-xs mt-1 text-[var(--color-text-muted)]">
                          {t("imBridge.weixinAccountIdHint")}
                        </p>
                      </div>
                    </div>
                  </details>
                </>
              )}
            </div>
          </div>

          {/* Actions */}
          <div className={settingsWorkspaceActionBarClass(_isDark)}>
            <div className="flex flex-wrap gap-2">
              <button
                onClick={onSaveConfig}
                disabled={imBusy || !canSaveIM()}
                className={primaryButtonClass(imBusy)}
              >
                {imBusy ? t("common:saving") : t("imBridge.saveConfig")}
              </button>

              {imStatus?.configured && (
                <>
                  {imStatus.running ? (
                    <button
                      onClick={onStopBridge}
                      disabled={imBusy}
                      className={dangerButtonClass()}
                    >
                      {t("imBridge.stopBridge")}
                    </button>
                  ) : (
                    <button
                      onClick={onStartBridge}
                      disabled={
                        imBusy || !bridgeCanStart || (imPlatform === "mattermost" && !canSaveIM())
                      }
                      className={secondaryButtonClass()}
                      title={!bridgeCanStart ? t("imBridge.weixinLoginRequired") : undefined}
                    >
                      {t("imBridge.startBridge")}
                    </button>
                  )}

                  <button
                    onClick={onRemoveConfig}
                    disabled={imBusy}
                    className={secondaryButtonClass()}
                  >
                    {t("imBridge.removeConfig")}
                  </button>
                </>
              )}
            </div>
          </div>

          {imConfigError && (
            <p
              role="alert"
              className="mt-2 break-words text-xs text-red-600 dark:text-red-400"
              data-status-tone="error"
            >
              {imConfigError}
            </p>
          )}

          {/* Pending Requests */}
          {imStatus?.configured && !usesAutomaticAuthorization && (
            <div className={settingsWorkspacePanelClass(_isDark)}>
              <div className="flex items-center justify-between">
                <h3 className={sectionTitleClass}>
                  {t("imBridge.pendingRequests", "Pending Requests")}
                </h3>
                <div className="flex items-center gap-1">
                  <button
                    onClick={loadIMAuthState}
                    disabled={pendingLoading || authLoading}
                    className={compactSecondaryButtonClass}
                  >
                    {pendingLoading || authLoading ? "..." : "↻"}
                  </button>
                </div>
              </div>

              {pendingError && (
                <p className="text-xs text-red-500" data-status-tone="error">
                  {pendingError}
                </p>
              )}

              {!pendingLoading && pendingRequests.length === 0 && !pendingError && (
                <p className="text-xs text-[var(--color-text-muted)]">
                  {t("imBridge.noPendingRequests", "No pending requests.")}
                </p>
              )}

              {pendingRequests.length > 0 && (
                <div
                  className={`${settingsWorkspaceSoftPanelClass(_isDark)} mt-3 space-y-0 divide-y divide-[var(--glass-border-subtle)]`}
                >
                  {pendingRequests.map((request) => {
                    const approveKey = `approve:${request.key}`;
                    const rejectKey = `reject:${request.key}`;
                    const actionBusy =
                      pendingActionKey === approveKey || pendingActionKey === rejectKey;
                    return (
                      <div
                        key={request.key}
                        className="flex items-center justify-between py-2 first:pt-0 last:pb-0 gap-2"
                      >
                        <div className="min-w-0 flex-1">
                          <div className="text-sm truncate text-[var(--color-text-secondary)]">
                            {request.chat_id}
                            {request.thread_id ? ` (thread: ${request.thread_id})` : ""}
                          </div>
                          <div className="text-xs text-[var(--color-text-muted)]">
                            {request.platform}
                            {` • `}
                            {t("imBridge.pendingKey", "key")}: {maskKey(request.key)}
                            {` • `}
                            {t("imBridge.expiresIn", {
                              seconds: Math.max(0, Math.floor(request.expires_in_seconds || 0)),
                              defaultValue: "expires in {{seconds}}s",
                            })}
                          </div>
                        </div>
                        <div className="flex items-center gap-2 shrink-0">
                          <button
                            onClick={() => handleApprovePending(request)}
                            disabled={actionBusy}
                            className="inline-flex items-center justify-center rounded-lg border border-emerald-500/25 bg-emerald-500/12 px-3 py-1.5 text-xs font-medium text-emerald-700 transition-colors hover:bg-emerald-500/18 dark:text-emerald-300 disabled:opacity-50"
                            data-status-tone="ok"
                          >
                            {pendingActionKey === approveKey
                              ? "..."
                              : t("imBridge.approve", "Approve")}
                          </button>
                          <button
                            onClick={() => handleRejectPending(request)}
                            disabled={actionBusy}
                            className={compactDangerButtonClass}
                          >
                            {pendingActionKey === rejectKey
                              ? "..."
                              : t("imBridge.rejectPending", "Reject")}
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          )}

          {/* Authorized Chats */}
          {imStatus?.configured && (
            <div className={settingsWorkspacePanelClass(_isDark)}>
              <div className="flex items-center justify-between">
                <h3 className={sectionTitleClass}>
                  {t("imBridge.authorizedChats", "Authorized Chats")}
                </h3>
                <div className="flex items-center gap-1">
                  {!usesAutomaticAuthorization && (
                    <>
                      <button
                        onClick={async () => {
                          setAuthError("");
                          setPendingError("");
                          try {
                            const ok = await copyTextToClipboard("/subscribe");
                            if (ok) {
                              setAuthInfo(
                                t(
                                  "imBridge.requestCopied",
                                  "Copied /subscribe. Send it in your IM chat to request a key, then approve it from Pending Requests (or bind by key).",
                                ),
                              );
                            } else {
                              setAuthInfo(
                                t(
                                  "imBridge.requestHint",
                                  "Step 1: In your IM chat, send /subscribe to request a temporary key. Step 2: the request will appear below in Pending Requests; click Approve (or paste the key in Bind). If foreman is online, you can forward the key and ask foreman to bind it for you.",
                                ),
                              );
                            }
                          } catch {
                            setAuthInfo(
                              t(
                                "imBridge.requestHint",
                                "Step 1: In your IM chat, send /subscribe to request a temporary key. Step 2: the request will appear below in Pending Requests; click Approve (or paste the key in Bind). If foreman is online, you can forward the key and ask foreman to bind it for you.",
                              ),
                            );
                          }
                        }}
                        className={compactSecondaryButtonClass}
                      >
                        {t("imBridge.requestKey", "Request Key")}
                      </button>
                      <button
                        onClick={() => {
                          setShowBindInput((v) => !v);
                          setBindKey("");
                          setAuthError("");
                          setAuthInfo("");
                        }}
                        className={compactSecondaryButtonClass}
                      >
                        + {t("imBridge.bind", "Bind")}
                      </button>
                    </>
                  )}
                  <button
                    onClick={loadIMAuthState}
                    disabled={authLoading}
                    className={compactSecondaryButtonClass}
                  >
                    {authLoading ? "..." : "↻"}
                  </button>
                </div>
              </div>

              <div className="mt-3 flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <p
                    id="im-chat-management-label"
                    className="text-sm text-[var(--color-text-secondary)]"
                  >
                    {t("imBridge.chatManagement", "Allow bridge settings commands in chats")}
                  </p>
                  <p className="mt-0.5 text-xs leading-5 text-[var(--color-text-muted)]">
                    {t(
                      "imBridge.chatManagementHint",
                      "Turn this off for public channels. Chats then can't use /verbose, /relay, /pause, /resume or /unsubscribe; change those settings in CCCC.",
                    )}
                  </p>
                </div>
                <SettingsSwitch
                  checked={allowChatManagement}
                  labelledBy="im-chat-management-label"
                  busy={chatManagementSaving}
                  onChange={(allowed) => void handleSetChatManagement(allowed)}
                />
              </div>

              {showBindInput && !usesAutomaticAuthorization && (
                <div
                  className={`${settingsWorkspaceSoftPanelClass(_isDark)} mt-3 flex items-center gap-2`}
                >
                  <span className="text-xs shrink-0 text-[var(--color-text-tertiary)]">
                    {t("imBridge.bindKey", "Key")}:
                  </span>
                  <input
                    type="text"
                    value={bindKey}
                    onChange={(e) => setBindKey(e.target.value)}
                    placeholder={t("imBridge.bindPlaceholder", "Paste bind key")}
                    className={`${inputClass()} flex-1 text-xs`}
                    disabled={binding}
                  />
                  <button
                    onClick={async () => {
                      if (!groupId || !bindKey.trim()) return;
                      setBinding(true);
                      setAuthError("");
                      setAuthInfo("");
                      try {
                        const resp = await api.bindIMChat(groupId, bindKey.trim());
                        if (resp.ok) {
                          setShowBindInput(false);
                          setBindKey("");
                          setAuthInfo(t("imBridge.bindSuccess", "Chat bound successfully."));
                          await loadIMAuthState();
                        } else {
                          const code = resp.error?.code;
                          setAuthError(
                            code === "invalid_key"
                              ? t("imBridge.bindError", "Key does not exist or has expired")
                              : resp.error?.message || t("imBridge.bindFailed"),
                          );
                        }
                      } catch {
                        setAuthError(t("imBridge.bindError", "Key does not exist or has expired"));
                      } finally {
                        setBinding(false);
                      }
                    }}
                    disabled={binding || !bindKey.trim()}
                    className={cn(
                      primaryButtonClass(binding),
                      "text-xs pointer-fine:min-h-8 pointer-fine:py-1 pointer-fine:text-[13px]",
                    )}
                  >
                    {binding ? "..." : t("imBridge.bind", "Bind")}
                  </button>
                  <button
                    onClick={() => {
                      setShowBindInput(false);
                      setBindKey("");
                      setAuthError("");
                      setAuthInfo("");
                    }}
                    className={compactSecondaryButtonClass}
                  >
                    ✕
                  </button>
                </div>
              )}

              {authError && (
                <p className="text-xs text-red-500" data-status-tone="error">
                  {authError}
                </p>
              )}
              {!authError && authInfo && (
                <p className="text-xs text-emerald-600 dark:text-emerald-400" data-status-tone="ok">
                  {authInfo}
                </p>
              )}

              {!authLoading && authChats.length === 0 && !authError && (
                <p className="text-xs text-[var(--color-text-muted)]">
                  {t("imBridge.noAuthorizedChats", "No authorized chats yet.")}
                </p>
              )}

              {authChats.length > 0 && (
                <div
                  className={`${settingsWorkspaceSoftPanelClass(_isDark)} mt-3 space-y-0 divide-y divide-[var(--glass-border-subtle)]`}
                >
                  {authChats.map((chat) => {
                    const key = imRevokeKey(chat.chat_id, chat.thread_id);
                    const isRevoking = revoking === key;
                    const isPausing = pausing === key;
                    return (
                      <div
                        key={key}
                        className="flex flex-wrap items-center justify-between gap-2 py-2 first:pt-0 last:pb-0"
                      >
                        <div className={cn("min-w-[10rem] flex-1", chat.paused && "opacity-60")}>
                          <div className="text-sm truncate text-[var(--color-text-secondary)]">
                            {chat.chat_id}
                            {chat.thread_id ? ` (thread: ${chat.thread_id})` : ""}
                          </div>
                          <div className="text-xs text-[var(--color-text-muted)]">
                            {chat.platform}
                            {chat.authorized_at &&
                              ` • ${new Date(chat.authorized_at * 1000).toLocaleDateString()}`}
                          </div>
                        </div>
                        <div className="flex max-w-full shrink-0 flex-wrap items-center gap-2">
                          <SelectCombobox
                            items={[
                              {
                                value: "all",
                                label: t("imBridge.verboseAll", "All messages"),
                                description: t(
                                  "imBridge.relayAllDescription",
                                  "Includes messages between agents",
                                ),
                              },
                              {
                                value: "user",
                                label: t("imBridge.verboseUserOnly", "User only"),
                                description: t(
                                  "imBridge.relayUserOnlyDescription",
                                  "Messages for you and the whole group",
                                ),
                              },
                            ]}
                            value={chat.verbose ? "all" : "user"}
                            onChange={(value) => {
                              const verbose = value === "all";
                              if (verbose !== Boolean(chat.verbose)) {
                                void handleSetVerbose(chat.chat_id, chat.thread_id, verbose);
                              }
                            }}
                            ariaLabel={t("imBridge.relayLabel", "Messages forwarded to this chat")}
                            className={cn(inputClass(), "w-36")}
                            contentClassName="min-w-[16rem]"
                            wrapOptionLabels
                          />
                          <button
                            onClick={() => {
                              // Not disabled while saving: a disabled button would drop keyboard focus.
                              if (pausing !== null) return;
                              void handleSetPaused(chat.chat_id, chat.thread_id, !chat.paused);
                            }}
                            aria-disabled={pausing !== null || undefined}
                            title={
                              chat.paused
                                ? t(
                                    "imBridge.resumeHint",
                                    "Paused. Resuming keeps the forwarding choice.",
                                  )
                                : t(
                                    "imBridge.pauseHint",
                                    "Stop forwarding to and from this chat until resumed.",
                                  )
                            }
                            className={cn(
                              compactSecondaryButtonClass,
                              "aria-disabled:cursor-not-allowed aria-disabled:opacity-50",
                            )}
                          >
                            {isPausing
                              ? "..."
                              : chat.paused
                                ? t("imBridge.resume", "Resume")
                                : t("imBridge.pause", "Pause")}
                          </button>
                          {chat.authorization_source !== "weixin_login" && (
                            <button
                              onClick={() => handleRevoke(chat.chat_id, chat.thread_id)}
                              disabled={isRevoking}
                              className={compactDangerButtonClass}
                            >
                              {isRevoking ? "..." : t("imBridge.revoke", "Revoke")}
                            </button>
                          )}
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          )}

          {/* Help */}
          <SettingsCard title={t("common:help", { defaultValue: "Help" })}>
            <div className="space-y-1 pt-3 text-xs text-[var(--color-text-muted)]">
              <p>{t("imBridge.setupGuide")}</p>
              <ol className="list-decimal list-inside space-y-0.5 ml-2">
                {usesAutomaticAuthorization ? (
                  <>
                    <li>{t("imBridge.weixinSetupStep1")}</li>
                    <li>{t("imBridge.weixinSetupStep2")}</li>
                    <li>{t("imBridge.weixinSetupStep3")}</li>
                  </>
                ) : (
                  <>
                    <li>{t("imBridge.setupStep1")}</li>
                    <li>{t("imBridge.setupStep2")}</li>
                    <li>{t("imBridge.setupStep3")}</li>
                    <li>{t("imBridge.setupStep4")}</li>
                  </>
                )}
              </ol>
            </div>
          </SettingsCard>
        </div>
      </section>
    </div>
  );
}
