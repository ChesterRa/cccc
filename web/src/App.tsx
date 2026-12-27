import React, { Suspense, useCallback, useEffect, useMemo } from "react";
import i18n from "i18next";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { WindowNotLoaded } from "./components/PartNotLoaded";
import { DropOverlay } from "./components/DropOverlay";
const AppModals = lazyPart(
  () => import("./components/AppModals").then((m) => ({ default: m.AppModals })),
  () => <WindowNotLoaded onClose={closeAppModals} />,
);
import { ReleaseUpdateNotice, WebUpdateNotice } from "./components/app/WebUpdateNotice";
import { ConnectionNotice, GroupListNotice } from "./components/app/ConnectionNotice";
import { useCcccUnreachable } from "./hooks/useCcccUnreachable";
import { AppFeedback } from "./components/app/AppFeedback";
import { DaemonVersionNotice } from "./components/app/DaemonVersionNotice";
import { useCodexVoiceShell } from "./features/codexVoice/useCodexVoiceShell";
import { useChetAttention } from "./features/chet/useChetAttention";
import { VoiceMenuKey } from "./features/codexVoice/VoiceMenuKey";
import { VoiceStatusBar } from "./features/codexVoice/VoiceStatusBar";
import { AppShell } from "./components/app/AppShell";
import { useTextScale } from "./hooks/useTextScale";
import { useTheme } from "./hooks/useTheme";
import { useActorActions } from "./hooks/useActorActions";
import { useSelectedGroupRuntime } from "./hooks/useSelectedGroupRuntime";
import { useSSE } from "./hooks/useSSE";
import { useStartupInputRefresh } from "./hooks/useStartupInputRefresh";
import { useDragDrop } from "./hooks/useDragDrop";
import { useGroupActions } from "./hooks/useGroupActions";
import { useOrderedGroups } from "./hooks/useOrderedGroups";
import { useSwipeNavigation } from "./hooks/useSwipeNavigation";
import { useCrossGroupRecipients } from "./hooks/useCrossGroupRecipients";
import { useDeepLink } from "./hooks/useDeepLink";
import { useGlobalEvents } from "./hooks/useGlobalEvents";
import {
  VISUAL_VIEWPORT_BOX,
  VISUAL_VIEWPORT_BOX_ATTRIBUTE,
  useViewportHeight,
} from "./hooks/useViewportHeight";
import { useAppChrome } from "./hooks/useAppChrome";
import { useReleaseNotice } from "./hooks/useReleaseNotice";
import { useAppGroupLifecycle } from "./hooks/useAppGroupLifecycle";
import { useAppTabState } from "./hooks/useAppTabState";
import {
  useGroupStore,
  useUIStore,
  closeAppModals,
  useModalStore,
  useComposerStore,
  useFormStore,
  useObservabilityStore,
} from "./stores";
import { useChatOutboxStore } from "./stores/chatOutboxStore";
import { requestWorkspaceNavigation } from "./stores/workspaceNavigation";
import type { LedgerEvent } from "./types";
import type { ComposerMentionKind } from "./pages/chat/chatMentionSuggestions";
import { shouldMountAppModals } from "./utils/appLazyMount";
import { lazyPart } from "./utils/lazyPart";
import { publishCapabilityChanged } from "./utils/capabilityEvents";
import { filterVisibleRuntimeActors } from "./utils/runtimeVisibility";
import { getEffectiveComposerDestGroupId } from "./stores/useComposerStore";
import { getChatSession } from "./stores/useUIStore";
import { buildReplyComposerState } from "./utils/chatReply";
import { chetGeneration } from "./utils/chetIdentity";
import { useShallow } from "zustand/react/shallow";
import { useConnectWorkbench } from "./features/connect/useConnectWorkbench";
import { ConnectRemotePanel } from "./features/connect/ConnectRemotePanel";
import { PendingReplyProvider } from "./features/pendingReplies/PendingReplyProvider";
import { usePageSoundController } from "./features/pageSound/controller";
import { useComposerDraftKeep } from "./hooks/useComposerDraftKeep";
import { usePendingGroupTerminal } from "./features/groupTerminal/usePendingGroupTerminal";

// Body already reserves the top safe area. Keep this flow box inside the
// visual viewport; fixed overlays still use the complete VISUAL_VIEWPORT_BOX.
const APP_VIEWPORT_HEIGHT =
  "calc(var(--app-viewport-height, 100dvh) - env(safe-area-inset-top, 0px))";
const APP_VIEWPORT_BOX = {
  ...VISUAL_VIEWPORT_BOX,
  height: APP_VIEWPORT_HEIGHT,
  maxHeight: APP_VIEWPORT_HEIGHT,
};

// ============ Main App Component ============

export default function App({
  connectEmbedded = false,
  onOpenParentSidebar,
  embeddedAccountLabel,
}: {
  connectEmbedded?: boolean;
  embeddedAccountLabel?: string | null;
  onOpenParentSidebar?: () => void;
}) {
  // Theme
  const { theme, setTheme, isDark } = useTheme();
  const { textScale, setTextScale } = useTextScale();

  // Virtual keyboard viewport adjustment for mobile
  useViewportHeight();

  // Zustand stores
  const groups = useGroupStore((state) => state.groups);
  const groupsLoaded = useGroupStore((state) => state.groupsLoaded);
  const initialGroupsFailed = useGroupStore((state) => state.initialGroupsFailed);
  const archivedGroupIds = useGroupStore((state) => state.archivedGroupIds);
  const selectedGroupId = useGroupStore((state) => state.selectedGroupId);
  const groupDoc = useGroupStore((state) => state.groupDoc);
  const actors = useGroupStore((state) => state.actors);
  const internalRuntimeActorsByGroup = useGroupStore((state) => state.internalRuntimeActorsByGroup);
  const groupContext = useGroupStore((state) => state.groupContext);
  const groupSettings = useGroupStore((state) => state.groupSettings);
  const selectedGroupActorsHydrating = useGroupStore((state) => state.selectedGroupActorsHydrating);
  const selectedGroupActorStatusProvisional = useGroupStore(
    (state) => state.selectedGroupActorStatusProvisional,
  );
  const setSelectedGroupId = useGroupStore((state) => state.setSelectedGroupId);
  const setGroups = useGroupStore((state) => state.setGroups);
  const getGroupsSnapshot = useCallback(() => useGroupStore.getState().groups, []);
  const refreshGroups = useGroupStore((state) => state.refreshGroups);
  const refreshActors = useGroupStore((state) => state.refreshActors);
  const refreshInternalRuntimeActors = useGroupStore((state) => state.refreshInternalRuntimeActors);
  const loadGroup = useGroupStore((state) => state.loadGroup);
  const warmGroup = useGroupStore((state) => state.warmGroup);
  const openChatWindow = useGroupStore((state) => state.openChatWindow);
  const closeChatWindow = useGroupStore((state) => state.closeChatWindow);
  const reorderGroupsInSection = useGroupStore((state) => state.reorderGroupsInSection);
  const archiveGroup = useGroupStore((state) => state.archiveGroup);
  const restoreGroup = useGroupStore((state) => state.restoreGroup);

  const busy = useUIStore((s) => s.busy);
  const errorMsg = useUIStore((s) => s.errorMsg);
  const notice = useUIStore((s) => s.notice);
  const terminalViewShown = useUIStore(
    (s) => getChatSession(selectedGroupId, s.chatSessions).workView === "terminals",
  );
  const isTransitioning = useUIStore((s) => s.isTransitioning);
  const sidebarOpen = useUIStore((s) => s.sidebarOpen);
  const sidebarCollapsed = useUIStore((s) => s.sidebarCollapsed);
  const sidebarWidth = useUIStore((s) => s.sidebarWidth);
  const activeTab = useUIStore((s) => s.activeTab);
  const isSmallScreen = useUIStore((s) => s.isSmallScreen);
  const webReadOnly = useUIStore((s) => s.webReadOnly);
  const isWebAdmin = useUIStore((s) => s.isWebAdmin);
  const showError = useUIStore((s) => s.showError);
  const dismissError = useUIStore((s) => s.dismissError);
  const dismissNotice = useUIStore((s) => s.dismissNotice);
  const setSidebarOpen = useUIStore((s) => s.setSidebarOpen);
  const toggleSidebarCollapsed = useUIStore((s) => s.toggleSidebarCollapsed);
  const setSidebarWidth = useUIStore((s) => s.setSidebarWidth);
  const setActiveTab = useUIStore((s) => s.setActiveTab);
  const setShowScrollButton = useUIStore((s) => s.setShowScrollButton);
  const setChatUnreadCount = useUIStore((s) => s.setChatUnreadCount);
  const setSmallScreen = useUIStore((s) => s.setSmallScreen);
  const setWebReadOnly = useUIStore((s) => s.setWebReadOnly);
  const sseStatus = useUIStore((s) => s.sseStatus);

  const openModal = useModalStore((s) => s.openModal);
  const openSettingsTarget = useModalStore((s) => s.openSettingsTarget);
  const groupEditOpen = useModalStore((s) => s.modals.groupEdit);
  const searchOpen = useModalStore((s) => s.modals.search);
  const addActorOpen = useModalStore((s) => s.modals.addActor);
  const editingActor = useModalStore((s) => s.editingActor);
  const shouldRenderAppModals = useModalStore((s) =>
    shouldMountAppModals({
      modals: s.modals,
      recipientsEventId: s.recipientsEventId,
      presentationViewer: s.presentationViewer,
      presentationPin: s.presentationPin,
      editingActor: s.editingActor,
    }),
  );
  const peerRuntimeVisibility = useObservabilityStore((state) => state.peerRuntimeVisibility);
  const assistantRuntimeVisibility = useObservabilityStore(
    (state) => state.assistantRuntimeVisibility,
  );

  const {
    activeGroupId,
    destGroupId,
    replyTarget,
    setDestGroupId,
    setReplyTarget,
    setReplyToText,
  } = useComposerStore(
    useShallow((s) => ({
      activeGroupId: s.activeGroupId,
      destGroupId: s.destGroupId,
      replyTarget: s.replyTarget,
      setDestGroupId: s.setDestGroupId,
      setReplyTarget: s.setReplyTarget,
      setReplyToText: s.setReplyToText,
    })),
  );

  const { setEditGroupTitle, setEditGroupTopic, setDirSuggestions } = useFormStore(
    useShallow((s) => ({
      setEditGroupTitle: s.setEditGroupTitle,
      setEditGroupTopic: s.setEditGroupTopic,
      setDirSuggestions: s.setDirSuggestions,
    })),
  );
  const clearAllOutbox = useChatOutboxStore((state) => state.clearAll);

  // Actor actions hook
  const {
    getTermEpoch,
    toggleActorEnabled,
    relaunchActor,
    startNewActorSession,
    editActor,
    removeActor,
    openActorInbox,
  } = useActorActions(selectedGroupId);

  const [showMentionMenu, setShowMentionMenu] = React.useState(false);
  const [mentionFilter, setMentionFilter] = React.useState("");
  const [mentionKind, setMentionKind] = React.useState<ComposerMentionKind>("agent");
  const [mentionActorScope, setMentionActorScope] = React.useState<"selected" | "destination">(
    "selected",
  );
  // Group whose actors feed the `@` destination menu (set when typing `#group @`).
  // Decoupled from destGroupId so it never turns the message into a cross-send.
  const [mentionTargetGroupId, setMentionTargetGroupId] = React.useState<string>("");
  const [mentionSelectedIndex, setMentionSelectedIndex] = React.useState(0);
  const internalRuntimeActors = useMemo(
    () => internalRuntimeActorsByGroup[String(selectedGroupId || "").trim()] || [],
    [internalRuntimeActorsByGroup, selectedGroupId],
  );
  const refreshRuntimeActors = useCallback(
    async (groupIdArg?: string, opts?: { includeUnread?: boolean }) => {
      const gid = String(groupIdArg || selectedGroupId || "").trim();
      if (!gid) return;
      await refreshActors(gid, opts);
    },
    [refreshActors, selectedGroupId],
  );
  const visibleRuntimeActors = useMemo(
    () =>
      filterVisibleRuntimeActors(
        [
          ...actors,
          ...internalRuntimeActors.filter(
            (actor) =>
              !actors.some((existing) => String(existing.id || "") === String(actor.id || "")),
          ),
        ],
        { peerRuntimeVisibility, assistantRuntimeVisibility },
      ),
    [actors, internalRuntimeActors, peerRuntimeVisibility, assistantRuntimeVisibility],
  );

  useEffect(() => {
    const handlePageHide = () => clearAllOutbox();
    window.addEventListener("pagehide", handlePageHide);
    return () => {
      window.removeEventListener("pagehide", handlePageHide);
      clearAllOutbox();
    };
  }, [clearAllOutbox]);

  const {
    composerRef,
    fileInputRef,
    eventContainerRef,
    contentRef,
    activeTabRef,
    chatAtBottomRef,
    actorsRef,
    allTabs,
    handleTabChange,
    onNativeActorCreated,
  } = useAppTabState({
    activeTab,
    runtimeActors: visibleRuntimeActors,
    selectedGroupId,
    isSmallScreen,
    setActiveTab,
    setShowScrollButton,
    setChatUnreadCount,
  });

  useEffect(() => {
    const gid = String(selectedGroupId || "").trim();
    if (!gid) {
      return undefined;
    }
    // loadGroup already hydrates internal actors for a newly selected group.
    // Keep this interval as a freshness poll instead of duplicating that initial read.
    const interval = window.setInterval(() => {
      void refreshInternalRuntimeActors(gid);
    }, 60000);
    return () => window.clearInterval(interval);
  }, [selectedGroupId, refreshInternalRuntimeActors]);

  useStartupInputRefresh(String(selectedGroupId || "").trim());

  // Custom hooks
  const {
    connectStream,
    fetchContext,
    cleanup: cleanupSSE,
  } = useSSE({ activeTabRef, chatAtBottomRef, actorsRef });

  const { handleStartGroup, handleGroupControl, handleDeleteGroup } = useGroupActions();

  const computedSendGroupId = getEffectiveComposerDestGroupId(
    destGroupId,
    activeGroupId,
    selectedGroupId,
  );

  const { recipientActors, recipientActorsBusy, destGroupScopeLabel } = useCrossGroupRecipients({
    actors,
    groupDoc,
    selectedGroupId,
    composerGroupId: activeGroupId,
    sendGroupId: computedSendGroupId,
    mentionTargetGroupId,
    selectedGroupActorsHydrating,
  });
  const sendGroupId = computedSendGroupId;

  const startReply = React.useCallback(
    (ev: LedgerEvent) => {
      const replyComposerState = buildReplyComposerState(
        ev,
        selectedGroupId,
        actors,
        groupSettings,
        groupDoc?.group_id === selectedGroupId ? chetGeneration(groupDoc) : "",
      );
      if (!replyComposerState) {
        showError(i18n.t("chat:replyTargetUnavailable"));
        return;
      }

      if (replyComposerState.destGroupId) {
        setDestGroupId(replyComposerState.destGroupId);
      }
      setReplyToText(replyComposerState.toText);
      setReplyTarget(replyComposerState.replyTarget);
      requestAnimationFrame(() => composerRef.current?.focus());
    },
    [
      selectedGroupId,
      actors,
      composerRef,
      groupDoc,
      groupSettings,
      setDestGroupId,
      setReplyTarget,
      setReplyToText,
      showError,
    ],
  );

  // Message links need the Connect selection, which is created after the
  // access check below; startup routing reaches them through this forwarder.
  const parseUrlDeepLinkRef = React.useRef<() => void>(() => {});
  const parseUrlDeepLink = useCallback(() => parseUrlDeepLinkRef.current(), []);

  useGlobalEvents({
    refreshGroups,
    refreshActors: refreshRuntimeActors,
    selectedGroupId,
    refreshCapabilities: (groupId) => {
      publishCapabilityChanged(groupId);
    },
  });

  const {
    canManageGroups,
    webModeKnown,
    ccccHome,
    daemonVersionMismatch,
    dismissDaemonVersionMismatch,
    webUpdateAvailable,
    dismissWebUpdate,
    fetchDirSuggestions,
    refreshWebAccessSession,
  } = useAppChrome({
    parseUrlDeepLink,
    refreshGroups,
    setWebReadOnly,
    setSmallScreen,
    showError,
    setDirSuggestions,
    groupEditOpen,
    addActorOpen,
    editingActor,
    sseStatus,
  });
  // The same condition shows the Notifications settings where the page sound is chosen.
  usePageSoundController(webModeKnown && !webReadOnly && !connectEmbedded);
  // Unsent text of the signed-in credential survives a reload of this tab (private Web only).
  useComposerDraftKeep(webModeKnown && !webReadOnly && !connectEmbedded);
  const connect = useConnectWorkbench(!connectEmbedded && !webReadOnly, refreshWebAccessSession);
  const remoteSelected = Boolean(connect.selected);
  // A remote Group replaces the local workspace, so no local Group is shown.
  const shownGroupId = remoteSelected ? "" : selectedGroupId;
  // The list of waiting requests also replaces it, but the Group behind the list stays loaded
  // and connected, so returning keeps its view. Links and dropped files still treat that Group
  // as not shown: a link leaves the list for its Group, a dropped file is not added unseen.
  const pendingInboxOpen = useUIStore((state) => state.pendingInboxOpen);
  const localWorkspaceHidden = remoteSelected || pendingInboxOpen;
  const navigationGroupId = localWorkspaceHidden ? "" : selectedGroupId;
  const { selectLocal } = connect;
  const applyLocalGroup = useCallback(
    (groupId: string) => {
      selectLocal();
      useUIStore.getState().setPendingInboxOpen(false);
      setSelectedGroupId(groupId);
    },
    [selectLocal, setSelectedGroupId],
  );
  const { dropOverlayOpen, handleAppendComposerFiles, resetDragDrop, WEB_MAX_FILE_MB } =
    useDragDrop({ selectedGroupId: navigationGroupId });

  const {
    parseUrlDeepLink: parseMessageLink,
    openMessageWindow,
    selectGroup: showLocalGroup,
  } = useDeepLink({
    groups,
    groupsLoaded,
    setGroups,
    getGroupsSnapshot,
    selectedGroupId: navigationGroupId,
    setSelectedGroupId: applyLocalGroup,
    localWorkspaceHidden,
    setActiveTab,
    openChatWindow,
    showError,
  });
  parseUrlDeepLinkRef.current = parseMessageLink;

  const [pendingMember, setPendingMember] = React.useState<{
    groupId: string;
    actorId: string;
  } | null>(null);
  const openLocalMember = useCallback(
    (groupId: string, actorId: string) => {
      requestWorkspaceNavigation(() => {
        const modals = useModalStore.getState();
        modals.closeModal("settings");
        modals.setRecipientsModal(null);
        showLocalGroup(groupId);
        setPendingMember({ groupId, actorId });
      });
    },
    [showLocalGroup],
  );

  const { handleTouchStart, handleTouchEnd } = useSwipeNavigation({
    tabs: allTabs,
    activeTab,
    onTabChange: handleTabChange,
  });

  const { selectedGroupRunning, selectedGroupRuntimeStatus } = useSelectedGroupRuntime({
    groups,
    selectedGroupId,
    groupDoc,
    actors,
  });
  const orderedGroups = useOrderedGroups();

  const groupLabelById = useMemo(() => {
    const out: Record<string, string> = {};
    for (const g of groups || []) {
      const gid = String(g.group_id || "").trim();
      if (!gid) continue;
      const title = String(g.title || "").trim();
      out[gid] = title || gid;
    }
    return out;
  }, [groups]);

  const hasReplyTarget = !!replyTarget;

  useAppGroupLifecycle({
    selectedGroupId: shownGroupId,
    destGroupId,
    sendGroupId,
    hasReplyTarget,
    setDestGroupId,
    fileInputRef,
    resetDragDrop,
    setActiveTab,
    closeChatWindow,
    loadGroup,
    connectStream,
    cleanupSSE,
  });

  // Wait for that Group's member list before locating a member, since IDs can
  // repeat in different Groups.
  useEffect(() => {
    if (!pendingMember) return;
    const inTargetGroup = navigationGroupId === pendingMember.groupId;
    if (inTargetGroup && selectedGroupActorsHydrating) return;
    setPendingMember(null);
    if (
      inTargetGroup &&
      !selectedGroupActorStatusProvisional &&
      visibleRuntimeActors.some((actor) => actor.id === pendingMember.actorId)
    ) {
      useUIStore.getState().revealTerminal(pendingMember.groupId, pendingMember.actorId);
    }
  }, [
    navigationGroupId,
    pendingMember,
    selectedGroupActorStatusProvisional,
    selectedGroupActorsHydrating,
    visibleRuntimeActors,
  ]);
  // A command brought from Chet's panel opens its Group's terminal once that Group is visible.
  const openGroupTerminal = usePendingGroupTerminal(navigationGroupId, showLocalGroup);

  const voiceAllowed = !webReadOnly && canManageGroups && !connectEmbedded;
  const codexVoice = useCodexVoiceShell(voiceAllowed, { openMessage: openMessageWindow });
  // Chet takes no work after a failed start or while saved settings wait for a restart.
  const chetAttention = useChetAttention(
    codexVoice.controller,
    Boolean(codexVoice.chet.status?.start_problem || codexVoice.chet.status?.restart_required),
  );
  const showChetAttention = voiceAllowed && chetAttention;
  const voiceMenuKey = voiceAllowed ? (
    <div className="shrink-0 border-r border-[var(--glass-border-subtle)] md:hidden">
      <VoiceMenuKey controller={codexVoice.controller} onOpenPanel={codexVoice.openCallPanel} />
    </div>
  ) : null;
  const voiceStatusBar =
    voiceAllowed && codexVoice.controller.isEngaged ? (
      <div className="shrink-0 md:hidden">
        <VoiceStatusBar controller={codexVoice.controller} />
      </div>
    ) : null;
  // Whole-host figures are for a confirmed administrator of this private Web. Settings access
  // alone is not enough: a remote Web that still awaits its first administrator grants it.
  const hostStatusAllowed = webModeKnown && !webReadOnly && isWebAdmin === true && !connectEmbedded;
  const releaseUpdate = useReleaseNotice(
    webModeKnown && !webReadOnly && isWebAdmin === true,
    sseStatus,
    showError,
  );
  // An embedded workbench has its own reconnecting page around it. A failed check on this CCCC
  // says nothing about the contents of a remote Group shown here.
  const ccccUnreachable = useCcccUnreachable(
    !connectEmbedded && !!shownGroupId && sseStatus !== "connected",
  );
  // Keep the action reachable when the local list itself is out of view.
  const groupListNotice =
    initialGroupsFailed &&
    !notice?.retriesGroupList &&
    !remoteSelected &&
    (connectEmbedded || sidebarCollapsed || (isSmallScreen && !sidebarOpen));
  const hasNotice = Boolean(
    ccccUnreachable ||
    groupListNotice ||
    daemonVersionMismatch ||
    webUpdateAvailable ||
    releaseUpdate.notice,
  );
  const topNoticeRef = React.useRef<HTMLDivElement>(null);
  const [topNoticeHeight, setTopNoticeHeight] = React.useState(0);

  const offsetMobileHeader = hasNotice && isSmallScreen;
  React.useLayoutEffect(() => {
    if (!hasNotice) {
      setTopNoticeHeight(0);
      return;
    }
    const notice = topNoticeRef.current;
    if (!notice) return;
    const update = () => setTopNoticeHeight(notice.getBoundingClientRect().height);
    update();
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(update);
    observer?.observe(notice);
    window.addEventListener("resize", update);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", update);
    };
  }, [hasNotice]);

  // The notice row pushes the whole shell down on every screen size; feedback layers that are
  // fixed to the viewport add this height to stay below the shell's top controls.
  const appViewportStyle = {
    ...APP_VIEWPORT_BOX,
    ...(hasNotice ? { "--app-top-notice-height": `${topNoticeHeight}px` } : {}),
    ...(offsetMobileHeader
      ? {
          "--app-mobile-header-top": `calc(env(safe-area-inset-top, 0px) + ${topNoticeHeight}px)`,
          "--app-mobile-header-height": "48px",
          "--app-mobile-header-inset": "0px",
        }
      : {}),
  } as React.CSSProperties;

  return (
    <div
      className={`relative min-h-0 w-full overflow-hidden bg-[var(--color-body-bg)] text-[var(--color-text-primary)] ${hasNotice ? "grid grid-rows-[auto_minmax(0,1fr)]" : ""}`}
      style={appViewportStyle}
      {...{ [VISUAL_VIEWPORT_BOX_ATTRIBUTE]: "" }}
    >
      {hasNotice ? (
        <div
          ref={topNoticeRef}
          className="relative z-10 min-h-0 overflow-y-auto overscroll-contain"
          style={{
            maxHeight: "max(4.5rem, min(14rem, calc(var(--app-viewport-height, 100dvh) - 200px)))",
          }}
        >
          {ccccUnreachable ? (
            <ConnectionNotice />
          ) : groupListNotice ? (
            <GroupListNotice />
          ) : daemonVersionMismatch ? (
            <DaemonVersionNotice
              difference={daemonVersionMismatch}
              onDismiss={dismissDaemonVersionMismatch}
            />
          ) : webUpdateAvailable ? (
            <WebUpdateNotice onDismiss={dismissWebUpdate} />
          ) : releaseUpdate.notice ? (
            <ReleaseUpdateNotice
              notice={releaseUpdate.notice}
              onOpenUpdate={() =>
                openSettingsTarget({ scope: "global", tab: "update", checkRelease: true })
              }
              onDismiss={releaseUpdate.dismiss}
            />
          ) : null}
        </div>
      ) : null}

      <PendingReplyProvider
        enabled={webModeKnown && !webReadOnly && (!connectEmbedded || groupsLoaded)}
        embedded={connectEmbedded}
        groupIds={orderedGroups.map((group) => group.group_id)}
      >
        <AppShell
          codexVoice={codexVoice}
          connectEmbedded={connectEmbedded}
          connect={connectEmbedded ? undefined : connect}
          remoteWorkspace={
            remoteSelected ? (
              <ConnectRemotePanel
                workbench={connect}
                onOpenSidebar={() => setSidebarOpen(true)}
                chetAttention={showChetAttention}
                voiceMenuKey={voiceMenuKey}
                voiceStatusBar={voiceStatusBar}
              />
            ) : undefined
          }
          canUseVoice={voiceAllowed}
          chetAttention={showChetAttention}
          voiceMenuKey={voiceMenuKey}
          voiceStatusBar={voiceStatusBar}
          onOpenGroupTerminal={openGroupTerminal}
          onOpenMessage={openMessageWindow}
          orderedGroups={orderedGroups}
          archivedGroupIds={archivedGroupIds}
          selectedGroupId={selectedGroupId}
          groupDoc={groupDoc}
          groupContext={groupContext}
          actors={actors}
          runtimeActors={visibleRuntimeActors}
          recipientActors={recipientActors}
          recipientActorsBusy={recipientActorsBusy}
          destGroupScopeLabel={destGroupScopeLabel}
          busy={busy}
          isTransitioning={isTransitioning}
          sidebarOpen={sidebarOpen}
          sidebarCollapsed={sidebarCollapsed}
          sidebarWidth={sidebarWidth}
          isDark={isDark}
          isSmallScreen={isSmallScreen}
          webReadOnly={webReadOnly}
          selectedGroupRunning={selectedGroupRunning}
          selectedGroupRuntimeStatus={selectedGroupRuntimeStatus}
          selectedGroupActorsHydrating={selectedGroupActorsHydrating}
          selectedGroupActorStatusProvisional={selectedGroupActorStatusProvisional}
          theme={theme}
          textScale={textScale}
          sseStatus={sseStatus}
          groupLabelById={groupLabelById}
          mentionFilter={mentionFilter}
          mentionKind={mentionKind}
          mentionActorScope={mentionActorScope}
          mentionSelectedIndex={mentionSelectedIndex}
          showMentionMenu={showMentionMenu}
          composerRef={composerRef}
          fileInputRef={fileInputRef}
          eventContainerRef={eventContainerRef}
          contentRef={contentRef}
          chatAtBottomRef={chatAtBottomRef}
          onThemeChange={setTheme}
          onTextScaleChange={setTextScale}
          onSelectGroup={showLocalGroup}
          onWarmGroup={(gid) => void warmGroup(gid)}
          onCreateGroup={
            !webReadOnly && canManageGroups
              ? () => {
                  openModal("createGroup");
                  void fetchDirSuggestions();
                }
              : undefined
          }
          onCloseSidebar={() => setSidebarOpen(false)}
          onToggleSidebar={toggleSidebarCollapsed}
          onResizeSidebar={setSidebarWidth}
          onReorderGroupsInSection={reorderGroupsInSection}
          onArchiveGroup={archiveGroup}
          onRestoreGroup={restoreGroup}
          onControlGroup={handleGroupControl}
          onDeleteGroup={handleDeleteGroup}
          onOpenSidebar={onOpenParentSidebar || (() => setSidebarOpen(true))}
          onOpenGroupEdit={
            canManageGroups
              ? () => {
                  if (groupDoc) {
                    setEditGroupTitle(groupDoc.title || "");
                    setEditGroupTopic(groupDoc.topic || "");
                    openModal("groupEdit");
                  }
                }
              : undefined
          }
          searchOpen={searchOpen && !isSmallScreen}
          onOpenSearch={() => {
            // Search is a mode of the message area; the header button opens and closes it.
            if (useModalStore.getState().modals.search)
              useModalStore.getState().closeModal("search");
            else openModal("search");
          }}
          onOpenContext={() => {
            if (selectedGroupId && !groupContext) void fetchContext(selectedGroupId);
            openModal("context");
          }}
          onStartGroup={handleStartGroup}
          onOpenSettings={() => openModal("settings")}
          canAccessAccount={canManageGroups}
          hostStatusAllowed={hostStatusAllowed}
          accountLabel={connectEmbedded ? embeddedAccountLabel : connect.accountLabel}
          onOpenAccount={() => openSettingsTarget({ scope: "global", tab: "account" })}
          onOpenPhoneAccess={() => openSettingsTarget({ scope: "global", tab: "webAccess" })}
          onOpenMobileMenu={() => openModal("mobileMenu")}
          appendComposerFiles={handleAppendComposerFiles}
          setMentionFilter={setMentionFilter}
          setMentionKind={setMentionKind}
          setMentionActorScope={setMentionActorScope}
          setMentionTargetGroupId={setMentionTargetGroupId}
          setMentionSelectedIndex={setMentionSelectedIndex}
          setShowMentionMenu={setShowMentionMenu}
          getTermEpoch={getTermEpoch}
          onToggleActorEnabled={toggleActorEnabled}
          onRelaunchActor={relaunchActor}
          onNewActorSession={startNewActorSession}
          onEditActor={editActor}
          onRemoveActor={removeActor}
          onOpenActorInbox={openActorInbox}
          onRefreshActors={refreshRuntimeActors}
          onTouchStart={handleTouchStart}
          onTouchEnd={handleTouchEnd}
        />
      </PendingReplyProvider>

      <AppFeedback
        webReadOnly={webReadOnly}
        errorMsg={errorMsg}
        notice={notice?.composerGroupId ? null : notice}
        terminalView={terminalViewShown}
        dismissError={dismissError}
        dismissNotice={dismissNotice}
      />

      {shouldRenderAppModals ? (
        <ErrorBoundary overlay>
          <Suspense fallback={null}>
            <AppModals
              codexVoice={codexVoice}
              voiceHeaderKey={voiceAllowed}
              isDark={isDark}
              theme={theme}
              textScale={textScale}
              readOnly={webReadOnly}
              notificationsAllowed={webModeKnown && !webReadOnly && !connectEmbedded}
              ccccHome={ccccHome}
              composerRef={composerRef}
              onStartReply={startReply}
              onNativeActorCreated={onNativeActorCreated}
              onSelectGroup={showLocalGroup}
              onOpenMember={openLocalMember}
              onThemeChange={setTheme}
              onTextScaleChange={setTextScale}
              onDeleteGroup={handleDeleteGroup}
              fetchContext={fetchContext}
              canManageGroups={canManageGroups}
              hostStatusAllowed={hostStatusAllowed}
              accountLabel={connectEmbedded ? embeddedAccountLabel : connect.accountLabel}
            />
          </Suspense>
        </ErrorBoundary>
      ) : null}

      <DropOverlay isOpen={dropOverlayOpen} isDark={isDark} maxFileMb={WEB_MAX_FILE_MB} />
    </div>
  );
}
