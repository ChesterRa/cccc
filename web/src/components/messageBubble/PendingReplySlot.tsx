import { useContext } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { PendingSummaryContext } from "../../features/pendingReplies/context";
import {
  matchesSubmittedAnswer,
  matchesSubmittedFiles,
  pendingReplyView,
  recordedOption,
} from "../../features/pendingReplies/model";
import {
  EMPTY_REPLY_ENTRY,
  PendingReplyStoreContext,
  replyKey,
  type PendingReplyStoreApi,
} from "../../features/pendingReplies/store";
import type { ReplyAnswer } from "../../features/pendingReplies/types";
import { cancelReplyRequest } from "../../services/api/context";
import { answerPendingReply, type PendingReplyAnswer } from "../../services/api/pendingReplies";
import { useGroupStore } from "../../stores";
import { useUIStore } from "../../stores/useUIStore";
import type { ChatMessageData, LedgerEvent } from "../../types";
import { CHET_PRINCIPAL, isChetAnswer } from "../../utils/chetIdentity";
import { newClientId } from "../../utils/clientId";
import { formatDaemonError } from "../../utils/daemonErrorText";
import { extractCancelledReason } from "../../utils/ledgerEventHandlers";
import { PendingReplyCard } from "./PendingReplyCard";

function ReplyEntry({
  store,
  groupId,
  event,
  onUseComposer,
  checking,
  settled,
}: {
  store: PendingReplyStoreApi;
  groupId: string;
  event: LedgerEvent;
  onUseComposer?: () => void;
  checking?: boolean;
  settled?: boolean;
}) {
  const { t } = useTranslation("chat");
  const summary = useContext(PendingSummaryContext);
  const eventId = event.id!;
  const key = replyKey(groupId, eventId);
  const entry = useStore(store, (state) => state.entries[key] ?? EMPTY_REPLY_ENTRY);
  const prompts = useUIStore((state) => state.showPendingPrompts);
  const view = pendingReplyView(event)!;
  const replyId = event._user_request?.reply_event_id;
  const loadedReply = useGroupStore((groupState) => {
    if (!replyId) return undefined;
    const bucket = groupState.chatByGroup[groupId];
    return (
      bucket?.events.find((item) => item.id === replyId) ??
      bucket?.chatWindow?.events.find((item) => item.id === replyId) ??
      bucket?.senderHistory?.events.find((item) => item.id === replyId)
    );
  });
  const answeredByChet =
    view.state === "answered" &&
    (event._user_request?.reply_by === CHET_PRINCIPAL || isChetAnswer(loadedReply));
  const state =
    entry.closed === "withdrawn" && view.state === "answered"
      ? "answered"
      : (entry.closed ?? (entry.attempt && !answeredByChet ? "pending" : view.state));
  const localOptionId =
    entry.confirmed && entry.draft.selection?.kind === "option" ? entry.draft.selection.id : null;
  const localOption = view.question?.options.find((option) => option.id === localOptionId);
  const answeredOption =
    state === "answered"
      ? (localOption ?? recordedOption(view.question, eventId, event.by ?? "", loadedReply))
      : null;

  const send = async (answer: PendingReplyAnswer, files: readonly File[]) => {
    const previous = store.getState().entries[key]?.attempt;
    let attempt: ReturnType<ReturnType<PendingReplyStoreApi["getState"]>["begin"]>;
    try {
      attempt = store.getState().begin(key, answer, files, newClientId, view.question);
    } catch {
      store.getState().setError(key, "idUnavailable");
      return;
    }
    if (!attempt) return;
    const response = await answerPendingReply(
      groupId,
      eventId,
      attempt.clientId,
      attempt.answer,
      attempt.files,
    ).catch(() => null);
    // The authenticated scope can disappear while the request is in flight.
    if (store.getState().entries[key]?.attempt?.clientId !== attempt.clientId) return;
    const result = response?.ok ? response.result?.event : undefined;
    const data = result?.data as ChatMessageData | undefined;
    if (
      result?.id &&
      result.kind === "chat.message" &&
      result.by === "user" &&
      result.group_id === groupId &&
      data?.reply_to === eventId &&
      Array.isArray(data.to) &&
      data.to.length === 1 &&
      data.to[0] === event.by &&
      data.client_id === attempt.clientId &&
      matchesSubmittedAnswer(attempt.question, attempt.answer, result) &&
      matchesSubmittedFiles(attempt.files, result)
    ) {
      const groups = useGroupStore.getState();
      // A Group whose conversation this page has not read gets the answer from its first
      // read: added alone, it would pass for read history and hold that read back.
      if (groupId === groups.selectedGroupId || groups.chatByGroup[groupId]?.events.length)
        groups.appendEvent(result, groupId);
      groups.updateObligationStatus(eventId, { reply: result }, groupId);
      store.getState().complete(key, attempt.clientId);
      summary?.refresh();
      return;
    }
    const code = response && !response.ok ? String(response.error?.code || "").toLowerCase() : "";
    const details =
      response && !response.ok
        ? (response.error?.details as { state?: unknown } | undefined)
        : undefined;
    if (
      code === "reply_request_closed" &&
      (details?.state === "answered" || details?.state === "cancelled")
    ) {
      store
        .getState()
        .close(key, attempt.clientId, details.state === "answered" ? "answered" : "withdrawn");
      summary?.refresh();
      return;
    }
    // Only errors after the daemon's strict idempotency lookup prove that a
    // previous uncertain attempt did not write an answer.
    const afterLookup = [
      "invalid_source_event",
      "requester_unavailable",
      "requester_unknown",
      "unsupported_request_source",
      "question_unavailable",
    ].includes(code);
    const definite = [
      "invalid_answer",
      "invalid_args",
      "invalid_source_event",
      "requester_unavailable",
      "requester_unknown",
      "unsupported_request_source",
      "question_unavailable",
      // The requester is a session on another computer, which takes text only. It frees a first
      // attempt; how the requester receives can change back, so it proves nothing about an
      // earlier uncertain one.
      "attachments_unsupported",
      "permission_denied",
      "idempotency_conflict",
      // Refused before anything is written: a malformed or too large upload, or a file the
      // Group does not hold. These free a first attempt; after an uncertain one an earlier
      // upload may still be on its way to the write, so they prove nothing about it.
      "invalid_request",
      "attachment_too_large",
      "invalid_attachments",
    ].includes(code);
    const uncertain = previous?.phase === "uncertain" ? !afterLookup : !definite;
    const error = uncertain
      ? "uncertain"
      : code === "requester_unknown"
        ? "requesterUnknown"
        : code === "requester_unavailable"
          ? "unavailable"
          : code === "unsupported_request_source"
            ? "unsupported"
            : code === "attachments_unsupported"
              ? "textOnly"
              : "rejected";
    store.getState().fail(key, attempt.clientId, error, uncertain);
    if (definite) summary?.refresh();
  };
  // A choice without a note stays the original answer, which every daemon accepts.
  const submit = (answer: ReplyAnswer, files: readonly File[]) =>
    void send(
      answer.kind === "other"
        ? { v: 1, text: answer.text }
        : answer.note === undefined
          ? { v: 1, option_id: answer.id }
          : { v: 2, option_id: answer.id, note: answer.note },
      files,
    );
  const closeRequest = async () => {
    const token = store.getState().beginClose(key);
    if (!token) return;
    const response = await cancelReplyRequest(groupId, eventId).catch(() => null);
    if (store.getState().entries[key]?.closingToken !== token) return;
    if (response?.ok) {
      const cancelReason = extractCancelledReason(
        (response.result as { event?: unknown } | undefined)?.event,
      );
      useGroupStore
        .getState()
        .updateObligationStatus(
          eventId,
          cancelReason ? { cancelled: true, cancelReason } : { cancelled: true },
          groupId,
        );
      store.getState().completeClose(key, token, cancelReason);
      summary?.refresh();
      return;
    }
    store
      .getState()
      .failClose(
        key,
        token,
        formatDaemonError(
          response && !response.ok ? response.error : undefined,
          t("pendingReply.closeFailed"),
        ),
      );
  };
  const canCloseRequest = state === "unavailable" || state === "requesterUnknown";
  // Before the first read covering it finishes, a request's missing status is not news:
  // no card, rather than "status unavailable" flashing before the real one.
  if (state === "unknown" && settled === false) return null;
  // With 'Waiting for you' indicators off, a request without a question reads as an
  // ordinary message, answered with the usual Reply. A question keeps its choices, and
  // an answer already being sent keeps its card so that it can still be retried.
  if (
    !prompts &&
    (event.data as ChatMessageData | undefined)?.question == null &&
    !entry.attempt &&
    !answeredByChet
  )
    return null;
  return (
    <PendingReplyCard
      groupId={groupId}
      question={entry.attempt ? entry.attempt.question : view.question}
      state={state}
      draft={entry.draft}
      sending={entry.attempt?.phase === "sending"}
      uncertain={entry.attempt?.phase === "uncertain"}
      checking={checking}
      error={entry.error ? t(`pendingReply.${entry.error}`) : undefined}
      showRetainedDraft={!entry.confirmed}
      answeredByChet={answeredByChet}
      answeredOption={answeredOption}
      cancelReason={state === "withdrawn" ? (entry.cancelReason ?? view.cancelReason) : undefined}
      closing={canCloseRequest && !!entry.closingToken}
      closeError={canCloseRequest && entry.closeError ? entry.closeError : undefined}
      quiet={!prompts}
      onDraftChange={(draft) => store.getState().setDraft(key, draft)}
      onSubmit={submit}
      onRetry={() => {
        if (entry.attempt) void send(entry.attempt.answer, entry.attempt.files);
      }}
      onUseComposer={onUseComposer}
      onCloseRequest={canCloseRequest ? () => void closeRequest() : undefined}
    />
  );
}

export function PendingReplySlot({
  event,
  groupId,
  readOnly,
  onUseComposer,
  checking,
  settled,
}: {
  event: LedgerEvent;
  groupId: string;
  readOnly?: boolean;
  /** Absent where the request's Group composer is not on screen. */
  onUseComposer?: () => void;
  checking?: boolean;
  /** False until a status read has covered the request; absent where none is made. */
  settled?: boolean;
}) {
  const store = useContext(PendingReplyStoreContext);
  if (readOnly || !store || !groupId || !event.id || !pendingReplyView(event)) return null;
  return (
    <ReplyEntry
      store={store}
      groupId={groupId}
      event={event}
      onUseComposer={onUseComposer}
      checking={checking}
      settled={settled}
    />
  );
}
