import { useMemo } from "react";
import type { OutboxEntry } from "../../stores/chatOutboxStore";
import type { GroupChatBucket } from "../../stores/groupStoreCore";
import { getChatSession } from "../../stores/useUIStore";
import type { Actor, GroupDoc, LedgerEvent, ObligationStatus } from "../../types";
import { isFormalChatMessageEvent } from "../../utils/chatSend";
import { hasRenderableChatMessageContent } from "../../utils/ledgerEventHandlers";
import { browserGroupRecipientIds } from "../../utils/webModelDeliveryStatus";
import {
  shouldRestoreScrollSnapshot,
  shouldShowInConversation,
  toVisibleConversationEvent,
} from "./chatTabBasics";
import {
  buildUnfilteredLiveChatMessages,
  mergeVisibleChatMessages,
  sortChatMessages,
} from "./chatMessageOrdering";
import {
  collapseActorStreamingPlaceholders,
  dedupeStreamingEvents,
  dropOrphanQueuedPlaceholders,
} from "./chatStreamingProjection";
import { resolveChatListHistoryState } from "./chatListHistoryState";
import { resolveInitialChatScroll } from "./chatScrollFocus";
import { matchesChatFilters } from "./chatMessageFilters";
import { useChatSenderHistory } from "./useChatSenderHistory";
import { collectTaskConversation } from "../../features/taskView/taskConversationModel";
import { useTaskConversation } from "../../features/taskView/useTaskConversation";
import { usePinnedMessages } from "../../features/pins/usePinnedMessages";

const EMPTY_SENDERS: readonly string[] = [];
const EMPTY_IDS: readonly string[] = [];
const EMPTY_MEMBERS: ReadonlySet<string> = new Set();
// Bound automatic reads by the history still in memory, before filtering by recipient.
const USER_HISTORY_FILL_LIMIT = 600;

type ChatEmptyState = "ready" | "hydrating" | "business_empty" | "filtered_empty";

// A browser member's delivery only moves forward: an unsettled one settles, and an unverified
// one can still be confirmed. A copy showing an earlier step is the older copy.
function laterBrowserDelivery(was: string, now: string): boolean {
  return (
    ((was === "" || was === "claimed") && (now === "ambiguous" || now === "accepted")) ||
    (was === "ambiguous" && now === "accepted")
  );
}

export function useChatMessageView(input: {
  selectedGroupId: string;
  liveJump: {
    groupId: string;
    eventId: string;
    requestId: number;
    filter: ReturnType<typeof getChatSession>["chatFilter"];
    highlight?: false;
  } | null;
  events: LedgerEvent[];
  streamingEvents: LedgerEvent[];
  outboxEntries: Pick<OutboxEntry, "localId" | "event">[];
  chatWindow: GroupChatBucket["chatWindow"];
  chatFilter: ReturnType<typeof getChatSession>["chatFilter"];
  senders?: readonly string[];
  /** The task whose conversation replaces the full one; empty shows the full conversation. */
  taskId?: string;
  scrollSnapshot: ReturnType<typeof getChatSession>["scrollSnapshot"];
  hasLoadedTail: boolean;
  hasMoreHistory: boolean;
  isLoadingHistory: boolean;
  groupDoc: GroupDoc | null;
  groupContext: unknown;
  groupSettings: unknown;
  actors: Actor[];
  needsActors: boolean;
}) {
  const senders = input.senders ?? EMPTY_SENDERS;
  const inChatWindow =
    !!input.chatWindow &&
    String(input.chatWindow.groupId || "") === String(input.selectedGroupId || "");
  // A task's conversation takes the place of the filters while it is open.
  const taskId = inChatWindow ? "" : String(input.taskId || "").trim();
  const task = useTaskConversation(input.selectedGroupId, taskId);
  const pinned = usePinnedMessages(
    input.selectedGroupId,
    input.chatFilter === "pinned" && !inChatWindow && !taskId,
  );
  // Attachments lists its own rows, read from the server, in place of the conversation list.
  const attachmentsActive = input.chatFilter === "attachments" && !inChatWindow && !taskId;
  // Pinned, Attachments and task conversations are server projections; they filter by sender
  // themselves.
  const projection = pinned.active || task.active || attachmentsActive;
  const senderHistory = useChatSenderHistory(
    input.selectedGroupId,
    projection ? EMPTY_SENDERS : senders,
  );
  const conversationEvents = senders.length === 0 ? input.events : senderHistory.events;
  const historyLoaded = senders.length === 0 ? input.hasLoadedTail : senderHistory.loaded;
  // A jump lands in All, or in User-related when that view shows the message.
  const liveJump =
    !inChatWindow &&
    input.liveJump?.groupId === input.selectedGroupId &&
    input.liveJump.filter === input.chatFilter &&
    (input.chatFilter === "all" || input.chatFilter === "user") &&
    !senders.length &&
    !taskId
      ? input.liveJump
      : null;
  // Each landing opens its own window, also on the message the window already shows.
  const viewKey =
    inChatWindow && input.chatWindow
      ? `${input.selectedGroupId}:window:${input.chatWindow.centerEventId}${input.chatWindow.landing !== undefined ? `:${input.chatWindow.landing}` : ""}`
      : taskId
        ? `${input.selectedGroupId}:task:${taskId}`
        : `${input.selectedGroupId}:live:${input.chatFilter}:${JSON.stringify(senders)}${liveJump ? `:jump:${liveJump.requestId}` : ""}`;
  const orderState = useMemo(
    () => ({ viewKey, map: new Map<string, number>(), next: 0 }),
    [viewKey],
  );

  const liveWorkEvents = useMemo(() => {
    const canonical = input.events.filter((event) => event.kind === "chat.message");
    const streams = dedupeStreamingEvents(
      input.streamingEvents.filter((event) => event.kind === "chat.message"),
    );
    return dropOrphanQueuedPlaceholders(canonical, collapseActorStreamingPlaceholders(streams));
  }, [input.events, input.streamingEvents]);

  const unfilteredLiveEvents = useMemo(
    () => buildUnfilteredLiveChatMessages(input.events, input.outboxEntries, orderState),
    [input.events, input.outboxEntries, orderState],
  );
  const unfilteredLiveChatMessages = useMemo(
    () => unfilteredLiveEvents.map(toVisibleConversationEvent),
    [unfilteredLiveEvents],
  );

  const liveChatMessages = useMemo(() => {
    const canonical = conversationEvents
      .filter(isFormalChatMessageEvent)
      .filter(shouldShowInConversation)
      .map(toVisibleConversationEvent);
    const canonicalClientIds = new Set(
      canonical
        .filter(hasRenderableChatMessageContent)
        .map((event) => {
          const data =
            event.data && typeof event.data === "object"
              ? (event.data as { client_id?: unknown })
              : null;
          return typeof data?.client_id === "string" ? data.client_id.trim() : "";
        })
        .filter(Boolean),
    );
    const pending = input.outboxEntries
      .filter((entry) => !canonicalClientIds.has(entry.localId))
      .map((entry) => entry.event);
    const merged = mergeVisibleChatMessages(
      canonical,
      [],
      pending,
      senders.length ? { map: new Map(), next: 0 } : orderState,
    );
    const ordered = senders.length ? merged : sortChatMessages(merged, new Map());
    return ordered.filter((event) => matchesChatFilters(event, input.chatFilter, senders));
  }, [conversationEvents, input.chatFilter, input.outboxEntries, orderState, senders]);

  const chatMessages = useMemo(() => {
    if (!inChatWindow || !input.chatWindow) return liveChatMessages;
    return input.chatWindow.events
      .filter(isFormalChatMessageEvent)
      .filter(shouldShowInConversation)
      .map(toVisibleConversationEvent);
  }, [inChatWindow, input.chatWindow, liveChatMessages]);
  // Pins are read over the complete ledger. Keep unpinned rows until the user leaves the view.
  // The task's messages come from the server search over the whole history and from the
  // loaded conversation, so one sent or received while the view is open joins it at once.
  const taskConversation = useMemo(
    () =>
      task.active
        ? collectTaskConversation(task.events, unfilteredLiveEvents, taskId, task.serverMemberIds)
        : null,
    [task.active, task.events, task.serverMemberIds, taskId, unfilteredLiveEvents],
  );
  // A pinned row is read when the view opens. In a message to several browser Web Model
  // members, each member's delivery may since have moved on in the loaded copy, which live
  // receipts keep current; the row takes only such a step, and nothing else from that copy.
  const pinnedEvents = useMemo(() => {
    if (!pinned.active) return pinned.events;
    const loaded = new Map(unfilteredLiveEvents.map((event) => [event.id, event]));
    return pinned.events.map((event) => {
      const own = event._obligation_status;
      const live = event.id ? loaded.get(event.id)?._obligation_status : undefined;
      if (!own || !live) return event;
      // The same members the row names, so the two never disagree on which messages apply.
      const members = browserGroupRecipientIds(event, input.actors);
      if (members.length < 2) return event;
      let next: Record<string, ObligationStatus> | null = null;
      for (const id of members) {
        const now = live[id];
        if (!now || !laterBrowserDelivery(own[id].delivery_state, now.delivery_state)) continue;
        next ??= { ...own };
        next[id] = {
          ...own[id],
          delivery_state: now.delivery_state,
          delivery_reason: now.delivery_reason,
          delivery_reason_code: now.delivery_reason_code,
          delivery_evidence: now.delivery_evidence,
          waiting_reason: now.waiting_reason,
        };
      }
      return next ? { ...event, _obligation_status: next } : event;
    });
  }, [pinned.active, pinned.events, input.actors, unfilteredLiveEvents]);
  const displayedMessages = useMemo(() => {
    if (taskConversation) return taskConversation.events.map(toVisibleConversationEvent);
    return pinned.active
      ? pinnedEvents.filter((event) => !senders.length || senders.includes(event.by ?? ""))
      : chatMessages;
  }, [taskConversation, pinned.active, pinnedEvents, senders, chatMessages]);

  const hasAnyChatMessages = useMemo(
    () =>
      input.events.some(
        (event) => isFormalChatMessageEvent(event) && shouldShowInConversation(event),
      ) ||
      input.outboxEntries.length > 0 ||
      senderHistory.events.length > 0,
    [input.events, input.outboxEntries, senderHistory.events.length],
  );
  const initialScroll = useMemo(
    () =>
      resolveInitialChatScroll({
        snapshot:
          !inChatWindow && shouldRestoreScrollSnapshot(input.scrollSnapshot, viewKey)
            ? input.scrollSnapshot!
            : null,
        viewKey,
        conversation: unfilteredLiveChatMessages,
        view: displayedMessages,
        exactOnly: projection,
      }),
    [
      displayedMessages,
      inChatWindow,
      input.scrollSnapshot,
      projection,
      unfilteredLiveChatMessages,
      viewKey,
    ],
  );
  const historyState = resolveChatListHistoryState({
    selectedGroupId: input.selectedGroupId,
    chatFilter: input.chatFilter,
    senderFiltered: senders.length > 0,
    filteredMessageCount: displayedMessages.length,
    hasAnyChatMessages,
    inChatWindow,
    hasLoadedTail: historyLoaded,
    hasMoreHistory: senders.length === 0 ? input.hasMoreHistory : senderHistory.hasMore,
    isLoadingHistory: senders.length === 0 ? input.isLoadingHistory : senderHistory.loading,
  });
  const effectiveIsLoadingHistory = task.active
    ? task.loading
    : pinned.active
      ? pinned.loading
      : historyState.isLoadingHistory;
  // All pins arrive in one read.
  const effectiveHasMoreHistory = !task.active && !pinned.active && historyState.hasMoreHistory;
  const hydratedDoc =
    !!input.groupDoc &&
    input.groupDoc.group_id === input.selectedGroupId &&
    (Object.prototype.hasOwnProperty.call(input.groupDoc, "scopes") ||
      Object.prototype.hasOwnProperty.call(input.groupDoc, "active_scope_key"));
  const settledActors =
    !!input.selectedGroupId &&
    (input.actors.length > 0 || input.groupContext !== null || input.groupSettings !== null);
  const emptyState: ChatEmptyState =
    // The Attachments list says itself when it is loading or empty.
    displayedMessages.length > 0 || attachmentsActive
      ? "ready"
      : task.active
        ? !task.loaded && !task.error
          ? "hydrating"
          : "filtered_empty"
        : pinned.active
          ? !pinned.loaded && !pinned.error
            ? "hydrating"
            : "filtered_empty"
          : !input.selectedGroupId
            ? "business_empty"
            : historyState.isFilteredEmpty
              ? "filtered_empty"
              : effectiveIsLoadingHistory ||
                  effectiveHasMoreHistory ||
                  !hydratedDoc ||
                  (input.needsActors && !settledActors)
                ? "hydrating"
                : "business_empty";

  const centerEventId = inChatWindow ? input.chatWindow?.centerEventId : undefined;
  return {
    inChatWindow,
    chatViewKey: viewKey,
    liveWorkEvents,
    unfilteredLiveChatMessages,
    chatMessages: displayedMessages,
    hasAnyChatMessages,
    chatInitialScrollAnchorId: liveJump?.eventId || initialScroll.anchorId,
    // A jump opens at the reading top, never at another view's saved place.
    chatInitialScrollAnchorOffsetPx: liveJump ? undefined : initialScroll.anchorOffsetPx,
    chatInitialScrollOffsetPx: initialScroll.scrollOffsetPx,
    chatInitialScrollHighlight: liveJump
      ? liveJump.highlight !== false
      : initialScroll.highlight === true,
    liveJumpActive: !!liveJump,
    chatWindowProps:
      inChatWindow && input.chatWindow
        ? {
            centerEventId: input.chatWindow.centerEventId,
            mode: input.chatWindow.mode ?? "peek",
            landing: input.chatWindow.landing,
            hasMoreBefore: input.chatWindow.hasMoreBefore,
            hasMoreAfter: input.chatWindow.hasMoreAfter,
            isLoadingAfter: input.chatWindow.isLoadingAfter === true,
            afterError: input.chatWindow.afterError === true,
          }
        : null,
    chatInitialScrollTargetId: centerEventId,
    // A window put back as it was, as on leaving search, does not flash its message again.
    chatHighlightEventId: input.chatWindow?.highlight === false ? undefined : centerEventId,
    effectiveIsLoadingHistory,
    effectiveHasMoreHistory,
    // An empty page of matches still advances the selected conversation's cursor.
    userHistoryCursor:
      input.chatFilter !== "user" || !historyLoaded
        ? undefined
        : conversationEvents.length >= USER_HISTORY_FILL_LIMIT
          ? null
          : conversationEvents.find((event) => event.kind === "chat.message")?.id,
    chatEmptyState: emptyState,
    senderHistoryError: senders.length === 0 ? "" : senderHistory.error,
    loadSenderHistory: senderHistory.loadMore,
    pinnedActive: pinned.active,
    attachmentsActive,
    pinnedError: pinned.active && pinned.error,
    pinnedUnavailable: pinned.active ? pinned.unavailable : EMPTY_IDS,
    retryPinned: pinned.refresh,
    taskViewActive: task.active,
    taskViewLoading: task.active && task.loading,
    taskViewError: task.active && task.error,
    taskViewTruncated: task.active && task.truncated,
    taskViewContextIncomplete: !!taskConversation?.contextIncomplete,
    taskViewMemberIds: taskConversation?.memberIds ?? EMPTY_MEMBERS,
    retryTaskView: task.refresh,
  };
}
