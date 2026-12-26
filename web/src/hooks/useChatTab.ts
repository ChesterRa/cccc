import {
  getDisplayedTaskView,
  getTaskView,
  useDisplayedTaskView,
  useEndTaskViewOnGroupChange,
  useTaskView,
  useTaskViewStore,
} from "../features/taskView/taskViewStore";
import { chatSetupRequirements, projectScopeRoot } from "./chat/chatSetupRequirements";
import { getSelectedGroupStatus } from "../utils/groupStatus";
import { clearOpenedMessageFromUrl, shouldShowInConversation } from "./chat/chatTabBasics";
import { sentMessageShowsInTaskView } from "../features/taskView/taskSendVisibility";
import { useTaskViewPrefill } from "../features/taskView/useTaskViewPrefill";
import { groupMessagesVisible } from "../stores/useUIStore";
import { useMemo, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  useGroupStore,
  useUIStore,
  useComposerStore,
  useModalStore,
  useFormStore,
  selectChatBucketState,
} from "../stores";
import {
  getEffectiveComposerDestGroupId,
  isComposerGroupSettled,
  normalizeReplyMessageMode,
} from "../stores/useComposerStore";
import {
  CHAT_SCROLL_SNAPSHOT_COORDINATE_VERSION,
  type ChatScrollSnapshot,
  getChatSession,
} from "../stores/useUIStore";
import { useChatOutboxStore, selectOutboxEntries } from "../stores/chatOutboxStore";
import { beginPendingPageWork } from "../stores/usePendingPageWork";
import type { Actor, GroupRuntimeStatus, LedgerEvent, MessageRef } from "../types";
import {
  formatSendMessageError,
  isFormalChatMessageEvent,
  isSendResultUnknown,
} from "../utils/chatSend";
import { CHET_SELECTOR, chetGeneration } from "../utils/chetIdentity";
import { messageModeForRecipients } from "../stores/composerMessageMode";
import { parseSlashCommandInput } from "../utils/slashCommands";
import { useSlashCommands, type SlashDispatchMessageOptions } from "./useSlashCommands";
import { useSlashSkillDispatch } from "./useSlashSkillDispatch";
import { useConnectMentionGroups } from "./useConnectMentionGroups";
import {
  pruneComposerAgentMentionTokens,
  pruneComposerGroupMentionTokens,
} from "./composerGroupMentions";
import {
  buildComposerConnectGroupRefs,
  buildComposerLocalGroupRouteRefs,
} from "./composerLocalGroupRouteRefs";
import { buildComposerSendPlanTargets } from "./composerSendPlan";
import {
  buildComposerMentionSuggestions,
  type ComposerMentionKind,
} from "../pages/chat/chatMentionSuggestions";
import { useRemoteComposerMention } from "./useRemoteComposerMention";
import {
  completeCanonicalOutboxReconciliation,
  confirmsLocalSend,
  reconcileCanonicalOutboxEvent,
} from "../utils/chatOutboxReconciliation";
import {
  consumeChatSendScrollRequest,
  createChatSendScrollRequest,
  invalidateChatSendScrollRequestForOwner,
  type ChatSendScrollRequest,
} from "../utils/chatSendScrollRequest";

import { shouldFollowChatSendFromViewport } from "./chat/chatSendAutoFollow";
import {
  buildComposerSendRecipientTokens,
  buildComposerSendRoutingSnapshot,
  captureSendComposerState,
  clearSendComposerState,
  describeSendFailure,
  restoreFailedSendComposerState,
  shouldRestoreComposerAfterFailedSend,
  unavailableComposerRecipients,
} from "./chat/chatComposerState";
export * from "./chat/chatTabBasics";
export * from "./chat/chatStreamingProjection";
export * from "./chat/chatReplySlots";
export * from "./chat/chatMessageOrdering";
export * from "./chat/chatComposerState";
import {
  buildAssistantPlaceholders,
  buildOptimisticMessage,
  dispatchPreparedMessage,
  retrySendKey,
} from "./chat/chatMessageSend";
import { prepareComposerMessage } from "./chat/prepareComposerMessage";
import { useChatMessageActions } from "./chat/useChatMessageActions";
import { useChatMessageView } from "./chat/useChatMessageView";
import { matchesChatFilters, shownChatFilter } from "./chat/chatMessageFilters";
import { setPinned, usePinStore } from "../features/pins/pinStore";
import { useTaskReferenceIndex } from "./chat/useTaskReferenceIndex";
import { useShallow } from "zustand/react/shallow";
interface UseChatTabOptions {
  selectedGroupId: string;
  selectedGroupRunning: boolean | null;
  /** The selected Group's runtime as the top bar reads it. */
  selectedGroupRuntimeStatus?: GroupRuntimeStatus | null;
  /** False while the selected Group's members or their running state are still loading. */
  selectedGroupActorsSettled?: boolean;
  actors: Actor[];
  recipientActors: Actor[];
  showMentionMenu?: boolean;
  mentionFilter?: string;
  mentionKind?: ComposerMentionKind;
  mentionActorScope?: "selected" | "destination";
  mentionTriggerIndex?: number | null;
  /** Callback for when message is sent */
  onMessageSent?: () => void;
  /** Refs for composer interactions */
  composerRef?: React.RefObject<HTMLTextAreaElement | null>;
  fileInputRef?: React.RefObject<HTMLInputElement | null>;
  /** Chat at bottom ref for scroll state */
  chatAtBottomRef?: React.MutableRefObject<boolean>;
  /** Scroll container ref for programmatic scrolling (e.g. after send) */
  scrollRef?: React.MutableRefObject<HTMLDivElement | null>;
}

type TaskMembers = { taskId: string; memberIds: ReadonlySet<string> };
const NO_TASK_MEMBERS: ReadonlySet<string> = new Set();
// With a fresh 120-message tail, ten pages of 50 reach this threshold. Evicting
// the Group's history also restores its allowance, without a separate counter.
const USER_HISTORY_FILL_LIMIT = 600;

/** The members of the task view on screen, or none when that view shows another task. */
function taskMembersFor(current: TaskMembers, taskId: string): ReadonlySet<string> {
  return current.taskId === taskId ? current.memberIds : NO_TASK_MEMBERS;
}

// A waking tab can reload as it becomes visible. A row in its background
// list is not a landing yet. Let the page keep its message link through that
// transition, without delaying jumps on a page already in the foreground.
function useMessageLandingReady(active: boolean) {
  const [waiting, setWaiting] = useState(false);
  useLayoutEffect(() => {
    if (!active) return;
    let frame = 0;
    const changed = () => {
      cancelAnimationFrame(frame);
      if (document.hidden) setWaiting(true);
      else frame = requestAnimationFrame(() => setWaiting(document.hidden));
    };
    setWaiting(document.hidden);
    document.addEventListener("visibilitychange", changed);
    return () => {
      document.removeEventListener("visibilitychange", changed);
      cancelAnimationFrame(frame);
    };
  }, [active]);
  return !active || (!waiting && !document.hidden);
}

export function useChatTab({
  selectedGroupId,
  selectedGroupRunning,
  selectedGroupRuntimeStatus = null,
  selectedGroupActorsSettled = true,
  actors,
  recipientActors,
  showMentionMenu = false,
  mentionFilter = "",
  mentionKind = "agent",
  mentionActorScope = "selected",
  mentionTriggerIndex,
  onMessageSent,
  composerRef,
  fileInputRef,
  chatAtBottomRef,
  scrollRef,
}: UseChatTabOptions) {
  const { t } = useTranslation(["chat", "common"]);
  const [sendScrollRequest, setSendScrollRequest] = useState<ChatSendScrollRequest | null>(null);
  // A jump opens its message at the reading top of the live list, below any chrome laid over it.
  // It belongs to the filter it landed in.
  const [liveJump, setLiveJump] = useState<{
    groupId: string;
    eventId: string;
    requestId: number;
    filter: ReturnType<typeof getChatSession>["chatFilter"];
    highlight?: false;
  } | null>(null);
  const nextLiveJumpIdRef = useRef(0);
  // The live list marks a message whose whole row it shows now, without a jump.
  const highlightVisibleMessageRef = useRef<((eventId: string) => boolean) | null>(null);
  const nextSendScrollRequestIdRef = useRef(0);
  // ============ Stores ============
  const {
    events,
    streamingEvents,
    chatWindow,
    chatWindowPending,
    hasMoreHistory,
    hasLoadedTail,
    isLoadingHistory,
  } = useGroupStore(
    useShallow((state) => {
      const bucket = selectChatBucketState(state, selectedGroupId);
      return {
        events: bucket.events,
        streamingEvents: bucket.streamingEvents,
        chatWindow: bucket.chatWindow,
        chatWindowPending: bucket.chatWindowPending,
        hasMoreHistory: bucket.hasMoreHistory,
        hasLoadedTail: bucket.hasLoadedTail,
        isLoadingHistory: bucket.isLoadingHistory,
      };
    }),
  );
  const groups = useGroupStore((state) => state.groups);
  const appendEvent = useGroupStore((state) => state.appendEvent);
  const upsertStreamingEvent = useGroupStore((state) => state.upsertStreamingEvent);
  const removeStreamingEventsByPrefix = useGroupStore(
    (state) => state.removeStreamingEventsByPrefix,
  );
  const promoteStreamingEventsByPrefix = useGroupStore(
    (state) => state.promoteStreamingEventsByPrefix,
  );
  const groupDoc = useGroupStore((state) => state.groupDoc);
  const groupContext = useGroupStore((state) => state.groupContext);
  const groupSettings = useGroupStore((state) => state.groupSettings);
  const closeChatWindow = useGroupStore((state) => state.closeChatWindow);
  const openChatWindow = useGroupStore((state) => state.openChatWindow);
  const loadMoreChatWindowAfter = useGroupStore((state) => state.loadMoreChatWindowAfter);
  const loadMoreHistory = useGroupStore((state) => state.loadMoreHistory);

  const busy = useUIStore((s) => s.busy);
  const chatSessions = useUIStore((s) => s.chatSessions);
  const setChatFilter = useUIStore((s) => s.setChatFilter);
  const setChatSenderFilter = useUIStore((s) => s.setChatSenderFilter);
  const setShowScrollButton = useUIStore((s) => s.setShowScrollButton);
  const setChatUnreadCount = useUIStore((s) => s.setChatUnreadCount);
  const setChatScrollSnapshot = useUIStore((s) => s.setChatScrollSnapshot);
  const setChatMobileSurface = useUIStore((s) => s.setChatMobileSurface);
  const showError = useUIStore((s) => s.showError);

  const setChatAtBottom = useCallback(
    (value: boolean) => {
      if (chatAtBottomRef) chatAtBottomRef.current = value;
    },
    [chatAtBottomRef],
  );
  const showNotice = useUIStore((s) => s.showNotice);

  const chatSession = useMemo(
    () => getChatSession(selectedGroupId, chatSessions),
    [selectedGroupId, chatSessions],
  );
  const {
    chatFilter: storedChatFilter,
    chatSenderFilter,
    showScrollButton,
    chatUnreadCount,
    scrollSnapshot,
  } = chatSession;
  // Pinned is the user's: an exhibit never reads or offers it. ChatTab reads the pins.
  const webReadOnly = useUIStore((state) => state.webReadOnly);
  const pinsUnsupported = usePinStore((state) => !!state.groups[selectedGroupId]?.unsupported);
  const pinnedTabOffered = !webReadOnly && !pinsUnsupported;
  const chatFilter = shownChatFilter(storedChatFilter, {
    pinned: pinnedTabOffered,
    attachments: !webReadOnly,
  });
  const senders = chatSenderFilter;
  const userChatVisible = useUIStore(
    (state) => chatFilter === "user" && groupMessagesVisible(selectedGroupId, state),
  );
  const taskView = useTaskView(selectedGroupId);
  useEndTaskViewOnGroupChange(selectedGroupId);
  const taskViewPrefix = useCallback((taskId: string) => t("taskViewPrefill", { taskId }), [t]);
  // The prefix follows the view on screen: a message's context window hides the task's
  // conversation, so a draft started there must not carry the task's number.
  const displayedTaskView = useDisplayedTaskView(selectedGroupId);
  const { prefixOnlyDraft, refillAfterSend } = useTaskViewPrefill(
    selectedGroupId,
    displayedTaskView,
    !webReadOnly,
    taskViewPrefix,
  );
  // A sent message hidden by the filters raises a notice that stays until dismissed, so it can
  // lead back from another Group. Once its own Group's view shows the message, for example
  // after Waiting for you returns to All, the notice no longer holds and is retired.
  const hiddenSendNotice = useRef<{ notice: unknown; groupId: string; event: LedgerEvent } | null>(
    null,
  );

  const {
    composerGroupMentionTokens,
    setComposerGroupMentionTokens,
    composerAgentMentionTokens,
    setComposerAgentMentionTokens,
    activeGroupId,
    composerFiles,
    toText,
    replyTarget,
    quotedPresentationRef,
    quotedVoiceDocumentRef,
    messageMode,
    destGroupId,
    setComposerText,
    setComposerFiles,
    setToText,
    setReplyToText,
    setReplyTarget,
    setQuotedPresentationRef,
    setQuotedVoiceDocumentRef,
    setMessageMode,
    setDestGroupId,
  } = useComposerStore(
    useShallow((s) => ({
      composerGroupMentionTokens: s.composerGroupMentionTokens,
      setComposerGroupMentionTokens: s.setComposerGroupMentionTokens,
      composerAgentMentionTokens: s.composerAgentMentionTokens,
      setComposerAgentMentionTokens: s.setComposerAgentMentionTokens,
      activeGroupId: s.activeGroupId,
      composerFiles: s.composerFiles,
      toText: s.toText,
      replyTarget: s.replyTarget,
      quotedPresentationRef: s.quotedPresentationRef,
      quotedVoiceDocumentRef: s.quotedVoiceDocumentRef,
      messageMode: s.messageMode,
      destGroupId: s.destGroupId,
      setComposerText: s.setComposerText,
      setComposerFiles: s.setComposerFiles,
      setToText: s.setToText,
      setReplyToText: s.setReplyToText,
      setReplyTarget: s.setReplyTarget,
      setQuotedPresentationRef: s.setQuotedPresentationRef,
      setQuotedVoiceDocumentRef: s.setQuotedVoiceDocumentRef,
      setMessageMode: s.setMessageMode,
      setDestGroupId: s.setDestGroupId,
    })),
  );
  const composerGroupSettled = isComposerGroupSettled(activeGroupId, selectedGroupId);
  const { setRecipientsModal, setRelayModal, openModal } = useModalStore(
    useShallow((s) => ({
      setRecipientsModal: s.setRecipientsModal,
      setRelayModal: s.setRelayModal,
      openModal: s.openModal,
    })),
  );
  const { setNewActorRole } = useFormStore(
    useShallow((s) => ({ setNewActorRole: s.setNewActorRole })),
  );

  // Outbox (optimistic pending messages) — stable selector, no new array allocation.
  const outboxEntries = useChatOutboxStore(
    useCallback((s) => selectOutboxEntries(s, selectedGroupId), [selectedGroupId]),
  );
  const enqueueOutbox = useChatOutboxStore((s) => s.enqueue);
  const removeOutbox = useChatOutboxStore((s) => s.remove);
  const sendInFlightRef = useRef(false);
  const [sendInFlight, setSendInFlight] = useState(false);
  const uploadAbortRef = useRef<AbortController | null>(null);
  const [uploadInFlight, setUploadInFlight] = useState(false);
  const stopUploadWaiting = useCallback(() => {
    uploadAbortRef.current?.abort();
    setUploadInFlight(false);
  }, []);

  // ============ Computed Values ============

  const resolveAssistantTargets = useCallback(
    (tokens: string[]): Actor[] => {
      const normalized = tokens.map((token) => String(token || "").trim()).filter((token) => token);
      const resolved = new Map<string, Actor>();
      const policy = groupSettings?.default_send_to || "foreman";
      const effectiveTokens =
        normalized.length > 0 ? normalized : policy === "foreman" ? ["@foreman"] : ["@all"];
      const allActors = actors.filter((actor) => {
        const actorId = String(actor.id || "").trim();
        const internalKind = String(actor.internal_kind || "").trim();
        return actorId && actorId !== "user" && !internalKind;
      });
      const peers = allActors.filter((actor) => String(actor.role || "").trim() !== "foreman");
      const foremen = allActors.filter((actor) => String(actor.role || "").trim() === "foreman");

      const addActors = (items: Actor[]) => {
        for (const actor of items) {
          const actorId = String(actor.id || "").trim();
          if (!actorId || resolved.has(actorId)) continue;
          resolved.set(actorId, actor);
        }
      };

      for (const token of effectiveTokens) {
        if (token === "@all") {
          addActors(allActors);
          continue;
        }
        if (token === "@peers") {
          addActors(peers);
          continue;
        }
        if (token === "@foreman") {
          addActors(foremen);
          continue;
        }
        const actor = allActors.find((item) => String(item.id || "").trim() === token);
        if (actor) addActors([actor]);
      }

      return Array.from(resolved.values()).filter(
        (actor) => String(actor.runtime || "").trim() === "codex",
      );
    },
    [actors, groupSettings?.default_send_to],
  );

  // Recipient parsing accepts tokens selected from either the current group or
  // the destination group, because @ suggestions can switch source by cursor
  // position while selected chips still serialize into one toText field.
  const validRecipientSet = useMemo(() => {
    const out = new Set<string>(["@all", "@foreman", "@peers", CHET_SELECTOR]);
    for (const a of actors) {
      const id = String(a.id || "").trim();
      if (id) out.add(id);
    }
    for (const a of recipientActors) {
      const id = String(a.id || "").trim();
      if (id) out.add(id);
    }
    return out;
  }, [actors, recipientActors]);

  const crossGroupValidRecipientSet = useMemo(() => {
    // Keep an existing service target visible on a changed route so the
    // server can reject an unsupported relay, rather than silently retarget it.
    const out = new Set<string>(["@all", "@foreman", "@peers", CHET_SELECTOR]);
    for (const a of recipientActors) {
      const id = String(a.id || "").trim();
      if (id) out.add(id);
    }
    return out;
  }, [recipientActors]);

  // Send group ID (respects cross-group destination)
  const sendGroupId = useMemo(() => {
    return getEffectiveComposerDestGroupId(destGroupId, activeGroupId, selectedGroupId);
  }, [destGroupId, activeGroupId, selectedGroupId]);

  // Parse toText into validated tokens
  const toTokens = useMemo(() => {
    if (replyTarget?.crossGroup) return [];
    return buildComposerSendRecipientTokens({
      toText,
      isCrossGroup: !!sendGroupId && !!selectedGroupId && sendGroupId !== selectedGroupId,
      validRecipientSet,
      crossGroupValidRecipientSet,
    });
  }, [
    crossGroupValidRecipientSet,
    replyTarget,
    sendGroupId,
    selectedGroupId,
    toText,
    validRecipientSet,
  ]);

  const unavailableRecipients = useMemo(
    () =>
      unavailableComposerRecipients({
        toText,
        isCrossGroup: !!sendGroupId && !!selectedGroupId && sendGroupId !== selectedGroupId,
        replyTarget,
        validRecipientSet,
        crossGroupValidRecipientSet,
      }),
    [
      crossGroupValidRecipientSet,
      replyTarget,
      selectedGroupId,
      sendGroupId,
      toText,
      validRecipientSet,
    ],
  );

  const composerRouteGroups = groups;
  const connectMentions = useConnectMentionGroups(
    selectedGroupId,
    showMentionMenu && mentionKind === "group" && composerGroupSettled,
  );
  // Subscribe to the referenced target, not every composer keystroke. The
  // resolved snapshot is stable until the user changes mention context.
  const remoteMention = useRemoteComposerMention(
    mentionKind,
    mentionActorScope,
    mentionTriggerIndex,
  );

  // Message-body mentions are text helpers: @ autocompletes names/references, # adds delegation hints.
  const mentionSuggestions = useMemo(() => {
    const mentionActors = remoteMention
      ? remoteMention.actors
          .filter((actor) => actor.enabled)
          .map((actor) => ({ id: actor.id, title: actor.title || undefined }))
      : mentionKind === "agent" && mentionActorScope === "selected"
        ? actors
        : recipientActors;
    return buildComposerMentionSuggestions({
      kind: mentionKind,
      filter: mentionFilter,
      recipientActors: mentionActors,
      groups: composerRouteGroups,
      remoteGroups: connectMentions.groups,
    });
  }, [
    actors,
    composerRouteGroups,
    mentionActorScope,
    mentionFilter,
    mentionKind,
    recipientActors,
    remoteMention,
    connectMentions.groups,
  ]);

  // Project root
  const projectRoot = useMemo(() => projectScopeRoot(groupDoc), [groupDoc]);

  // Has foreman
  const hasForeman = useMemo(() => actors.some((a) => a.role === "foreman"), [actors]);

  // Selected group running state
  // Setup checklist conditions
  const selectedGroupStatusKey =
    selectedGroupId && selectedGroupActorsSettled
      ? getSelectedGroupStatus(selectedGroupRunning, selectedGroupRuntimeStatus, groupDoc?.state)
          .key
      : null;
  const {
    needsScope,
    needsActors,
    needsStart,
    needsNativeResume,
    nativeResumeActorId,
    showSetupCard,
  } = chatSetupRequirements(
    selectedGroupId,
    projectRoot,
    actors,
    selectedGroupRunning,
    selectedGroupStatusKey,
  );
  const dispatchSlashSkillMessage = useSlashSkillDispatch({
    selectedGroupId,
    toTokens,
    setChatFilter,
    setChatMobileSurface,
    enqueueOutbox,
    removeOutbox,
    showError,
    onMessageSent,
    t,
  });

  const beginSlashDispatch = useCallback(
    (text: string, options: SlashDispatchMessageOptions) => {
      const state = useComposerStore.getState();
      // A slash command may resolve differently after a capability refresh. Never reuse an
      // accepted ID unless its resolved command, recipients and reply target also match.
      const retryKey = JSON.stringify([
        "slash",
        selectedGroupId,
        text,
        toTokens,
        options.command || "",
        options.capabilityId || "",
        options.replyTarget || null,
      ]);
      const previous = state.retryCandidate;
      const same =
        previous?.originGroupId === selectedGroupId &&
        previous.retryKey === retryKey &&
        previous.text === state.composerText &&
        previous.files.length === state.composerFiles.length &&
        previous.files.every((file, index) => file === state.composerFiles[index]);
      const clientId = same
        ? previous.id
        : `local_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`;
      const snapshot = captureSendComposerState(selectedGroupId, clientId, retryKey);
      const afterClear = clearSendComposerState(selectedGroupId);
      return { clientId, restore: () => restoreFailedSendComposerState(snapshot, afterClear) };
    },
    [selectedGroupId, toTokens],
  );

  const { slashCommands, tryExecuteSlashCommand } = useSlashCommands({
    selectedGroupId,
    beginDispatch: beginSlashDispatch,
    showError,
    showNotice,
    dispatchMessage: dispatchSlashSkillMessage,
    onExecuted: () => {
      if (fileInputRef?.current && useComposerStore.getState().composerFiles.length === 0)
        fileInputRef.current.value = "";
    },
    t,
  });

  const {
    inChatWindow,
    chatViewKey,
    liveWorkEvents,
    unfilteredLiveChatMessages,
    chatMessages,
    hasAnyChatMessages,
    chatInitialScrollAnchorId,
    chatInitialScrollAnchorOffsetPx,
    chatInitialScrollOffsetPx,
    chatInitialScrollHighlight,
    liveJumpActive,
    chatWindowProps,
    chatInitialScrollTargetId,
    chatHighlightEventId,
    effectiveIsLoadingHistory,
    effectiveHasMoreHistory,
    chatEmptyState,
    senderHistoryError,
    loadSenderHistory,
    pinnedActive,
    attachmentsActive,
    pinnedError,
    pinnedUnavailable,
    retryPinned,
    taskViewActive,
    taskViewLoading,
    taskViewError,
    taskViewTruncated,
    taskViewContextIncomplete,
    taskViewMemberIds,
    retryTaskView,
  } = useChatMessageView({
    selectedGroupId,
    liveJump,
    events,
    streamingEvents,
    outboxEntries,
    chatWindow,
    chatFilter,
    senders,
    taskId: webReadOnly ? undefined : taskView?.taskId,
    scrollSnapshot,
    hasLoadedTail,
    hasMoreHistory,
    isLoadingHistory,
    groupDoc,
    groupContext,
    groupSettings,
    actors,
    needsActors,
  });
  // The task view's members as of the last render, kept with their task: a send is judged against
  // the view shown when it completes, so one that completes after the reader moved to another
  // task is judged against that task, never the old one.
  const taskMembersRef = useRef<TaskMembers>({ taskId: "", memberIds: taskViewMemberIds });
  taskMembersRef.current = {
    taskId: webReadOnly ? "" : (taskView?.taskId ?? ""),
    memberIds: taskViewMemberIds,
  };
  useEffect(() => {
    const hidden = hiddenSendNotice.current;
    if (!hidden) return;
    const ui = useUIStore.getState();
    if (ui.notice !== hidden.notice) hiddenSendNotice.current = null;
    else if (
      hidden.groupId === selectedGroupId &&
      (taskViewActive
        ? chatMessages.some((event) => event.id === hidden.event.id)
        : matchesChatFilters(hidden.event, chatFilter, senders))
    ) {
      hiddenSendNotice.current = null;
      ui.dismissNotice();
    }
  }, [chatFilter, chatMessages, selectedGroupId, senders, taskViewActive]);

  const shouldFollowCurrentSend = useCallback(
    () =>
      groupMessagesVisible(selectedGroupId, useUIStore.getState()) &&
      shouldFollowChatSendFromViewport(scrollRef?.current, chatMessages.length),
    [chatMessages.length, scrollRef, selectedGroupId],
  );

  useEffect(() => {
    setSendScrollRequest((current) =>
      invalidateChatSendScrollRequestForOwner(current, selectedGroupId, chatViewKey),
    );
  }, [chatViewKey, selectedGroupId]);

  const consumeSendScrollRequest = useCallback((requestId: number) => {
    setSendScrollRequest((current) => consumeChatSendScrollRequest(current, requestId));
  }, []);

  // Choosing a filter or senders is the reader's own move: a message still on its way is no
  // longer waited for, and a message opened from outside gives way to the chosen view.
  const leaveForChosenView = useCallback(() => {
    const store = useGroupStore.getState();
    if (selectChatBucketState(store, selectedGroupId).chatWindow?.mode === "go") {
      closeChatWindow(selectedGroupId);
      clearOpenedMessageFromUrl();
    } else store.settleChatWindowPending(selectedGroupId);
  }, [closeChatWindow, selectedGroupId]);
  const updateChatFilter = useCallback(
    (nextFilter: ReturnType<typeof getChatSession>["chatFilter"]) => {
      if (!selectedGroupId) return;
      leaveForChosenView();
      setChatFilter(selectedGroupId, nextFilter);
    },
    [leaveForChosenView, selectedGroupId, setChatFilter],
  );
  const updateChatSenderFilter = useCallback(
    (value: ReturnType<typeof getChatSession>["chatSenderFilter"]) => {
      if (!selectedGroupId) return;
      leaveForChosenView();
      setChatSenderFilter(selectedGroupId, value);
    },
    [leaveForChosenView, selectedGroupId, setChatSenderFilter],
  );
  const toggleMessagePin = useCallback(
    async (eventId: string, pinned: boolean) => {
      if (!selectedGroupId) return;
      const result = await setPinned(selectedGroupId, eventId, pinned);
      if (result.ok) return;
      showError(
        result.code === "pin_limit_reached"
          ? t("pins.limitReached")
          : t(pinned ? "pins.pinFailed" : "pins.unpinFailed", { error: result.message }),
      );
    },
    [selectedGroupId, showError, t],
  );

  // Agent state snapshot
  const agentStates = useMemo(() => groupContext?.agent_states || [], [groupContext]);
  const taskById = useTaskReferenceIndex({
    groupId: selectedGroupId,
    events: chatMessages,
    tasksVersion: groupContext?.tasks_version,
    seedTasks: groupContext?.coordination?.tasks,
  });

  // ============ Actions ============

  const toggleRecipient = useCallback(
    (token: string) => {
      const t = token.trim();
      if (!t) return;
      // Do not discard an unavailable recipient when another chip is toggled.
      const cur = [
        ...new Set(
          useComposerStore
            .getState()
            .toText.split(",")
            .map((item) => item.trim())
            .filter(Boolean),
        ),
      ];
      const idx = cur.findIndex((x) => x === t);
      if (idx >= 0) {
        const next = cur.slice(0, idx).concat(cur.slice(idx + 1));
        setComposerAgentMentionTokens((tokens) =>
          tokens.filter((mention) => mention.scope !== "selected" || mention.actorId !== t),
        );
        setToText(next.join(", "));
      } else {
        // Chet is a separate audience domain and cannot be mixed with Actors.
        const next =
          t === CHET_SELECTOR ? [t] : cur.filter((item) => item !== CHET_SELECTOR).concat(t);
        setToText(next.join(", "));
      }
    },
    [setToText, setComposerAgentMentionTokens],
  );

  const clearRecipients = useCallback(() => {
    setToText("");
  }, [setToText]);

  const syncMentionRecipientsFromComposerText = useCallback(
    (textOrUpdater: string | ((prev: string) => string)) => {
      // Read the live text instead of subscribing to it: this hook feeds
      // ChatTab, and a per-keystroke subscription here re-renders the whole
      // message list under it.
      const text =
        typeof textOrUpdater === "function"
          ? textOrUpdater(useComposerStore.getState().composerText)
          : textOrUpdater;
      setComposerGroupMentionTokens((tokens) => pruneComposerGroupMentionTokens({ text, tokens }));
      const liveAgentMentionTokens = pruneComposerAgentMentionTokens({
        text,
        tokens: composerAgentMentionTokens,
      });
      if (liveAgentMentionTokens.length !== composerAgentMentionTokens.length) {
        setComposerAgentMentionTokens(liveAgentMentionTokens);
      }
      setComposerText(text);
    },
    [
      composerAgentMentionTokens,
      setComposerText,
      setComposerGroupMentionTokens,
      setComposerAgentMentionTokens,
    ],
  );

  const removeComposerFile = useCallback(
    (idx: number) => {
      setComposerFiles(composerFiles.filter((_, i) => i !== idx));
    },
    [composerFiles, setComposerFiles],
  );

  const {
    copyMessageLink,
    startReply,
    cancelReply,
    showRecipients,
    relayMessage,
    openSourceMessage,
    exitChatWindow,
    handleScrollButtonClick,
    handleScrollChange,
    handleScrollSnapshot,
    addAgent,
    loadCurrentGroupHistory,
  } = useChatMessageActions({
    selectedGroupId,
    actors,
    groupSettings,
    groupGeneration: groupDoc?.group_id === selectedGroupId ? chetGeneration(groupDoc) : "",
    composerRef,
    setChatAtBottom,
    hasForeman,
    inChatWindow,
    t,
    showError,
    showNotice,
    setDestGroupId,
    setReplyToText,
    setReplyTarget,
    setRecipientsModal,
    setRelayModal,
    openChatWindow,
    closeChatWindow,
    setShowScrollButton,
    setChatUnreadCount,
    setChatScrollSnapshot,
    setNewActorRole,
    openModal,
    loadMoreHistory,
  });

  // Another Group, filter, sender choice or task conversation ends a landed jump, so it never
  // returns when its view is shown again; so does a context window opening over it.
  const windowLanding = chatWindow?.landing;
  useEffect(() => {
    setLiveJump((current) =>
      current &&
      (current.groupId !== selectedGroupId ||
        current.filter !== chatFilter ||
        senders.length ||
        taskViewActive ||
        windowLanding !== undefined)
        ? null
        : current,
    );
  }, [selectedGroupId, chatFilter, senders.length, taskViewActive, windowLanding]);
  // A window opened from outside also leaves a task's conversation for good, so closing the
  // window does not bring the task back over the conversation.
  const outsideLanding =
    chatWindow?.mode === "go" && !chatWindow.restore ? chatWindow.landing : undefined;
  useEffect(() => {
    if (outsideLanding !== undefined && getTaskView(selectedGroupId))
      useTaskViewStore.getState().close();
  }, [outsideLanding, selectedGroupId]);

  const contextTailId = String(chatMessages.at(-1)?.id || "");
  const liveTailId = String(unfilteredLiveChatMessages.at(-1)?.id || "");
  const contextTailInLive =
    !!contextTailId && unfilteredLiveChatMessages.some((event) => event.id === contextTailId);
  const contextCenterInLive =
    !!chatWindow &&
    unfilteredLiveChatMessages.some((event) => event.id === chatWindow.centerEventId);
  const opening = chatWindowPending ?? chatWindow;
  const landingReady = useMessageLandingReady(opening?.mode === "go" && !opening.restore);
  // A message asked for from outside the conversation (a notification, link, panel or source
  // key) lands in the live list as soon as it is there, whether it was already loaded or arrives
  // while its context is read: in place when the view shows it, otherwise in All. Pinned,
  // Waiting for you and Attachments are server projections and always give way to All.
  useLayoutEffect(() => {
    const pending = chatWindowPending;
    if (!landingReady || !selectedGroupId || !pending || pending.mode !== "go" || pending.restore)
      return;
    const state = useGroupStore.getState();
    const bucket = selectChatBucketState(state, selectedGroupId);
    if (
      state.selectedGroupId !== selectedGroupId ||
      bucket.chatWindowPending?.requestId !== pending.requestId
    )
      return;
    const target = bucket.events.find(
      (event) =>
        event.id === pending.centerEventId &&
        isFormalChatMessageEvent(event) &&
        shouldShowInConversation(event),
    );
    if (!target) return;
    const ui = useUIStore.getState();
    const session = getChatSession(selectedGroupId, ui.chatSessions);
    const shown = shownChatFilter(session.chatFilter, {
      pinned: pinnedTabOffered,
      attachments: !webReadOnly,
    });
    // A task's conversation counts even under a window: closing the window would bring it back
    // over the message.
    const taskOpen = !!getTaskView(selectedGroupId);
    const inPlace =
      !taskOpen &&
      session.chatSenderFilter.length === 0 &&
      (shown === "all" || (shown === "user" && matchesChatFilters(target, "user", [])));
    state.settleChatWindowPending(selectedGroupId, pending.requestId);
    // A message the view already shows whole is marked where it is: a jump would open a new
    // view and lay the list out again under the reader.
    if (
      inPlace &&
      !bucket.chatWindow &&
      highlightVisibleMessageRef.current?.(pending.centerEventId)
    ) {
      clearOpenedMessageFromUrl();
      return;
    }
    if (bucket.chatWindow) closeChatWindow(selectedGroupId);
    if (!inPlace) {
      if (taskOpen) useTaskViewStore.getState().close();
      ui.setChatSenderFilter(selectedGroupId, []);
      ui.setChatFilter(selectedGroupId, "all");
    }
    clearOpenedMessageFromUrl();
    setLiveJump({
      groupId: selectedGroupId,
      eventId: pending.centerEventId,
      requestId: ++nextLiveJumpIdRef.current,
      filter: inPlace ? shown : "all",
    });
  }, [
    chatWindowPending,
    closeChatWindow,
    events,
    landingReady,
    pinnedTabOffered,
    selectedGroupId,
    webReadOnly,
  ]);

  const handleContextReady = useCallback(() => {
    if (!chatWindow || !selectedGroupId || !contextCenterInLive) return;
    const state = useGroupStore.getState();
    const bucket = selectChatBucketState(state, selectedGroupId);
    const ui = useUIStore.getState();
    const session = getChatSession(selectedGroupId, ui.chatSessions);
    const params = new URLSearchParams(window.location.search);
    const el = scrollRef?.current;
    const row =
      el &&
      Array.from(el.querySelectorAll<HTMLElement>('[data-message-row="true"]')).find(
        (node) => node.dataset.messageId === chatWindow.centerEventId,
      );
    if (
      !el ||
      !row ||
      state.selectedGroupId !== selectedGroupId ||
      !groupMessagesVisible(selectedGroupId, ui) ||
      bucket.chatWindow !== chatWindow ||
      bucket.chatWindowPending ||
      !bucket.hasLoadedTail ||
      getTaskView(selectedGroupId) ||
      shownChatFilter(session.chatFilter, {
        pinned: pinnedTabOffered,
        attachments: !webReadOnly,
      }) !== "all" ||
      session.chatSenderFilter.length ||
      !bucket.events.some((event) => event.id === chatWindow.centerEventId) ||
      (params.get("group") && params.get("group") !== selectedGroupId) ||
      (params.get("event") && params.get("event") !== chatWindow.centerEventId)
    )
      return;
    // The reader has not acted here, so the target is at the context's reading top; the live list
    // opens it at its own, which on a phone lies below the chrome laid over the list.
    const eventId = chatWindow.centerEventId;
    const restoreFocus = el.contains(document.activeElement);
    setLiveJump({
      groupId: selectedGroupId,
      eventId,
      requestId: ++nextLiveJumpIdRef.current,
      filter: "all",
      ...(chatWindow.highlight === false ? { highlight: false as const } : {}),
    });
    exitChatWindow();
    if (restoreFocus)
      requestAnimationFrame(() => {
        if (
          useGroupStore.getState().selectedGroupId === selectedGroupId &&
          document.activeElement === document.body
        ) {
          scrollRef?.current?.focus({ preventScroll: true });
        }
      });
  }, [
    chatWindow,
    contextCenterInLive,
    exitChatWindow,
    scrollRef,
    selectedGroupId,
    pinnedTabOffered,
    webReadOnly,
  ]);
  // A message still on its way owns the next landing; the window on screen stays as it is.
  const onContextReady =
    landingReady &&
    inChatWindow &&
    !chatWindowPending &&
    hasLoadedTail &&
    chatFilter === "all" &&
    senders.length === 0 &&
    contextCenterInLive
      ? handleContextReady
      : undefined;

  // Both return controls use this path; automatic target-preserving handoff
  // still uses exitChatWindow directly. Do not acknowledge unread messages
  // until the live list actually reports that its bottom is visible. With keepPlace,
  // as on the way back to a filtered conversation, that view reopens where it was read;
  // otherwise the conversation opens at its newest message.
  const returnToLatest = useCallback(
    (requestFocus = false, keepPlace = false) => {
      if (!inChatWindow || !chatWindow || !selectedGroupId) return false;
      const state = useGroupStore.getState();
      const ui = useUIStore.getState();
      const bucket = selectChatBucketState(state, selectedGroupId);
      const params = new URLSearchParams(window.location.search);
      if (
        state.selectedGroupId !== selectedGroupId ||
        !groupMessagesVisible(selectedGroupId, ui) ||
        bucket.chatWindow !== chatWindow ||
        (params.get("group") && params.get("group") !== selectedGroupId) ||
        (params.get("event") && params.get("event") !== chatWindow.centerEventId)
      )
        return false;
      const restoreFocus = requestFocus || !!scrollRef?.current?.contains(document.activeElement);
      setLiveJump(null);
      // The place saved before the window opened is still the view's own: the window
      // saves none of its scrolling.
      if (!keepPlace)
        setChatScrollSnapshot(selectedGroupId, {
          coordinateVersion: CHAT_SCROLL_SNAPSHOT_COORDINATE_VERSION,
          mode: "follow",
          anchorId: "",
          offsetPx: 0,
          updatedAt: Date.now(),
        });
      exitChatWindow();
      if (restoreFocus)
        requestAnimationFrame(() => {
          if (
            useGroupStore.getState().selectedGroupId === selectedGroupId &&
            document.activeElement === document.body
          ) {
            scrollRef?.current?.focus({ preventScroll: true });
          }
        });
      return true;
    },
    [chatWindow, exitChatWindow, inChatWindow, scrollRef, selectedGroupId, setChatScrollSnapshot],
  );
  // Leaving search puts the reader back in the view and at the place saved when search opened,
  // whatever opening its results did to the list. The list being left saves its own place as
  // it unmounts, so the restored place is written again after that.
  const pendingChatPlaceRef = useRef<{ groupId: string; place: ChatScrollSnapshot } | null>(null);
  const restoreChatPlace = useCallback(
    (snapshot: ChatScrollSnapshot | null) => {
      if (!selectedGroupId) return;
      const place: ChatScrollSnapshot = {
        ...(snapshot ?? {
          coordinateVersion: CHAT_SCROLL_SNAPSHOT_COORDINATE_VERSION,
          mode: "follow",
          anchorId: "",
          offsetPx: 0,
        }),
        updatedAt: Date.now(),
      };
      setChatScrollSnapshot(selectedGroupId, place);
      pendingChatPlaceRef.current = { groupId: selectedGroupId, place };
      setLiveJump(null);
      if (inChatWindow) exitChatWindow();
    },
    [exitChatWindow, inChatWindow, selectedGroupId, setChatScrollSnapshot],
  );
  useLayoutEffect(() => {
    const pending = pendingChatPlaceRef.current;
    if (!pending) return;
    pendingChatPlaceRef.current = null;
    if (useGroupStore.getState().selectedGroupId === pending.groupId)
      setChatScrollSnapshot(pending.groupId, pending.place);
  });
  const handleScrollButtonForView = useCallback(() => {
    if (inChatWindow) return void returnToLatest();
    handleScrollButtonClick();
  }, [handleScrollButtonClick, inChatWindow, returnToLatest]);
  // Pressing Return to latest is the reader's newer choice: a message on its way from outside
  // stops here, so its late read cannot take the view back. Reaching the bottom by scrolling
  // does not end it, and a newer request the button never saw stays.
  const returnToLatestByButton = useCallback(() => {
    const pending = chatWindowPending;
    const state = useGroupStore.getState();
    if (
      !inChatWindow &&
      pending?.mode === "go" &&
      !pending.restore &&
      state.selectedGroupId === selectedGroupId &&
      groupMessagesVisible(selectedGroupId, useUIStore.getState())
    )
      state.settleChatWindowPending(selectedGroupId, pending.requestId);
    handleScrollButtonForView();
  }, [chatWindowPending, handleScrollButtonForView, inChatWindow, selectedGroupId]);

  const handleReachedContextEnd = useCallback(
    (initial: boolean, atBottom: boolean) => {
      if (!chatWindow || !selectedGroupId) return false;
      const state = useGroupStore.getState();
      const bucket = selectChatBucketState(state, selectedGroupId);
      const ui = useUIStore.getState();
      const session = getChatSession(selectedGroupId, ui.chatSessions);
      const params = new URLSearchParams(window.location.search);
      const active = document.activeElement;
      const el = scrollRef?.current;
      const editing =
        active instanceof HTMLElement &&
        !!el?.contains(active) &&
        (active.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(active.tagName));
      if (
        editing ||
        state.selectedGroupId !== selectedGroupId ||
        !groupMessagesVisible(selectedGroupId, ui) ||
        bucket.chatWindow !== chatWindow ||
        (params.get("group") && params.get("group") !== selectedGroupId) ||
        (params.get("event") && params.get("event") !== chatWindow.centerEventId)
      )
        return false;
      // The window keeps reading forward while another message is on its way; only handing the
      // view back to the live list waits for that message.
      if (chatWindow.hasMoreAfter) {
        if (initial || chatWindow.isLoadingAfter || chatWindow.afterError) return false;
        void loadMoreChatWindowAfter(selectedGroupId);
        return true;
      }
      if (
        !atBottom ||
        bucket.chatWindowPending ||
        !bucket.hasLoadedTail ||
        getTaskView(selectedGroupId) ||
        shownChatFilter(session.chatFilter, {
          pinned: pinnedTabOffered,
          attachments: !webReadOnly,
        }) !== "all" ||
        session.chatSenderFilter.length ||
        !contextTailInLive ||
        !bucket.events.some((event) => event.id === contextTailId)
      )
        return false;
      if (
        initial &&
        (!contextCenterInLive ||
          liveTailId !== contextTailId ||
          String(
            bucket.events.filter((event) => event.kind === "chat.message").at(-1)?.id || "",
          ) !== contextTailId)
      )
        return false;
      const restoreFocus = !!el?.contains(active);
      handleScrollButtonClick();
      exitChatWindow();
      if (restoreFocus)
        requestAnimationFrame(() => {
          if (
            useGroupStore.getState().selectedGroupId === selectedGroupId &&
            document.activeElement === document.body
          ) {
            scrollRef?.current?.focus({ preventScroll: true });
          }
        });
      return false;
    },
    [
      chatWindow,
      contextCenterInLive,
      contextTailId,
      contextTailInLive,
      exitChatWindow,
      handleScrollButtonClick,
      liveTailId,
      loadMoreChatWindowAfter,
      scrollRef,
      selectedGroupId,
      pinnedTabOffered,
      webReadOnly,
    ],
  );
  const onReachedContextEnd =
    landingReady &&
    inChatWindow &&
    chatWindow &&
    (chatWindow.hasMoreAfter
      ? !chatWindow.isLoadingAfter && !chatWindow.afterError
      : !chatWindowPending && chatFilter === "all" && senders.length === 0)
      ? handleReachedContextEnd
      : undefined;
  const onLoadNewerContext =
    inChatWindow && chatWindow?.hasMoreAfter
      ? () => void loadMoreChatWindowAfter(selectedGroupId)
      : undefined;

  const sendMessage = useCallback(async () => {
    if (sendInFlightRef.current) return; // keyboard shortcut can bypass UI state; keep send single-flight locally
    if (!selectedGroupId) return;
    const groupAtSend = useGroupStore.getState();
    const latestSelectedGroupId = String(groupAtSend.selectedGroupId || "").trim();
    if (latestSelectedGroupId !== selectedGroupId) return;
    // The window the message was sent from, by its landing: paging replaces the window object
    // but keeps the landing, and a later landing on the same message is another window.
    const windowAtSend = selectChatBucketState(groupAtSend, selectedGroupId).chatWindow;
    const windowLandingAtSend = windowAtSend
      ? { center: windowAtSend.centerEventId, landing: windowAtSend.landing }
      : null;
    const composerStateSnapshot = useComposerStore.getState();
    const routingSnapshot = buildComposerSendRoutingSnapshot({
      selectedGroupId: latestSelectedGroupId,
      activeGroupId: composerStateSnapshot.activeGroupId,
      destGroupId: composerStateSnapshot.destGroupId,
    });
    if (!routingSnapshot.composerGroupSettled) return;
    const originGroupId = routingSnapshot.selectedGroupId;
    const draftTextSnapshot = String(composerStateSnapshot.composerText || "").trim();
    const draftFilesSnapshot = composerStateSnapshot.composerFiles.slice();
    if (
      draftFilesSnapshot.length === 0 &&
      (!draftTextSnapshot || composerStateSnapshot.taskPrefillId)
    )
      return;
    const replyTargetSnapshot = composerStateSnapshot.replyTarget;
    const thread = replyTargetSnapshot?.crossGroup;
    const dstGroup = thread?.groupId ?? routingSnapshot.destGroupId;
    const isCrossGroup = !!thread || routingSnapshot.isCrossGroup;
    // A fixed reply has no editable recipients. Live member lists must
    // not change the retry key or turn it into a local optimistic send.
    const toTextSnapshot = thread ? "" : composerStateSnapshot.toText;
    const localToTokensSnapshot = buildComposerSendRecipientTokens({
      toText: toTextSnapshot,
      isCrossGroup: false,
      validRecipientSet,
      crossGroupValidRecipientSet,
    });
    const crossToTokensSnapshot = buildComposerSendRecipientTokens({
      toText: toTextSnapshot,
      isCrossGroup: true,
      validRecipientSet,
      crossGroupValidRecipientSet,
    });
    const unresolvedRecipients = unavailableComposerRecipients({
      toText: toTextSnapshot,
      isCrossGroup,
      replyTarget: composerStateSnapshot.replyTarget,
      validRecipientSet,
      crossGroupValidRecipientSet,
    });
    // Dropping a formerly valid recipient can route a message to the Group's
    // default audience. Keep the draft instead of silently changing its target.
    const slash = parseSlashCommandInput(composerStateSnapshot.composerText, slashCommands);
    if (unresolvedRecipients.length > 0 && slash?.item.sourceType !== "dynamic_tool") {
      showError(
        t("recipientUnavailable", {
          defaultValue:
            "One or more recipients are unavailable. Check the recipients before sending.",
        }),
      );
      return;
    }
    const sendPlanTargets = buildComposerSendPlanTargets({
      selectedGroupId: originGroupId,
      dstGroupId: dstGroup,
      isCrossGroup,
      text: composerStateSnapshot.composerText,
      groupMentionTokens: composerGroupMentionTokens,
      groups: composerRouteGroups,
    });
    const sendsCrossGroup = sendPlanTargets.some((target) => target.isCrossGroup);
    const sendsLocal = sendPlanTargets.some((target) => !target.isCrossGroup);
    const { text: txt, files: composerFilesSnapshot } = prepareComposerMessage({
      text: draftTextSnapshot,
      files: draftFilesSnapshot,
      targets: sendPlanTargets,
    });
    const slashGuardSendGroupId = sendsCrossGroup
      ? sendPlanTargets.find((target) => target.isCrossGroup)?.groupId || dstGroup
      : dstGroup;
    if (
      slash &&
      (await tryExecuteSlashCommand({
        text: composerStateSnapshot.composerText,
        composerFilesCount: composerFilesSnapshot.length,
        hasReplyTarget: !!composerStateSnapshot.replyTarget,
        replyTarget: composerStateSnapshot.replyTarget,
        hasQuotedPresentationRef: !!composerStateSnapshot.quotedPresentationRef,
        hasQuotedVoiceDocumentRef: !!composerStateSnapshot.quotedVoiceDocumentRef,
        sendGroupId: slashGuardSendGroupId,
      }))
    ) {
      return;
    }
    const quotedPresentationRefSnapshot = composerStateSnapshot.quotedPresentationRef;
    const quotedVoiceDocumentRefSnapshot = composerStateSnapshot.quotedVoiceDocumentRef;
    // Local delegation hints are not instructions for another Group.
    const composedRefs: MessageRef[] = thread
      ? []
      : [
          ...(quotedPresentationRefSnapshot ? [quotedPresentationRefSnapshot] : []),
          ...(quotedVoiceDocumentRefSnapshot ? [quotedVoiceDocumentRefSnapshot] : []),
          ...buildComposerConnectGroupRefs(
            composerStateSnapshot.composerText,
            composerGroupMentionTokens,
          ),
          ...buildComposerLocalGroupRouteRefs({
            text: composerStateSnapshot.composerText,
            selectedGroupId,
            tokens: composerGroupMentionTokens,
            groups: composerRouteGroups,
          }),
        ];
    const messageModeSnapshot = messageModeForRecipients(
      replyTargetSnapshot
        ? normalizeReplyMessageMode(composerStateSnapshot.messageMode)
        : composerStateSnapshot.messageMode,
      localToTokensSnapshot,
      !!replyTargetSnapshot?.toChet,
    );
    const assistantTargets =
      sendsLocal &&
      !sendsCrossGroup &&
      !replyTargetSnapshot?.connectInstanceId &&
      messageModeSnapshot !== "mail"
        ? resolveAssistantTargets(localToTokensSnapshot)
        : [];

    const retryKey = retrySendKey({
      groupId: selectedGroupId,
      // The draft as typed: a long draft becomes an attachment named by the current time.
      text: draftTextSnapshot,
      localTo: localToTokensSnapshot,
      crossTo: crossToTokensSnapshot,
      messageMode: messageModeSnapshot,
      replyTarget: replyTargetSnapshot,
      refs: composedRefs,
      sendPlanTargets,
    });
    const failedSend = composerStateSnapshot.retryCandidate;
    const untouchedRetry =
      failedSend?.originGroupId === originGroupId &&
      failedSend.retryKey === retryKey &&
      failedSend.text === composerStateSnapshot.composerText &&
      failedSend.files.length === composerStateSnapshot.composerFiles.length &&
      failedSend.files.every((file, index) => file === composerStateSnapshot.composerFiles[index]);
    const localId = untouchedRetry
      ? failedSend.id
      : `local_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`;
    const failedSnapshot = captureSendComposerState(
      originGroupId,
      localId,
      retryKey,
      composerStateSnapshot,
    );
    const insertLocalAssistantPlaceholders = () => {
      for (const placeholder of buildAssistantPlaceholders(
        assistantTargets,
        localId,
        selectedGroupId,
      )) {
        upsertStreamingEvent(placeholder, selectedGroupId);
      }
    };

    const clearLocalAssistantPlaceholders = () => {
      removeStreamingEventsByPrefix(`local:${localId}:`, selectedGroupId);
    };

    const applyImmediateComposerFeedback = (shouldLockBottom: boolean) => {
      // Consume only the draft being sent. Completion may arrive after the
      // user has composed another draft or switched to another Group.
      const afterClear = clearSendComposerState(originGroupId);
      if (chatAtBottomRef) chatAtBottomRef.current = shouldLockBottom;
      if (selectedGroupId) {
        setShowScrollButton(selectedGroupId, !shouldLockBottom);
      }
      if (shouldLockBottom) {
        nextSendScrollRequestIdRef.current += 1;
        setSendScrollRequest(
          createChatSendScrollRequest(
            nextSendScrollRequestIdRef.current,
            selectedGroupId,
            chatViewKey,
          ),
        );
      }
      return afterClear;
    };

    if (replyTargetSnapshot && sendsCrossGroup && !thread) {
      showError("Cross-group send does not support replies.");
      setDestGroupId(selectedGroupId);
      return;
    }
    if (quotedPresentationRefSnapshot && sendsCrossGroup) {
      showError("Cross-group send does not support quoted presentation views.");
      setDestGroupId(selectedGroupId);
      return;
    }
    if (quotedVoiceDocumentRefSnapshot && sendsCrossGroup) {
      showError("Cross-group send does not support quoted voice documents.");
      setDestGroupId(selectedGroupId);
      return;
    }
    // Preserve reading intent before optimistic rows change the list geometry.
    const shouldLockBottomAfterSend = shouldFollowCurrentSend();
    // Only a send to this Group gets an optimistic row; it also owns the files' preview URLs.
    const optimisticEvent =
      sendsLocal && !sendsCrossGroup
        ? buildOptimisticMessage({
            localId,
            groupId: selectedGroupId,
            text: txt,
            to: localToTokensSnapshot,
            messageMode: messageModeSnapshot,
            replyTarget: replyTargetSnapshot,
            refs: composedRefs,
            files: composerFilesSnapshot,
          })
        : null;
    // A task's view shows only the task's messages, so whether this one joins the list on screen
    // depends on what it names and answers, not on the chat filters behind the view.
    const taskViewAtSend = getDisplayedTaskView(selectedGroupId);
    const sentMessageVisible = taskViewAtSend
      ? !!optimisticEvent &&
        sentMessageShowsInTaskView(
          optimisticEvent,
          taskMembersFor(taskMembersRef.current, taskViewAtSend.taskId),
          taskViewAtSend.taskId,
        )
      : matchesChatFilters(
          { by: "user", data: { message_mode: messageModeSnapshot } } as LedgerEvent,
          chatFilter,
          senders,
        );

    if (optimisticEvent) {
      enqueueOutbox(selectedGroupId, localId, optimisticEvent);
      insertLocalAssistantPlaceholders();
    }

    // The send follows the conversation; a message still on its way would pull it elsewhere.
    useGroupStore.getState().settleChatWindowPending(selectedGroupId);
    const finishPageWork = beginPendingPageWork();
    const uploadController = composerFilesSnapshot.length > 0 ? new AbortController() : null;
    let afterClear: ReturnType<typeof applyImmediateComposerFeedback> | undefined;
    let successfulSendCount = 0;
    try {
      afterClear = applyImmediateComposerFeedback(shouldLockBottomAfterSend && sentMessageVisible);
      sendInFlightRef.current = true;
      setSendInFlight(true);
      uploadAbortRef.current = uploadController;
      setUploadInFlight(!!uploadController);
      const dispatched = await dispatchPreparedMessage({
        selectedGroupId,
        text: txt,
        localTo: localToTokensSnapshot,
        crossTo: crossToTokensSnapshot,
        files: composerFilesSnapshot,
        messageMode: messageModeSnapshot,
        localId,
        refs: composedRefs,
        replyTarget: replyTargetSnapshot,
        sendPlanTargets,
        sendsCrossGroup,
        uploadSignal: uploadController?.signal,
      });
      let resp = dispatched.response;
      successfulSendCount = dispatched.successfulSendCount;
      // A lost response or a gateway's non-JSON error can arrive after the ledger.
      // Look for the actual event: hiding the page can also empty the outbox.
      const uncertain =
        !!optimisticEvent &&
        !resp.ok &&
        (isSendResultUnknown(resp.error?.code) ||
          (resp.error?.code === "HTTP_ERROR" && (resp.error.httpStatus ?? 0) >= 500));
      if (uncertain && failedSnapshot.personEpoch === useComposerStore.getState().personEpoch) {
        const event = selectChatBucketState(useGroupStore.getState(), selectedGroupId).events.find(
          (row) => confirmsLocalSend(row, selectedGroupId, localId),
        );
        if (event) {
          resp = { ok: true, result: { event } };
          successfulSendCount = 1;
        }
      }
      if (!resp.ok) {
        const sendError = resp.error || { code: "send_failed", message: "send failed" };
        // Pending-only outbox: failed sends roll back to the composer.
        removeOutbox(selectedGroupId, localId);
        clearLocalAssistantPlaceholders();
        if (failedSnapshot.personEpoch !== useComposerStore.getState().personEpoch) return;
        const shouldRestoreComposer = shouldRestoreComposerAfterFailedSend(successfulSendCount);
        if (shouldRestoreComposer)
          restoreFailedSendComposerState({ ...failedSnapshot, uncertain }, afterClear);
        const detail =
          thread &&
          (sendError.code === "invalid_recipient" || sendError.code === "reply_target_unavailable")
            ? t("crossGroupReplyUnavailable")
            : formatSendMessageError({ code: sendError.code, message: sendError.message, t });
        showError(
          describeSendFailure(originGroupId, detail),
          uncertain ? { groupId: originGroupId, clientId: localId } : undefined,
        );
        return;
      }
      const result = resp.result as {
        event?: LedgerEvent;
        source_event?: LedgerEvent;
        src_event?: LedgerEvent;
        duplicate?: boolean;
      } | null;
      const canonicalEvent = sendsLocal && !sendsCrossGroup ? result?.event : undefined;
      const sourceEvent = canonicalEvent ?? result?.source_event ?? result?.src_event;

      if (sendsCrossGroup) {
        removeOutbox(selectedGroupId, localId);
      }
      if (canonicalEvent && !sendsCrossGroup) {
        const reconciliation = reconcileCanonicalOutboxEvent(canonicalEvent, selectedGroupId);
        const canonicalEventId = String(reconciliation.event.id || "").trim();
        appendEvent(reconciliation.event, selectedGroupId);
        // A retried send the daemon already accepted returns the old event and starts no new
        // work, so this attempt's queued placeholders would never settle.
        if (result?.duplicate === true) clearLocalAssistantPlaceholders();
        else if (canonicalEventId) {
          promoteStreamingEventsByPrefix(`local:${localId}:`, canonicalEventId, selectedGroupId);
        }
        completeCanonicalOutboxReconciliation(selectedGroupId, reconciliation);
      }
      if (fileInputRef?.current) fileInputRef.current.value = "";
      const currentGroups = useGroupStore.getState();
      const bucketAfterSend = selectChatBucketState(currentGroups, selectedGroupId);
      // A message opened after the send began is on its way; it settles the window itself.
      if (
        windowLandingAtSend &&
        currentGroups.selectedGroupId === selectedGroupId &&
        !bucketAfterSend.chatWindowPending &&
        bucketAfterSend.chatWindow?.centerEventId === windowLandingAtSend.center &&
        bucketAfterSend.chatWindow.landing === windowLandingAtSend.landing
      ) {
        closeChatWindow(selectedGroupId);
        clearOpenedMessageFromUrl();
      }
      // Acceptance is not reading: unread messages clear when the reader reaches the live bottom.
      if (selectedGroupId) setChatMobileSurface(selectedGroupId, "messages");
      const ui = useUIStore.getState();
      const currentSession = getChatSession(selectedGroupId, ui.chatSessions);
      const currentFilter = shownChatFilter(currentSession.chatFilter, {
        pinned: pinnedTabOffered,
        attachments: !webReadOnly,
      });
      const taskViewNow = getDisplayedTaskView(selectedGroupId);
      if (
        sourceEvent?.id &&
        useGroupStore.getState().selectedGroupId === selectedGroupId &&
        (taskViewNow
          ? !sentMessageShowsInTaskView(
              sourceEvent,
              taskMembersFor(taskMembersRef.current, taskViewNow.taskId),
              taskViewNow.taskId,
            )
          : !matchesChatFilters(sourceEvent, currentFilter, currentSession.chatSenderFilter))
      ) {
        const eventId = sourceEvent.id;
        const notice = {
          message: t(taskViewNow ? "sentOutsideTaskView" : "sentOutsideChatFilter"),
          actionLabel: t("viewSentMessage"),
          onAction: () => {
            useUIStore.getState().dismissNotice();
            openSourceMessage(selectedGroupId, eventId, "peek");
          },
        };
        hiddenSendNotice.current = { notice, groupId: selectedGroupId, event: sourceEvent };
        showNotice(notice);
      }
      if (taskViewAtSend) refillAfterSend(selectedGroupId, taskViewAtSend.taskId);
      onMessageSent?.();
    } catch (error) {
      const message = error instanceof Error ? error.message : "send failed";
      // Pending-only outbox: failed sends roll back to the composer.
      removeOutbox(selectedGroupId, localId);
      clearLocalAssistantPlaceholders();
      const shouldRestoreComposer = shouldRestoreComposerAfterFailedSend(successfulSendCount);
      if (shouldRestoreComposer) restoreFailedSendComposerState(failedSnapshot, afterClear);
      showError(describeSendFailure(originGroupId, message));
    } finally {
      uploadAbortRef.current = null;
      setUploadInFlight(false);
      sendInFlightRef.current = false;
      setSendInFlight(false);
      finishPageWork();
    }
  }, [
    selectedGroupId,
    tryExecuteSlashCommand,
    slashCommands,
    validRecipientSet,
    crossGroupValidRecipientSet,
    appendEvent,
    enqueueOutbox,
    removeOutbox,
    showError,
    setDestGroupId,
    closeChatWindow,
    fileInputRef,
    shouldFollowCurrentSend,
    chatFilter,
    senders,
    showNotice,
    openSourceMessage,
    setChatMobileSurface,
    setShowScrollButton,
    onMessageSent,
    refillAfterSend,
    promoteStreamingEventsByPrefix,
    removeStreamingEventsByPrefix,
    resolveAssistantTargets,
    upsertStreamingEvent,
    t,
    composerGroupMentionTokens,
    composerRouteGroups,
    chatAtBottomRef,
    chatViewKey,
    pinnedTabOffered,
    webReadOnly,
  ]);

  // ============ Return ============

  return {
    // Chat state
    chatMessages,
    suggestionSourceMessages: unfilteredLiveChatMessages,
    liveWorkEvents,
    hasAnyChatMessages,
    chatFilter,
    setChatFilter: updateChatFilter,
    chatSenderFilter,
    setChatSenderFilter: updateChatSenderFilter,
    senderHistoryError,
    retrySenderHistory: loadSenderHistory,
    pinnedActive,
    attachmentsActive,
    // The loaded conversation, from which the Attachments list takes messages as they arrive.
    loadedEvents: events,
    pinnedError,
    pinnedUnavailable,
    retryPinned,
    pinnedTabOffered,
    taskView: taskViewActive ? taskView : null,
    prefixOnlyDraft,
    taskViewLoading,
    taskViewError,
    taskViewTruncated,
    taskViewContextIncomplete,
    retryTaskView,
    toggleMessagePin: pinnedTabOffered ? toggleMessagePin : undefined,
    viewMessageContext: (eventId: string) => openSourceMessage(selectedGroupId, eventId, "peek"),
    chatViewKey,
    chatWindowProps,
    chatInitialScrollTargetId,
    chatInitialScrollAnchorId,
    chatInitialScrollAnchorOffsetPx,
    chatInitialScrollOffsetPx,
    chatInitialScrollHighlight,
    chatHighlightEventId,
    liveJumpActive,
    highlightVisibleMessageRef,
    inChatWindow,
    isLoadingHistory: effectiveIsLoadingHistory,
    hasMoreHistory: effectiveHasMoreHistory,
    // The cursor is from the full conversation. A page with no matching rows still advances it.
    userHistoryCursor:
      userChatVisible &&
      hasLoadedTail &&
      !webReadOnly &&
      !senders.length &&
      !taskViewActive &&
      !inChatWindow &&
      !chatWindowPending &&
      !liveJumpActive
        ? events.length >= USER_HISTORY_FILL_LIMIT
          ? null
          : events.find((event) => event.kind === "chat.message")?.id
        : undefined,
    loadMoreHistory:
      taskViewActive || inChatWindow || pinnedActive || attachmentsActive
        ? undefined
        : senders.length > 0
          ? loadSenderHistory
          : loadCurrentGroupHistory,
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
    hasForeman,

    // Composer state
    setComposerText: syncMentionRecipientsFromComposerText,
    composerGroupMentionTokens,
    setComposerGroupMentionTokens,
    composerAgentMentionTokens,
    setComposerAgentMentionTokens,
    composerFiles,
    setComposerFiles,
    removeComposerFile,
    replyTarget,
    quotedPresentationRef,
    quotedVoiceDocumentRef,
    cancelReply,
    clearQuotedPresentationRef: () => setQuotedPresentationRef(null),
    setQuotedVoiceDocumentRef,
    clearQuotedVoiceDocumentRef: () => setQuotedVoiceDocumentRef(null),
    toTokens,
    unavailableRecipients,
    toggleRecipient,
    clearRecipients,
    messageMode,
    setMessageMode,
    destGroupId: sendGroupId,
    setDestGroupId,
    composerGroupSettled,
    composerRouteGroups,
    mentionSuggestions,
    connectMentionStatus: connectMentions.loading
      ? ("loading" as const)
      : connectMentions.incomplete
        ? ("incomplete" as const)
        : undefined,

    // Agent state
    agentStates,
    taskById,

    // Actions
    sendMessage,
    slashCommands,
    copyMessageLink,
    startReply,
    showRecipients,
    relayMessage,
    openSourceMessage,
    exitChatWindow,
    returnToLatest,
    restoreChatPlace,
    handleScrollButtonClick: handleScrollButtonForView,
    returnToLatestByButton,
    handleScrollChange,
    onContextReady,
    onReachedContextEnd,
    onLoadNewerContext,
    handleScrollSnapshot,
    addAgent,
  };
}
