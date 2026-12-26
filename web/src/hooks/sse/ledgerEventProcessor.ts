import i18n from "../../i18n";
import { clearActorsReadOnlyRequest } from "../../services/api/base";
import { useGroupStore, useModalStore, useUIStore } from "../../stores";
import { getCachedGroupActors } from "../../stores/groupStoreCore";
import { groupMessagesVisible } from "../../stores/useUIStore";
import { signalBacklogChanged } from "../../stores/backlogSignals";
import type { Actor, ChatMessageData, LedgerEvent } from "../../types";
import { chetGeneration, isChetAnswer, isChetMessage } from "../../utils/chetIdentity";
import {
  extractMailReadData,
  extractCancelledReason,
  extractCancelledSourceEventId,
  extractFailedExit,
  extractRuntimeDeliveryData,
  getActorRefreshMode,
  getRecipientActorIdsForEvent,
  hasRenderableChatMessageContent,
  initializeObligationStatus,
  initializeReadStatus,
  isActorActivityEvent,
  isChatMessageEvent,
  isMailReadEvent,
  isReplyRequestCancelledEvent,
  isRuntimeDeliveryEvent,
  isContextSyncEvent,
  isPresentationClearEvent,
  isPresentationPublishEvent,
  memberStopShown,
  shouldIncrementUnread,
} from "../../utils/ledgerEventHandlers";
import { getPresentationMessageRefs, getPresentationRefStatus } from "../../utils/presentationRefs";
import { isRuntimeUnobservable } from "../../utils/terminalWorkingState";
import {
  completeCanonicalOutboxReconciliation,
  reconcileCanonicalOutboxEvent,
} from "../../utils/chatOutboxReconciliation";
import {
  computeGroupRuntimeFromActorActivityUpdates,
  getRuntimeStatusFallbackForGroup,
} from "./runtimeStatus";

type GroupState = ReturnType<typeof useGroupStore.getState>;
type UiState = ReturnType<typeof useUIStore.getState>;
type ModalState = ReturnType<typeof useModalStore.getState>;

function earlierObservation(incoming?: string | null, current?: string | null): boolean {
  if (!incoming || !current || incoming === current) return false;
  const left = Date.parse(incoming);
  const right = Date.parse(current);
  if (left !== right) return left < right;
  // Date.parse accounts for UTC offsets but truncates the daemon's microseconds.
  const fraction = (stamp: string) => (stamp.match(/\.(\d+)/)?.[1] || "").replace(/0+$/, "");
  return fraction(incoming) < fraction(current);
}

export type LedgerEventProcessorDeps = {
  alreadyProcessed?: boolean;
  actors: Actor[];
  activeTab: string;
  chatAtBottom: boolean;
  onContextSync: () => void;
  onGroupScopeChanged: () => void;
  appendEvent: GroupState["appendEvent"];
  updateReadStatus: GroupState["updateReadStatus"];
  updateObligationStatus: GroupState["updateObligationStatus"];
  incrementActorUnread: GroupState["incrementActorUnread"];
  incrementWebModelQueued: GroupState["incrementWebModelQueued"];
  updateActorActivity: GroupState["updateActorActivity"];
  updateGroupRuntimeState: GroupState["updateGroupRuntimeState"];
  promoteStreamingEventsByPrefix: GroupState["promoteStreamingEventsByPrefix"];
  removeStreamingEvent: GroupState["removeStreamingEvent"];
  clearEmptyStreamingEventsForActor: GroupState["clearEmptyStreamingEventsForActor"];
  refreshActors: GroupState["refreshActors"];
  refreshPresentation: GroupState["refreshPresentation"];
  incrementChatUnread: UiState["incrementChatUnread"];
  showError: UiState["showError"];
  markPresentationSlotAttention: ModalState["markPresentationSlotAttention"];
  clearPresentationSlotAttention: ModalState["clearPresentationSlotAttention"];
};

// A shared list read that left before this event may still be out: reload from a new one.
function reloadActorList(groupId: string, deps: LedgerEventProcessorDeps): void {
  clearActorsReadOnlyRequest(groupId);
  void deps.refreshActors(groupId, { includeUnread: false });
}

// A user message (including work delegated through Chet) can restore access
// without an actor event. Broadcast recipients alone do not regain access.
function mayRestoreAccess(groupId: string, event: LedgerEvent, store: GroupState): boolean {
  if (groupId !== store.selectedGroupId) return false;
  const data = event.data as ChatMessageData;
  const to = data.to;
  if (!Array.isArray(to) || !to.length || "answer" in data) return false;
  if (event.by !== "user") {
    const group = store.groupDoc;
    if (
      group?.group_id !== groupId ||
      !isChetMessage(event, chetGeneration(group)) ||
      isChetAnswer(event)
    ) {
      return false;
    }
  }
  return store.actors.some(
    (actor) =>
      actor.enabled === false &&
      (to.includes(actor.id) || (actor.role === "foreman" && to.includes("@foreman"))),
  );
}

export function processLedgerEvent(
  groupId: string,
  event: LedgerEvent,
  deps: LedgerEventProcessorDeps,
): void {
  const eventId = String(event.id || "").trim();
  const store = useGroupStore.getState();
  const bucket = store.chatByGroup[groupId];
  const alreadyApplied = !!eventId && !!deps.alreadyProcessed;
  // A sparse-view fetch can beat the live event without the reader reaching
  // it. It does not suppress the chat count; its actor badges need a refresh
  // because their last server snapshot may already include this event.
  const seenElsewhere =
    !!eventId &&
    [bucket?.events, bucket?.senderHistory?.events, bucket?.chatWindow?.events].some((events) =>
      events?.some((item) => item.id === eventId),
    );
  if (isContextSyncEvent(event)) {
    // A backlog write is a file change, not a Context write: it carries no version, and the
    // task board has nothing to read again unless the same event also changed tasks.
    const data = event.data as { backlog?: unknown; changes?: unknown } | undefined;
    if (data?.backlog) signalBacklogChanged(groupId);
    const changes = Array.isArray(data?.changes) ? data.changes : [];
    const backlogOnly =
      !!data?.backlog &&
      changes.length > 0 &&
      changes.every((change) =>
        String((change as { op?: unknown } | null)?.op || "").startsWith("backlog."),
      );
    if (!backlogOnly) deps.onContextSync();
    return;
  }
  if (isActorActivityEvent(event)) {
    const actors = event.data?.actors;
    const terminalProgramOnly = event.data?.terminal_program_only === true;
    if (Array.isArray(actors) && actors.length > 0) {
      const current = new Map<string, Actor>();
      if (store.selectedGroupId === groupId) {
        for (const actor of store.internalRuntimeActorsByGroup[groupId] || [])
          current.set(actor.id, actor);
        for (const actor of store.actors) current.set(actor.id, actor);
      }
      // A stopped or unobservable member must still clear the previous observation.
      const retained: Actor[] = [];
      const updates = actors.filter((row) => {
        const actor = current.get(row.id);
        if (
          !terminalProgramOnly &&
          actor &&
          row.running &&
          earlierObservation(row.effective_working_updated_at, actor.effective_working_updated_at)
        ) {
          retained.push(actor);
          return false;
        }
        return true;
      });
      if (!updates.length) return;
      if (terminalProgramOnly) {
        deps.updateActorActivity(updates, groupId, true);
      } else {
        deps.updateActorActivity(updates, groupId);
        deps.updateGroupRuntimeState(
          groupId,
          computeGroupRuntimeFromActorActivityUpdates(
            [...deps.actors.map((actor) => current.get(actor.id) ?? actor), ...retained],
            updates,
            getRuntimeStatusFallbackForGroup(store, groupId),
          ),
        );
      }
      if (
        store.selectedGroupId === groupId &&
        updates.some((row) => {
          const shown = current.get(row.id);
          const incoming = row.terminal_program_status;
          const currentReport = shown?.terminal_program_status;
          return (
            // Only the list row can confirm whether a managed member that just woke
            // for a message needs the user's terminal. A pending start alone cannot.
            (!terminalProgramOnly &&
              shown !== undefined &&
              ((isRuntimeUnobservable(shown) && !isRuntimeUnobservable(row)) ||
                (row.running &&
                  row.effective_working_reason === "managed_agent_session_pending" &&
                  (!shown.running ||
                    shown.effective_working_reason !== row.effective_working_reason)))) ||
            ((incoming?.state || currentReport?.state) &&
              incoming?.session_started_at !== currentReport?.session_started_at)
          );
        })
      ) {
        // This also covers the first report from a terminal and a lost observation.
        reloadActorList(groupId, deps);
      }
    }
    return;
  }
  if (isPresentationPublishEvent(event)) {
    void deps.refreshPresentation(groupId);
    const slotId = String(event.data?.slot_id || "").trim();
    if (slotId) deps.markPresentationSlotAttention(groupId, slotId);
    return;
  }
  if (isPresentationClearEvent(event)) {
    void deps.refreshPresentation(groupId);
    for (const slot of Array.isArray(event.data?.cleared_slots) ? event.data.cleared_slots : []) {
      const slotId = String(slot || "").trim();
      if (slotId) deps.clearPresentationSlotAttention(groupId, slotId);
    }
    return;
  }
  if (isMailReadEvent(event)) {
    const data = extractMailReadData(event);
    if (data) deps.updateReadStatus(data.eventId, data.actorId, groupId);
    if (getActorRefreshMode(event) === "unread") {
      void deps.refreshActors(groupId, { includeUnread: true });
    }
    return;
  }
  if (isRuntimeDeliveryEvent(event)) {
    const data = extractRuntimeDeliveryData(event);
    if (data) {
      deps.updateObligationStatus(
        data.eventId,
        {
          actorId: data.actorId,
          deliveryState: data.state,
          deliveryReason: data.reason,
          deliveryReasonCode: data.reasonCode,
          deliveryEvidence: data.evidence,
          waitingReason: data.waitingReason,
        },
        groupId,
      );
    }
    // Reload until the member shows the refusal; a manual-start hint reloads every time.
    const shown = data && memberStopShown(data.reasonCode);
    if (
      data &&
      shown &&
      !(
        store.selectedGroupId === groupId &&
        store.actors.some((actor) => actor.id === data.actorId && shown(actor))
      )
    ) {
      reloadActorList(groupId, deps);
    }
    return;
  }
  if (isReplyRequestCancelledEvent(event)) {
    if (event.data?.connect_cancel) deps.appendEvent(event, groupId);
    const sourceEventId = extractCancelledSourceEventId(event);
    if (sourceEventId) {
      const cancelReason = extractCancelledReason(event);
      deps.updateObligationStatus(
        sourceEventId,
        cancelReason ? { cancelled: true, cancelReason } : { cancelled: true },
        groupId,
      );
    }
    return;
  }
  if (["group.set_active_scope", "group.attach", "group.detach_scope"].includes(event.kind || "")) {
    deps.onGroupScopeChanged();
  }
  const reconciliation = reconcileCanonicalOutboxEvent(event, groupId);
  const nextEvent = reconciliation.event;
  // Hiding runtime tabs does not remove recipients from the user's messages.
  const statusActors =
    nextEvent.by === "user" && isChatMessageEvent(nextEvent)
      ? store.selectedGroupId === groupId
        ? store.actors
        : getCachedGroupActors(groupId)
      : deps.actors;
  initializeReadStatus(nextEvent, statusActors);
  initializeObligationStatus(nextEvent, statusActors);
  // A read can beat the live event. appendEvent deduplicates the live list;
  // processed events may have been trimmed and must not be appended again.
  if (!deps.alreadyProcessed) deps.appendEvent(nextEvent, groupId);

  // Nothing else says so: Start Group would just look ignored.
  const exit = deps.alreadyProcessed ? null : extractFailedExit(nextEvent);
  if (exit) {
    const actor = deps.actors.find((item) => item.id === exit.actorId);
    deps.showError(
      i18n.t("actors:memberExited", {
        name: actor?.title || exit.actorId,
        code: exit.code,
        defaultValue: "{{name}} stopped (exit code {{code}}). Check its terminal.",
      }),
    );
  }

  if (isChatMessageEvent(nextEvent)) {
    const data = nextEvent.data as ChatMessageData;
    const streamId = String(data?.stream_id || "").trim();
    if (streamId) deps.removeStreamingEvent(streamId, groupId);

    const clientId = String(data?.client_id || "").trim();
    const canonicalEventId = String(nextEvent.id || "").trim();
    if (nextEvent.by === "user" && clientId && hasRenderableChatMessageContent(nextEvent)) {
      if (canonicalEventId) {
        deps.promoteStreamingEventsByPrefix(`local:${clientId}:`, canonicalEventId, groupId);
      }
      completeCanonicalOutboxReconciliation(groupId, reconciliation);
    }

    const replyTo = String(data?.reply_to || "").trim();
    const replyBy = String(nextEvent.by || "").trim();
    if (replyTo && replyBy) {
      deps.updateObligationStatus(replyTo, { reply: nextEvent }, groupId);
    }
    if (hasRenderableChatMessageContent(nextEvent) && replyBy && replyBy !== "user") {
      deps.clearEmptyStreamingEventsForActor(replyBy, groupId);
    }
    if (replyBy !== "user") {
      const needsAttention = data?.message_mode === "request_reply";
      for (const ref of getPresentationMessageRefs(data?.refs)) {
        if (needsAttention || getPresentationRefStatus(ref, data, event) === "needs_user") {
          const slotId = String(ref.slot_id || "").trim();
          if (slotId) deps.markPresentationSlotAttention(groupId, slotId);
        }
      }
    }
    if (!alreadyApplied && data?.message_mode === "mail") {
      const recipients = getRecipientActorIdsForEvent(nextEvent, deps.actors);
      if (recipients.length > 0) {
        if (seenElsewhere) void deps.refreshActors(groupId, { includeUnread: true });
        else deps.incrementActorUnread(recipients);
      }
    } else if (
      !alreadyApplied &&
      (data?.message_mode === "send" || data?.message_mode === "request_reply")
    ) {
      const recipients = getRecipientActorIdsForEvent(nextEvent, deps.actors);
      if (seenElsewhere && recipients.length > 0) {
        void deps.refreshActors(groupId, { includeUnread: true });
      } else {
        if (recipients.length > 0) deps.incrementWebModelQueued(recipients);
        if (mayRestoreAccess(groupId, nextEvent, store)) reloadActorList(groupId, deps);
      }
    }
  }

  if (
    !alreadyApplied &&
    shouldIncrementUnread(
      nextEvent,
      deps.activeTab === "chat" && groupMessagesVisible(groupId, useUIStore.getState()),
      deps.chatAtBottom,
    )
  ) {
    deps.incrementChatUnread(groupId);
  }
  const refreshMode = getActorRefreshMode(nextEvent);
  if (refreshMode === "unread") {
    void deps.refreshActors(groupId, { includeUnread: true });
  } else if (refreshMode === "readonly") {
    reloadActorList(groupId, deps);
  }
}
