// ChatTab is the main chat page component.
// Refactored to use useChatTab hook for business logic, reducing prop drilling.

import {
  Suspense,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type MutableRefObject,
  type RefObject,
} from "react";
import { ChevronDownIcon, ChevronUpIcon, InfoIcon } from "../../components/Icons";
import {
  Actor,
  GroupRuntimeStatus,
  LedgerEvent,
  PresentationMessageRef,
  TaskMessageRef,
  VoiceDocumentMessageRef,
  isBrowserWebModelRuntime,
} from "../../types";
import { actorGenerationIdentity } from "../../utils/actorIdentity";
import {
  currentReplyAttention,
  pausedStartup,
  sameTerminalNotice,
} from "../../utils/currentReplyErrors";
import { reportedStartupWait } from "../../utils/terminalProgramStatus";
import { hasPendingActorSwitch } from "../../features/runtimeSwitch/runtimeSwitchState";
import { VirtualMessageList } from "../../components/VirtualMessageList";
import { AttachmentLightbox } from "../../components/messageBubble/AttachmentLightbox";
import { getReadingTopAnchorOffset } from "../../components/virtualMessageListAnchorRestore";
import { PendingReplyEditingContext } from "../../components/messageBubble/PendingReplyEditingContext";
import { LivePendingStatusContext } from "../../features/pendingReplies/liveStatusContext";
import { MessagePathContext } from "../../components/messageBubble/messagePathContext";
import { pendingIndicator } from "../../features/pendingReplies/indicator";
import { useNewsSeen } from "../../features/pendingReplies/useNewsSeen";
import { useVisiblePendingSummary } from "../../features/pendingReplies/useVisiblePendingSummary";
import { useLivePendingStatuses } from "../../features/pendingReplies/useLivePendingStatuses";
import { PanelNotLoaded } from "../../components/PartNotLoaded";
import { ChangesNotLoaded } from "../../components/workspace/ChangesNotLoaded";
import { lazyPart } from "../../utils/lazyPart";
import { NotificationPrompt } from "../../features/pushNotifications/NotificationPrompt";
import { useNotificationPromptOffer } from "../../features/pushNotifications/useNotificationPromptOffer";
import { classNames } from "../../utils/classNames";
import { buttonVariants } from "../../components/ui/button-variants";
import { framedTouchTextKey } from "../../components/ui/toolbarKey";
import { ChatComposer } from "./ChatComposer";
import { ComposerFailedSends } from "./ComposerFailedSends";
import { ChatFilterTabs } from "./ChatFilterTabs";
import { ChatAttachmentList } from "./ChatAttachmentList";
import { forgetAttachmentListReturns } from "../../hooks/chat/useAttachmentMessages";
import { TaskViewBanner } from "../../features/taskView/TaskViewBanner";
import { useTaskView, useTaskViewStore } from "../../features/taskView/taskViewStore";
import { usePinnedIds } from "../../features/pins/pinStore";
import {
  GroupWorkArea,
  type ComposerCompactState,
  type RuntimeActorRenderer,
} from "./GroupWorkArea";
import { WorkViewComposerSlot } from "./WorkViewComposerSlot";
import { RuntimeDock } from "./RuntimeDock";
import { ChatSenderFilter } from "./ChatSenderFilter";
import { pinnedEmptyKey } from "../../hooks/chat/chatMessageFilters";
import { starterFits, startersReachForeman } from "../../hooks/chat/chatStarters";
import { useChatTab } from "../../hooks/useChatTab";
import { QuickAddAgents } from "./QuickAddAgents";
import { MemberTerminalNotices } from "./MemberTerminalNotices";
import { useTranslation } from "react-i18next";
import { useShallow } from "zustand/react/shallow";
import {
  useComposerStore,
  useGroupStore,
  useModalStore,
  useObservabilityStore,
  useUIStore,
} from "../../stores";
import { type ChatScrollSnapshot, getChatSession } from "../../stores/useUIStore";
import { requestWorkspaceNavigation } from "../../stores/workspaceNavigation";
import { selectChatBucketState, type ChatWindowMode } from "../../stores/groupStoreCore";
import { externalMessageNavigationCount } from "../../stores/chatMessageNavigation";
import { findPresentationSlot } from "../../utils/presentation";
import { buildPresentationRefForSlot } from "../../utils/presentationRefs";
import { clearPresentationSlot } from "../../services/api";
import { formatDaemonError } from "../../utils/daemonErrorText";
import { ResizableSidePanel } from "../../components/layout/ResizableSidePanel";
import { MOBILE_APP_HEADER_HEIGHT_PX } from "../../utils/responsiveLayout";
import { useMediaQuery } from "../../hooks/useMediaQuery";
import { useShortTouchViewport } from "../../hooks/useShortTouchViewport";
import { useMobileReadingChrome } from "../../hooks/useMobileReadingChrome";
import { useKeepInlineReplyVisible } from "../../hooks/useKeepInlineReplyVisible";
import {
  chatWebModelDeliveryStatuses,
  latestWebModelDeliveryStatusNeedingAppPermissionHint,
} from "../../utils/webModelDeliveryStatus";
import {
  CHATGPT_APP_PERMISSION_HINT_DISMISSED_EVENT,
  dismissChatGptAppPermissionHint,
  readChatGptAppPermissionHintDismissed,
} from "../../utils/chatGptAppPermissionHint";
import { useRuntimeDockWorkCards } from "./useRuntimeDockWorkCards";
import { useRuntimeDockHeight } from "./useRuntimeDockHeight";
import { useWorkspaceTabChoice } from "./useWorkspaceTabChoice";
import { usePreloadQuickReplyTemplates } from "../../features/quickReplies/templateStore";
import { type ComposerMentionKind } from "./chatMentionSuggestions";
import { useWorkspaceFiles } from "../../components/workspace/useWorkspaceFiles";
import { WorkspaceFilesTrigger } from "../../components/workspace/WorkspaceFilesTrigger";
import { useSidePanelSelection } from "../../hooks/useSidePanelSelection";
import { ResourcePanelTrigger } from "../../components/resourcePanel/ResourcePanelTrigger";
import {
  type ClosedEntry,
  type PresentationResource,
  useGroupResourcePanel,
  useResourcePanelStore,
} from "../../stores/useResourcePanelStore";
import type { WorkspaceOpenFileOptions } from "../../components/workspace/useWorkspaceEditor";
import { ensurePresentation } from "../../utils/presentation";
import { PresentationTrigger } from "../../components/presentation/PresentationTrigger";
import { MobilePresentationSurface } from "../../components/presentation/MobilePresentationSurface";
import { useGroupTerminalAvailable } from "../../features/groupTerminal/groupTerminalAccess";
import {
  useGroupTerminal,
  useGroupTerminalStore,
} from "../../features/groupTerminal/groupTerminalStore";

// The filter's 44px content row has a 1px bottom border.
const MOBILE_READING_CHROME_HEIGHT_PX = MOBILE_APP_HEADER_HEIGHT_PX + 45;

const PresentationRail = lazyPart(() =>
  import("../../components/presentation/PresentationRail").then((module) => ({
    default: module.PresentationRail,
  })),
);
const WorkspaceFilesPanel = lazyPart(() =>
  import("../../components/workspace/WorkspaceFilesPanel").then((module) => ({
    default: module.WorkspaceFilesPanel,
  })),
);
const MessageSearch = lazyPart(
  () =>
    import("../../components/MessageSearch").then((module) => ({ default: module.MessageSearch })),
  PanelNotLoaded,
);
const WorkspaceViewer = lazyPart(
  () =>
    import("../../components/workspace/WorkspaceViewer").then((module) => ({
      default: module.WorkspaceViewer,
    })),
  ChangesNotLoaded,
);
function ResourcePanelNotLoaded({ groupId }: { groupId: string }) {
  const { open } = useGroupResourcePanel(groupId);
  const setOpen = useResourcePanelStore((state) => state.setOpen);
  return <PanelNotLoaded isOpen={open} onClose={() => setOpen(groupId, false)} />;
}
const ResourcePanel = lazyPart(
  () =>
    import("../../components/resourcePanel/ResourcePanel").then((module) => ({
      default: module.ResourcePanel,
    })),
  ResourcePanelNotLoaded,
);
const SetupChecklist = lazyPart(() =>
  import("./SetupChecklist").then((module) => ({ default: module.SetupChecklist })),
);

const EMPTY_PRESENTATION_ATTENTION: Record<string, boolean> = {};
function ChatLazyFallback({ className }: { className?: string }) {
  return <div className={classNames("min-h-0", className)} />;
}

function ChatGptAppPermissionNotice({ onDismiss }: { onDismiss: () => void }) {
  const { t } = useTranslation("chat");
  // Framed like the notification offer above the composer, with the same key.
  return (
    <div className="flex-shrink-0 px-2 pb-1.5 sm:px-2.5">
      <div
        className="chat-reading-width mx-auto flex max-w-5xl items-start gap-2.5 rounded-lg border border-[var(--color-border-primary)] bg-[var(--color-bg-elevated)] px-3 py-2 text-xs leading-5 text-[var(--color-text-primary)] shadow-sm"
        role="status"
        aria-live="polite"
      >
        <InfoIcon size={16} className="mt-0.5 shrink-0" aria-hidden="true" />
        <div className="min-w-0 flex-1">{t("webModelDelivery.permissionHint")}</div>
        <button
          type="button"
          onClick={onDismiss}
          className={buttonVariants({ variant: "ghost", size: "sm" })}
          data-lcd-key
        >
          {t("webModelDelivery.permissionHintDismiss")}
        </button>
      </div>
    </div>
  );
}

export interface ChatTabProps {
  // UI configuration
  isDark: boolean;
  isSmallScreen: boolean;
  readOnly?: boolean;
  /** The viewer may create a Group, so the empty chat can offer it. */
  canCreateGroup?: boolean;
  mobileAppHeaderReserved?: boolean;
  /** The app header shows the realtime voice key, so narrow phones move Presentation into ⋮. */
  voiceHeaderKey?: boolean;
  onMobileReadingHiddenChange?: (hidden: boolean) => void;
  onMobileReadingOverlayChange?: (overlay: boolean) => void;

  // Core data (must be passed from App)
  selectedGroupId: string;
  selectedGroupRunning: boolean | null;
  /** The selected Group's runtime as the top bar reads it. */
  selectedGroupRuntimeStatus?: GroupRuntimeStatus | null;
  selectedGroupActorsHydrating: boolean;
  selectedGroupActorStatusProvisional: boolean;
  groupLabelById: Record<string, string>;
  actors: Actor[];
  runtimeActors: Actor[];
  renderRuntimeActor: RuntimeActorRenderer;
  workControlsHost?: HTMLElement | null;
  sidePanelControlsHost?: HTMLElement | null;

  // Recipient actors for cross-group messaging
  recipientActors: Actor[];
  recipientActorsBusy?: boolean;
  destGroupScopeLabel?: string;
  mentionFilter?: string;
  mentionKind?: ComposerMentionKind;
  mentionActorScope?: "selected" | "destination";

  // Refs (shared with App for external interactions)
  scrollRef: MutableRefObject<HTMLDivElement | null>;
  composerRef: RefObject<HTMLTextAreaElement | null>;
  fileInputRef: RefObject<HTMLInputElement | null>;

  // Refs for scroll state (shared with App)
  chatAtBottomRef?: MutableRefObject<boolean>;

  // File handling (from useDragDrop)
  appendComposerFiles: (files: File[], folders?: readonly string[]) => void;

  // Group actions (from useGroupActions)
  onStartGroup: () => void;

  // Mention menu state (local state in App)
  showMentionMenu: boolean;
  setShowMentionMenu: React.Dispatch<React.SetStateAction<boolean>>;
  mentionSelectedIndex: number;
  setMentionSelectedIndex: React.Dispatch<React.SetStateAction<number>>;
  setMentionFilter: React.Dispatch<React.SetStateAction<string>>;
  setMentionKind: React.Dispatch<React.SetStateAction<ComposerMentionKind>>;
  setMentionActorScope: React.Dispatch<React.SetStateAction<"selected" | "destination">>;
  setMentionTargetGroupId: React.Dispatch<React.SetStateAction<string>>;
}

export function ChatTab({
  isDark,
  isSmallScreen,
  readOnly,
  canCreateGroup = false,
  mobileAppHeaderReserved = false,
  voiceHeaderKey = false,
  onMobileReadingHiddenChange,
  onMobileReadingOverlayChange,
  selectedGroupId,
  selectedGroupRunning,
  selectedGroupRuntimeStatus = null,
  selectedGroupActorsHydrating,
  selectedGroupActorStatusProvisional,
  groupLabelById,
  actors,
  runtimeActors,
  renderRuntimeActor,
  workControlsHost = null,
  sidePanelControlsHost = null,
  recipientActors,
  recipientActorsBusy,
  destGroupScopeLabel,
  mentionFilter,
  mentionKind,
  mentionActorScope,
  scrollRef,
  composerRef,
  fileInputRef,
  chatAtBottomRef,
  appendComposerFiles,
  onStartGroup,
  showMentionMenu,
  setShowMentionMenu,
  mentionSelectedIndex,
  setMentionSelectedIndex,
  setMentionFilter,
  setMentionKind,
  setMentionActorScope,
  setMentionTargetGroupId,
}: ChatTabProps) {
  usePreloadQuickReplyTemplates(!readOnly);
  const shortTouchViewport = useShortTouchViewport();
  const [composerInputFocused, setComposerInputFocused] = useState(false);
  const [mentionTriggerIndex, setMentionTriggerIndex] = useState<number | null>(null);
  const [inlineReplyEditor, setInlineReplyEditor] = useState<string | null>(null);
  const updateInlineReplyFocus = useCallback((editorId: string, focused: boolean) => {
    setInlineReplyEditor((current) => (focused ? editorId : current === editorId ? null : current));
  }, []);
  const [shortVisualViewport, setShortVisualViewport] = useState(
    () =>
      typeof window !== "undefined" && (window.visualViewport?.height ?? window.innerHeight) < 500,
  );
  useEffect(() => {
    const viewport = window.visualViewport;
    const update = () => setShortVisualViewport((viewport?.height ?? window.innerHeight) < 500);
    update();
    viewport?.addEventListener("resize", update);
    window.addEventListener("resize", update);
    return () => {
      viewport?.removeEventListener("resize", update);
      window.removeEventListener("resize", update);
    };
  }, []);
  const hideDockForKeyboard =
    (isSmallScreen || shortTouchViewport) &&
    (composerInputFocused || inlineReplyEditor !== null) &&
    shortVisualViewport &&
    !mobileAppHeaderReserved;
  const selectedGroupActorsSettled =
    !selectedGroupActorsHydrating && !selectedGroupActorStatusProvisional;
  // Use the refactored hook for business logic
  const {
    // Chat state
    chatMessages,
    suggestionSourceMessages,
    liveWorkEvents,
    hasAnyChatMessages,
    chatFilter,
    setChatFilter,
    chatSenderFilter,
    setChatSenderFilter,
    senderHistoryError,
    retrySenderHistory,
    pinnedActive,
    attachmentsActive,
    loadedEvents,
    pinnedError,
    pinnedUnavailable,
    retryPinned,
    pinnedTabOffered,
    taskView,
    prefixOnlyDraft,
    taskViewLoading,
    taskViewError,
    taskViewTruncated,
    taskViewContextIncomplete,
    retryTaskView,
    toggleMessagePin,
    viewMessageContext,
    chatViewKey,
    chatWindowProps,
    chatInitialScrollTargetId,
    chatInitialScrollAnchorId,
    chatInitialScrollAnchorOffsetPx,
    chatInitialScrollOffsetPx,
    chatInitialScrollHighlight,
    liveJumpActive,
    highlightVisibleMessageRef,
    chatHighlightEventId,
    isLoadingHistory,
    hasMoreHistory,
    userHistoryCursor,
    loadMoreHistory,
    chatEmptyState,

    // UI state
    busy,
    sendInFlight,
    uploadInFlight,
    stopUploadWaiting,
    showScrollButton,
    chatUnreadCount,
    sendScrollRequest,
    consumeSendScrollRequest,

    // Setup checklist
    showSetupCard,
    needsScope,
    needsActors,
    needsStart,
    needsNativeResume,
    nativeResumeActorId,

    // Composer state
    setComposerText,
    composerGroupMentionTokens,
    setComposerGroupMentionTokens,
    composerAgentMentionTokens,
    setComposerAgentMentionTokens,
    composerFiles,
    removeComposerFile,
    replyTarget,
    quotedPresentationRef,
    quotedVoiceDocumentRef,
    cancelReply,
    clearQuotedPresentationRef,
    setQuotedVoiceDocumentRef,
    clearQuotedVoiceDocumentRef,
    toTokens,
    unavailableRecipients,
    toggleRecipient,
    clearRecipients,
    messageMode,
    setMessageMode,
    destGroupId,
    setDestGroupId,
    composerGroupSettled,
    composerRouteGroups,
    mentionSuggestions,
    connectMentionStatus,
    slashCommands,

    // Agent state
    agentStates,
    taskById,

    // Actions
    sendMessage,
    copyMessageLink,
    startReply,
    showRecipients,
    relayMessage,
    openSourceMessage,
    returnToLatest,
    restoreChatPlace,
    handleScrollButtonClick,
    returnToLatestByButton,
    handleScrollChange,
    onContextReady,
    onReachedContextEnd,
    onLoadNewerContext,
    handleScrollSnapshot,
    addAgent,
  } = useChatTab({
    selectedGroupId,
    selectedGroupRunning,
    selectedGroupRuntimeStatus,
    selectedGroupActorsSettled,
    actors,
    recipientActors,
    showMentionMenu: showMentionMenu && !readOnly,
    mentionFilter,
    mentionKind,
    mentionActorScope,
    mentionTriggerIndex,
    composerRef,
    fileInputRef,
    chatAtBottomRef,
    scrollRef,
  });

  const messageGroupLabelById = groupLabelById;

  const { t } = useTranslation("chat");
  const groupPresentation = useGroupStore((state) => state.groupPresentation);
  const setGroupPresentation = useGroupStore((state) => state.setGroupPresentation);
  const presentationViewer = useModalStore((state) => state.presentationViewer);
  const setPresentationViewer = useModalStore((state) => state.setPresentationViewer);
  const setPresentationPin = useModalStore((state) => state.setPresentationPin);
  const clearPresentationSlotAttention = useModalStore(
    (state) => state.clearPresentationSlotAttention,
  );
  const openContextTask = useModalStore((state) => state.openContextTask);
  const closeTaskView = useTaskViewStore((state) => state.close);
  const mobileSurface = useUIStore((state) =>
    selectedGroupId
      ? getChatSession(selectedGroupId, state.chatSessions).mobileSurface
      : "messages",
  );
  // The view on screen, messages or terminals; a member key switches it for the Group.
  const displayedView = useUIStore((state) =>
    selectedGroupId ? getChatSession(selectedGroupId, state.chatSessions).workView : "messages",
  );
  // The terminals view hides the composer until the key at the end of its member bar opens
  // it, one Group at a time. A recording, a send or an open menu keeps it in view, and a new
  // attachment, reply or quote opens it to show what arrived; a waiting draft marks the key.
  const [composerOpenGroup, setComposerOpenGroup] = useState<string | null>(null);
  const [composerHold, setComposerHold] = useState<{ groupId: string; held: boolean } | null>(null);
  const terminalComposerOpen = Boolean(selectedGroupId) && composerOpenGroup === selectedGroupId;
  const composerHeld =
    (composerHold?.groupId === selectedGroupId && composerHold.held) ||
    Boolean(busy) ||
    Boolean(sendInFlight) ||
    Boolean(uploadInFlight);
  const groupTerminalAvailable = useGroupTerminalAvailable() && !readOnly && !!selectedGroupId;
  // Only where the member bar, and so the key, is shown.
  const terminalDockShown =
    displayedView === "terminals" && (runtimeActors.length > 0 || groupTerminalAvailable);
  const composerHidden = terminalDockShown && !readOnly && !terminalComposerOpen && !composerHeld;
  const draftText = useComposerStore((state) => state.composerText);
  const composerWaiting =
    Boolean(draftText.trim()) ||
    composerFiles.length > 0 ||
    Boolean(replyTarget) ||
    Boolean(quotedPresentationRef) ||
    Boolean(quotedVoiceDocumentRef);
  const arrivalKey = (value: unknown) => (value ? JSON.stringify(value) : "");
  const arrivalsRef = useRef({
    group: selectedGroupId,
    settled: composerGroupSettled,
    files: composerFiles.length,
    reply: arrivalKey(replyTarget),
    presentation: arrivalKey(quotedPresentationRef),
    voice: arrivalKey(quotedVoiceDocumentRef),
  });
  useEffect(() => {
    const before = arrivalsRef.current;
    const now = {
      group: selectedGroupId,
      settled: composerGroupSettled,
      files: composerFiles.length,
      reply: arrivalKey(replyTarget),
      presentation: arrivalKey(quotedPresentationRef),
      voice: arrivalKey(quotedVoiceDocumentRef),
    };
    arrivalsRef.current = now;
    // Showing a Group loads its saved draft: only what arrives once it has settled opens it.
    if (!before.settled || !now.settled || before.group !== now.group) return;
    const arrived =
      now.files > before.files ||
      (now.reply && now.reply !== before.reply) ||
      (now.presentation && now.presentation !== before.presentation) ||
      (now.voice && now.voice !== before.voice);
    if (arrived && selectedGroupId) setComposerOpenGroup(selectedGroupId);
  }, [
    composerFiles.length,
    replyTarget,
    quotedPresentationRef,
    quotedVoiceDocumentRef,
    selectedGroupId,
    composerGroupSettled,
  ]);
  const toggleTerminalComposer = useCallback(() => {
    if (!selectedGroupId) return;
    if (terminalComposerOpen) {
      setComposerOpenGroup(null);
      return;
    }
    setComposerOpenGroup(selectedGroupId);
    // Typing starts at once: the composer is shown before the next frame.
    window.requestAnimationFrame(() => composerRef.current?.focus());
  }, [composerRef, selectedGroupId, terminalComposerOpen]);
  // The composer reports whether it is the collapsed row; the work area reads it while it
  // measures, so typing keeps the terminal layout instead of re-paging it. A hidden composer
  // counts as collapsed: opening it is then the expansion that keeps the terminal page.
  const composerStateRef = useRef<ComposerCompactState>({ groupId: "", compact: true });
  const composerReportRef = useRef<ComposerCompactState>({ groupId: "", compact: true });
  const composerHiddenRef = useRef(composerHidden);
  const handleComposerCompact = useCallback((state: ComposerCompactState) => {
    composerReportRef.current = state;
    composerStateRef.current = {
      groupId: state.groupId,
      compact: state.compact || composerHiddenRef.current,
    };
  }, []);
  useLayoutEffect(() => {
    composerHiddenRef.current = composerHidden;
    const reported = composerReportRef.current;
    composerStateRef.current = {
      groupId: reported.groupId || selectedGroupId || "",
      compact: reported.compact || composerHidden,
    };
  }, [composerHidden, selectedGroupId]);
  // Both member bars, under the messages and under the terminals, show the member in the
  // terminal view the same way: its page in the current layout, its pane framed.
  const jumpToRuntimeActor = useCallback(
    (actorId: string) => {
      if (selectedGroupId) useUIStore.getState().revealTerminal(selectedGroupId, actorId);
    },
    [selectedGroupId],
  );
  const setChatMobileSurface = useUIStore((state) => state.setChatMobileSurface);
  const showError = useUIStore((state) => state.showError);
  const setQuotedPresentationRef = useComposerStore((state) => state.setQuotedPresentationRef);
  const setComposerDestGroupId = useComposerStore((state) => state.setDestGroupId);
  const liveWorkBucket = useGroupStore(
    useShallow((state) => {
      const bucket = state.chatByGroup[String(selectedGroupId || "").trim()];
      if (!bucket) return undefined;
      return {
        events: bucket.events,
        chatWindow: bucket.chatWindow,
        latestActorPreviewByActorId: bucket.latestActorPreviewByActorId,
        previewSessionsByActorId: bucket.previewSessionsByActorId,
        latestActorTextByActorId: bucket.latestActorTextByActorId,
        latestActorActivitiesByActorId: bucket.latestActorActivitiesByActorId,
        replySessionsByKey: bucket.replySessionsByKey,
      };
    }),
  );
  const presentationAttention = useModalStore((state) =>
    selectedGroupId
      ? state.presentationAttention[selectedGroupId] || EMPTY_PRESENTATION_ATTENTION
      : EMPTY_PRESENTATION_ATTENTION,
  );
  const switchingGroup = useGroupStore((state) =>
    state.groupDoc?.runtime_switches?.length ? state.groupDoc : null,
  );
  const lifecycle = selectedGroupRuntimeStatus?.lifecycle_state;
  const awaitingGroups = useGroupStore((state) => !selectedGroupId && !state.groupsLoaded);
  // A program waiting for input during startup says nothing about which message it holds.
  const terminalNotices = useMemo(() => {
    const members: Actor[] = [];
    const messages: Actor[] = [];
    const paused = [];
    const open = (actor: Actor) => {
      const group = useGroupStore.getState();
      const current = group.actors.find((a) => a.id === actor.id);
      if (
        group.selectedGroupId === selectedGroupId &&
        !group.selectedGroupActorsHydrating &&
        !group.selectedGroupActorStatusProvisional &&
        !useUIStore.getState().webReadOnly &&
        useObservabilityStore.getState().peerRuntimeVisibility === "visible" &&
        current &&
        sameTerminalNotice(actor, current) &&
        actorGenerationIdentity(current) === actorGenerationIdentity(actor)
      )
        jumpToRuntimeActor(actor.id);
    };
    if (selectedGroupActorsSettled && !readOnly) {
      for (const actor of runtimeActors) {
        if (actor.runtime_confirmation_required) messages.push(actor);
        else if (
          lifecycle !== "paused" &&
          lifecycle !== "stopped" &&
          !hasPendingActorSwitch(switchingGroup, actor, selectedGroupId)
        ) {
          const reason = pausedStartup(actor);
          if (reason)
            paused.push({
              id: actor.id,
              label: actor.title || actor.id,
              reason,
              open: () => open(actor),
            });
          if (reportedStartupWait(actor)) members.push(actor);
          else messages.push(actor);
        }
      }
    }
    return { members, messages, paused, open };
  }, [
    selectedGroupActorsSettled,
    readOnly,
    runtimeActors,
    lifecycle,
    switchingGroup,
    selectedGroupId,
    jumpToRuntimeActor,
  ]);
  const replyAttentionByEventId = useMemo(
    () =>
      selectedGroupActorsSettled && !readOnly
        ? currentReplyAttention(selectedGroupId, liveWorkBucket?.events, actors, {
            visible: terminalNotices.messages,
            open: terminalNotices.open,
          })
        : undefined,
    [
      actors,
      liveWorkBucket?.events,
      readOnly,
      terminalNotices,
      selectedGroupActorsSettled,
      selectedGroupId,
    ],
  );
  const webModelDeliveryStatuses = useMemo(
    () =>
      chatWebModelDeliveryStatuses(
        [...(liveWorkBucket?.events || []), ...(liveWorkBucket?.chatWindow?.events || [])],
        chatMessages,
        new Set(
          actors
            .filter((actor) => isBrowserWebModelRuntime(actor.runtime))
            .map((actor) => actor.id),
        ),
      ),
    [actors, chatMessages, liveWorkBucket?.chatWindow?.events, liveWorkBucket?.events],
  );
  const [appPermissionHintDismissed, setAppPermissionHintDismissed] = useState(
    readChatGptAppPermissionHintDismissed,
  );
  useEffect(() => {
    if (typeof window === "undefined") return undefined;
    const handleDismissed = () => setAppPermissionHintDismissed(true);
    window.addEventListener(CHATGPT_APP_PERMISSION_HINT_DISMISSED_EVENT, handleDismissed);
    return () =>
      window.removeEventListener(CHATGPT_APP_PERMISSION_HINT_DISMISSED_EVENT, handleDismissed);
  }, []);
  const appPermissionHintStatus = useMemo(
    () =>
      latestWebModelDeliveryStatusNeedingAppPermissionHint(
        webModelDeliveryStatuses.live,
        appPermissionHintDismissed,
      ),
    [appPermissionHintDismissed, webModelDeliveryStatuses.live],
  );
  // The notice asks for an action on the host's ChatGPT page, which only this Web's administrator
  // can take.
  const browserAdministrator = useUIStore(
    (state) => state.isWebAdmin === true && !state.webReadOnly,
  );
  const showAppPermissionNotice = !readOnly && browserAdministrator && !!appPermissionHintStatus;
  const dismissAppPermissionNotice = useCallback(() => {
    setAppPermissionHintDismissed(true);
    dismissChatGptAppPermissionHint();
  }, []);

  const isHydratingEmptyState = chatMessages.length === 0 && chatEmptyState === "hydrating";
  const livePendingStatuses = useLivePendingStatuses(
    selectedGroupId,
    chatMessages,
    !readOnly && !attachmentsActive,
  );
  const isBusinessEmptyState = chatMessages.length === 0 && chatEmptyState === "business_empty";
  const isFilteredEmptyState = chatMessages.length === 0 && chatEmptyState === "filtered_empty";
  // The open Group's pins, read when it opens and again when the page becomes visible.
  const groupPins = usePinnedIds(selectedGroupId, pinnedTabOffered);
  const pinnedCount = groupPins?.loaded ? groupPins.ids.length : null;
  const pinnedEmpty = pinnedEmptyKey(pinnedError, pinnedCount);
  const listIsLoadingHistory = isLoadingHistory || isHydratingEmptyState;
  const listHasMoreHistory = hasMoreHistory || isHydratingEmptyState;
  const liveWorkCards = useRuntimeDockWorkCards({
    actors: runtimeActors,
    events: liveWorkEvents,
    bucket: liveWorkBucket,
  });

  // A request for the side-by-side viewer, which is now a resource tab (see below).
  const panelPresentationRequest =
    presentationViewer?.groupId === selectedGroupId && presentationViewer.surface === "split"
      ? presentationViewer
      : null;
  // One right-hand column, two surfaces. The activity rail selects which one occupies it.
  const { activeSidePanel, selectSidePanel } = useSidePanelSelection(selectedGroupId);
  const searchOpen = useModalStore((state) => state.modals.search);
  const closeModal = useModalStore((state) => state.closeModal);
  // Search is a mode of the message area, on a phone as on a desktop.
  const showSearch = searchOpen && !!selectedGroupId;
  const workspaceFilesTriggerRef = useRef<HTMLButtonElement>(null);
  const resourcePanelTriggerRef = useRef<HTMLButtonElement>(null);
  const presentationTriggerRef = useRef<HTMLButtonElement>(null);
  const resourceDock = useResourcePanelStore((state) => state.dock);
  const resourcePanel = useGroupResourcePanel(selectedGroupId);
  const setResourcePanelOpen = useResourcePanelStore((state) => state.setOpen);
  const resourcePanelEmpty = resourcePanel.tabs.length === 0;
  // An empty panel waits in the right column, wherever it is docked, so the messages whose
  // attachments it waits for stay in reach. A phone shows no empty panel.
  const resourcePanelDock = resourcePanelEmpty ? "right" : resourceDock;
  const resourcePanelExpanded =
    !!selectedGroupId && resourcePanel.open && (!resourcePanelEmpty || !isSmallScreen);
  // A phone shows the panel as its own full-screen surface instead.
  const resourcePanelShown = !isSmallScreen && resourcePanelExpanded;
  // Docked right, the panel takes the column over the surface beneath it; collapsing it shows
  // that surface again.
  const resourcePanelInColumn = resourcePanelShown && resourcePanelDock === "right";
  // Docked over the messages it belongs to the message view: the terminal view hides it
  // without collapsing it. Maximized, it covers the messages wherever it is docked.
  const resourcePanelCoversChat =
    resourcePanelShown &&
    displayedView !== "terminals" &&
    (resourcePanelDock === "left" || resourcePanel.maximized);
  const showSplitFiles = !isSmallScreen && activeSidePanel === "files" && !resourcePanelInColumn;
  const showSplitPresentation =
    !isSmallScreen && activeSidePanel === "presentation" && !resourcePanelInColumn;
  const showSplitSurface = showSplitPresentation || showSplitFiles || resourcePanelInColumn;
  const columnSurface = resourcePanelInColumn ? "resources" : activeSidePanel;
  const [chatWorkSurface, setChatWorkSurface] = useState<HTMLDivElement | null>(null);
  const [resourceColumnSlot, setResourceColumnSlot] = useState<HTMLDivElement | null>(null);
  // Files and Presentation share the column with the docked panel: choosing one of them while
  // the panel covers the column shows it instead of toggling it away unseen.
  const selectColumnSurface = useCallback(
    (surface: "files" | "presentation") => {
      if (resourcePanelInColumn) {
        setResourcePanelOpen(selectedGroupId, false);
        if (activeSidePanel !== surface) selectSidePanel(surface);
        return;
      }
      selectSidePanel(surface);
    },
    [
      activeSidePanel,
      resourcePanelInColumn,
      selectSidePanel,
      selectedGroupId,
      setResourcePanelOpen,
    ],
  );
  // A phone has no room for a side column, so the tree becomes its own full-screen surface.
  const showMobileFiles = isSmallScreen && mobileSurface === "files" && !!selectedGroupId;
  // The tree lives in the right column while the opened file takes the main area, so the
  // controller is owned here rather than inside the panel.
  const workspaceScope = useGroupStore((state) =>
    state.groupDoc?.group_id === selectedGroupId
      ? state.groupDoc.scopes?.find((scope) => scope.scope_key === state.groupDoc?.active_scope_key)
      : undefined,
  );
  const workspaceScopeReady = useGroupStore(
    (state) => state.groupDoc?.group_id === selectedGroupId && Array.isArray(state.groupDoc.scopes),
  );
  const workspaceFiles = useWorkspaceFiles(
    selectedGroupId,
    showSplitFiles || showMobileFiles,
    workspaceScope?.scope_key || "",
    workspaceScope?.url || "",
  );
  // Changes are not part of the resource panel: a selected diff still opens over the messages.
  const changesSelection = workspaceFiles.changes.selection;
  // A panel the user brought back over the messages stays on top; the diff returns when it goes.
  const showChangesViewer =
    showSplitFiles &&
    workspaceFiles.mode === "changes" &&
    !!changesSelection &&
    !resourcePanelCoversChat;
  const chatCovered = resourcePanelCoversChat || showChangesViewer;
  // The Group terminal: read its status for the selected Group, and again when the page
  // returns, so a terminal opened on another device shows here. Reading never starts one.
  const groupTerminalRunning = useGroupTerminal(selectedGroupId).running;
  const refreshGroupTerminal = useGroupTerminalStore((state) => state.refresh);
  useEffect(() => {
    if (!groupTerminalAvailable) return;
    void refreshGroupTerminal(selectedGroupId);
    const onVisible = () => {
      if (document.visibilityState === "visible") void refreshGroupTerminal(selectedGroupId);
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, [groupTerminalAvailable, refreshGroupTerminal, selectedGroupId]);
  // A message opened from outside shows the conversation: a diff over it closes, as a panel over
  // it steps aside. The tree stays in Changes, and no file edit is touched.
  // Only the diff shown when the message was asked for closes: one the reader opens while it
  // is on its way stays.
  const awaitedFromOutside = useGroupStore((state) => {
    const pending = selectChatBucketState(state, selectedGroupId).chatWindowPending;
    return pending?.mode === "go" && !pending.restore ? pending.requestId : 0;
  });
  const closeChanges = workspaceFiles.changes.close;
  const changesClosedFor = useRef("");
  useLayoutEffect(() => {
    const request = awaitedFromOutside ? `${selectedGroupId}:${awaitedFromOutside}` : "";
    if (!request || changesClosedFor.current === request) return;
    changesClosedFor.current = request;
    if (showChangesViewer) closeChanges();
  }, [awaitedFromOutside, closeChanges, selectedGroupId, showChangesViewer]);
  const setWorkspaceFileViewerGroupId = useUIStore((state) => state.setWorkspaceFileViewerGroupId);
  useLayoutEffect(() => {
    if (!chatCovered) return;
    // The panel or a diff covers the message area. Do not mark hidden messages as viewed
    // or suppress their Voice notifications while it is there.
    setWorkspaceFileViewerGroupId(selectedGroupId);
    return () => setWorkspaceFileViewerGroupId("");
  }, [selectedGroupId, chatCovered, setWorkspaceFileViewerGroupId]);
  // A diff picked while the panel covers the messages would open underneath it, so the panel
  // steps aside; its tabs stay.
  const panelCoverRef = useRef({ covers: resourcePanelCoversChat, groupId: selectedGroupId });
  useLayoutEffect(() => {
    panelCoverRef.current = { covers: resourcePanelCoversChat, groupId: selectedGroupId };
  }, [resourcePanelCoversChat, selectedGroupId]);
  useEffect(() => {
    const { covers, groupId } = panelCoverRef.current;
    if (changesSelection && covers && groupId) setResourcePanelOpen(groupId, false);
  }, [changesSelection, setResourcePanelOpen]);

  const workspaceScopeKey = workspaceScope?.scope_key || "";
  const workspaceScopeUrl = workspaceScope?.url || "";
  // Every file the editor ends up holding gets a tab. A file the user asks for is also selected
  // once it is read, wherever it was asked for: the tree, the path box, Changes, a diff's Open
  // file, a path in a message, a link in a document or a tab.
  const {
    choose: chooseWorkspaceTab,
    settle: settleWorkspaceTab,
    follow: followWorkspaceTab,
  } = useWorkspaceTabChoice(
    selectedGroupId,
    workspaceScopeKey,
    workspaceScopeUrl,
    workspaceFiles.file?.path || "",
  );
  const requestWorkspaceFile = useCallback(() => {
    const choice = chooseWorkspaceTab();
    // Docked over the messages, the panel shows only in the message view: a file picked while
    // the terminals are up brings that view back now, not when a slow read finishes.
    if (
      selectedGroupId &&
      !isSmallScreen &&
      resourceDock === "left" &&
      displayedView === "terminals"
    )
      useUIStore.getState().setGroupWorkView(selectedGroupId, "messages");
    return choice;
  }, [chooseWorkspaceTab, isSmallScreen, resourceDock, selectedGroupId, displayedView]);
  const { openFile: openWorkspaceFile, locatePath: locateWorkspaceFile } = workspaceFiles;
  const locateWorkspaceTab = useCallback(
    async (path: string) => {
      const choice = requestWorkspaceFile();
      const opened = await locateWorkspaceFile(path);
      if (opened) settleWorkspaceTab(opened, choice);
      return opened;
    },
    [locateWorkspaceFile, requestWorkspaceFile, settleWorkspaceTab],
  );
  const panelWorkspaceFiles = useMemo(
    () => ({
      ...workspaceFiles,
      // Reopening the current file leaves the editor unchanged, so its tab is selected here.
      openFile: async (path: string, options?: WorkspaceOpenFileOptions) => {
        const choice = requestWorkspaceFile();
        const opened = await openWorkspaceFile(path, options);
        if (opened) settleWorkspaceTab(opened, choice);
        return opened;
      },
      locatePath: locateWorkspaceTab,
      // Loads the file of the tab already in front without choosing a tab. A load that counted
      // as a choice could take the selection from the file the user just opened, and the two
      // tabs would then keep taking it from each other. A file now found at another path, as
      // after it became a symlink, gives that path's tab the front instead.
      loadFile: async (path: string, options?: WorkspaceOpenFileOptions) => {
        const since = useResourcePanelStore.getState().generation;
        const opened = await openWorkspaceFile(path, options);
        if (opened && opened !== path) followWorkspaceTab(opened, since);
        return opened;
      },
    }),
    [
      followWorkspaceTab,
      locateWorkspaceTab,
      openWorkspaceFile,
      requestWorkspaceFile,
      settleWorkspaceTab,
      workspaceFiles,
    ],
  );
  // A diff's Open file asks for its file like the path box does.
  const viewerWorkspaceFiles = useMemo(
    () => ({ ...workspaceFiles, locatePath: locateWorkspaceTab }),
    [locateWorkspaceTab, workspaceFiles],
  );
  const setGroupWorkView = useUIStore((state) => state.setGroupWorkView);
  // Search shows in the message view, so opening it from the terminals brings that view forward;
  // going back to the terminals afterwards stays possible.
  const searchWasOpen = useRef(false);
  useEffect(() => {
    if (showSearch && !searchWasOpen.current && displayedView === "terminals")
      setGroupWorkView(selectedGroupId, "messages");
    searchWasOpen.current = showSearch;
  }, [selectedGroupId, setGroupWorkView, showSearch, displayedView]);
  // Docked over the messages, the panel is hidden in the terminal view without being collapsed;
  // the header entry then brings back the messages with it rather than collapsing it unseen.
  const resourcePanelVisible =
    resourcePanelShown && (resourcePanelDock === "right" || displayedView !== "terminals");
  // A message attachment opens in the panel only while the panel is on screen beside it.
  const setResourcePanelShown = useResourcePanelStore((state) => state.setShown);
  useEffect(() => {
    setResourcePanelShown(resourcePanelVisible ? selectedGroupId : "");
    return () => setResourcePanelShown("");
  }, [resourcePanelVisible, selectedGroupId, setResourcePanelShown]);
  const toggleResourcePanel = useCallback(() => {
    if (!selectedGroupId) return;
    if (resourcePanelVisible) {
      setResourcePanelOpen(selectedGroupId, false);
      return;
    }
    if (!isSmallScreen && resourcePanelDock === "left" && displayedView === "terminals") {
      setGroupWorkView(selectedGroupId, "messages");
    }
    setResourcePanelOpen(selectedGroupId, true);
  }, [
    isSmallScreen,
    resourcePanelDock,
    resourcePanelVisible,
    selectedGroupId,
    setGroupWorkView,
    setResourcePanelOpen,
    displayedView,
  ]);
  const closeResourcePanel = useCallback(() => {
    if (selectedGroupId) setResourcePanelOpen(selectedGroupId, false);
  }, [selectedGroupId, setResourcePanelOpen]);
  // Reopening what was closed, from the empty panel: its tabs go where the panel is docked.
  const restoreResourceEntry = useCallback(
    (entry: ClosedEntry) => {
      if (!selectedGroupId) return;
      if (!isSmallScreen && resourceDock === "left" && displayedView === "terminals") {
        setGroupWorkView(selectedGroupId, "messages");
      }
      useResourcePanelStore.getState().restore(selectedGroupId, entry.id);
      const last = entry.tabs[entry.tabs.length - 1];
      if (
        last?.kind === "workspace" &&
        last.scopeKey === workspaceFiles.scopeKey &&
        last.scopeUrl === workspaceFiles.scopeUrl
      )
        void workspaceFiles.openFile(last.path);
    },
    [isSmallScreen, resourceDock, selectedGroupId, setGroupWorkView, displayedView, workspaceFiles],
  );

  const showMobilePresentationViewer =
    isSmallScreen &&
    presentationViewer?.groupId === selectedGroupId &&
    presentationViewer.surface !== "split";
  const splitLayoutRef = useRef<HTMLDivElement | null>(null);

  // A Presentation slot, or one message's reference to it, opens as a resource tab like any other
  // resource.
  const openPresentationTab = useCallback(
    (
      slotId: string,
      reference?: { ref: PresentationMessageRef; eventId: string; refIndex: number } | null,
      /** The tab's own key, when it comes back from the window. */
      tabRefKey?: string,
    ) => {
      if (!selectedGroupId || !slotId) return;
      const slot = findPresentationSlot(groupPresentation, slotId);
      const slotIndex = slot?.index ?? (Number(slotId.replace("slot-", "")) || 0);
      const title =
        String(reference?.ref.title || slot?.card?.title || "").trim() ||
        t("resourcePanel.fromSlot", { slot: slotIndex });
      if (!isSmallScreen && resourceDock === "left" && displayedView === "terminals") {
        setGroupWorkView(selectedGroupId, "messages");
      }
      useResourcePanelStore
        .getState()
        .open(
          selectedGroupId,
          {
            kind: "presentation",
            slotId,
            slotIndex,
            refKey:
              tabRefKey || (reference ? `${reference.eventId}:${reference.refIndex}` : "live"),
            focusEventId: reference?.eventId || undefined,
            focusRef: reference?.ref ?? null,
          },
          title,
        );
    },
    [
      groupPresentation,
      isSmallScreen,
      resourceDock,
      selectedGroupId,
      setGroupWorkView,
      t,
      displayedView,
    ],
  );

  const openPresentationSlot = useCallback(
    (slotId: string) => openPresentationTab(slotId),
    [openPresentationTab],
  );

  const openPresentationRef = useCallback(
    (ref: PresentationMessageRef, event: LedgerEvent, refIndex = 0) => {
      const slotId = String(ref.slot_id || "").trim();
      const eventId = String(event.id || "").trim();
      openPresentationTab(slotId, eventId ? { ref, eventId, refIndex } : null);
    },
    [openPresentationTab],
  );

  // Callers outside this page (a slot just pinned, the window's "open beside" action) ask for the
  // side-by-side viewer; that viewer is now a resource tab.
  useEffect(() => {
    if (!panelPresentationRequest) return;
    const { slotId, focusRef, focusEventId, refKey } = panelPresentationRequest;
    setPresentationViewer(null);
    openPresentationTab(
      slotId,
      focusRef && focusEventId ? { ref: focusRef, eventId: focusEventId, refIndex: 0 } : null,
      refKey,
    );
  }, [openPresentationTab, panelPresentationRequest, setPresentationViewer]);

  const openTaskRef = useCallback(
    (ref: TaskMessageRef, _event?: LedgerEvent) => {
      const taskId = String(ref.task_id || "").trim();
      if (!taskId) return;
      // A task named in a message opens its details, which lead on to its conversation.
      openContextTask(taskId);
    },
    [openContextTask],
  );

  const pinPresentationSlot = useCallback(
    (slotId: string) => {
      if (!selectedGroupId || !slotId || readOnly) return;
      setPresentationPin({ groupId: selectedGroupId, slotId });
    },
    [readOnly, selectedGroupId, setPresentationPin],
  );

  /** Drops a workspace-relative path into the composer so the next message can name the file. */
  const attachWorkspacePath = useCallback(
    (path: string) => {
      const reference = `\`${path}\``;
      setComposerText((previous) => {
        const trimmed = previous.replace(/\s+$/, "");
        return trimmed ? `${trimmed} ${reference} ` : `${reference} `;
      });
      if (selectedGroupId) setGroupWorkView(selectedGroupId, "messages");
      window.setTimeout(() => composerRef.current?.focus(), 0);
    },
    [composerRef, selectedGroupId, setComposerText, setGroupWorkView],
  );

  const pinWorkspacePath = useCallback(
    (path: string) => {
      if (!selectedGroupId || readOnly) return;
      const slots = ensurePresentation(groupPresentation).slots;
      const target = slots.find((slot) => !slot.card) || slots[0];
      if (!target) return;
      setPresentationPin({ groupId: selectedGroupId, slotId: target.slot_id, workspacePath: path });
    },
    [groupPresentation, readOnly, selectedGroupId, setPresentationPin],
  );

  const { setMode: setWorkspaceMode } = workspaceFiles;
  const openMessagePath = useCallback(
    (path: string) => {
      if (!selectedGroupId) return;
      // Beside a panel docked over the messages the tree stays in view; a panel docked right
      // takes the column itself. A phone opens the file in its panel surface, and Back returns
      // to the messages.
      if (!isSmallScreen && resourceDock === "left" && activeSidePanel !== "files")
        selectSidePanel("files");
      setWorkspaceMode("files");
      void locateWorkspaceTab(path);
    },
    [
      activeSidePanel,
      isSmallScreen,
      locateWorkspaceTab,
      resourceDock,
      selectSidePanel,
      selectedGroupId,
      setWorkspaceMode,
    ],
  );
  const scopeKey = workspaceScope?.scope_key || "";
  const scopeRoot = workspaceScope?.url || "";
  // An exhibit has no workspace, and a Group without a project folder has nothing to open.
  const messagePaths = useMemo(
    () =>
      readOnly || !scopeKey || !scopeRoot
        ? null
        : { scopeKey, rootPath: scopeRoot, open: openMessagePath },
    [openMessagePath, readOnly, scopeKey, scopeRoot],
  );

  const closeMobileFiles = useCallback(() => {
    const gid = String(selectedGroupId || "").trim();
    if (!gid) return;
    setChatMobileSurface(gid, "messages");
  }, [selectedGroupId, setChatMobileSurface]);

  const closeMobilePresentation = useCallback(() => {
    const gid = String(selectedGroupId || "").trim();
    if (!gid) return;
    setChatMobileSurface(gid, "messages");
    window.setTimeout(() => {
      document.querySelector<HTMLButtonElement>("[data-mobile-presentation-trigger]")?.focus();
    }, 0);
  }, [selectedGroupId, setChatMobileSurface]);

  const handleQuotePresentationReference = useCallback(
    (payload: { slotId: string; ref?: PresentationMessageRef | null }) => {
      const gid = String(selectedGroupId || "").trim();
      const normalizedSlotId = String(payload.slotId || "").trim();
      if (!gid || !normalizedSlotId) return;
      const slot = findPresentationSlot(groupPresentation, normalizedSlotId);
      const ref = payload.ref || buildPresentationRefForSlot(slot);
      if (!ref) {
        showError(
          t("presentationMissingCard", { defaultValue: "This presentation slot is empty." }),
        );
        return;
      }
      setQuotedPresentationRef(ref);
      setComposerDestGroupId(gid);
      setChatMobileSurface(gid, "messages");
      setGroupWorkView(gid, "messages");
      setPresentationViewer(null);
      // A phone's panel or a maximized one covers the composer the reference goes into.
      if (isSmallScreen || resourcePanel.maximized) setResourcePanelOpen(gid, false);
      window.setTimeout(() => composerRef.current?.focus(), 0);
    },
    [
      composerRef,
      groupPresentation,
      isSmallScreen,
      resourcePanel.maximized,
      selectedGroupId,
      setChatMobileSurface,
      setComposerDestGroupId,
      setGroupWorkView,
      setPresentationViewer,
      setQuotedPresentationRef,
      setResourcePanelOpen,
      showError,
      t,
    ],
  );

  const defaultSendTo = useGroupStore((state) => state.groupSettings?.default_send_to);
  const offersStarters = startersReachForeman({
    emptyChat: isBusinessEmptyState,
    readOnly: !!readOnly,
    composerGroupSettled,
    destGroupId,
    selectedGroupId,
    defaultSendTo,
    actorsSettled: selectedGroupActorsSettled,
    actors,
  });
  // What the user has already written, attached or chosen stays; the composer takes the focus.
  const handleUseStarter = useCallback(
    (text: string) => {
      if (starterFits(useComposerStore.getState())) setComposerText(text);
      window.setTimeout(() => composerRef.current?.focus(), 0);
    },
    [composerRef, setComposerText],
  );

  const handleQuoteVoiceDocumentReference = useCallback(
    (ref: VoiceDocumentMessageRef) => {
      const gid = String(selectedGroupId || "").trim();
      if (!gid || ref.group_id !== gid || !String(ref.document_path || "").trim()) return;
      setQuotedVoiceDocumentRef(ref);
      setComposerDestGroupId(gid);
      setChatMobileSurface(gid, "messages");
      setGroupWorkView(gid, "messages");
      window.setTimeout(() => composerRef.current?.focus(), 0);
    },
    [
      composerRef,
      selectedGroupId,
      setChatMobileSurface,
      setComposerDestGroupId,
      setGroupWorkView,
      setQuotedVoiceDocumentRef,
    ],
  );

  const handleOpenPresentationWindow = useCallback(
    (tab: PresentationResource) => {
      const gid = String(selectedGroupId || "").trim();
      if (!gid) return;
      // The window has its own viewer of the slot; the panel steps aside rather than show two.
      setResourcePanelOpen(gid, false);
      setPresentationViewer({
        groupId: gid,
        slotId: tab.slotId,
        surface: "modal",
        focusRef: tab.focusRef ?? null,
        focusEventId: tab.focusEventId ?? null,
        reuseExistingSession: true,
        // Coming back beside the messages finds the same tab, not the message's first reference.
        refKey: tab.refKey,
      });
    },
    [selectedGroupId, setPresentationViewer, setResourcePanelOpen],
  );
  // Showing a resource's message brings the message view forward: a phone's full-screen panel, a
  // panel over the messages and a maximized one step aside, and the terminal view gives way.
  const locateMessageFromPanel = useCallback(
    (eventId: string) => {
      const gid = String(selectedGroupId || "").trim();
      if (!gid || !eventId) return;
      void useGroupStore
        .getState()
        .openChatWindow(gid, eventId, { mode: "go" })
        .then((opened) => {
          if (!opened && useGroupStore.getState().selectedGroupId === gid)
            showError(t("messageWindowFailed"));
        });
    },
    [selectedGroupId, showError, t],
  );
  // A search result opens with the messages around it, over the view search was opened from;
  // leaving search returns there. A panel over the messages steps aside for it.
  const openSearchResult = useCallback(
    (eventId: string) => {
      const gid = String(selectedGroupId || "").trim();
      if (!gid || !eventId) return;
      if (isSmallScreen || resourcePanelDock === "left" || resourcePanel.maximized) {
        setResourcePanelOpen(gid, false);
      }
      if (isSmallScreen) setChatMobileSurface(gid, "messages");
      else if (displayedView === "terminals") setGroupWorkView(gid, "messages");
      void useGroupStore
        .getState()
        .openChatWindow(gid, eventId, { mode: "peek" })
        .then((opened) => {
          if (!opened && useGroupStore.getState().selectedGroupId === gid)
            showError(t("messageWindowFailed"));
        });
      // The read is asked for at once, so leaving search can settle exactly this one.
      return selectChatBucketState(useGroupStore.getState(), gid).chatWindowPending?.requestId;
    },
    [
      isSmallScreen,
      resourcePanelDock,
      resourcePanel.maximized,
      selectedGroupId,
      setChatMobileSurface,
      setGroupWorkView,
      setResourcePanelOpen,
      showError,
      t,
      displayedView,
    ],
  );

  const handleSplitReplaceSlot = useCallback(
    (slotId: string) => {
      const gid = String(selectedGroupId || "").trim();
      if (!gid || !slotId) return;
      setPresentationViewer(null);
      setPresentationPin({ groupId: gid, slotId });
    },
    [selectedGroupId, setPresentationPin, setPresentationViewer],
  );

  const handleSplitClearSlot = useCallback(
    async (slotId: string) => {
      const gid = String(selectedGroupId || "").trim();
      const normalized = String(slotId || "").trim();
      if (!gid || !normalized) return;
      const confirmed = window.confirm(
        t("presentationClearConfirm", {
          index: Number(normalized.replace("slot-", "") || 0) || normalized,
          defaultValue: `Clear ${normalized}?`,
        }),
      );
      if (!confirmed) return;
      const resp = await clearPresentationSlot(gid, normalized);
      if (!resp.ok) {
        showError(formatDaemonError(resp.error));
        return;
      }
      setGroupPresentation(resp.result.presentation);
      setPresentationViewer(null);
      setPresentationPin(null);
      clearPresentationSlotAttention(gid, normalized);
    },
    [
      clearPresentationSlotAttention,
      selectedGroupId,
      setGroupPresentation,
      setPresentationPin,
      setPresentationViewer,
      showError,
      t,
    ],
  );
  const resourcePresentation = useMemo(
    () => ({
      data: groupPresentation,
      readOnly: !!readOnly,
      handlers: {
        onQuoteInChat: handleQuotePresentationReference,
        onOpenMessageContext: locateMessageFromPanel,
        onReplaceSlot: handleSplitReplaceSlot,
        onClearSlot: (slotId: string) => {
          void handleSplitClearSlot(slotId);
        },
        onSelectSlot: openPresentationSlot,
        onPinSlot: pinPresentationSlot,
      },
      // A phone's panel is already the whole screen.
      onOpenWindow: isSmallScreen ? undefined : handleOpenPresentationWindow,
    }),
    [
      groupPresentation,
      handleOpenPresentationWindow,
      handleQuotePresentationReference,
      handleSplitClearSlot,
      handleSplitReplaceSlot,
      isSmallScreen,
      locateMessageFromPanel,
      openPresentationSlot,
      pinPresentationSlot,
      readOnly,
    ],
  );

  const pending = useVisiblePendingSummary();
  useNewsSeen(selectedGroupId);
  const waiting =
    pending && selectedGroupId ? pendingIndicator(pending.summaries[selectedGroupId]) : null;
  const hasWaitingReplies = (waiting?.count ?? 0) > 0;
  const hasChatFilter = chatFilter !== "all" || chatSenderFilter.length > 0 || taskView !== null;
  // A window hides the task's conversation it was opened over; its way back returns there.
  const taskUnderWindow = useTaskView(selectedGroupId);
  const windowReturnKeepsPlace = hasChatFilter || (!!chatWindowProps && taskUnderWindow !== null);
  // Show in chat keeps the Attachments filter while the message's place covers it; choosing
  // another filter leaves the view for good, so its kept place goes too.
  useEffect(() => {
    if (chatFilter !== "attachments") forgetAttachmentListReturns();
  }, [chatFilter]);
  // A message opened from outside sits in All with its filters in reach, the way back to a
  // filtered view; a context opened from a filtered view keeps its banner instead.
  const peekWindow = chatWindowProps?.mode === "peek" ? chatWindowProps : null;
  // The notification offer can arrive before history. Keep its focus return target available.
  const showMessageFilters =
    !readOnly &&
    !peekWindow &&
    (hasAnyChatMessages || hasChatFilter || hasWaitingReplies || chatWindowProps?.mode === "go");
  const showSetupNotice =
    !readOnly &&
    (needsScope || needsActors || needsNativeResume) &&
    chatMessages.length > 0 &&
    !(inlineReplyEditor !== null && hideDockForKeyboard);
  // The member's own page names its state and the command that resumes it. That recovery
  // section is shown to the same viewers as on the member page (AgentTab), so the key is too;
  // other viewers still read why the group is offline.
  const canAccessNativeRecovery =
    useUIStore((state) => state.canAccessGlobalSettings !== false) && !readOnly;
  const openNativeRecovery = useCallback(() => {
    if (!nativeResumeActorId) return;
    requestWorkspaceNavigation(() => {
      const group = useGroupStore.getState();
      if (
        group.selectedGroupId !== selectedGroupId ||
        !group.actors.some((actor) => actor.id === nativeResumeActorId)
      )
        return;
      useUIStore.getState().revealTerminal(selectedGroupId, nativeResumeActorId);
    });
  }, [nativeResumeActorId, selectedGroupId]);
  const touch = useMediaQuery("(pointer: coarse)");
  const phoneChat =
    ((isSmallScreen && touch) || shortTouchViewport) &&
    displayedView === "messages" &&
    mobileSurface === "messages";
  const notificationOffer = useNotificationPromptOffer(
    !!pending &&
      !readOnly &&
      !!selectedGroupId &&
      (hasWaitingReplies || phoneChat) &&
      // In landscape the two prompts together can cover the whole message.
      !(shortTouchViewport && terminalNotices.members.length > 0),
  );
  const messageFiltersRef = useRef<HTMLDivElement | null>(null);
  const restoreNotificationFocus = useCallback(() => {
    const filter = messageFiltersRef.current?.querySelector<HTMLElement>('[aria-pressed="true"]');
    (filter ?? scrollRef.current)?.focus();
  }, [scrollRef]);
  // Where the reader was when search opened, so closing it after opening results returns
  // there, whichever control closed it (the header key, the close key or Escape): the place
  // saved in the view they were reading, or the context they had open.
  const [searchResultsShown, setSearchResultsShown] = useState(false);
  const captureListPlace = useRef<(() => ChatScrollSnapshot | null) | null>(null);
  const searchEntry = useRef<{
    groupId: string;
    place: ChatScrollSnapshot | null;
    windowCenterId: string;
    windowMode: ChatWindowMode;
    /** A message opened from outside closes search and takes the reader elsewhere. */
    navigation: number;
    jumped: boolean;
    /** The read of the last result opened, settled if search closes before it lands. */
    requestId?: number;
  } | null>(null);

  // The main area shows an operable attach command: the setup notice, or the empty
  // group's checklist while search results do not lie over it.
  const mainShowsAttachCommand =
    needsScope &&
    !chatCovered &&
    (showSetupNotice ||
      (displayedView === "messages" &&
        isBusinessEmptyState &&
        showSetupCard &&
        !(showSearch && searchResultsShown)));
  useLayoutEffect(() => {
    if (!showSearch) {
      const entry = searchEntry.current;
      searchEntry.current = null;
      if (
        !entry ||
        entry.groupId !== selectedGroupId ||
        entry.navigation !== externalMessageNavigationCount()
      )
        return;
      if (entry.jumped) {
        const store = useGroupStore.getState();
        if (entry.requestId !== undefined)
          store.settleChatWindowPending(selectedGroupId, entry.requestId);
        // A message asked for elsewhere while search was open is where the reader goes next;
        // otherwise the context search was opened over may still be the one shown.
        const bucket = selectChatBucketState(useGroupStore.getState(), selectedGroupId);
        const shown = bucket.chatWindow;
        if (!bucket.chatWindowPending) {
          if (!entry.windowCenterId) restoreChatPlace(entry.place);
          else if (
            shown?.centerEventId !== entry.windowCenterId ||
            (shown.mode ?? "peek") !== entry.windowMode
          ) {
            const gid = selectedGroupId;
            void store
              .openChatWindow(gid, entry.windowCenterId, { mode: entry.windowMode, restore: true })
              .then((opened) => {
                if (!opened && useGroupStore.getState().selectedGroupId === gid)
                  showError(t("messageWindowFailed"));
              });
          }
        }
      }
      const header = workControlsHost?.closest("header");
      const trigger = Array.from(
        header?.querySelectorAll<HTMLButtonElement>(
          "[data-message-search-trigger], [data-group-header-menu]",
        ) ?? [],
      ).find(
        (button) =>
          !button.disabled &&
          !button.closest('[hidden], [inert], [aria-hidden="true"]') &&
          button.getClientRects().length > 0 &&
          getComputedStyle(button).visibility === "visible",
      );
      trigger?.focus({ preventScroll: true });
      return;
    }
    if (searchEntry.current?.groupId === selectedGroupId) return;
    searchEntry.current = {
      groupId: selectedGroupId,
      // The list's own reading, as the saved place lags a scroll by a moment.
      place:
        captureListPlace.current?.() ??
        getChatSession(selectedGroupId, useUIStore.getState().chatSessions).scrollSnapshot,
      windowCenterId: chatWindowProps ? chatWindowProps.centerEventId : "",
      windowMode: chatWindowProps?.mode ?? "peek",
      navigation: externalMessageNavigationCount(),
      jumped: false,
    };
  }, [
    chatWindowProps,
    restoreChatPlace,
    selectedGroupId,
    showError,
    showSearch,
    t,
    workControlsHost,
  ]);
  // The key that opened a message from a filtered view leaves with its row. Focus goes to
  // the opened view's way back, not into the message list, where it would end the brief
  // hold that keeps the message in place.
  const windowReturnKeyRef = useRef<HTMLButtonElement | null>(null);
  // A task's conversation stays under the window, so its way back returns to the task, and a
  // window that fails to open leaves the task as it was.
  const focusWindowReturn = useRef<{ groupId: string; requestId: number } | null>(null);
  const showInConversation = useCallback(
    (eventId: string) => {
      viewMessageContext(eventId);
      const pending = selectChatBucketState(
        useGroupStore.getState(),
        selectedGroupId,
      ).chatWindowPending;
      if (pending?.mode !== "peek" || pending.centerEventId !== eventId || pending.restore) return;
      const { requestId } = pending;
      focusWindowReturn.current = { groupId: selectedGroupId, requestId };
      return () => useGroupStore.getState().settleChatWindowPending(selectedGroupId, requestId);
    },
    [selectedGroupId, viewMessageContext],
  );
  const peekLanding = chatWindowProps?.mode === "peek" ? chatWindowProps.landing : undefined;
  useLayoutEffect(() => {
    const wanted = focusWindowReturn.current;
    if (!wanted || peekLanding === undefined) return;
    if (wanted.groupId !== selectedGroupId || wanted.requestId !== peekLanding) return;
    focusWindowReturn.current = null;
    const active = document.activeElement;
    if (!active || active === document.body || !active.isConnected)
      windowReturnKeyRef.current?.focus();
  }, [peekLanding, selectedGroupId]);
  // Keep the scroll viewport fixed beneath the mobile header and filters, so
  // showing or hiding those controls cannot move the reader's anchor. The
  // overlay reserves a fixed height, so extra rows under the filters keep the
  // controls in the normal flow instead.
  const overlayMobileChrome =
    isSmallScreen &&
    !mobileAppHeaderReserved &&
    mobileSurface === "messages" &&
    displayedView === "messages" &&
    !chatCovered &&
    !showSetupNotice &&
    !senderHistoryError &&
    !pinnedError &&
    !(pinnedUnavailable.length > 0 && toggleMessagePin) &&
    // The Attachments list scrolls on its own, under filters kept in place.
    !attachmentsActive &&
    showMessageFilters;
  useLayoutEffect(() => {
    onMobileReadingOverlayChange?.(overlayMobileChrome);
    return () => onMobileReadingOverlayChange?.(false);
  }, [onMobileReadingOverlayChange, overlayMobileChrome]);
  const reachedLatestWhileHidden = useRef("");
  const rememberReachedLatest = useCallback(() => {
    reachedLatestWhileHidden.current = selectedGroupId;
  }, [selectedGroupId]);
  const reading = useMobileReadingChrome(
    overlayMobileChrome && inlineReplyEditor === null,
    selectedGroupId,
    scrollRef,
    onMobileReadingHiddenChange,
    rememberReachedLatest,
  );
  const exitSearch = () => {
    if (reading.hidden) {
      reading.reveal();
      // The header must be usable when the search teardown returns focus.
      onMobileReadingHiddenChange?.(false);
    }
    closeModal("search");
  };
  const [scrollLatestHost, setScrollLatestHost] = useState<HTMLDivElement | null>(null);
  const [memberDock, setMemberDock] = useState<HTMLDivElement | null>(null);
  const showMessageDock =
    displayedView === "messages" &&
    !chatWindowProps &&
    (runtimeActors.length > 0 || groupTerminalAvailable);
  // Only the timeline and attachments reserve space at the end for a floating dock.
  // The empty view's controls need a scroll area that ends above it.
  const floatingMemberDock = showMessageDock && chatEmptyState === "ready";
  const memberDockHeight = useRuntimeDockHeight(
    floatingMemberDock ? memberDock : null,
    selectedGroupId,
  );
  const hideMemberDock = hideDockForKeyboard || reading.hidden;
  useKeepInlineReplyVisible(
    scrollRef,
    (isSmallScreen || shortTouchViewport) && inlineReplyEditor !== null,
    overlayMobileChrome ? MOBILE_READING_CHROME_HEIGHT_PX : 0,
  );
  useLayoutEffect(() => {
    if (reading.hidden || !reachedLatestWhileHidden.current) return;
    const reachedGroup = reachedLatestWhileHidden.current;
    reachedLatestWhileHidden.current = "";
    if (reachedGroup !== selectedGroupId) return;
    handleScrollButtonClick();
  }, [handleScrollButtonClick, reading.hidden, selectedGroupId]);

  // A CLI starts in the project folder, which a Group of sessions on other computers can lack.
  const quickAdd = (hint: string) => (fallback: React.ReactNode) =>
    workspaceScope?.url ? (
      <QuickAddAgents groupId={selectedGroupId} isDark={isDark} hint={hint} onMore={addAgent}>
        {fallback}
      </QuickAddAgents>
    ) : (
      fallback
    );

  return (
    <div className="flex flex-col h-full w-full overflow-hidden bg-transparent">
      {/* Group work view and the secondary side panel. */}
      <main className="flex flex-1 min-h-0 flex-col">
        <div ref={splitLayoutRef} className="relative flex min-h-0 flex-1">
          {!isSmallScreen || mobileSurface === "messages" ? (
            <section
              className="relative flex min-h-0 min-w-0 flex-1 flex-col"
              data-chat-column
              onTouchStartCapture={reading.onTouchStartCapture}
              onTouchMoveCapture={reading.onTouchMoveCapture}
              onTouchEndCapture={reading.onTouchEndCapture}
              onTouchCancelCapture={reading.onTouchCancelCapture}
              onCompositionStartCapture={reading.onCompositionStartCapture}
              onCompositionEndCapture={reading.onCompositionEndCapture}
              onScrollCapture={reading.onScrollCapture}
              onPointerDownCapture={(event) => {
                if (event.target instanceof Element && event.target.closest("footer")) {
                  reading.reveal();
                }
              }}
              onClickCapture={reading.onClickCapture}
              onFocusCapture={(event) => {
                reading.onFocusCapture(event);
                if (event.target instanceof HTMLTextAreaElement && event.target.closest("footer")) {
                  setComposerInputFocused(true);
                  reading.reveal();
                }
              }}
              onBlurCapture={(event) => {
                if (event.target instanceof HTMLTextAreaElement && event.target.closest("footer")) {
                  setComposerInputFocused(false);
                }
              }}
              style={{
                paddingTop:
                  isSmallScreen && !mobileAppHeaderReserved && !overlayMobileChrome
                    ? MOBILE_APP_HEADER_HEIGHT_PX
                    : undefined,
              }}
            >
              <div
                ref={setChatWorkSurface}
                className="relative flex min-h-0 flex-1 flex-col"
                data-chat-work-surface
                style={
                  overlayMobileChrome && !reading.hidden
                    ? ({
                        "--chat-reading-overlay": `${MOBILE_READING_CHROME_HEIGHT_PX}px`,
                      } as CSSProperties)
                    : undefined
                }
              >
                {(peekWindow || showSetupNotice) && (
                  <div
                    className="shrink-0"
                    inert={chatCovered || undefined}
                    aria-hidden={chatCovered || undefined}
                    data-chat-notices
                  >
                    {/* Jump-to window banner; search keeps its own line for this. */}
                    {peekWindow && !showSearch && (
                      <div className="px-4 pt-4">
                        <div
                          className="flex items-center justify-between gap-3 border border-[var(--color-border-primary)] bg-[var(--color-bg-elevated)] px-4 py-3"
                          role="status"
                          aria-label={t("viewingMessage")}
                        >
                          <div className="min-w-0">
                            <div className="text-sm font-semibold text-[var(--color-text-primary)]">
                              {t("viewingMessage")}
                            </div>
                            <div className="mt-0.5 text-xs text-[var(--color-text-secondary)]">
                              {peekWindow.hasMoreBefore
                                ? t("contextTruncated")
                                : peekWindow.hasMoreAfter
                                  ? t("contextNewerNotLoaded")
                                  : t("contextLoaded")}
                            </div>
                          </div>
                          <button
                            ref={windowReturnKeyRef}
                            type="button"
                            className={buttonVariants({ variant: "ghost", size: "sm" })}
                            data-lcd-key
                            onClick={(event) =>
                              returnToLatest(
                                event.detail === 0 ||
                                  document.activeElement === event.currentTarget,
                                windowReturnKeepsPlace,
                              )
                            }
                          >
                            {t(windowReturnKeepsPlace ? "returnToFilteredChat" : "returnToLatest")}
                          </button>
                        </div>
                      </div>
                    )}

                    {/* Compact setup card */}
                    {showSetupNotice && (
                      <div className="px-4 pt-3 pb-2">
                        <Suspense fallback={<ChatLazyFallback />}>
                          <SetupChecklist
                            isDark={isDark}
                            selectedGroupId={selectedGroupId}
                            busy={busy}
                            needsScope={needsScope}
                            needsActors={needsActors}
                            needsStart={false}
                            needsNativeResume={needsNativeResume}
                            onAddAgent={addAgent}
                            onStartGroup={onStartGroup}
                            onOpenNativeRecovery={
                              canAccessNativeRecovery ? openNativeRecovery : undefined
                            }
                            variant="compact"
                          />
                        </Suspense>
                      </div>
                    )}
                  </div>
                )}

                <GroupWorkArea
                  covered={chatCovered}
                  availableGroupIds={Object.keys(groupLabelById)}
                  readOnly={readOnly}
                  groupId={selectedGroupId}
                  actors={runtimeActors}
                  isDark={isDark}
                  isVisible={!isSmallScreen || mobileSurface === "messages"}
                  loading={selectedGroupActorsHydrating}
                  renderActor={renderRuntimeActor}
                  composerState={composerStateRef}
                  workControlsHost={workControlsHost}
                  sidePanelControlsHost={sidePanelControlsHost}
                  isSmallScreen={isSmallScreen}
                  sidePanelControls={
                    !selectedGroupId ? undefined : !isSmallScreen ? (
                      <>
                        <ResourcePanelTrigger
                          ref={resourcePanelTriggerRef}
                          groupId={selectedGroupId}
                          shown={resourcePanelVisible}
                          onToggle={toggleResourcePanel}
                        />
                        <WorkspaceFilesTrigger
                          ref={workspaceFilesTriggerRef}
                          active={columnSurface === "files"}
                          onToggle={() => selectColumnSurface("files")}
                        />
                        <PresentationTrigger
                          ref={presentationTriggerRef}
                          presentation={groupPresentation}
                          attentionSlots={presentationAttention}
                          isDark={isDark}
                          isOpen={columnSurface === "presentation"}
                          onOpen={() => selectColumnSurface("presentation")}
                        />
                      </>
                    ) : !chatWindowProps ? (
                      // A phone's header keeps room for the Group title; its open resources
                      // are listed in the menu instead. Below 440 px, when the header carries the
                      // realtime voice key, the Presentation key moves there too.
                      <>
                        <PresentationTrigger
                          mobile
                          className={voiceHeaderKey ? "max-[440px]:hidden" : undefined}
                          presentation={groupPresentation}
                          attentionSlots={presentationAttention}
                          isDark={isDark}
                          isOpen={mobileSurface === "presentation"}
                          onOpen={() => setChatMobileSurface(selectedGroupId, "presentation")}
                        />
                      </>
                    ) : undefined
                  }
                >
                  {showSearch ? (
                    <Suspense fallback={null}>
                      <MessageSearch
                        groupId={selectedGroupId}
                        actors={actors}
                        groupLabelById={messageGroupLabelById}
                        // The body already pads the safe area, so only the header height is cleared.
                        top={overlayMobileChrome ? MOBILE_APP_HEADER_HEIGHT_PX : 0}
                        barInFlow={!showMessageFilters}
                        onResultsShownChange={setSearchResultsShown}
                        onClose={exitSearch}
                        onJumpToMessage={(eventId) => {
                          const requestId = openSearchResult(eventId);
                          if (searchEntry.current) {
                            searchEntry.current.jumped = true;
                            searchEntry.current.requestId = requestId;
                          }
                        }}
                        onReply={(event) => {
                          startReply(event);
                          window.setTimeout(() => composerRef.current?.focus(), 0);
                        }}
                      />
                    </Suspense>
                  ) : null}
                  {/* What search lies over leaves the Tab order: the filters under the search row
                    in either state, the rest while results are shown. The composer is outside. */}
                  <div className="contents" inert={(showSearch && searchResultsShown) || undefined}>
                    {showMessageFilters && (
                      <div
                        className={classNames(
                          "shrink-0 border-b border-[var(--glass-border-subtle)] px-4",
                          overlayMobileChrome &&
                            "absolute inset-x-0 z-20 transition-transform duration-150 motion-reduce:transition-none",
                          reading.hidden && "pointer-events-none",
                        )}
                        style={
                          overlayMobileChrome
                            ? {
                                top: MOBILE_APP_HEADER_HEIGHT_PX,
                                transform: reading.hidden
                                  ? `translateY(-${MOBILE_READING_CHROME_HEIGHT_PX}px)`
                                  : undefined,
                                backgroundColor: "var(--color-bg-primary)",
                                backgroundImage:
                                  "linear-gradient(var(--color-chat-bg), var(--color-chat-bg))",
                              }
                            : undefined
                        }
                        // Hidden by scrolling, or under the search row in either state.
                        inert={reading.hidden || showSearch || undefined}
                        aria-hidden={reading.hidden || undefined}
                        data-message-filters
                      >
                        <div
                          ref={messageFiltersRef}
                          className="chat-reading-width flex min-h-[44px] md:min-h-9 flex-nowrap md:flex-wrap items-center gap-x-2"
                          role="group"
                          aria-label={t("chatFilters")}
                        >
                          {taskView ? (
                            <TaskViewBanner
                              taskId={taskView.taskId}
                              title={taskView.title}
                              count={chatMessages.length}
                              loading={taskViewLoading}
                              error={taskViewError}
                              truncated={taskViewTruncated}
                              contextIncomplete={taskViewContextIncomplete}
                              onDetails={() => openContextTask(taskView.taskId)}
                              onRetry={retryTaskView}
                              onExit={closeTaskView}
                            />
                          ) : (
                            <>
                              <ChatFilterTabs
                                filter={chatFilter}
                                onChange={setChatFilter}
                                pinned={pinnedTabOffered ? { count: pinnedCount } : null}
                                isSmallScreen={isSmallScreen}
                              />
                              <ChatSenderFilter
                                value={chatSenderFilter}
                                actors={actors}
                                onChange={setChatSenderFilter}
                              />
                            </>
                          )}
                        </div>
                        {senderHistoryError ? (
                          <div
                            role="status"
                            className="chat-reading-width flex items-center gap-2 pb-2 text-xs text-[var(--color-text-secondary)]"
                          >
                            <span>{t("senderHistoryFailed")}</span>
                            <button
                              type="button"
                              className="min-h-9 underline"
                              onClick={() => void retrySenderHistory()}
                            >
                              {t("common:retry")}
                            </button>
                          </div>
                        ) : null}
                        {pinnedError ? (
                          <div
                            role="status"
                            className="chat-reading-width flex items-center gap-2 pb-2 text-xs text-[var(--color-text-secondary)]"
                          >
                            <span>{t("pins.loadFailed")}</span>
                            <button
                              type="button"
                              className="min-h-9 underline"
                              onClick={retryPinned}
                            >
                              {t("common:retry")}
                            </button>
                          </div>
                        ) : null}
                        {pinnedUnavailable.length && toggleMessagePin ? (
                          <div
                            role="status"
                            className="chat-reading-width flex items-center gap-2 pb-2 text-xs text-[var(--color-text-secondary)]"
                          >
                            <span>
                              {t("pins.unavailable", { count: pinnedUnavailable.length })}
                            </span>
                            <button
                              type="button"
                              className="min-h-9 underline"
                              onClick={() => {
                                for (const id of pinnedUnavailable)
                                  void toggleMessagePin(id, false);
                              }}
                            >
                              {t("pins.removeUnavailable")}
                            </button>
                          </div>
                        ) : null}
                      </div>
                    )}

                    {awaitingGroups ? (
                      <div className="flex-1" />
                    ) : attachmentsActive ? (
                      <ChatAttachmentList
                        groupId={selectedGroupId}
                        senders={chatSenderFilter}
                        loadedEvents={loadedEvents}
                        actors={actors}
                        groupLabelById={messageGroupLabelById}
                        isDark={isDark}
                        readOnly={!!readOnly}
                        bottomInsetPx={memberDockHeight}
                        onShowInConversation={showInConversation}
                      />
                    ) : isBusinessEmptyState && showSetupCard ? (
                      <div
                        ref={scrollRef}
                        className="flex-1 min-h-0 overflow-auto px-4 py-4 relative"
                        role="log"
                        tabIndex={-1}
                        aria-label={t("chatMessages")}
                      >
                        <div className="flex min-h-full flex-col items-center justify-center text-center">
                          <div
                            className={classNames(
                              "w-full max-w-md",
                              isDark ? "text-slate-200" : "text-gray-800",
                            )}
                            data-setup-checklist
                          >
                            {readOnly ? (
                              <div
                                className={classNames(
                                  "text-sm",
                                  isDark ? "text-slate-400" : "text-gray-600",
                                )}
                                data-status-tone="muted"
                              >
                                {t("noMessagesYet")}
                              </div>
                            ) : (
                              <Suspense fallback={<ChatLazyFallback />}>
                                <SetupChecklist
                                  isDark={isDark}
                                  selectedGroupId={selectedGroupId}
                                  busy={busy}
                                  needsScope={needsScope}
                                  needsActors={needsActors}
                                  needsStart={needsStart}
                                  pausedMembers={terminalNotices.paused}
                                  needsNativeResume={needsNativeResume}
                                  onAddAgent={addAgent}
                                  quickAdd={quickAdd(t("quickAddFirst"))}
                                  onStartGroup={onStartGroup}
                                  onOpenNativeRecovery={
                                    canAccessNativeRecovery ? openNativeRecovery : undefined
                                  }
                                  variant="full"
                                />
                              </Suspense>
                            )}
                          </div>
                        </div>
                      </div>
                    ) : (
                      <PendingReplyEditingContext.Provider value={updateInlineReplyFocus}>
                        <LivePendingStatusContext.Provider value={livePendingStatuses}>
                          <MessagePathContext.Provider value={messagePaths}>
                            <VirtualMessageList
                              messages={chatMessages}
                              actors={actors}
                              agentStates={agentStates}
                              taskById={taskById}
                              isDark={isDark}
                              readOnly={readOnly}
                              groupId={selectedGroupId}
                              groupLabelById={messageGroupLabelById}
                              webModelDeliveryStatusByEventId={webModelDeliveryStatuses.rows}
                              replyAttentionByEventId={replyAttentionByEventId}
                              viewKey={chatViewKey}
                              topInsetPx={overlayMobileChrome ? MOBILE_READING_CHROME_HEIGHT_PX : 0}
                              bottomInsetPx={memberDockHeight}
                              followOnViewChangeKey={pinnedActive ? undefined : chatViewKey}
                              initialScrollTargetId={
                                pinnedActive ? undefined : chatInitialScrollTargetId
                              }
                              // Pinned opens at its newest message unless given a message to keep.
                              // A message given no height starts at the reading top.
                              initialScrollAnchorId={
                                pinnedActive
                                  ? chatInitialScrollAnchorId || chatMessages.at(-1)?.id
                                  : chatInitialScrollAnchorId
                              }
                              initialScrollAnchorOffsetPx={
                                chatInitialScrollAnchorOffsetPx ??
                                getReadingTopAnchorOffset(
                                  overlayMobileChrome ? MOBILE_READING_CHROME_HEIGHT_PX : 0,
                                )
                              }
                              initialScrollOffsetPx={chatInitialScrollOffsetPx}
                              highlightInitialScrollAnchor={chatInitialScrollHighlight}
                              highlightEventId={chatHighlightEventId}
                              liveJumpActive={liveJumpActive}
                              contextWindow={!!chatWindowProps}
                              contextTruncated={
                                chatWindowProps?.mode === "go" && chatWindowProps.hasMoreBefore
                              }
                              // Its way back to the latest; there is no banner to hold one.
                              contextLatestKey={
                                chatWindowProps?.mode === "go" && inlineReplyEditor === null
                              }
                              scrollRef={scrollRef}
                              captureSnapshotRef={captureListPlace}
                              highlightVisibleMessageRef={highlightVisibleMessageRef}
                              scrollLatestHost={scrollLatestHost}
                              onReply={startReply}
                              onShowRecipients={showRecipients}
                              onCopyLink={copyMessageLink}
                              onTogglePin={toggleMessagePin}
                              onViewContext={showInConversation}
                              onRelay={relayMessage}
                              onOpenSource={openSourceMessage}
                              onOpenPresentationRef={openPresentationRef}
                              onOpenTaskRef={openTaskRef}
                              // Keep the pending reply editor's actions in reach on short screens.
                              showScrollButton={showScrollButton && inlineReplyEditor === null}
                              onScrollButtonClick={returnToLatestByButton}
                              chatUnreadCount={chatUnreadCount}
                              sendScrollRequest={sendScrollRequest}
                              onSendScrollRequestConsumed={consumeSendScrollRequest}
                              onScrollChange={handleScrollChange}
                              onContextReady={onContextReady}
                              onReachedContextEnd={onReachedContextEnd}
                              onLoadNewerContext={onLoadNewerContext}
                              isLoadingNewerContext={chatWindowProps?.isLoadingAfter}
                              newerContextError={chatWindowProps?.afterError}
                              onScrollSnapshot={handleScrollSnapshot}
                              isLoadingHistory={listIsLoadingHistory}
                              hasMoreHistory={listHasMoreHistory}
                              userHistoryCursor={
                                chatCovered || showSearch ? undefined : userHistoryCursor
                              }
                              hasActiveFilters={hasChatFilter && !chatWindowProps}
                              isFilteredEmpty={isFilteredEmptyState}
                              emptyMessage={
                                !selectedGroupId
                                  ? t(
                                      readOnly
                                        ? "noGroupSelectedReadOnly"
                                        : canCreateGroup
                                          ? "noGroupSelected"
                                          : "noGroupSelectedNoCreate",
                                    )
                                  : pinnedActive && pinnedEmpty
                                    ? t(pinnedEmpty)
                                    : undefined
                              }
                              onUseStarter={offersStarters ? handleUseStarter : undefined}
                              quickAdd={readOnly ? undefined : quickAdd(t("quickAddSecond"))}
                              memberNotices={
                                readOnly ? undefined : (
                                  <MemberTerminalNotices
                                    groupId={selectedGroupId}
                                    actors={runtimeActors}
                                    onOpen={jumpToRuntimeActor}
                                  />
                                )
                              }
                              onLoadMore={loadMoreHistory}
                            />
                          </MessagePathContext.Provider>
                        </LivePendingStatusContext.Provider>
                      </PendingReplyEditingContext.Provider>
                    )}

                    <div
                      className={classNames(
                        "shrink-0 px-3 sm:px-4",
                        showMessageDock && chatCovered && "hidden",
                      )}
                      data-chat-bottom-row
                      data-floating={floatingMemberDock || undefined}
                    >
                      <div
                        className="chat-reading-width flex min-w-0 items-end"
                        data-chat-bottom-controls
                        data-read-only={readOnly || undefined}
                      >
                        {showMessageDock && (
                          <div
                            ref={setMemberDock}
                            className={classNames(
                              "min-w-0 flex-1 py-1",
                              hideMemberDock && "hidden",
                            )}
                            data-chat-member-dock
                            data-runtime-dock-keyboard-hidden={hideDockForKeyboard || undefined}
                          >
                            {floatingMemberDock &&
                              !attachmentsActive &&
                              terminalNotices.members.length > 0 && (
                                <div className="pointer-events-auto mx-auto mb-1 max-h-[20dvh] max-w-sm space-y-1 overflow-y-auto overscroll-contain break-words bg-[var(--color-bg-primary)]">
                                  <MemberTerminalNotices
                                    groupId={selectedGroupId}
                                    actors={terminalNotices.members}
                                    onOpen={jumpToRuntimeActor}
                                  />
                                </div>
                              )}
                            <RuntimeDock
                              motionVisible={!hideMemberDock}
                              groupId={selectedGroupId}
                              runtimeActors={runtimeActors}
                              liveWorkCards={liveWorkCards}
                              isDark={isDark}
                              isSmallScreen={isSmallScreen}
                              readOnly={readOnly}
                              actorStatusProvisional={selectedGroupActorStatusProvisional}
                              onAddAgent={!readOnly ? addAgent : undefined}
                              onOpenRuntimeActor={jumpToRuntimeActor}
                              terminal={
                                groupTerminalAvailable ? { running: groupTerminalRunning } : null
                              }
                            />
                          </div>
                        )}
                        <div
                          ref={setScrollLatestHost}
                          className="ml-auto shrink-0 empty:hidden"
                          data-chat-latest-host
                        />
                      </div>
                    </div>
                  </div>
                </GroupWorkArea>

                {/* `--color-chat-bg` is a 75% glass tint, so it alone would let the chat
                  underneath show through. The overlay composites it over the opaque page
                  background to match the chat surface exactly while staying fully opaque. */}
                {showChangesViewer ? (
                  <div
                    className="absolute inset-0 z-20 flex min-h-0 flex-col"
                    style={{
                      backgroundColor: "var(--color-bg-primary)",
                      backgroundImage:
                        "linear-gradient(var(--color-chat-bg), var(--color-chat-bg))",
                    }}
                    data-workspace-file-viewer="true"
                  >
                    <Suspense fallback={<ChatLazyFallback className="flex-1" />}>
                      <WorkspaceViewer
                        files={viewerWorkspaceFiles}
                        isDark={isDark}
                        readOnly={!!readOnly}
                        onAttach={attachWorkspacePath}
                      />
                    </Suspense>
                  </div>
                ) : null}
              </div>
              {displayedView === "terminals" &&
              (runtimeActors.length > 0 || groupTerminalAvailable) ? (
                <div
                  className={classNames(
                    "shrink-0 px-2",
                    // Like the messages bar: no jumps into terminals a panel is covering.
                    (hideDockForKeyboard || chatCovered) && "hidden",
                  )}
                  data-terminal-member-dock
                  data-runtime-dock-keyboard-hidden={hideDockForKeyboard || undefined}
                >
                  <div className="chat-reading-width flex min-w-0 items-end">
                    <div className="min-w-0 flex-1 py-1">
                      <RuntimeDock
                        motionVisible={!hideDockForKeyboard}
                        groupId={selectedGroupId}
                        runtimeActors={runtimeActors}
                        liveWorkCards={liveWorkCards}
                        isDark={isDark}
                        isSmallScreen={isSmallScreen}
                        readOnly={readOnly}
                        actorStatusProvisional={selectedGroupActorStatusProvisional}
                        onAddAgent={!readOnly ? addAgent : undefined}
                        onOpenRuntimeActor={jumpToRuntimeActor}
                        terminal={groupTerminalAvailable ? { running: groupTerminalRunning } : null}
                      />
                    </div>
                    {!readOnly ? (
                      <button
                        type="button"
                        data-terminal-composer-toggle
                        aria-expanded={!composerHidden}
                        disabled={!composerHidden && composerHeld}
                        title={
                          composerHidden && composerWaiting
                            ? t("terminalComposer.waiting")
                            : undefined
                        }
                        onClick={toggleTerminalComposer}
                        className={classNames(
                          "ml-2 inline-flex shrink-0 items-center gap-1.5 rounded-md border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-3 text-[13px] text-[var(--color-text-primary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] disabled:opacity-50",
                          // Centred on the member keys, measured from the bottom so the phone's
                          // ticker above the row cannot move it: the dock's py-1, the row's 0.375rem
                          // wrap gap, and half of what the 2.5rem key box adds to this 2rem key.
                          // Touch screens keep the 2rem frame, padded to 44px like the member tiles,
                          // whose taller touch box puts their centre 2rem above the row's bottom.
                          `mb-3.5 h-8 [@media(pointer:coarse)]:mb-4 ${framedTouchTextKey}`,
                        )}
                      >
                        {composerHidden ? (
                          <ChevronUpIcon size={14} />
                        ) : (
                          <ChevronDownIcon size={14} />
                        )}
                        <span>
                          {composerHidden
                            ? t("terminalComposer.open")
                            : t("terminalComposer.close")}
                        </span>
                        {composerHidden && composerWaiting ? (
                          <span
                            aria-hidden="true"
                            data-terminal-composer-waiting
                            className="size-1.5 bg-[var(--color-text-primary)]"
                          />
                        ) : null}
                      </button>
                    ) : null}
                  </div>
                </div>
              ) : null}
              {!readOnly && (
                <>
                  {showAppPermissionNotice ? (
                    <ChatGptAppPermissionNotice onDismiss={dismissAppPermissionNotice} />
                  ) : null}
                  {notificationOffer.visible && !hideDockForKeyboard ? (
                    <NotificationPrompt
                      onDismiss={notificationOffer.dismiss}
                      restoreFocus={restoreNotificationFocus}
                    />
                  ) : null}
                  {selectedGroupId ? (
                    <WorkViewComposerSlot groupId={selectedGroupId} hidden={composerHidden}>
                      <ChatComposer
                        isDark={isDark}
                        prefixOnlyDraft={prefixOnlyDraft}
                        taskMentionFilter={
                          mentionKind === "group" ? (mentionFilter ?? "") : undefined
                        }
                        taskById={taskById}
                        pathRoot={messagePaths?.rootPath}
                        isSmallScreen={isSmallScreen}
                        // Opened in the terminals view, it stays whole until Hide puts it away,
                        // including on a phone, where an idle composer would otherwise shrink.
                        keepExpanded={
                          mobileAppHeaderReserved || (terminalDockShown && !composerHidden)
                        }
                        onHoldChange={setComposerHold}
                        onCompactChange={handleComposerCompact}
                        selectedGroupId={selectedGroupId}
                        actors={actors}
                        recipientActorsBusy={recipientActorsBusy}
                        selectedGroupActorsHydrating={selectedGroupActorsHydrating}
                        destGroupId={destGroupId}
                        setDestGroupId={setDestGroupId}
                        composerGroupSettled={composerGroupSettled}
                        defaultSendTo={defaultSendTo}
                        composerRouteGroups={composerRouteGroups}
                        destGroupScopeLabel={destGroupScopeLabel}
                        busy={busy}
                        sendInFlight={sendInFlight}
                        uploadInFlight={uploadInFlight}
                        onStopUploadWaiting={stopUploadWaiting}
                        recentMessages={chatMessages}
                        suggestionSourceMessages={suggestionSourceMessages}
                        replyTarget={replyTarget}
                        onCancelReply={cancelReply}
                        quotedPresentationRef={quotedPresentationRef}
                        onClearQuotedPresentationRef={clearQuotedPresentationRef}
                        quotedVoiceDocumentRef={quotedVoiceDocumentRef}
                        onQuoteVoiceDocumentRef={handleQuoteVoiceDocumentReference}
                        onClearQuotedVoiceDocumentRef={clearQuotedVoiceDocumentRef}
                        toTokens={toTokens}
                        unavailableRecipients={unavailableRecipients}
                        onToggleRecipient={toggleRecipient}
                        onClearRecipients={clearRecipients}
                        composerFiles={composerFiles}
                        onRemoveComposerFile={removeComposerFile}
                        appendComposerFiles={appendComposerFiles}
                        fileInputRef={fileInputRef}
                        composerRef={composerRef}
                        setComposerText={setComposerText}
                        composerGroupMentionTokens={composerGroupMentionTokens}
                        setComposerGroupMentionTokens={setComposerGroupMentionTokens}
                        composerAgentMentionTokens={composerAgentMentionTokens}
                        setComposerAgentMentionTokens={setComposerAgentMentionTokens}
                        messageMode={messageMode}
                        setMessageMode={setMessageMode}
                        onSendMessage={sendMessage}
                        showMentionMenu={showMentionMenu}
                        setShowMentionMenu={setShowMentionMenu}
                        mentionSuggestions={mentionSuggestions}
                        connectMentionStatus={
                          mentionKind === "group" ? connectMentionStatus : undefined
                        }
                        mentionSelectedIndex={mentionSelectedIndex}
                        setMentionSelectedIndex={setMentionSelectedIndex}
                        setMentionFilter={setMentionFilter}
                        setMentionKind={setMentionKind}
                        setMentionActorScope={setMentionActorScope}
                        setMentionTargetGroupId={setMentionTargetGroupId}
                        setMentionTriggerIndex={setMentionTriggerIndex}
                        slashCommands={slashCommands}
                      />
                    </WorkViewComposerSlot>
                  ) : (
                    // With no Group open there is no composer, but sends waiting to be restored
                    // still need a place to be seen and discarded.
                    <div className="flex-shrink-0 px-2 pb-2 sm:px-4">
                      <div className="chat-reading-width">
                        <ComposerFailedSends groupId="" isDark={isDark} />
                      </div>
                    </div>
                  )}
                </>
              )}
            </section>
          ) : null}

          {showSplitSurface && columnSurface ? (
            <ResizableSidePanel
              groupId={selectedGroupId}
              surface={columnSurface}
              container={splitLayoutRef}
              isDark={isDark}
            >
              {({ compact, toggleCompact }) => (
                <>
                  {columnSurface === "resources" ? (
                    // The docked panel is mounted once and laid over this slot; it never moves
                    // into the column, because moving an iframe reloads it.
                    <div
                      ref={setResourceColumnSlot}
                      className="flex min-h-0 min-w-0 flex-1"
                      data-resource-panel-slot
                    />
                  ) : null}
                  {activeSidePanel === "files" ? (
                    // The tree stays mounted under a panel docked over the column, so coming back
                    // to it finds the same scroll position and typed path. The wrapper hides the
                    // loading placeholder too.
                    <div
                      className="flex min-h-0 min-w-0 flex-1 flex-col"
                      hidden={columnSurface === "resources"}
                    >
                      <Suspense fallback={<ChatLazyFallback className="flex-1" />}>
                        <WorkspaceFilesPanel
                          files={panelWorkspaceFiles}
                          isDark={isDark}
                          readOnly={!!readOnly}
                          // Keep a recovery command in the file panel when the main area has none.
                          showAttachCommand={!readOnly && !mainShowsAttachCommand}
                          // Routed through the selector so closing clears the column instead of
                          // letting the other surface pop up in its place.
                          onClose={() => {
                            workspaceFilesTriggerRef.current?.focus({ preventScroll: true });
                            selectSidePanel("files");
                          }}
                          onAttachPath={attachWorkspacePath}
                          onPinPath={pinWorkspacePath}
                        />
                      </Suspense>
                    </div>
                  ) : columnSurface === "presentation" ? (
                    // Presentation: the slot list that phones already use; a slot opens as a tab.
                    <Suspense fallback={<ChatLazyFallback className="flex-1" />}>
                      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
                        <PresentationRail
                          groupId={selectedGroupId}
                          compact={compact}
                          onToggleCompact={toggleCompact}
                          presentation={groupPresentation}
                          isDark={isDark}
                          readOnly={readOnly}
                          attentionSlots={presentationAttention}
                          onOpenSlot={openPresentationSlot}
                          onPinSlot={pinPresentationSlot}
                          onClose={() => {
                            presentationTriggerRef.current?.focus({ preventScroll: true });
                            selectSidePanel("presentation");
                          }}
                        />
                      </div>
                    </Suspense>
                  ) : null}
                </>
              )}
            </ResizableSidePanel>
          ) : null}

          {!isSmallScreen &&
          selectedGroupId &&
          (resourcePanel.tabs.length > 0 || resourcePanel.open) ? (
            <Suspense fallback={null}>
              <ResourcePanel
                key={selectedGroupId}
                groupId={selectedGroupId}
                dock={resourcePanelDock}
                visible={resourcePanelDock === "right" || displayedView !== "terminals"}
                slot={resourcePanelDock === "right" ? resourceColumnSlot : chatWorkSurface}
                container={splitLayoutRef}
                files={panelWorkspaceFiles}
                scopeReady={workspaceScopeReady}
                isDark={isDark}
                readOnly={!!readOnly}
                presentation={resourcePresentation}
                onLocateMessage={locateMessageFromPanel}
                onAttachPath={attachWorkspacePath}
                onRestore={restoreResourceEntry}
                onCollapse={() => resourcePanelTriggerRef.current?.focus({ preventScroll: true })}
                // Files or Presentation in the right column comes back when the last tab closes,
                // as when the panel collapses; otherwise the empty panel waits for the next one.
                onEmptied={activeSidePanel ? closeResourcePanel : undefined}
              />
            </Suspense>
          ) : null}

          <MobilePresentationSurface
            isOpen={isSmallScreen && resourcePanelExpanded}
            keepMounted={isSmallScreen && !!selectedGroupId && resourcePanel.tabs.length > 0}
            isDark={isDark}
            surface="resources"
            label={t("resourcePanel.tabs")}
            onClose={closeResourcePanel}
          >
            <Suspense fallback={<ChatLazyFallback className="flex-1" />}>
              <ResourcePanel
                key={selectedGroupId}
                groupId={selectedGroupId}
                dock={resourceDock}
                layout="phone"
                visible={resourcePanelExpanded}
                slot={null}
                container={splitLayoutRef}
                files={panelWorkspaceFiles}
                scopeReady={workspaceScopeReady}
                isDark={isDark}
                readOnly
                presentation={resourcePresentation}
                onLocateMessage={locateMessageFromPanel}
                onAttachPath={attachWorkspacePath}
                onEmptied={closeResourcePanel}
              />
            </Suspense>
          </MobilePresentationSurface>

          <MobilePresentationSurface
            isOpen={showMobileFiles && !resourcePanelExpanded}
            keepMounted={showMobileFiles}
            isDark={isDark}
            surface="files"
            label={t("workspaceFilesTitle", { defaultValue: "Files" })}
            onClose={closeMobileFiles}
          >
            <Suspense fallback={<ChatLazyFallback className="flex-1" />}>
              <div className="flex min-h-0 flex-1 flex-col">
                {workspaceFiles.mode === "changes" && workspaceFiles.changes.selection ? (
                  <WorkspaceViewer
                    files={viewerWorkspaceFiles}
                    isDark={isDark}
                    readOnly
                    onAttach={(path) => {
                      attachWorkspacePath(path);
                      closeMobileFiles();
                    }}
                  />
                ) : (
                  <WorkspaceFilesPanel
                    files={panelWorkspaceFiles}
                    isDark={isDark}
                    readOnly
                    showAttachCommand={!readOnly}
                    onClose={closeMobileFiles}
                    onAttachPath={(path) => {
                      attachWorkspacePath(path);
                      closeMobileFiles();
                    }}
                  />
                )}
              </div>
            </Suspense>
          </MobilePresentationSurface>

          <MobilePresentationSurface
            isOpen={
              isSmallScreen &&
              mobileSurface === "presentation" &&
              !showMobilePresentationViewer &&
              !resourcePanelExpanded
            }
            keepMounted={isSmallScreen && mobileSurface === "presentation"}
            isDark={isDark}
            label={t("presentationSectionLabel", { defaultValue: "Presentation" })}
            onClose={closeMobilePresentation}
          >
            <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
              <Suspense fallback={<ChatLazyFallback className="flex-1" />}>
                <PresentationRail
                  groupId={selectedGroupId}
                  presentation={groupPresentation}
                  isDark={isDark}
                  readOnly={readOnly}
                  onClose={closeMobilePresentation}
                  attentionSlots={presentationAttention}
                  onOpenSlot={openPresentationSlot}
                  onPinSlot={pinPresentationSlot}
                />
              </Suspense>
            </div>
          </MobilePresentationSurface>

          {selectedGroupId ? (
            <AttachmentLightbox
              groupId={selectedGroupId}
              isDark={isDark}
              canOpenInPanel={!isSmallScreen}
            />
          ) : null}
        </div>
      </main>
    </div>
  );
}
