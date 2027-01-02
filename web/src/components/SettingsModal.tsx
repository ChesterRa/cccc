// SettingsModal renders the settings modal.
import { GroupConnectionsPanel } from "../features/connect/GroupConnectionsControl";
import { ExistingSessionsHint } from "../features/connect/ExistingSessionsHint";
import { canOpenExistingSessions } from "../features/connect/existingSessionsAccess";
import { Suspense, useState, useEffect, useRef, useMemo, useCallback } from "react";
import { useTranslation } from "react-i18next";
import { GroupDoc, GroupSettings, WebAccessSession } from "../types";
import * as api from "../services/api";
import { useModalStore } from "../stores";
import { usePendingPageWork } from "../stores/usePendingPageWork";
import { useUIStore } from "../stores/useUIStore";
import { SettingsScope, GroupTabId, GlobalTabId } from "./modals/settings/types";
import {
  readSettingsLastLocation,
  writeSettingsLastLocation,
} from "./modals/settings/settingsLastLocation";
import { ModalFrame } from "./modals/ModalFrame";
import { PendingJumpNotice } from "./modals/PendingJumpNotice";
import { SettingsNotice } from "./modals/settings/SettingsKit";
import { SettingsNavigation } from "./modals/settings/SettingsNavigation";
import { useSettingsDiagnostics } from "./modals/settings/useSettingsDiagnostics";
import { useSettingsIMBridge } from "./modals/settings/useSettingsIMBridge";
import { useModalA11y } from "../hooks/useModalA11y";
import { useChatObscuringView } from "../hooks/useChatObscuringView";
import { useMediaQuery } from "../hooks/useMediaQuery";
import { lazyPart } from "../utils/lazyPart";

const AutomationTab = lazyPart(() =>
  import("./modals/settings/AutomationTab").then((module) => ({ default: module.AutomationTab })),
);
const DeliveryTab = lazyPart(() =>
  import("./modals/settings/DeliveryTab").then((module) => ({ default: module.DeliveryTab })),
);
const MessagingTab = lazyPart(() =>
  import("./modals/settings/MessagingTab").then((module) => ({ default: module.MessagingTab })),
);
const IMBridgeTab = lazyPart(() =>
  import("./modals/settings/IMBridgeTab").then((module) => ({ default: module.IMBridgeTab })),
);
const TranscriptTab = lazyPart(() =>
  import("./modals/settings/TranscriptTab").then((module) => ({ default: module.TranscriptTab })),
);
const GuidanceTab = lazyPart(() =>
  import("./modals/settings/GuidanceTab").then((module) => ({ default: module.GuidanceTab })),
);
const VoiceSettingsTab = lazyPart(() =>
  import("./modals/settings/VoiceSettingsTab").then((module) => ({
    default: module.VoiceSettingsTab,
  })),
);
const GroupSpaceTab = lazyPart(() =>
  import("./modals/settings/GroupSpaceTab").then((module) => ({ default: module.GroupSpaceTab })),
);
const CopyGroupsTab = lazyPart(() =>
  import("./modals/settings/CopyGroupsTab").then((module) => ({ default: module.CopyGroupsTab })),
);
const CapabilitiesTab = lazyPart(() =>
  import("./modals/settings/CapabilitiesTab").then((module) => ({
    default: module.CapabilitiesTab,
  })),
);
const ActorProfilesTab = lazyPart(() =>
  import("./modals/settings/ActorProfilesTab").then((module) => ({
    default: module.ActorProfilesTab,
  })),
);
const BrandingTab = lazyPart(() =>
  import("./modals/settings/BrandingTab").then((module) => ({ default: module.BrandingTab })),
);
const AccountTab = lazyPart(() =>
  import("./modals/settings/AccountTab").then((module) => ({ default: module.AccountTab })),
);
const WebAccessTab = lazyPart(() =>
  import("./modals/settings/WebAccessTab").then((module) => ({ default: module.WebAccessTab })),
);
const SessionAccessTab = lazyPart(() =>
  import("./modals/settings/SessionAccessTab").then((module) => ({
    default: module.SessionAccessTab,
  })),
);
const WebModelConnectorsTab = lazyPart(() =>
  import("./modals/settings/WebModelConnectorsTab").then((module) => ({ default: module.default })),
);
const DeveloperTab = lazyPart(() =>
  import("./modals/settings/DeveloperTab").then((module) => ({ default: module.DeveloperTab })),
);
const UpdateTab = lazyPart(() =>
  import("./modals/settings/UpdateTab").then((module) => ({ default: module.UpdateTab })),
);
const QuickRepliesTab = lazyPart(() =>
  import("./modals/settings/QuickRepliesTab").then((module) => ({
    default: module.QuickRepliesTab,
  })),
);
const NotificationsTab = lazyPart(() =>
  import("./modals/settings/NotificationsTab").then((module) => ({
    default: module.NotificationsTab,
  })),
);

interface SettingsModalProps {
  codexVoice: import("../features/codexVoice/useCodexVoiceShell").CodexVoiceShellState;
  isOpen: boolean;
  onClose: () => void;
  settings: GroupSettings | null;
  onUpdateSettings: (settings: Partial<GroupSettings>) => Promise<boolean | void>;
  onRegistryChanged?: () => Promise<void> | void;
  busy: boolean;
  isDark: boolean;
  groupId?: string;
  groupDoc?: GroupDoc | null;
  notificationsAllowed?: boolean;
  /** Shows a local Group in the workspace, as a click in the Group list does. */
  onSelectGroup?: (groupId: string) => void;
  onOpenMember?: (groupId: string, actorId: string) => void;
}

export function SettingsTabFallback() {
  const { t } = useTranslation("common");
  return (
    <div className="rounded-2xl border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] p-5 text-sm text-[var(--color-text-secondary)]">
      {t("loading")}
    </div>
  );
}

export function SettingsModal({
  codexVoice,
  isOpen,
  onClose,
  settings,
  onUpdateSettings,
  onRegistryChanged,
  busy,
  isDark,
  groupId,
  groupDoc,
  notificationsAllowed = false,
  onSelectGroup,
  onOpenMember,
}: SettingsModalProps) {
  const { t } = useTranslation("settings");
  const [voiceSection, setVoiceSection] = useState<"secretary" | "realtime">("realtime");
  const [voiceAudioRequest, setVoiceAudioRequest] = useState(0);
  const [voiceFeatureRequest, setVoiceFeatureRequest] = useState(0);
  const settingsBeforeLeave = useRef<() => boolean>(() => true);
  const registerBeforeLeave = useCallback((guard: () => boolean) => {
    settingsBeforeLeave.current = guard;
  }, []);
  const requestClose = () => {
    if (settingsBeforeLeave.current()) onClose();
  };
  // Whoever chose a section here may have left an unsaved field in another one.
  const sectionChosen = useRef(false);
  useEffect(() => {
    usePendingPageWork.setState({ settingsMayBeUnsaved: () => sectionChosen.current });
    return () => usePendingPageWork.setState({ settingsMayBeUnsaved: undefined });
  }, []);
  const initialVoiceFocus = useRef<HTMLElement | null>(null);
  const { modalRef } = useModalA11y(isOpen, requestClose, { initialFocusRef: initialVoiceFocus });
  const phoneLayout = useMediaQuery("(width < 40rem)");
  const canCopyGroups = useUIStore((state) => state.isWebAdmin === true && !state.webReadOnly);
  useChatObscuringView(isOpen);
  const [initialLocation] = useState(() => readSettingsLastLocation(Boolean(groupId)));
  const [scope, setScope] = useState<SettingsScope>(() => initialLocation.scope);
  const [groupTab, setGroupTab] = useState<GroupTabId>(() => initialLocation.groupTab);
  const [globalTab, setGlobalTab] = useState<GlobalTabId>(() => initialLocation.globalTab);
  const [accountReturnToWebAccess, setAccountReturnToWebAccess] = useState(false);
  // Where the Web Access page opens: the phone guide for the menu entry, remote access on return from Account.
  const [webAccessFocus, setWebAccessFocus] = useState<"phone" | "reach" | null>(null);
  const [canAccessGlobalSettings, setCanAccessGlobalSettings] = useState<boolean | null>(null);
  const [webAccessSession, setWebAccessSession] = useState<WebAccessSession | null>(null);
  const [webModelProvider, setWebModelProvider] = useState<api.WebModelView>("chatgpt_web");
  const [webModelFocusTarget, setWebModelFocusTarget] = useState<{
    section: "login" | "connector";
    nonce: number;
  }>();
  const settingsTarget = useModalStore((state) => state.settingsTarget);
  const clearSettingsTarget = useModalStore((state) => state.clearSettingsTarget);
  const [releaseCheckRequest, setReleaseCheckRequest] = useState(0);
  const consumeReleaseCheck = useCallback(() => setReleaseCheckRequest(0), []);
  useEffect(() => {
    if (!isOpen) {
      setWebModelFocusTarget(undefined);
      setReleaseCheckRequest(0);
    }
  }, [isOpen]);

  // Delivery settings state
  const [mailNoticeAfterSeconds, setMailNoticeAfterSeconds] = useState(1800);
  const [mailNoticeIdleAfterSeconds, setMailNoticeIdleAfterSeconds] = useState(60);
  const [replyNoticeAfterSeconds, setReplyNoticeAfterSeconds] = useState(900);

  // Messaging policy
  const [defaultSendTo, setDefaultSendTo] = useState<"foreman" | "broadcast">("foreman");

  // Terminal transcript (group-scoped policy)
  const [terminalVisibility, setTerminalVisibility] = useState<"off" | "foreman" | "all">(
    "foreman",
  );

  const {
    tailActorId,
    setTailActorId,
    tailMaxChars,
    setTailMaxChars,
    tailStripAnsi,
    setTailStripAnsi,
    tailCompact,
    setTailCompact,
    tailText,
    tailHint,
    tailErr,
    tailBusy,
    tailCopyInfo,
    copyTailLastLines,
    loadTerminalTail,
    clearTail,
    devActors,
    developerMode,
    savedDeveloperMode,
    setDeveloperMode,
    terminalBacklogMiB,
    setTerminalBacklogMiB,
    terminalScrollbackLines,
    setTerminalScrollbackLines,
    peerRuntimeVisibility,
    setPeerRuntimeVisibility,
    assistantRuntimeVisibility,
    setAssistantRuntimeVisibility,
    obsBusy,
    observabilityDirty,
    handleSaveObservability,
    debugSnapshot,
    debugSnapshotErr,
    debugSnapshotBusy,
    loadDebugSnapshot,
    clearDebugSnapshot,
    runtimeVersion,
    runtimeBuildInfo,
    daemonVersion,
    runtimeInfoErr,
    logComponent,
    setLogComponent,
    logLines,
    setLogLines,
    logText,
    logErr,
    logBusy,
    loadLogTail,
    handleClearLogs,
    registryBusy,
    registryErr,
    registryResult,
    loadRegistryPreview,
    handleReconcileRegistry,
  } = useSettingsDiagnostics({
    isOpen,
    groupId,
    scope,
    groupTab,
    globalTab,
    hasSettingsTarget: Boolean(settingsTarget),
    canAccessGlobalSettings,
    onRegistryChanged,
    t,
  });

  // IM Bridge state
  const {
    imStatus,
    imConfigError,
    imPlatform,
    handlePlatformChange,
    imBotTokenEnv,
    setImBotTokenEnv,
    imAppTokenEnv,
    setImAppTokenEnv,
    imMattermostUrl,
    setImMattermostUrl,
    imFeishuAppId,
    setImFeishuAppId,
    imFeishuAppSecret,
    setImFeishuAppSecret,
    imFeishuDomain,
    setImFeishuDomain,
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
    handleStartWeixinLogin,
    handleVerifyWeixin,
    handleLogoutWeixin,
    imBusy,
    handleSaveIMConfig,
    handleRemoveIMConfig,
    handleStartBridge,
    handleStopBridge,
  } = useSettingsIMBridge({
    isOpen,
    groupId,
    scope,
    groupTab,
    hasSettingsTarget: Boolean(settingsTarget),
    t,
  });

  const contentScrollRef = useRef<HTMLDivElement | null>(null);

  // ============ Effects ============

  const previousSettings = useRef<{ groupId: string | undefined; value: GroupSettings } | null>(
    null,
  );
  useEffect(() => {
    if (!isOpen || !settings) {
      previousSettings.current = null;
      return;
    }
    const previous =
      previousSettings.current && previousSettings.current.groupId === groupId
        ? previousSettings.current.value
        : null;
    // Refresh clean fields; another section's save must not overwrite a local draft.
    const sync = <T,>(current: T, before: T | undefined, next: T): T =>
      previous === null || Object.is(current, before) ? next : current;
    setMailNoticeAfterSeconds((current) =>
      sync(
        current,
        previous?.mail_notice_after_seconds ?? 1800,
        settings.mail_notice_after_seconds ?? 1800,
      ),
    );
    setMailNoticeIdleAfterSeconds((current) =>
      sync(
        current,
        previous?.mail_notice_idle_after_seconds ?? 60,
        settings.mail_notice_idle_after_seconds ?? 60,
      ),
    );
    setReplyNoticeAfterSeconds((current) =>
      sync(
        current,
        previous?.reply_notice_after_seconds ?? 900,
        settings.reply_notice_after_seconds ?? 900,
      ),
    );
    setDefaultSendTo((current) =>
      sync(current, previous?.default_send_to || "foreman", settings.default_send_to || "foreman"),
    );
    setTerminalVisibility((current) =>
      sync(
        current,
        previous?.terminal_transcript_visibility || "foreman",
        settings.terminal_transcript_visibility || "foreman",
      ),
    );
    previousSettings.current = { groupId, value: settings };
  }, [isOpen, groupId, settings]);

  // Settings reopen where the last visit ended; only a missing Group forces the global scope.
  useEffect(() => {
    if (!groupId) setScope("global");
  }, [groupId]);

  useEffect(() => {
    if (isOpen) return;
    initialVoiceFocus.current = null;
    setVoiceAudioRequest(0);
    setVoiceFeatureRequest(0);
    setAccountReturnToWebAccess(false);
    setWebAccessFocus(null);
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    let cancelled = false;
    const loadWebAccessSession = async () => {
      try {
        const resp = await api.fetchWebAccessSession();
        if (cancelled) return;
        const session = resp.ok ? (resp.result?.web_access_session ?? null) : null;
        setWebAccessSession(session);
        const allowed = Boolean(
          session?.can_access_global_settings ?? !(session?.login_active ?? false),
        );
        setCanAccessGlobalSettings(allowed);
        const allowGlobalScope = Boolean(allowed || session?.current_browser_signed_in);
        if (!allowGlobalScope && groupId) setScope("group");
      } catch {
        if (!cancelled) {
          setWebAccessSession(null);
          setCanAccessGlobalSettings(true);
        }
      }
    };
    void loadWebAccessSession();
    return () => {
      cancelled = true;
    };
  }, [isOpen, groupId]);

  // ============ Handlers ============

  const [saveFeedback, setSaveFeedback] = useState<{
    context: string;
    error: boolean;
    message: string;
  } | null>(null);
  const saveContext = JSON.stringify([
    isOpen,
    groupId,
    scope,
    scope === "group" ? groupTab : globalTab,
    mailNoticeAfterSeconds,
    mailNoticeIdleAfterSeconds,
    replyNoticeAfterSeconds,
    defaultSendTo,
    terminalVisibility,
  ]);
  const saveContextRef = useRef(saveContext);
  saveContextRef.current = saveContext;
  useEffect(
    () => () => {
      saveContextRef.current = "";
    },
    [],
  );
  const saveGroupSettings = async (patch: Partial<GroupSettings>) => {
    if (!settings) return;
    const context = saveContextRef.current;
    setSaveFeedback(null);
    try {
      const result = await onUpdateSettings(patch);
      if (saveContextRef.current === context) {
        setSaveFeedback({
          context,
          error: result === false,
          message: t(result === false ? "saveFeedback.failed" : "saveFeedback.saved"),
        });
      }
    } catch (error) {
      if (saveContextRef.current === context) {
        setSaveFeedback({
          context,
          error: true,
          message: error instanceof Error ? error.message : t("saveFeedback.failed"),
        });
      }
    }
  };

  // A save bar is live only when its fields differ from the saved Group settings, read with
  // the same defaults the drafts start from.
  const deliveryDirty =
    !!settings &&
    (mailNoticeAfterSeconds !== (settings.mail_notice_after_seconds ?? 1800) ||
      mailNoticeIdleAfterSeconds !== (settings.mail_notice_idle_after_seconds ?? 60) ||
      replyNoticeAfterSeconds !== (settings.reply_notice_after_seconds ?? 900));
  const messagingDirty = !!settings && defaultSendTo !== (settings.default_send_to || "foreman");
  const transcriptDirty =
    !!settings && terminalVisibility !== (settings.terminal_transcript_visibility || "foreman");

  const handleSaveDeliverySettings = async () => {
    await saveGroupSettings({
      mail_notice_after_seconds: mailNoticeAfterSeconds,
      mail_notice_idle_after_seconds: mailNoticeIdleAfterSeconds,
      reply_notice_after_seconds: replyNoticeAfterSeconds,
    });
  };

  const handleSaveTranscriptSettings = async () => {
    await saveGroupSettings({ terminal_transcript_visibility: terminalVisibility });
  };

  const handleSaveMessagingSettings = async () => {
    await saveGroupSettings({ default_send_to: defaultSendTo });
  };

  // ============ Derived state (must be before early return to keep hooks stable) ============

  const globalSettingsEnabled = canAccessGlobalSettings === true;
  const currentBrowserSignedIn = Boolean(webAccessSession?.current_browser_signed_in);
  const globalScopeEnabled = globalSettingsEnabled || currentBrowserSignedIn;

  const globalTabs = useMemo<{ id: GlobalTabId; label: string }[]>(
    () => [
      ...(globalSettingsEnabled
        ? [
            { id: "account" as const, label: t("tabs.account") },
            { id: "capabilities" as const, label: t("tabs.capabilities") },
            { id: "actorProfiles" as const, label: t("tabs.actorProfiles") },
            { id: "voice" as const, label: t("tabs.voice") },
          ]
        : []),
      // Non-admin signed-in users see My Profiles; admin already has Actor Profiles covering all
      ...(currentBrowserSignedIn && !globalSettingsEnabled
        ? [{ id: "myProfiles" as const, label: t("tabs.myProfiles") }]
        : []),
      ...(notificationsAllowed && (globalSettingsEnabled || currentBrowserSignedIn)
        ? [{ id: "notifications" as const, label: t("tabs.notifications") }]
        : []),
      // Each signed-in identity keeps its own reply templates, administrator or not.
      ...(globalSettingsEnabled || currentBrowserSignedIn
        ? [{ id: "quickReplies" as const, label: t("tabs.quickReplies") }]
        : []),
      ...(globalSettingsEnabled
        ? [
            { id: "branding" as const, label: t("tabs.branding") },
            { id: "webAccess" as const, label: t("tabs.webAccess") },
            { id: "sessionAccess" as const, label: t("tabs.sessionAccess") },
            {
              id: "webModels" as const,
              label: t("tabs.webModels", { defaultValue: "ChatGPT Web Model" }),
            },
            { id: "update" as const, label: t("tabs.update") },
            { id: "developer" as const, label: t("tabs.developer") },
          ]
        : []),
    ],
    [globalSettingsEnabled, currentBrowserSignedIn, notificationsAllowed, t],
  );

  useEffect(() => {
    if (scope !== "global") return;
    if (!globalTabs.length) return;
    if (!globalTabs.some((tab) => tab.id === globalTab)) {
      setGlobalTab(globalTabs[0].id);
    }
  }, [globalTab, globalTabs, scope]);

  useEffect(() => {
    if (!isOpen || !settingsTarget) return;
    if (settingsTarget.checkRelease && !globalSettingsEnabled) return;
    if (!settingsBeforeLeave.current()) {
      clearSettingsTarget();
      return;
    }
    const nextScope =
      settingsTarget.scope === "global"
        ? "global"
        : settingsTarget.scope === "group"
          ? "group"
          : "";
    const nextTab = String(settingsTarget.tab || "").trim();
    setReleaseCheckRequest(
      settingsTarget.checkRelease && nextScope === "global" && nextTab === "update"
        ? settingsTarget.nonce
        : 0,
    );
    if (nextScope === "global") {
      setScope("global");
      setAccountReturnToWebAccess(false);
      // Only "Open on your phone" asks for this page from outside.
      setWebAccessFocus(nextTab === "webAccess" ? "phone" : null);
      if (nextTab) setGlobalTab(nextTab as GlobalTabId);
    } else if (nextScope === "group") {
      setScope("group");
      setAccountReturnToWebAccess(false);
      setWebAccessFocus(null);
      if (nextTab) setGroupTab(nextTab as GroupTabId);
    }
    if (settingsTarget.voiceSection) setVoiceSection(settingsTarget.voiceSection);
    setVoiceAudioRequest(settingsTarget.voiceAudio ? settingsTarget.nonce : 0);
    setVoiceFeatureRequest(
      settingsTarget.voiceSection && !settingsTarget.voiceAudio ? settingsTarget.nonce : 0,
    );
    if (settingsTarget.webModelProvider) setWebModelProvider(settingsTarget.webModelProvider);
    setWebModelFocusTarget(
      settingsTarget.webModelSection
        ? { section: settingsTarget.webModelSection, nonce: settingsTarget.nonce }
        : undefined,
    );
    clearSettingsTarget();
  }, [clearSettingsTarget, globalSettingsEnabled, isOpen, settingsTarget]);

  const groupTabs: { id: GroupTabId; label: string }[] = [
    { id: "guidance", label: t("tabs.guidance") },
    { id: "automation", label: t("tabs.automation") },
    { id: "delivery", label: t("tabs.delivery") },
    { id: "space", label: t("tabs.space") },
    { id: "messaging", label: t("tabs.messaging") },
    { id: "im", label: t("tabs.im") },
    ...(globalSettingsEnabled
      ? [{ id: "connections" as const, label: t("layout:groupConnections.title") }]
      : []),
    { id: "transcript", label: t("tabs.transcript") },
    ...(canCopyGroups ? [{ id: "copyGroups" as const, label: t("tabs.copyGroups") }] : []),
  ];
  const tabs = scope === "group" ? groupTabs : globalScopeEnabled ? globalTabs : [];
  const visibleGroupTab = groupTab === "copyGroups" && !canCopyGroups ? "guidance" : groupTab;
  const activeTab = scope === "group" ? visibleGroupTab : globalTab;
  const mobilePanelTab = phoneLayout && tabs.some((tab) => tab.id === activeTab);
  const setActiveTab = (tab: GroupTabId | GlobalTabId) => {
    setAccountReturnToWebAccess(false);
    setWebAccessFocus(null);
    if (scope === "group") setGroupTab(tab as GroupTabId);
    else setGlobalTab(tab as GlobalTabId);
  };

  const openAccountFromWebAccess = () => {
    setAccountReturnToWebAccess(true);
    setWebAccessFocus(null);
    setGlobalTab("account");
  };

  const openWebAccessFromAccount = () => {
    setAccountReturnToWebAccess(false);
    setWebAccessFocus("reach");
    setGlobalTab("webAccess");
  };

  useEffect(() => {
    if (!isOpen) return;
    writeSettingsLastLocation({ scope, groupTab, globalTab });
  }, [globalTab, groupTab, isOpen, scope]);

  useEffect(() => {
    const el = contentScrollRef.current;
    if (!isOpen || !el) return;
    requestAnimationFrame(() => {
      el.scrollTo({ top: 0, behavior: "auto" });
    });
  }, [isOpen, scope, activeTab]);

  // ============ Render ============

  if (!isOpen) return null;

  // A document still loading for the previously selected group must not name this one.
  const ownGroupDoc =
    groupDoc && String(groupDoc.group_id || "") === String(groupId || "") ? groupDoc : null;
  const groupTitle = String(ownGroupDoc?.title || "").trim();

  const scopeRootUrl = (() => {
    if (!ownGroupDoc) return "";
    const scopes = Array.isArray(ownGroupDoc.scopes) ? ownGroupDoc.scopes : [];
    const activeKey = String(ownGroupDoc.active_scope_key || "");
    const active = scopes.find(
      (s) => String(s?.scope_key || "") === activeKey && String(s?.url || "").trim(),
    );
    const first = scopes.find((s) => String(s?.url || "").trim());
    return String((active || first)?.url || "").trim();
  })();

  return (
    <ModalFrame
      isDark={isDark}
      onClose={requestClose}
      titleId="settings-modal-title"
      surface="solid"
      title={
        // Group settings name their group, wrapped in full, so two similar names stay
        // distinguishable on a phone; the scope switch below only says which scope.
        <h2
          className="text-lg font-semibold text-[var(--color-text-primary)] [overflow-wrap:anywhere]"
          data-settings-title
        >
          {t("title")}
          {scope === "group" && groupTitle ? (
            <span className="font-normal text-[var(--color-text-secondary)]"> · {groupTitle}</span>
          ) : null}
        </h2>
      }
      closeAriaLabel={t("closeAriaLabel")}
      panelClassName="w-full h-full sm:h-[min(90dvh,920px)] sm:max-w-[min(1280px,calc(100vw-2rem))] sm:max-h-[90dvh]"
      modalRef={modalRef}
    >
      <div className="min-h-0 flex-1 flex flex-col sm:flex-row overflow-hidden">
        <SettingsNavigation
          groupId={groupId}
          scope={scope}
          scopeRootUrl={scopeRootUrl}
          globalEnabled={globalScopeEnabled}
          tabs={tabs}
          activeTab={activeTab}
          onScopeChange={(nextScope) => {
            if (nextScope !== scope && !settingsBeforeLeave.current()) return;
            sectionChosen.current = true;
            setAccountReturnToWebAccess(false);
            setWebAccessFocus(null);
            setScope(nextScope);
          }}
          onTabChange={(tab) => {
            if (tab !== activeTab && !settingsBeforeLeave.current()) return;
            sectionChosen.current = true;
            setActiveTab(tab as GroupTabId | GlobalTabId);
          }}
        />

        {/* Main Content Area */}
        <div
          ref={contentScrollRef}
          id={mobilePanelTab ? "settings-mobile-panel" : undefined}
          role={mobilePanelTab ? "tabpanel" : undefined}
          aria-labelledby={mobilePanelTab ? `settings-mobile-tab-${activeTab}` : undefined}
          className="min-h-0 min-w-0 flex-1 overflow-y-auto scrollbar-subtle flex flex-col [scrollbar-gutter:stable] bg-[var(--color-bg-primary)]"
        >
          <div className="px-4 pt-5 pb-4 sm:px-8 sm:pt-7 lg:px-10 space-y-6">
            {scope === "global" && canAccessGlobalSettings === false && !currentBrowserSignedIn ? (
              <div data-settings-global-locked>
                <SettingsNotice tone="warning">
                  <div className="font-medium">{t("navigation.globalLockedTitle")}</div>
                  <div className="mt-1">{t("navigation.globalLockedContent")}</div>
                </SettingsNotice>
                {groupId ? (
                  <button
                    type="button"
                    onClick={() => setScope("group")}
                    className="mt-4 px-3 py-2 rounded-lg text-xs font-medium border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] text-[var(--color-text-primary)] hover:bg-[var(--glass-tab-bg-hover)] transition-all"
                  >
                    {t("navigation.thisGroup")}
                  </button>
                ) : null}
              </div>
            ) : !tabs.some((tab) => tab.id === activeTab) ? null : (
              <Suspense fallback={<SettingsTabFallback />}>
                {scope === "group" &&
                  activeTab === "connections" &&
                  groupId &&
                  globalSettingsEnabled && (
                    <section className="space-y-4">
                      <div>
                        <h3 className="text-base font-semibold">
                          {t("layout:groupConnections.title")} ·{" "}
                          {groupDoc?.group_id === groupId ? groupDoc.title || groupId : groupId}
                        </h3>
                        <p className="mt-2 text-sm text-[var(--color-text-secondary)]">
                          {t("layout:groupConnections.description")}
                        </p>
                      </div>
                      <ExistingSessionsHint
                        onOpen={() => {
                          if (!canOpenExistingSessions(groupId) || !settingsBeforeLeave.current())
                            return;
                          onClose();
                          useModalStore.getState().openExistingSessions(groupId);
                        }}
                      />
                      <GroupConnectionsPanel
                        key={groupId}
                        groupId={groupId}
                        groupTitle={
                          groupDoc?.group_id === groupId ? groupDoc.title || groupId : groupId
                        }
                        onOpenAccount={() => {
                          setAccountReturnToWebAccess(false);
                          setWebAccessFocus(null);
                          setScope("global");
                          setGlobalTab("account");
                        }}
                      />
                    </section>
                  )}
                {activeTab === "automation" && (
                  <AutomationTab
                    isDark={isDark}
                    groupId={groupId}
                    groupState={
                      groupDoc && groupDoc.group_id === groupId
                        ? groupDoc.runtime_status?.lifecycle_state || groupDoc.state
                        : undefined
                    }
                    devActors={devActors}
                    onBeforeLeaveChange={registerBeforeLeave}
                  />
                )}

                {activeTab === "delivery" && (
                  <DeliveryTab
                    isDark={isDark}
                    busy={busy}
                    dirty={deliveryDirty}
                    mailNoticeAfterSeconds={mailNoticeAfterSeconds}
                    setMailNoticeAfterSeconds={setMailNoticeAfterSeconds}
                    mailNoticeIdleAfterSeconds={mailNoticeIdleAfterSeconds}
                    setMailNoticeIdleAfterSeconds={setMailNoticeIdleAfterSeconds}
                    replyNoticeAfterSeconds={replyNoticeAfterSeconds}
                    setReplyNoticeAfterSeconds={setReplyNoticeAfterSeconds}
                    onSave={handleSaveDeliverySettings}
                  />
                )}

                {activeTab === "messaging" && (
                  <MessagingTab
                    isDark={isDark}
                    busy={busy}
                    dirty={messagingDirty}
                    defaultSendTo={defaultSendTo}
                    setDefaultSendTo={setDefaultSendTo}
                    onSave={handleSaveMessagingSettings}
                  />
                )}

                {activeTab === "im" && (
                  <IMBridgeTab
                    // A save still on its way for one Group must not show in another's.
                    key={groupId ?? ""}
                    isDark={isDark}
                    groupId={groupId}
                    imStatus={imStatus}
                    imConfigError={imConfigError}
                    imPlatform={imPlatform}
                    onPlatformChange={handlePlatformChange}
                    imBotTokenEnv={imBotTokenEnv}
                    setImBotTokenEnv={setImBotTokenEnv}
                    imAppTokenEnv={imAppTokenEnv}
                    setImAppTokenEnv={setImAppTokenEnv}
                    imMattermostUrl={imMattermostUrl}
                    setImMattermostUrl={setImMattermostUrl}
                    imFeishuAppId={imFeishuAppId}
                    setImFeishuAppId={setImFeishuAppId}
                    imFeishuAppSecret={imFeishuAppSecret}
                    setImFeishuAppSecret={setImFeishuAppSecret}
                    imFeishuDomain={imFeishuDomain}
                    setImFeishuDomain={setImFeishuDomain}
                    imDingtalkAppKey={imDingtalkAppKey}
                    setImDingtalkAppKey={setImDingtalkAppKey}
                    imDingtalkAppSecret={imDingtalkAppSecret}
                    setImDingtalkAppSecret={setImDingtalkAppSecret}
                    imDingtalkRobotCode={imDingtalkRobotCode}
                    setImDingtalkRobotCode={setImDingtalkRobotCode}
                    imWecomBotId={imWecomBotId}
                    setImWecomBotId={setImWecomBotId}
                    imWecomSecret={imWecomSecret}
                    setImWecomSecret={setImWecomSecret}
                    imWeixinAccountId={imWeixinAccountId}
                    setImWeixinAccountId={setImWeixinAccountId}
                    imSecretSaved={imSecretSaved}
                    weixinLoginStatus={weixinLoginStatus}
                    onStartWeixinLogin={handleStartWeixinLogin}
                    onVerifyWeixin={handleVerifyWeixin}
                    onLogoutWeixin={handleLogoutWeixin}
                    imBusy={imBusy}
                    onSaveConfig={handleSaveIMConfig}
                    onRemoveConfig={handleRemoveIMConfig}
                    onStartBridge={handleStartBridge}
                    onStopBridge={handleStopBridge}
                  />
                )}

                {activeTab === "transcript" && (
                  <TranscriptTab
                    isDark={isDark}
                    busy={busy}
                    groupId={groupId}
                    devActors={devActors}
                    terminalVisibility={terminalVisibility}
                    setTerminalVisibility={setTerminalVisibility}
                    transcriptDirty={transcriptDirty}
                    onSaveTranscriptSettings={handleSaveTranscriptSettings}
                    tailActorId={tailActorId}
                    setTailActorId={setTailActorId}
                    tailMaxChars={tailMaxChars}
                    setTailMaxChars={setTailMaxChars}
                    tailStripAnsi={tailStripAnsi}
                    setTailStripAnsi={setTailStripAnsi}
                    tailCompact={tailCompact}
                    setTailCompact={setTailCompact}
                    tailText={tailText}
                    tailHint={tailHint}
                    tailErr={tailErr}
                    tailBusy={tailBusy}
                    tailCopyInfo={tailCopyInfo}
                    onLoadTail={loadTerminalTail}
                    onCopyTail={copyTailLastLines}
                    onClearTail={clearTail}
                  />
                )}

                {activeTab === "guidance" && (
                  <GuidanceTab
                    isDark={isDark}
                    groupId={groupId}
                    onBeforeLeaveChange={registerBeforeLeave}
                  />
                )}

                {activeTab === "space" && (
                  <GroupSpaceTab
                    isDark={isDark}
                    groupId={groupId}
                    isActive={scope === "group" && activeTab === "space"}
                  />
                )}

                {activeTab === "copyGroups" && (
                  <CopyGroupsTab
                    isDark={isDark}
                    groupId={groupId}
                    groupTitle={groupDoc?.title || ""}
                    onSelectGroup={onSelectGroup}
                  />
                )}

                {activeTab === "capabilities" && (
                  <CapabilitiesTab
                    isDark={isDark}
                    isActive={scope === "global" && activeTab === "capabilities"}
                    groupId={groupId}
                  />
                )}

                {activeTab === "actorProfiles" && (
                  <ActorProfilesTab
                    isDark={isDark}
                    isActive={scope === "global" && activeTab === "actorProfiles"}
                    scope="global"
                  />
                )}

                {activeTab === "voice" && scope === "global" && globalSettingsEnabled && (
                  <VoiceSettingsTab
                    voice={codexVoice}
                    section={voiceSection}
                    audioRequest={voiceAudioRequest}
                    featureRequest={voiceFeatureRequest}
                    initialFocusRef={initialVoiceFocus}
                    onSectionChange={setVoiceSection}
                    isDark={isDark}
                    isActive={isOpen}
                    onBeforeLeaveChange={registerBeforeLeave}
                  />
                )}

                {activeTab === "myProfiles" && (
                  <ActorProfilesTab
                    isDark={isDark}
                    isActive={scope === "global" && activeTab === "myProfiles"}
                    scope="my"
                  />
                )}

                {activeTab === "notifications" && notificationsAllowed && <NotificationsTab />}

                {activeTab === "quickReplies" && (
                  <QuickRepliesTab onBeforeLeaveChange={registerBeforeLeave} />
                )}

                {activeTab === "branding" && (
                  <BrandingTab
                    isDark={isDark}
                    isActive={scope === "global" && activeTab === "branding"}
                  />
                )}

                {activeTab === "account" && (
                  <AccountTab
                    isDark={isDark}
                    isActive={scope === "global" && activeTab === "account"}
                    returnToWebAccess={accountReturnToWebAccess}
                    onOpenWebAccess={openWebAccessFromAccount}
                  />
                )}

                {activeTab === "webAccess" && (
                  <WebAccessTab
                    isDark={isDark}
                    isActive={scope === "global" && activeTab === "webAccess"}
                    focus={webAccessFocus}
                    groupId={groupId}
                    onOpenAccount={openAccountFromWebAccess}
                  />
                )}

                {activeTab === "sessionAccess" && (
                  <SessionAccessTab
                    isActive={scope === "global" && activeTab === "sessionAccess"}
                  />
                )}

                {activeTab === "webModels" && (
                  <WebModelConnectorsTab
                    focusTarget={webModelFocusTarget}
                    provider={webModelProvider}
                    onProviderChange={setWebModelProvider}
                    isDark={isDark}
                    isActive={scope === "global" && activeTab === "webModels"}
                    currentGroupId={groupId}
                    onOpenWebAccess={() => setGlobalTab("webAccess")}
                  />
                )}

                {activeTab === "update" && (
                  <UpdateTab
                    isActive={scope === "global" && activeTab === "update"}
                    releaseCheckRequest={releaseCheckRequest}
                    onReleaseCheckConsumed={consumeReleaseCheck}
                    onOpenMember={
                      onOpenMember &&
                      ((groupId, actorId) => {
                        if (settingsBeforeLeave.current()) onOpenMember(groupId, actorId);
                      })
                    }
                  />
                )}

                {activeTab === "developer" && (
                  <DeveloperTab
                    isDark={isDark}
                    groupId={groupId}
                    runtimeVersion={runtimeVersion}
                    runtimeBuildInfo={runtimeBuildInfo}
                    daemonVersion={daemonVersion}
                    runtimeInfoErr={runtimeInfoErr}
                    developerMode={developerMode}
                    savedDeveloperMode={savedDeveloperMode}
                    setDeveloperMode={setDeveloperMode}
                    terminalBacklogMiB={terminalBacklogMiB}
                    setTerminalBacklogMiB={setTerminalBacklogMiB}
                    terminalScrollbackLines={terminalScrollbackLines}
                    setTerminalScrollbackLines={setTerminalScrollbackLines}
                    peerRuntimeVisibility={peerRuntimeVisibility}
                    setPeerRuntimeVisibility={setPeerRuntimeVisibility}
                    assistantRuntimeVisibility={assistantRuntimeVisibility}
                    setAssistantRuntimeVisibility={setAssistantRuntimeVisibility}
                    obsBusy={obsBusy}
                    observabilityDirty={observabilityDirty}
                    onSaveObservability={handleSaveObservability}
                    debugSnapshot={debugSnapshot}
                    debugSnapshotErr={debugSnapshotErr}
                    debugSnapshotBusy={debugSnapshotBusy}
                    onLoadDebugSnapshot={loadDebugSnapshot}
                    onClearDebugSnapshot={clearDebugSnapshot}
                    logComponent={logComponent}
                    setLogComponent={setLogComponent}
                    logLines={logLines}
                    setLogLines={setLogLines}
                    logText={logText}
                    logErr={logErr}
                    logBusy={logBusy}
                    onLoadLogTail={loadLogTail}
                    onClearLogs={handleClearLogs}
                    registryBusy={registryBusy}
                    registryErr={registryErr}
                    registryResult={registryResult}
                    onPreviewRegistry={loadRegistryPreview}
                    onReconcileRegistry={handleReconcileRegistry}
                  />
                )}
              </Suspense>
            )}
            {saveFeedback?.context === saveContext && (
              <p
                role={saveFeedback.error ? "alert" : "status"}
                data-status-tone={saveFeedback.error ? "error" : "ok"}
                className={`text-sm ${saveFeedback.error ? "text-rose-700 dark:text-rose-300" : "text-[var(--color-accent-success)]"}`}
              >
                {saveFeedback.message}
              </p>
            )}
          </div>
        </div>
      </div>
      <PendingJumpNotice />
    </ModalFrame>
  );
}
